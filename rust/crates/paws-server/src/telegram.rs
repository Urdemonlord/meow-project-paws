//! Telegram adapter for Paws, Phase 12 (A21).
//!
//! The same bot Hermes already runs: `@aleistermbot`
//! (id 7990434526). Paws is a discussion endpoint for that bot,
//! NOT a second bot (Arya, 23 Nov 2026: "bot yg sama kan gunanya
//! buat biar kamu bisa diskusi"). One Telegram chat maps to one
//! persistent Paws room (the regnull/openbot pattern from the
//! Lark/OpenBot research report §3.1), via long-polling
//! `getUpdates`: Paws needs no public URL, so no webhook.
//!
//! ## Handover (NOT done here, see `PHASE12-AUDIT.md`)
//!
//! Telegram long-polling allows exactly ONE consumer per token.
//! While Hermes still polls, Paws must not. At deploy time the
//! Hermes gateway polling is switched off first, then Paws
//! starts polling. Two pollers on the same token steal each
//! other's updates (same failure as the Hermes multiplex
//! conflict of 9-10 Nov 2026).
//!
//! ## Security
//!
//! - The token comes from `PAWS_TELEGRAM_BOT_TOKEN` in the
//!   server env only (on the VPS it lives in
//!   `/home/meowlabs/paws.env`). It is NEVER printed, logged,
//!   stored in the repo, or returned in any API response. Every
//!   error string in this module is built from fixed text, HTTP
//!   status codes, or Telegram's own `description` field: a
//!   `reqwest::Error` is never formatted, because its Display
//!   includes the request URL, and the URL contains the token.
//! - Only allowlisted chats get a room. Today that is the DM
//!   Hermes already knows (id 7890561449) plus whatever
//!   `PAWS_TELEGRAM_ALLOWED_CHATS` lists (comma-separated chat
//!   ids, for the Meowlabs Project group, whose numeric id was
//!   not known in the sandbox). Any other chat that writes to
//!   the bot is counted in `telegram_denied`: no room, no reply.
//! - Inbound messages are recorded in the room as-is and WAIT
//!   for Arya or an agent. There is no auto-reply and no fake
//!   agent answer: a Telegram message is a room message like
//!   any other. Outbound traffic is only the relay of messages
//!   Arya or an agent actually wrote in a linked room.
//! - The `getUpdates` offset is persisted (`telegram_state`,
//!   migration 017), so a restart never re-processes an update.
//!   The per-chat relay cursor (`telegram_chats.
//!   last_relayed_message_id`) likewise survives restarts, so a
//!   room message is never sent to Telegram twice.
//!
//! ## What is NOT handled
//!
//! Only text messages are recorded. Photos, stickers, voice,
//! and other non-text updates advance the offset but are not
//! turned into room messages (recorded honestly in the audit,
//! not faked as text). Group topics (Hermes uses topic 2250
//! and 508 in the Meowlabs Project group) are not split into
//! separate rooms: one chat, one room.

use std::collections::HashMap;
use std::sync::Mutex;

use paws_core::{Message, WorkspaceStore};
use serde::{Deserialize, Serialize};

/// Telegram Bot API base. The public default; override with
/// `PAWS_TELEGRAM_API_BASE` only for tests (a local mock) or a
/// self-hosted Bot API server.
pub const DEFAULT_API_BASE: &str = "https://api.telegram.org";

/// The DM Hermes already knows. Always allowed; the group id is
/// added through `PAWS_TELEGRAM_ALLOWED_CHATS` at deploy time
/// (it was not known in the sandbox).
pub const ALLOWED_DM_CHAT_ID: i64 = 7890561449;

/// The bot this adapter shares with Hermes. Shown in status
/// responses: a username is not a secret.
pub const BOT_USERNAME: &str = "aleistermbot";

/// Marker appended to the sender name of an inbound Telegram
/// message in the room ("haryaafendi (Telegram)"), so the room
/// shows where it came from, and so the outbound relay can tell
/// Telegram-originated messages apart from Arya/agent messages
/// without any schema change.
pub const TELEGRAM_SENDER_SUFFIX: &str = " (Telegram)";

/// Config for the Telegram client, read from the environment
/// only. No secret is ever written to code, config files, or
/// the repo.
#[derive(Clone, Debug)]
pub struct TelegramConfig {
    pub api_base: String,
    pub token: String,
    /// Chat ids that get a room: the known DM plus
    /// `PAWS_TELEGRAM_ALLOWED_CHATS`.
    pub allowed_chats: Vec<i64>,
}

impl TelegramConfig {
    /// Reads `PAWS_TELEGRAM_API_BASE` (default `DEFAULT_API_BASE`),
    /// `PAWS_TELEGRAM_BOT_TOKEN`, and `PAWS_TELEGRAM_ALLOWED_CHATS`
    /// (comma-separated chat ids). Returns `None` unless the token
    /// is set and non-empty. `get` is injected so tests can pass
    /// a fake env.
    pub fn from_env_vars(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let api_base = get("PAWS_TELEGRAM_API_BASE")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_BASE.to_string());
        let token = get("PAWS_TELEGRAM_BOT_TOKEN")?;
        if token.trim().is_empty() {
            return None;
        }
        let mut allowed_chats = vec![ALLOWED_DM_CHAT_ID];
        if let Some(list) = get("PAWS_TELEGRAM_ALLOWED_CHATS") {
            for part in list.split(',') {
                if let Ok(id) = part.trim().parse::<i64>() {
                    if !allowed_chats.contains(&id) {
                        allowed_chats.push(id);
                    }
                }
            }
        }
        Some(Self {
            api_base: api_base.trim_end_matches('/').to_string(),
            token,
            allowed_chats,
        })
    }

    pub fn from_env() -> Option<Self> {
        Self::from_env_vars(|k| std::env::var(k).ok())
    }

    pub fn is_allowed(&self, chat_id: i64) -> bool {
        self.allowed_chats.contains(&chat_id)
    }
}

/// What `/api/telegram/status` reports. The bot username is
/// public; the token is never included.
#[derive(Clone, Debug, Serialize)]
pub struct TelegramStatus {
    pub configured: bool,
    /// The watcher loop is alive and attempts a poll every cycle
    /// whenever a token is configured. It says nothing about the
    /// last poll: see `reachable` / `last_error`.
    pub polling: bool,
    pub bot_username: Option<String>,
    pub last_update_id: i64,
    pub linked_chats: usize,
    pub denied_chats: usize,
    /// Whether the last poll cycle succeeded.
    pub reachable: bool,
    pub last_error: Option<String>,
}

/// One `getUpdates` item. Only the fields Paws uses are typed;
/// the rest of the Telegram payload is ignored.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct TelegramUpdate {
    pub update_id: i64,
    #[serde(default)]
    pub message: Option<TelegramMessage>,
}

/// One Telegram message (text only for this phase).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct TelegramMessage {
    pub message_id: i64,
    #[serde(default)]
    pub date: i64,
    #[serde(default)]
    pub text: Option<String>,
    pub chat: TelegramChat,
    #[serde(default)]
    pub from: Option<TelegramUser>,
}

/// The chat a message arrived in. `kind` is Telegram's `type`:
/// `private`, `group`, `supergroup`, or `channel`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct TelegramChat {
    pub id: i64,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
}

/// The Telegram user who sent a message.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct TelegramUser {
    pub id: i64,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub first_name: String,
}

#[derive(Clone, Debug, Deserialize)]
struct GetUpdatesResponse {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    result: Vec<TelegramUpdate>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct GetMeResponse {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    result: Option<GetMeResult>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct GetMeResult {
    #[serde(default)]
    username: Option<String>,
}

/// Parse a raw `getUpdates` body. Pure, so tests can feed it a
/// recorded payload without any network. An `ok: false` body is
/// an error carrying Telegram's own `description` (never the
/// token: Telegram never echoes it).
pub fn parse_updates(body: &str) -> Result<Vec<TelegramUpdate>, String> {
    let parsed: GetUpdatesResponse =
        serde_json::from_str(body).map_err(|e| format!("Telegram getUpdates JSON rusak: {e}"))?;
    if !parsed.ok {
        return Err(format!(
            "Telegram menolak getUpdates: {}",
            parsed
                .description
                .unwrap_or_else(|| "tanpa keterangan".to_string())
        ));
    }
    Ok(parsed.result)
}

/// The next `getUpdates` offset after a batch: one past the
/// highest update id seen, so nothing is processed twice.
/// `0` when the batch is empty (no offset to advance).
pub fn next_offset(updates: &[TelegramUpdate]) -> i64 {
    updates
        .iter()
        .map(|u| u.update_id)
        .max()
        .map(|m| m + 1)
        .unwrap_or(0)
}

/// Display name for a chat: the group title for groups, the
/// username (else first name) for DMs. Never the bare numeric id
/// alone: a room called "Telegram: 7890561449" tells Arya nothing.
pub fn display_name_for_chat(chat: &TelegramChat, from: Option<&TelegramUser>) -> String {
    if chat.kind == "group" || chat.kind == "supergroup" {
        if let Some(title) = &chat.title {
            if !title.trim().is_empty() {
                return title.trim().to_string();
            }
        }
    }
    if let Some(user) = from {
        if let Some(username) = &user.username {
            if !username.trim().is_empty() {
                return username.trim().to_string();
            }
        }
        if !user.first_name.trim().is_empty() {
            return user.first_name.trim().to_string();
        }
    }
    if let Some(username) = &chat.username {
        if !username.trim().is_empty() {
            return username.trim().to_string();
        }
    }
    format!("chat {}", chat.id)
}

/// The Paws room name for a Telegram chat.
pub fn room_name_for_chat(chat: &TelegramChat, from: Option<&TelegramUser>) -> String {
    format!("Telegram: {}", display_name_for_chat(chat, from))
}

/// The sender name an inbound message gets in the room. The
/// ` (Telegram)` suffix marks its origin and lets the outbound
/// relay skip it later.
pub fn sender_name_for_message(message: &TelegramMessage) -> String {
    let display = match &message.from {
        Some(user) => {
            if let Some(username) = &user.username {
                if !username.trim().is_empty() {
                    username.trim().to_string()
                } else if !user.first_name.trim().is_empty() {
                    user.first_name.trim().to_string()
                } else {
                    format!("pengguna {}", user.id)
                }
            } else if !user.first_name.trim().is_empty() {
                user.first_name.trim().to_string()
            } else {
                format!("pengguna {}", user.id)
            }
        }
        None => "Telegram".to_string(),
    };
    format!("{display}{TELEGRAM_SENDER_SUFFIX}")
}

/// Whether a room message came from Telegram (and must never be
/// relayed back to Telegram).
pub fn is_telegram_message(sender: &str) -> bool {
    sender.ends_with(TELEGRAM_SENDER_SUFFIX)
}

/// One row of `telegram_chats`: a chat and its persistent room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TelegramChatLink {
    pub chat_id: i64,
    pub room_id: String,
    pub chat_title: String,
    /// Id of the last room message relayed to this chat. The
    /// relay resumes after it; an empty string means "from the
    /// first message in the room".
    pub last_relayed_message_id: String,
}

/// One row of `telegram_denied`, kept in memory and persisted
/// with the rest of the state.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DeniedEntry {
    first_seen: i64,
    last_seen: i64,
    hits: i64,
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A transport failure, described WITHOUT the underlying error:
/// `reqwest::Error`'s Display includes the request URL, and the
/// URL contains the bot token. Only the failure kind is kept.
fn transport_error(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "Telegram tidak menjawab dalam batas waktu".to_string()
    } else if e.is_connect() {
        "Telegram tidak terjangkau".to_string()
    } else {
        "Telegram tidak terjangkau".to_string()
    }
}

/// The Telegram client. `config` is `None` when the env vars are
/// absent: every call then fails fast with "not configured" and
/// the server reports that status instead of attempting a poll.
/// `pool` is `Some` when the server hands over its SQLite pool:
/// the offset, chat links, and denied counts are then persisted
/// in `telegram_state` / `telegram_chats` / `telegram_denied`
/// (migration 017) and survive restarts. With `None` (tests,
/// memory mode) the state lives in memory only.
pub struct TelegramClient {
    config: Option<TelegramConfig>,
    http: reqwest::Client,
    bot_username: Mutex<Option<String>>,
    last_error: Mutex<Option<String>>,
    last_poll_ok: Mutex<Option<bool>>,
    last_update_id: Mutex<i64>,
    links: Mutex<HashMap<i64, TelegramChatLink>>,
    denied: Mutex<HashMap<i64, DeniedEntry>>,
    pool: Option<sqlx::sqlite::SqlitePool>,
    state_loaded: Mutex<bool>,
}

impl TelegramClient {
    pub fn new(config: Option<TelegramConfig>) -> Self {
        Self::with_pool(config, None)
    }

    pub fn with_pool(
        config: Option<TelegramConfig>,
        pool: Option<sqlx::sqlite::SqlitePool>,
    ) -> Self {
        Self {
            config,
            // Long-poll timeout is 30s; the HTTP client must
            // outlive it or every poll dies as a timeout.
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(45))
                .user_agent("paws-server/0.1 (Telegram adapter)")
                .build()
                .expect("building the Telegram HTTP client"),
            bot_username: Mutex::new(None),
            last_error: Mutex::new(None),
            last_poll_ok: Mutex::new(None),
            last_update_id: Mutex::new(0),
            links: Mutex::new(HashMap::new()),
            denied: Mutex::new(HashMap::new()),
            pool,
            state_loaded: Mutex::new(false),
        }
    }

    // Kept for tests / unconfigured use: the server builds the
    // client with `from_env_with_pool` instead.
    #[allow(dead_code)]
    pub fn from_env() -> Self {
        Self::new(TelegramConfig::from_env())
    }

    /// Like `from_env`, but the client persists its state in the
    /// given pool (migration 017). This is the constructor the
    /// server uses.
    pub fn from_env_with_pool(pool: sqlx::sqlite::SqlitePool) -> Self {
        Self::with_pool(TelegramConfig::from_env(), Some(pool))
    }

    pub fn configured(&self) -> bool {
        self.config.is_some()
    }

    /// The cached bot username from `getMe`, if the watcher has
    /// fetched it already. `None` before the first successful
    /// poll: the status endpoint never calls the network itself.
    pub fn bot_username(&self) -> Option<String> {
        self.bot_username.lock().ok().and_then(|g| g.clone())
    }

    pub fn last_update_id(&self) -> i64 {
        self.last_update_id.lock().map(|g| *g).unwrap_or(0)
    }

    pub fn linked_chats(&self) -> usize {
        self.links.lock().map(|g| g.len()).unwrap_or(0)
    }

    pub fn denied_chats(&self) -> usize {
        self.denied.lock().map(|g| g.len()).unwrap_or(0)
    }

    async fn set_error(&self, error: Option<String>) {
        if let Ok(mut guard) = self.last_error.lock() {
            *guard = error;
        }
    }

    fn set_poll_ok(&self, ok: bool) {
        if let Ok(mut guard) = self.last_poll_ok.lock() {
            *guard = Some(ok);
        }
    }

    /// Current status for `/api/telegram/status`. Makes NO
    /// network call: `bot_username` is the cached `getMe`
    /// result, `reachable` is the last poll's outcome.
    pub async fn status(&self) -> TelegramStatus {
        let configured = self.configured();
        let (bot_username, last_error, last_poll_ok) = (
            self.bot_username(),
            self.last_error.lock().ok().and_then(|g| g.clone()),
            self.last_poll_ok.lock().ok().and_then(|g| *g),
        );
        TelegramStatus {
            configured,
            polling: configured,
            bot_username,
            last_update_id: self.last_update_id(),
            linked_chats: self.linked_chats(),
            denied_chats: self.denied_chats(),
            reachable: last_poll_ok.unwrap_or(false),
            last_error,
        }
    }

    /// The Bot API URL for one method. Private on purpose: the
    /// URL embeds the token, so it must never reach a log line,
    /// an error string, or a response. Callers only ever see the
    /// fixed error text from `transport_error` / the HTTP status.
    fn api_url(&self, method: &str) -> Option<String> {
        self.config
            .as_ref()
            .map(|c| format!("{}/bot{}/{}", c.api_base, c.token, method))
    }

    /// `GET getMe` → the bot username, cached. Fails fast when
    /// unconfigured. The error never contains the token or URL.
    pub async fn get_me(&self) -> Result<String, String> {
        let url = self
            .api_url("getMe")
            .ok_or_else(|| "Telegram belum dikonfigurasi".to_string())?;
        let resp = self.http.get(&url).send().await.map_err(transport_error)?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail: String = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("description")
                        .and_then(|d| d.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(format!(
                "Telegram menolak getMe (HTTP {}): {}",
                status.as_u16(),
                detail
            ));
        }
        let parsed: GetMeResponse =
            serde_json::from_str(&body).map_err(|_| "Telegram getMe JSON rusak".to_string())?;
        if !parsed.ok {
            return Err(format!(
                "Telegram menolak getMe: {}",
                parsed
                    .description
                    .unwrap_or_else(|| "tanpa keterangan".to_string())
            ));
        }
        let username = parsed
            .result
            .and_then(|r| r.username)
            .ok_or_else(|| "Telegram getMe tanpa username".to_string())?;
        if let Ok(mut guard) = self.bot_username.lock() {
            *guard = Some(username.clone());
        }
        self.set_error(None).await;
        Ok(username)
    }

    /// `GET getUpdates?offset&timeout` (long-poll). `offset` is
    /// `None` on the very first poll. Returns the updates; the
    /// caller advances the offset with `next_offset` and persists
    /// it. Fails fast when unconfigured.
    pub async fn get_updates(
        &self,
        offset: Option<i64>,
        timeout_secs: u64,
    ) -> Result<Vec<TelegramUpdate>, String> {
        let url = self
            .api_url("getUpdates")
            .ok_or_else(|| "Telegram belum dikonfigurasi".to_string())?;
        let mut req = self.http.get(&url);
        if let Some(offset) = offset {
            req = req.query(&[("offset", offset)]);
        }
        req = req.query(&[("timeout", timeout_secs)]);
        let resp = req.send().await.map_err(transport_error)?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail: String = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("description")
                        .and_then(|d| d.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(format!(
                "Telegram menolak getUpdates (HTTP {}): {}",
                status.as_u16(),
                detail
            ));
        }
        parse_updates(&body)
    }

    /// `POST sendMessage { chat_id, text }`. Fails fast when
    /// unconfigured. The error never contains the token or URL.
    pub async fn send_message(&self, chat_id: i64, text: &str) -> Result<(), String> {
        let url = self
            .api_url("sendMessage")
            .ok_or_else(|| "Telegram belum dikonfigurasi".to_string())?;
        let resp = self
            .http
            .post(&url)
            .json(&serde_json::json!({ "chat_id": chat_id, "text": text }))
            .send()
            .await
            .map_err(transport_error)?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail: String = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("description")
                        .and_then(|d| d.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            return Err(format!(
                "Telegram menolak sendMessage (HTTP {}): {}",
                status.as_u16(),
                detail
            ));
        }
        Ok(())
    }

    /// Record a poll outcome for the status endpoint: success
    /// clears the last error, failure keeps it.
    pub async fn record_poll_result(&self, result: &Result<Vec<TelegramUpdate>, String>) {
        match result {
            Ok(_) => {
                self.set_poll_ok(true);
                self.set_error(None).await;
            }
            Err(e) => {
                self.set_poll_ok(false);
                self.set_error(Some(e.clone())).await;
            }
        }
    }

    /// Advance the in-memory offset (the watcher persists it
    /// with `save_state_to_db` after the cycle).
    pub fn advance_offset(&self, offset: i64) {
        if let Ok(mut guard) = self.last_update_id.lock() {
            if offset > *guard {
                *guard = offset;
            }
        }
    }

    /// The link for a chat, if this chat already has a room.
    pub fn link_for(&self, chat_id: i64) -> Option<TelegramChatLink> {
        self.links
            .lock()
            .ok()
            .and_then(|g| g.get(&chat_id).cloned())
    }

    /// All chat links, for the watcher's outbound relay.
    pub fn links_snapshot(&self) -> Vec<TelegramChatLink> {
        self.links
            .lock()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Load the persisted offset, links, and denied counts from
    /// the pool (migration 017). Once per client; a missing pool
    /// or a missing table is "no state yet", never an error.
    pub async fn load_state_from_db(&self) {
        let needs = {
            let mut loaded = match self.state_loaded.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            let needs = !*loaded;
            *loaded = true;
            needs
        };
        if !needs {
            return;
        }
        let Some(pool) = self.pool.clone() else {
            return;
        };
        if let Ok(row) =
            sqlx::query_as::<_, (i64,)>("SELECT last_update_id FROM telegram_state WHERE id = 1")
                .fetch_optional(&pool)
                .await
        {
            if let Some((offset,)) = row {
                self.advance_offset(offset);
            }
        }
        if let Ok(rows) = sqlx::query_as::<_, (i64, String, String, String)>(
            "SELECT chat_id, room_id, chat_title, last_relayed_message_id FROM telegram_chats",
        )
        .fetch_all(&pool)
        .await
        {
            if let Ok(mut links) = self.links.lock() {
                for (chat_id, room_id, chat_title, last_relayed_message_id) in rows {
                    links.insert(
                        chat_id,
                        TelegramChatLink {
                            chat_id,
                            room_id,
                            chat_title,
                            last_relayed_message_id,
                        },
                    );
                }
            }
        }
        if let Ok(rows) = sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT chat_id, first_seen, last_seen, hits FROM telegram_denied",
        )
        .fetch_all(&pool)
        .await
        {
            if let Ok(mut denied) = self.denied.lock() {
                for (chat_id, first_seen, last_seen, hits) in rows {
                    denied.insert(
                        chat_id,
                        DeniedEntry {
                            first_seen,
                            last_seen,
                            hits,
                        },
                    );
                }
            }
        }
    }

    /// Persist the offset, links, and denied counts to the pool
    /// (migration 017). Best-effort: a failed write is recorded
    /// in `last_error` but never fails the poll cycle; the
    /// in-memory state still works for this process lifetime.
    pub async fn save_state_to_db(&self) {
        let Some(pool) = self.pool.clone() else {
            return;
        };
        let offset = self.last_update_id();
        if let Err(e) = sqlx::query(
            "INSERT INTO telegram_state (id, last_update_id) VALUES (1, ?) \
             ON CONFLICT(id) DO UPDATE SET last_update_id = excluded.last_update_id",
        )
        .bind(offset)
        .execute(&pool)
        .await
        {
            self.set_error(Some(format!("Telegram offset gagal disimpan: {e}")))
                .await;
            return;
        }
        let links: Vec<TelegramChatLink> = self
            .links
            .lock()
            .map(|g| g.values().cloned().collect())
            .unwrap_or_default();
        for link in links {
            if let Err(e) = sqlx::query(
                "INSERT INTO telegram_chats (chat_id, room_id, chat_title, last_relayed_message_id, updated_at) \
                 VALUES (?, ?, ?, ?, ?) \
                 ON CONFLICT(chat_id) DO UPDATE SET room_id = excluded.room_id, \
                 chat_title = excluded.chat_title, \
                 last_relayed_message_id = excluded.last_relayed_message_id, \
                 updated_at = excluded.updated_at",
            )
            .bind(link.chat_id)
            .bind(&link.room_id)
            .bind(&link.chat_title)
            .bind(&link.last_relayed_message_id)
            .bind(now_unix())
            .execute(&pool)
            .await
            {
                self.set_error(Some(format!("Telegram chat gagal disimpan: {e}"))).await;
                return;
            }
        }
        let denied: Vec<(i64, DeniedEntry)> = self
            .denied
            .lock()
            .map(|g| g.iter().map(|(k, v)| (*k, v.clone())).collect())
            .unwrap_or_default();
        for (chat_id, entry) in denied {
            let _ = sqlx::query(
                "INSERT INTO telegram_denied (chat_id, first_seen, last_seen, hits) \
                 VALUES (?, ?, ?, ?) \
                 ON CONFLICT(chat_id) DO UPDATE SET first_seen = excluded.first_seen, \
                 last_seen = excluded.last_seen, hits = excluded.hits",
            )
            .bind(chat_id)
            .bind(entry.first_seen)
            .bind(entry.last_seen)
            .bind(entry.hits)
            .execute(&pool)
            .await;
        }
    }

    /// The outcome of handling one update against the store.
    /// Pure store work (no network): the watcher calls this
    /// inside `spawn_blocking`, then persists the state.
    pub fn process_update(
        &self,
        store: &mut dyn WorkspaceStore,
        update: &TelegramUpdate,
    ) -> ProcessOutcome {
        let Some(message) = &update.message else {
            return ProcessOutcome::Skipped;
        };
        // Text only in this phase: a photo, sticker, or voice
        // note advances the offset but becomes no room message.
        let Some(text) = message.text.as_ref().filter(|t| !t.trim().is_empty()) else {
            return ProcessOutcome::Skipped;
        };
        let chat_id = message.chat.id;
        let Some(config) = self.config.as_ref() else {
            return ProcessOutcome::Skipped;
        };
        if !config.is_allowed(chat_id) {
            let now = now_unix();
            if let Ok(mut denied) = self.denied.lock() {
                let entry = denied.entry(chat_id).or_insert(DeniedEntry {
                    first_seen: now,
                    last_seen: now,
                    hits: 0,
                });
                entry.last_seen = now;
                entry.hits += 1;
            }
            return ProcessOutcome::Denied { chat_id };
        }
        let room_name = room_name_for_chat(&message.chat, message.from.as_ref());
        let sender = sender_name_for_message(message);
        // One project holds every Telegram room, so the rooms
        // stay together in the sidebar instead of scattering.
        let project_id = match store.projects().into_iter().find(|p| p.name == "Telegram") {
            Some(project) => project.id,
            None => store.add_project("Telegram"),
        };
        let (room_id, created_room) = match store
            .rooms_for_project(&project_id)
            .into_iter()
            .find(|r| r.name == room_name)
        {
            Some(room) => (room.id, false),
            None => (store.add_room(&project_id, &room_name), true),
        };
        if room_id.is_empty() {
            return ProcessOutcome::Skipped;
        }
        // Keep the link (chat -> room) so the outbound relay
        // knows where a room's replies go, and so a renamed
        // chat still finds its room.
        if let Ok(mut links) = self.links.lock() {
            links
                .entry(chat_id)
                .and_modify(|link| {
                    link.room_id = room_id.clone();
                    link.chat_title = display_name_for_chat(&message.chat, message.from.as_ref());
                })
                .or_insert(TelegramChatLink {
                    chat_id,
                    room_id: room_id.clone(),
                    chat_title: display_name_for_chat(&message.chat, message.from.as_ref()),
                    last_relayed_message_id: String::new(),
                });
        }
        let message_id = store.add_message(&room_id, &sender, text, None);
        ProcessOutcome::Recorded {
            room_id,
            message_id,
            created_room,
        }
    }

    /// Relay the room messages that Arya or an agent wrote after
    /// the last relayed one to this chat. Telegram-originated
    /// messages (sender ends with ` (Telegram)`) are skipped but
    /// still advance the cursor, so they never block the relay.
    /// Returns the ids that were sent. Stops at the first send
    /// failure (the cursor stays at the last success, so the
    /// failed message is retried next cycle, not lost and not
    /// skipped). `messages` must be in room order (the snapshot
    /// order `messages_for_room` returns).
    pub async fn relay_room_messages(
        &self,
        chat_id: i64,
        messages: &[Message],
    ) -> Result<Vec<String>, String> {
        let start_after = self
            .link_for(chat_id)
            .map(|l| l.last_relayed_message_id)
            .unwrap_or_default();
        // Resume after the cursor. An empty cursor means "from
        // the first message"; a cursor that no longer exists (the
        // message was deleted) also resumes from the first
        // message rather than relaying nothing forever.
        let start_idx = if start_after.is_empty() {
            0
        } else {
            messages
                .iter()
                .position(|m| m.id == start_after)
                .map(|i| i + 1)
                .unwrap_or(0)
        };
        let mut sent: Vec<String> = Vec::new();
        for message in &messages[start_idx..] {
            if is_telegram_message(&message.sender) || message.text.trim().is_empty() {
                // Advance past it: it is not ours to send.
                self.advance_relay_cursor(chat_id, &message.id);
                continue;
            }
            self.send_message(chat_id, &message.text).await?;
            self.advance_relay_cursor(chat_id, &message.id);
            sent.push(message.id.clone());
        }
        Ok(sent)
    }

    fn advance_relay_cursor(&self, chat_id: i64, message_id: &str) {
        if let Ok(mut links) = self.links.lock() {
            if let Some(link) = links.get_mut(&chat_id) {
                link.last_relayed_message_id = message_id.to_string();
            }
        }
    }
}

/// What `process_update` did with one Telegram update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessOutcome {
    /// No message, or a non-text message: the offset still
    /// advances, but nothing is recorded.
    Skipped,
    /// The chat is not on the allowlist: counted in
    /// `telegram_denied`, no room, no reply.
    Denied { chat_id: i64 },
    /// The message is now a room message.
    Recorded {
        room_id: String,
        message_id: String,
        created_room: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::MemoryStore;
    use std::collections::HashMap;

    fn env(vars: &[(&str, &str)]) -> HashMap<String, String> {
        vars.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn fake_config() -> TelegramConfig {
        TelegramConfig {
            api_base: DEFAULT_API_BASE.to_string(),
            token: "000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE".to_string(),
            allowed_chats: vec![ALLOWED_DM_CHAT_ID],
        }
    }

    #[test]
    fn config_needs_token() {
        let full = env(&[
            (
                "PAWS_TELEGRAM_BOT_TOKEN",
                "000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE",
            ),
            ("PAWS_TELEGRAM_ALLOWED_CHATS", "123, 456"),
        ]);
        let cfg = TelegramConfig::from_env_vars(|k| full.get(k).cloned()).unwrap();
        assert_eq!(cfg.api_base, DEFAULT_API_BASE);
        assert!(cfg.is_allowed(ALLOWED_DM_CHAT_ID));
        assert!(cfg.is_allowed(123));
        assert!(cfg.is_allowed(456));
        assert!(!cfg.is_allowed(999));
        // The known DM is allowed even when the env list is empty.
        let no_list = env(&[("PAWS_TELEGRAM_BOT_TOKEN", "000000000:FAKE")]);
        let cfg = TelegramConfig::from_env_vars(|k| no_list.get(k).cloned()).unwrap();
        assert_eq!(cfg.allowed_chats, vec![ALLOWED_DM_CHAT_ID]);
        // Missing or empty token is "not configured".
        assert!(TelegramConfig::from_env_vars(|_| None).is_none());
        let empty = env(&[("PAWS_TELEGRAM_BOT_TOKEN", "   ")]);
        assert!(TelegramConfig::from_env_vars(|k| empty.get(k).cloned()).is_none());
        // A trailing slash on the API base is stripped.
        let slash = env(&[
            ("PAWS_TELEGRAM_BOT_TOKEN", "000000000:FAKE"),
            ("PAWS_TELEGRAM_API_BASE", "http://127.0.0.1:8899/"),
        ]);
        let cfg = TelegramConfig::from_env_vars(|k| slash.get(k).cloned()).unwrap();
        assert_eq!(cfg.api_base, "http://127.0.0.1:8899");
    }

    #[test]
    fn unconfigured_client_reports_status_without_network() {
        let client = TelegramClient::new(None);
        assert!(!client.configured());
        assert!(client.bot_username().is_none());
        assert_eq!(client.last_update_id(), 0);
        assert_eq!(client.linked_chats(), 0);
    }

    #[test]
    fn parse_updates_matches_bot_api_shape() {
        let body = r#"{"ok":true,"result":[
            {"update_id":101,"message":{"message_id":1,"date":1794000000,"text":"Halo dari Telegram","chat":{"id":7890561449,"type":"private","username":"haryaafendi"},"from":{"id":7890561449,"username":"haryaafendi","first_name":"Arya"}}},
            {"update_id":102,"message":{"message_id":2,"date":1794000001,"text":"Diskusi di grup","chat":{"id":-100123,"type":"supergroup","title":"Meowlabs Project"},"from":{"id":7890561449,"first_name":"Arya"}}},
            {"update_id":103,"message":{"message_id":3,"date":1794000002,"chat":{"id":7890561449,"type":"private"},"from":{"id":7890561449,"first_name":"Arya"}}}
        ]}"#;
        let updates = parse_updates(body).unwrap();
        assert_eq!(updates.len(), 3);
        assert_eq!(
            updates[0].message.as_ref().unwrap().text.as_deref(),
            Some("Halo dari Telegram")
        );
        assert_eq!(updates[1].message.as_ref().unwrap().chat.kind, "supergroup");
        // A message with no text parses (it is skipped later, not
        // a parse error).
        assert!(updates[2].message.as_ref().unwrap().text.is_none());
        assert_eq!(next_offset(&updates), 104);
        assert_eq!(next_offset(&[]), 0);
        // An ok:false body is an error, never a silent empty list.
        let denied = parse_updates(r#"{"ok":false,"error_code":401,"description":"Unauthorized"}"#);
        assert!(denied.is_err());
        assert!(denied.unwrap_err().contains("Unauthorized"));
        assert!(parse_updates("bukan json").is_err());
    }

    #[test]
    fn room_and_sender_names() {
        let dm = TelegramChat {
            id: ALLOWED_DM_CHAT_ID,
            kind: "private".to_string(),
            title: None,
            username: Some("haryaafendi".to_string()),
        };
        let user = TelegramUser {
            id: ALLOWED_DM_CHAT_ID,
            username: Some("haryaafendi".to_string()),
            first_name: "Arya".to_string(),
        };
        assert_eq!(
            room_name_for_chat(&dm, Some(&user)),
            "Telegram: haryaafendi"
        );
        assert_eq!(
            sender_name_for_message(&TelegramMessage {
                message_id: 1,
                date: 0,
                text: Some("hi".to_string()),
                chat: dm.clone(),
                from: Some(user.clone()),
            }),
            "haryaafendi (Telegram)"
        );
        let group = TelegramChat {
            id: -100123,
            kind: "supergroup".to_string(),
            title: Some("Meowlabs Project".to_string()),
            username: None,
        };
        assert_eq!(
            room_name_for_chat(&group, Some(&user)),
            "Telegram: Meowlabs Project"
        );
        // No username, no title, no first name: the id is the
        // last resort, never a crash.
        let bare = TelegramChat {
            id: 555,
            kind: "private".to_string(),
            title: None,
            username: None,
        };
        assert_eq!(room_name_for_chat(&bare, None), "Telegram: chat 555");
        assert!(is_telegram_message("haryaafendi (Telegram)"));
        assert!(!is_telegram_message("Arya"));
    }

    fn dm_update(update_id: i64, chat_id: i64, text: &str) -> TelegramUpdate {
        TelegramUpdate {
            update_id,
            message: Some(TelegramMessage {
                message_id: update_id,
                date: 1794000000,
                text: Some(text.to_string()),
                chat: TelegramChat {
                    id: chat_id,
                    kind: "private".to_string(),
                    title: None,
                    username: Some("haryaafendi".to_string()),
                },
                from: Some(TelegramUser {
                    id: chat_id,
                    username: Some("haryaafendi".to_string()),
                    first_name: "Arya".to_string(),
                }),
            }),
        }
    }

    #[test]
    fn process_update_maps_chat_to_persistent_room() {
        let client = TelegramClient::new(Some(fake_config()));
        let mut store = MemoryStore::new();
        // First message: creates the "Telegram" project + room.
        let out = client.process_update(&mut store, &dm_update(101, ALLOWED_DM_CHAT_ID, "Halo"));
        let room_id = match out {
            ProcessOutcome::Recorded {
                room_id,
                created_room,
                ..
            } => {
                assert!(created_room);
                room_id
            }
            other => panic!("expected Recorded, got {other:?}"),
        };
        assert_eq!(client.linked_chats(), 1);
        let room = store.rooms().into_iter().find(|r| r.id == room_id).unwrap();
        assert_eq!(room.name, "Telegram: haryaafendi");
        assert_eq!(
            store
                .projects()
                .iter()
                .find(|p| p.id == room.project_id)
                .unwrap()
                .name,
            "Telegram"
        );
        let messages = store.messages_for_room(&room_id);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].sender, "haryaafendi (Telegram)");
        assert_eq!(messages[0].text, "Halo");
        // Second message, same chat: the SAME room, no duplicate.
        let out = client.process_update(&mut store, &dm_update(102, ALLOWED_DM_CHAT_ID, "Lanjut"));
        match out {
            ProcessOutcome::Recorded {
                room_id: second,
                created_room,
                ..
            } => {
                assert!(!created_room);
                assert_eq!(second, room_id);
            }
            other => panic!("expected Recorded, got {other:?}"),
        }
        assert_eq!(store.messages_for_room(&room_id).len(), 2);
        assert_eq!(client.linked_chats(), 1);
    }

    #[test]
    fn process_update_refuses_unknown_chat_and_skips_non_text() {
        let client = TelegramClient::new(Some(fake_config()));
        let mut store = MemoryStore::new();
        // A stranger: counted as denied, no room, no message.
        let out = client.process_update(&mut store, &dm_update(201, 999888777, "Spam?"));
        assert_eq!(out, ProcessOutcome::Denied { chat_id: 999888777 });
        assert!(store.rooms().is_empty());
        assert!(store.projects().iter().all(|p| p.name != "Telegram"));
        assert_eq!(client.denied_chats(), 1);
        // The same stranger again: still denied, count grows.
        let out = client.process_update(&mut store, &dm_update(202, 999888777, "Spam lagi"));
        assert_eq!(out, ProcessOutcome::Denied { chat_id: 999888777 });
        assert_eq!(client.denied_chats(), 1);
        // No message at all (e.g. an edited-message update).
        let out = client.process_update(
            &mut store,
            &TelegramUpdate {
                update_id: 203,
                message: None,
            },
        );
        assert_eq!(out, ProcessOutcome::Skipped);
        // A message with no text (photo/sticker): skipped, no room.
        let mut photo = dm_update(204, ALLOWED_DM_CHAT_ID, "x");
        photo.message.as_mut().unwrap().text = None;
        let out = client.process_update(&mut store, &photo);
        assert_eq!(out, ProcessOutcome::Skipped);
        assert!(store.rooms().is_empty());
    }

    // --- Mock Telegram server (same shape as the mock IRIS in
    // iris.rs): getMe answers the bot username, getUpdates
    // answers a canned batch, sendMessage records every call.
    // Tests never touch the live Telegram API.

    use axum::{
        extract::State as AxumState,
        http::StatusCode,
        response::IntoResponse,
        routing::{get as axum_get, post as axum_post},
        Router,
    };
    use std::sync::{Arc as StdArc, Mutex as StdMutex};

    struct MockInner {
        sent: Vec<(i64, String)>,
        fail_send: bool,
    }

    struct MockTelegram {
        inner: StdMutex<MockInner>,
    }

    async fn mock_get_me() -> impl IntoResponse {
        (
            StatusCode::OK,
            "{\"ok\":true,\"result\":{\"id\":7990434526,\"is_bot\":true,\"first_name\":\"ambabot\",\"username\":\"aleistermbot\"}}",
        )
    }

    async fn mock_get_updates() -> impl IntoResponse {
        (StatusCode::OK, "{\"ok\":true,\"result\":[]}")
    }

    async fn mock_send_message(
        AxumState(m): AxumState<StdArc<MockTelegram>>,
        body: String,
    ) -> impl IntoResponse {
        let value: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
        let chat_id = value.get("chat_id").and_then(|v| v.as_i64()).unwrap_or(0);
        let text = value
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let mut inner = m.inner.lock().unwrap();
        inner.sent.push((chat_id, text));
        if inner.fail_send {
            return (
                StatusCode::FORBIDDEN,
                "{\"ok\":false,\"error_code\":403,\"description\":\"Forbidden: bot was blocked by the user\"}",
            );
        }
        (
            StatusCode::OK,
            "{\"ok\":true,\"result\":{\"message_id\":99}}",
        )
    }

    async fn start_mock(fail_send: bool) -> (StdArc<MockTelegram>, String) {
        let mock = StdArc::new(MockTelegram {
            inner: StdMutex::new(MockInner {
                sent: vec![],
                fail_send,
            }),
        });
        let app = Router::new()
            .route(
                "/bot000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE/getMe",
                axum_get(mock_get_me),
            )
            .route(
                "/bot000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE/getUpdates",
                axum_get(mock_get_updates),
            )
            .route(
                "/bot000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE/sendMessage",
                axum_post(mock_send_message),
            )
            .with_state(mock.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (mock, format!("http://{addr}"))
    }

    fn mock_config(base_url: String) -> TelegramConfig {
        TelegramConfig {
            api_base: base_url,
            token: "000000000:FAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKEFAKE".to_string(),
            allowed_chats: vec![ALLOWED_DM_CHAT_ID],
        }
    }

    #[tokio::test]
    async fn get_me_caches_username_and_get_updates_parses() {
        let (_mock, base_url) = start_mock(false).await;
        let client = TelegramClient::new(Some(mock_config(base_url)));
        assert_eq!(client.get_me().await.unwrap(), "aleistermbot");
        assert_eq!(client.bot_username().as_deref(), Some("aleistermbot"));
        let updates = client.get_updates(None, 1).await.unwrap();
        assert!(updates.is_empty());
    }

    #[tokio::test]
    async fn send_message_posts_correct_url_and_body() {
        let (mock, base_url) = start_mock(false).await;
        let client = TelegramClient::new(Some(mock_config(base_url)));
        client
            .send_message(ALLOWED_DM_CHAT_ID, "Balasan dari Room")
            .await
            .unwrap();
        let sent = mock.inner.lock().unwrap().sent.clone();
        assert_eq!(
            sent,
            vec![(ALLOWED_DM_CHAT_ID, "Balasan dari Room".to_string())]
        );
    }

    #[tokio::test]
    async fn relay_sends_only_arya_and_agent_messages() {
        let (mock, base_url) = start_mock(false).await;
        let client = TelegramClient::new(Some(mock_config(base_url)));
        let mut store = MemoryStore::new();
        // Seed the link: one inbound message creates the room.
        let out = client.process_update(&mut store, &dm_update(101, ALLOWED_DM_CHAT_ID, "Halo"));
        let room_id = match out {
            ProcessOutcome::Recorded { room_id, .. } => room_id,
            other => panic!("expected Recorded, got {other:?}"),
        };
        // Arya replies in the room; an agent would too. The
        // inbound Telegram message must NOT be sent back.
        store.add_message(&room_id, "Arya", "Siap, dibahas di sini.", None);
        let messages = store.messages_for_room(&room_id);
        assert_eq!(messages.len(), 2);
        let sent = client
            .relay_room_messages(ALLOWED_DM_CHAT_ID, &messages)
            .await
            .unwrap();
        assert_eq!(
            sent.len(),
            1,
            "only Arya's reply is relayed, not the inbound message"
        );
        assert_eq!(sent[0], messages[1].id);
        let recorded = mock.inner.lock().unwrap().sent.clone();
        assert_eq!(
            recorded,
            vec![(ALLOWED_DM_CHAT_ID, "Siap, dibahas di sini.".to_string())]
        );
        // A second relay sends nothing: the cursor advanced.
        let sent = client
            .relay_room_messages(ALLOWED_DM_CHAT_ID, &messages)
            .await
            .unwrap();
        assert!(sent.is_empty());
        assert_eq!(mock.inner.lock().unwrap().sent.len(), 1);
    }

    #[tokio::test]
    async fn relay_failure_stops_and_retries_next_cycle() {
        let (mock, base_url) = start_mock(true).await;
        let client = TelegramClient::new(Some(mock_config(base_url)));
        let mut store = MemoryStore::new();
        let out = client.process_update(&mut store, &dm_update(101, ALLOWED_DM_CHAT_ID, "Halo"));
        let room_id = match out {
            ProcessOutcome::Recorded { room_id, .. } => room_id,
            other => panic!("expected Recorded, got {other:?}"),
        };
        store.add_message(&room_id, "Arya", "Balasan yang gagal.", None);
        let messages = store.messages_for_room(&room_id);
        let err = client
            .relay_room_messages(ALLOWED_DM_CHAT_ID, &messages)
            .await
            .unwrap_err();
        // The error names the failure, never the token or URL.
        assert!(err.contains("403"), "{err}");
        assert!(!err.contains("FAKEFAKE"), "{err}");
        assert!(!err.contains("bot000000000"), "{err}");
        assert!(
            mock.inner.lock().unwrap().sent.len() == 1,
            "the attempt was made once"
        );
    }

    async fn test_pool_with_telegram_tables() -> sqlx::sqlite::SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE telegram_state (id INTEGER PRIMARY KEY CHECK (id = 1), \
             last_update_id INTEGER NOT NULL DEFAULT 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE telegram_chats (chat_id INTEGER PRIMARY KEY, \
             room_id TEXT NOT NULL, chat_title TEXT NOT NULL DEFAULT '', \
             last_relayed_message_id TEXT NOT NULL DEFAULT '', \
             updated_at INTEGER NOT NULL DEFAULT 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE telegram_denied (chat_id INTEGER PRIMARY KEY, \
             first_seen INTEGER NOT NULL DEFAULT 0, last_seen INTEGER NOT NULL DEFAULT 0, \
             hits INTEGER NOT NULL DEFAULT 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    #[tokio::test]
    async fn offset_and_links_survive_a_restart_through_sqlite() {
        let pool = test_pool_with_telegram_tables().await;
        let client = TelegramClient::with_pool(Some(fake_config()), Some(pool.clone()));
        let mut store = MemoryStore::new();
        let out = client.process_update(&mut store, &dm_update(101, ALLOWED_DM_CHAT_ID, "Halo"));
        let room_id = match out {
            ProcessOutcome::Recorded { room_id, .. } => room_id,
            other => panic!("expected Recorded, got {other:?}"),
        };
        store.add_message(&room_id, "Arya", "Oke.", None);
        let messages = store.messages_for_room(&room_id);
        // Relay needs the network; point this client at a mock
        // instead of the real API by swapping the client: the
        // relay cursor is what matters here, so advance it
        // directly through a successful relay against the mock.
        let (mock, base_url) = start_mock(false).await;
        let relay_client =
            TelegramClient::with_pool(Some(mock_config(base_url)), Some(pool.clone()));
        // The link lives in the first client's memory; copy it
        // the way the watcher would after loading from the DB:
        // persist from client one, load into client two.
        client.advance_offset(102);
        client.save_state_to_db().await;
        relay_client.load_state_from_db().await;
        assert_eq!(relay_client.last_update_id(), 102);
        assert_eq!(relay_client.linked_chats(), 1);
        let link = relay_client.link_for(ALLOWED_DM_CHAT_ID).unwrap();
        assert_eq!(link.room_id, room_id);
        let sent = relay_client
            .relay_room_messages(ALLOWED_DM_CHAT_ID, &messages)
            .await
            .unwrap();
        assert_eq!(sent.len(), 1);
        relay_client.save_state_to_db().await;
        // A third client (a restart) sees the same offset, the
        // same link, and the advanced relay cursor: no duplicate
        // inbound processing, no duplicate outbound send.
        let restarted = TelegramClient::with_pool(Some(fake_config()), Some(pool.clone()));
        restarted.load_state_from_db().await;
        assert_eq!(restarted.last_update_id(), 102);
        let link = restarted.link_for(ALLOWED_DM_CHAT_ID).unwrap();
        assert_eq!(link.room_id, room_id);
        assert_eq!(link.last_relayed_message_id, messages[1].id);
        let sent = restarted
            .relay_room_messages(ALLOWED_DM_CHAT_ID, &messages)
            .await
            .unwrap();
        assert!(
            sent.is_empty(),
            "restart must not re-send the relayed reply"
        );
        assert_eq!(mock.inner.lock().unwrap().sent.len(), 1);
    }
}
