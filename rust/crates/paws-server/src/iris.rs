//! IRIS webmail client for Paws, Phase 06.
//!
//! Everything here is verified against the live IRIS source on the
//! VPS (21 Nov 2026, `apps/api/src/main.rs`,
//! `apps/api/src/compose.rs`, `apps/api/src/pending_sends.rs`,
//! `crates/mail/src/lib.rs`, `crates/config/src/lib.rs`,
//! `crates/auth/src/lib.rs`). Nothing is invented: where the IRIS
//! API cannot do something, this module says so instead of faking
//! it.
//!
//! ## Verified endpoints (all behind the IRIS session, see below)
//!
//! - `GET /api/v1/mailboxes` → `{ mailboxes: [{ id,
//!   email_address, status, is_primary, unlocked }] }`
//! - `GET /api/v1/mailboxes/:mailbox_id/messages?folder&limit&
//!   position&q` → `{ messages: [MessageSummary], total,
//!   position }`. `folder` defaults to `inbox`; roles are
//!   `inbox`, `sent`, `drafts`, `trash` (plus custom `folder_id`,
//!   `view=starred`, `label`). Limit is clamped server-side.
//! - `GET /api/v1/mailboxes/:mailbox_id/messages/:message_id` →
//!   `{ message: MessageDetail }`
//! - `GET /api/v1/mailboxes/:mailbox_id/events` → SSE new-mail
//!   stream (not used here: Paws polls the list instead, see
//!   `watch_mail` in `main.rs`).
//! - `POST /api/v1/mailboxes/:mailbox_id/send`
//!   `{ to[], cc[], bcc[], subject, text, html?, in_reply_to?,
//!   references?, attachments?, draft_id? }` → `{ pending: true,
//!   id, send_at }`. The send is QUEUED, not dispatched: it goes
//!   out from the IRIS sweeper after a 10-second undo window
//!   (`UNDO_WINDOW_SECS = 10`), and lands in Stalwart Sent.
//!   Undo: `DELETE /api/v1/mailboxes/:mailbox_id/pending-sends/:id`.
//! - `POST /api/v1/mailboxes/:mailbox_id/messages/:message_id/seen`
//!   `{ seen: bool }` → 204.
//!
//! `MessageSummary` fields (exact names): `id`, `from`, `to`,
//! `subject`, `preview`, `received_at`, `is_read`, `is_draft`,
//! `has_attachment`, `size_bytes`, `is_starred`, `labels`,
//! `thread_id`. `MessageDetail` adds `text_body`, `html_body`,
//! `cc`, `message_id`, `references`, `attachments`, `mime_parts`,
//! `body_source`, `raw_blob_id`.
//!
//! ## Auth (verified): session cookie, not an API key
//!
//! The webmail routes sit behind IRIS `require_session`: a login
//! session cookie (`iris_session`) plus, for unsafe methods, the
//! double-submit CSRF cookie (`iris_csrf`) and header
//! (`x-csrf-token`). Login is `POST /auth/login`
//! `{ email, password }` after `GET /auth/csrf` issues the CSRF
//! cookie. There is NO API key that works on the webmail routes:
//! the integration keys (`POST /api/v1/integrations/email`,
//! Bearer, scoped `email:template:<id>`) are template-only with a
//! fixed sender (`IRIS_INTEGRATION_EMAIL_FROM`) and cannot carry
//! personal mail.
//!
//! ## The blocker (read this before debugging a login failure)
//!
//! The live IRIS login ALSO required a Cloudflare Turnstile token
//! while `TURNSTILE_SECRET_KEY` was set (`apps/api/src/main.rs`
//! login handler + `apps/api/src/turnstile.rs`): a missing token
//! was rejected with `turnstile_failed`, and there is no
//! non-browser exemption. A server cannot mint a Turnstile token.
//! That gate is now OFF for all IRIS logins (secret removed from
//! the IRIS env 22 Nov 2026, verified live in Phase 08: the
//! Paws watcher logs in with only `IRIS_EMAIL` +
//! `IRIS_MAILBOX_PASSWORD`). If Turnstile ever comes back, the
//! server login fails again with `turnstile_failed` and the
//! failure surfaces verbatim in the status error. Never log,
//! print, or persist the mailbox password: it lives only in the
//! process env and in memory inside this client.

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// IRIS API base URL. Default is the public webmail origin, whose
/// nginx proxies `/api/` and `/auth/` to the API on
/// 127.0.0.1:8000 (verified from the live
/// `/etc/nginx/sites-enabled/mail.meowlabs.id`).
pub const DEFAULT_API_URL: &str = "https://mail.meowlabs.id";

// Session trust (durable fix, 22 Nov 2026): there is no TTL
// anymore. The stored session cookie is trusted until IRIS
// answers 401 (the IRIS session itself expires after
// `SESSION_DAYS = 30`). The old 30-minute TTL forced a re-login
// every poll cycle, and every login minted a new Stalwart app
// password (quota 5) that was never revoked, until logins
// started failing with 502 `mail_server_error` / `overQuota`.
// The session now lives in the `iris_session` table (migration
// 013, one row), is loaded on first use, saved on every login,
// and discarded (best-effort `POST /auth/logout` + row delete)
// only when IRIS answers 401.

/// Config for the IRIS client, read from the environment only.
/// No secret is ever written to code, config files, or the repo.
#[derive(Clone, Debug)]
pub struct IrisConfig {
    pub base_url: String,
    pub mailbox_id: String,
    pub email: String,
    pub password: String,
}

impl IrisConfig {
    /// Reads `IRIS_API_URL` (default `DEFAULT_API_URL`),
    /// `IRIS_MAILBOX_ID`, `IRIS_EMAIL`, `IRIS_MAILBOX_PASSWORD`.
    /// Returns `None` unless email, password, and mailbox id are
    /// all set and non-empty: a half-configured client must report
    /// "not configured", never attempt a login it cannot complete.
    /// `get` is injected so tests can pass a fake env.
    pub fn from_env_vars(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let base_url = get("IRIS_API_URL")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_URL.to_string());
        let mailbox_id = get("IRIS_MAILBOX_ID")?;
        let email = get("IRIS_EMAIL")?;
        let password = get("IRIS_MAILBOX_PASSWORD")?;
        if mailbox_id.trim().is_empty() || email.trim().is_empty() || password.is_empty() {
            return None;
        }
        Some(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            mailbox_id,
            email,
            password,
        })
    }

    pub fn from_env() -> Option<Self> {
        Self::from_env_vars(|k| std::env::var(k).ok())
    }
}

/// What `/api/mail/status` reports. `email` is the mailbox login
/// address (not a secret); the password is never included.
#[derive(Clone, Debug, Serialize)]
pub struct IrisStatus {
    pub configured: bool,
    pub mailbox_id: Option<String>,
    pub email: Option<String>,
    pub reachable: bool,
    pub last_error: Option<String>,
}

/// One logged-in IRIS session, held in memory and persisted in
/// the `iris_session` table (migration 013). Only the cookie +
/// CSRF token + established time are stored: never the mailbox
/// password.
#[derive(Clone)]
struct Session {
    /// The `iris_session=...` cookie value.
    session_cookie: String,
    /// The `iris_csrf=...` cookie value, sent back as the
    /// `x-csrf-token` header on unsafe methods.
    csrf_token: String,
    /// When this session was established (unix seconds).
    /// Observability only: no TTL is enforced against it.
    established_at: u64,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Minimal cookie-jar parsing: pull one named cookie value out of
/// the `Set-Cookie` headers of a response. IRIS sets one cookie
/// per header, so a substring scan per header is enough.
fn cookie_from_headers(headers: &reqwest::header::HeaderMap, name: &str) -> Option<String> {
    let prefix = format!("{name}=");
    for value in headers.get_all(reqwest::header::SET_COOKIE).iter() {
        let text = value.to_str().unwrap_or_default();
        for part in text.split(';') {
            let part = part.trim();
            if let Some(rest) = part.strip_prefix(&prefix) {
                return Some(rest.to_string());
            }
        }
    }
    None
}

/// The IRIS client. `config` is `None` when the env vars are
/// absent: every call then fails fast with "not configured" and
/// the server reports that status instead of attempting a login.
/// `pool` is `Some` when the server hands over its SQLite pool:
/// the session is then persisted in `iris_session` (migration
/// 013) and survives restarts. With `None` (tests, unconfigured
/// clients) the session lives in memory only.
pub struct IrisClient {
    config: Option<IrisConfig>,
    http: reqwest::Client,
    session: Mutex<Option<Session>>,
    last_error: Mutex<Option<String>>,
    pool: Option<sqlx::sqlite::SqlitePool>,
    /// Whether the stored session has been loaded from the DB
    /// already (lazy, once per client). `false` until the first
    /// `ensure_session` call.
    store_loaded: Mutex<bool>,
}

impl IrisClient {
    // Kept for tests / unconfigured use: the server builds the
    // client with `from_env_with_pool` instead.
    #[allow(dead_code)]
    pub fn new(config: Option<IrisConfig>) -> Self {
        Self::with_pool(config, None)
    }

    pub fn with_pool(config: Option<IrisConfig>, pool: Option<sqlx::sqlite::SqlitePool>) -> Self {
        Self {
            config,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .user_agent("paws-server/0.1 (IRIS integration)")
                .build()
                .expect("building the IRIS HTTP client"),
            session: Mutex::new(None),
            last_error: Mutex::new(None),
            pool,
            store_loaded: Mutex::new(false),
        }
    }

    #[allow(dead_code)]
    pub fn from_env() -> Self {
        Self::new(IrisConfig::from_env())
    }

    /// Like `from_env`, but the client persists its session in
    /// the given pool (`iris_session` table, migration 013).
    /// This is the constructor the server uses.
    pub fn from_env_with_pool(pool: sqlx::sqlite::SqlitePool) -> Self {
        Self::with_pool(IrisConfig::from_env(), Some(pool))
    }

    pub fn configured(&self) -> bool {
        self.config.is_some()
    }

    pub fn mailbox_id(&self) -> Option<String> {
        self.config.as_ref().map(|c| c.mailbox_id.clone())
    }

    async fn set_error(&self, error: Option<String>) {
        *self.last_error.lock().await = error;
    }

    /// Load the stored session (one row, id = 1) from the
    /// `iris_session` table. `None` when there is no pool, no
    /// row, or the row cannot be read: a missing row just means
    /// "log in fresh", never an error. Only the cookie + CSRF
    /// token + established time are ever stored here.
    async fn load_stored_session(&self) -> Option<Session> {
        let pool = self.pool.as_ref()?;
        let row = sqlx::query_as::<_, (String, String, i64)>(
            "SELECT session_cookie, csrf_token, established_at FROM iris_session WHERE id = 1",
        )
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()?;
        let (session_cookie, csrf_token, established_at) = row;
        if session_cookie.is_empty() || csrf_token.is_empty() {
            return None;
        }
        Some(Session {
            session_cookie,
            csrf_token,
            established_at: u64::try_from(established_at).unwrap_or(0),
        })
    }

    /// Save the session to the `iris_session` table (single row,
    /// id = 1). Best-effort: a failed write is logged to
    /// `last_error` but never fails the login, the in-memory
    /// session still works for this process lifetime.
    async fn save_session(&self, session: &Session) {
        let Some(pool) = self.pool.as_ref() else {
            return;
        };
        let result = sqlx::query(
            "INSERT INTO iris_session (id, session_cookie, csrf_token, established_at) \
             VALUES (1, ?, ?, ?) \
             ON CONFLICT(id) DO UPDATE SET session_cookie = excluded.session_cookie, \
             csrf_token = excluded.csrf_token, established_at = excluded.established_at",
        )
        .bind(&session.session_cookie)
        .bind(&session.csrf_token)
        .bind(session.established_at as i64)
        .execute(pool)
        .await;
        if let Err(e) = result {
            self.set_error(Some(format!("IRIS sesi gagal disimpan: {e}")))
                .await;
        }
    }

    /// Delete the stored session row. Best-effort, like the save.
    async fn delete_stored_session(&self) {
        let Some(pool) = self.pool.as_ref() else {
            return;
        };
        if let Err(e) = sqlx::query("DELETE FROM iris_session WHERE id = 1")
            .execute(pool)
            .await
        {
            self.set_error(Some(format!("IRIS sesi gagal dihapus: {e}")))
                .await;
        }
    }

    /// Best-effort `POST /auth/logout` with the old session's
    /// cookies, so IRIS revokes the session server-side and
    /// destroys its Stalwart app password (`revoke_by_token`,
    /// `main.rs:933`). Every failure is ignored: the session is
    /// likely already dead (that is why it is being discarded),
    /// and logout needs a valid session + CSRF, so a 401/403
    /// here is expected, not an error. Callers always clear the
    /// local session afterwards regardless of the outcome.
    async fn logout_best_effort(&self, old: &Session) {
        let Some(config) = self.config.clone() else {
            return;
        };
        let cookie = format!(
            "iris_session={}; iris_csrf={}",
            old.session_cookie, old.csrf_token
        );
        let _ = self
            .http
            .post(format!("{}/auth/logout", config.base_url))
            .header("Cookie", cookie)
            .header("x-csrf-token", &old.csrf_token)
            .send()
            .await;
    }

    /// Discard the current session: best-effort logout (frees
    /// the server-side slot), then clear memory + the stored row.
    /// Used only on a 401, when IRIS has already rejected the
    /// session. Returns the discarded session, if any, so the
    /// next login can send its cookie for IRIS-side rotation.
    async fn discard_session(&self) -> Option<Session> {
        let old = self.session.lock().await.take();
        if let Some(old) = &old {
            self.logout_best_effort(old).await;
        }
        self.delete_stored_session().await;
        old
    }

    /// Current status for `/api/mail/status`. When configured,
    /// `reachable` is probed with an authenticated
    /// `GET /api/v1/mailboxes` (cheap, no mail content); the
    /// probe result and the last error are reported, never the
    /// password.
    pub async fn status(&self) -> IrisStatus {
        let Some(config) = self.config.clone() else {
            return IrisStatus {
                configured: false,
                mailbox_id: None,
                email: None,
                reachable: false,
                last_error: None,
            };
        };
        let mut status = IrisStatus {
            configured: true,
            mailbox_id: Some(config.mailbox_id.clone()),
            email: Some(config.email.clone()),
            reachable: false,
            last_error: self.last_error.lock().await.clone(),
        };
        match self.mailboxes().await {
            Ok(_) => {
                status.reachable = true;
                status.last_error = None;
                self.set_error(None).await;
            }
            Err(e) => {
                status.last_error = Some(e);
            }
        }
        status
    }

    /// `POST /auth/login` after `GET /auth/csrf`. Stores the
    /// session + CSRF cookies in memory and in the `iris_session`
    /// table. The password is sent only to the configured IRIS
    /// base URL, over HTTPS, and never logged. When a previous
    /// session exists, its `iris_session` cookie is sent on the
    /// login request too: IRIS revokes the old session after the
    /// new one is persisted (rotation, `main.rs` ~855-862), so
    /// the old slot is freed even if the logout on discard did
    /// not go through.
    async fn login(&self) -> Result<(), String> {
        let old = self.session.lock().await.clone();
        self.login_with_old(old).await
    }

    async fn login_with_old(&self, old: Option<Session>) -> Result<(), String> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| "IRIS belum dikonfigurasi".to_string())?;
        // Step 1: the CSRF cookie. IRIS issues (or re-issues) it
        // here; the web calls this before its first write.
        let csrf_resp = self
            .http
            .get(format!("{}/auth/csrf", config.base_url))
            .send()
            .await
            .map_err(|e| format!("IRIS /auth/csrf tidak terjangkau: {e}"))?;
        let csrf_token = cookie_from_headers(csrf_resp.headers(), "iris_csrf")
            .ok_or_else(|| "IRIS tidak memberi cookie iris_csrf".to_string())?;
        let mut login_cookie = format!("iris_csrf={csrf_token}");
        // Rotation: carry the old session cookie so IRIS revokes
        // it after persisting the new session. Without this the
        // old app password is orphaned until its 30-day expiry.
        if let Some(old) = &old {
            login_cookie.push_str(&format!("; iris_session={}", old.session_cookie));
        }
        // Step 2: login with the CSRF token as header + cookie.
        // No Turnstile token is sent: a server cannot mint one,
        // and the live server rejects the login with
        // `turnstile_failed` while TURNSTILE_SECRET_KEY is set.
        // That failure surfaces verbatim in the status error so
        // Arya can see the blocker instead of a vague login error.
        // (Turnstile is currently off for all IRIS logins, but
        // the client still sends no token: nothing to mint.)
        let resp = self
            .http
            .post(format!("{}/auth/login", config.base_url))
            .header("x-csrf-token", &csrf_token)
            .header("Cookie", &login_cookie)
            .json(&serde_json::json!({
                "email": config.email,
                "password": config.password,
            }))
            .send()
            .await
            .map_err(|e| format!("IRIS /auth/login tidak terjangkau: {e}"))?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail: String = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .unwrap_or_else(|| body.chars().take(200).collect());
            return Err(format!(
                "IRIS login gagal (HTTP {}): {}",
                status.as_u16(),
                detail
            ));
        }
        let session_cookie = cookie_from_headers(&headers, "iris_session").ok_or_else(|| {
            "IRIS login sukses tapi tidak memberi cookie iris_session".to_string()
        })?;
        // The login response may rotate the CSRF token; keep the
        // one the response set, if any.
        let csrf_token = cookie_from_headers(&headers, "iris_csrf").unwrap_or(csrf_token);
        let session = Session {
            session_cookie,
            csrf_token,
            established_at: now_unix(),
        };
        self.save_session(&session).await;
        *self.session.lock().await = Some(session);
        self.set_error(None).await;
        Ok(())
    }

    /// A logged-in session. The stored session (memory, else the
    /// `iris_session` row loaded once) is trusted until IRIS
    /// answers 401: no TTL, no re-login on a timer. Only when
    /// there is no session at all is a fresh login attempted.
    async fn ensure_session(&self) -> Result<(String, String), String> {
        if let Some(s) = self.session.lock().await.clone() {
            return Ok((s.session_cookie, s.csrf_token));
        }
        let needs_load = {
            let mut loaded = self.store_loaded.lock().await;
            let needs = !*loaded;
            *loaded = true;
            needs
        };
        if needs_load {
            if let Some(stored) = self.load_stored_session().await {
                let pair = (stored.session_cookie.clone(), stored.csrf_token.clone());
                *self.session.lock().await = Some(stored);
                return Ok(pair);
            }
        }
        self.login().await?;
        let guard = self.session.lock().await;
        match guard.as_ref() {
            Some(s) => Ok((s.session_cookie.clone(), s.csrf_token.clone())),
            None => Err("IRIS login gagal: tidak ada sesi".to_string()),
        }
    }

    /// One authenticated request. Retries exactly once after a
    /// fresh login when the first attempt answers 401 (expired
    /// or revoked session): the dead session is discarded first
    /// (best-effort logout + stored row deleted), and the
    /// re-login carries the old cookie so IRIS rotation frees
    /// the old slot if the logout did not.
    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| "IRIS belum dikonfigurasi".to_string())?;
        let url = format!("{}{}", config.base_url, path);
        for attempt in 0..2 {
            let (session_cookie, csrf_token) = self.ensure_session().await?;
            let cookie = format!("iris_session={session_cookie}; iris_csrf={csrf_token}");
            let mut req = self
                .http
                .request(method.clone(), &url)
                .header("Cookie", cookie)
                .header("x-csrf-token", &csrf_token);
            if let Some(body) = &body {
                req = req.json(body);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("IRIS tidak terjangkau: {e}"))?;
            let status = resp.status();
            if status == reqwest::StatusCode::UNAUTHORIZED && attempt == 0 {
                let old = self.discard_session().await;
                self.login_with_old(old).await?;
                continue;
            }
            let text = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                let detail: String = serde_json::from_str::<serde_json::Value>(&text)
                    .ok()
                    .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                    .unwrap_or_else(|| text.chars().take(200).collect());
                let err = format!("IRIS menjawab HTTP {}: {}", status.as_u16(), detail);
                self.set_error(Some(err.clone())).await;
                return Err(err);
            }
            if text.trim().is_empty() {
                return Ok(serde_json::Value::Null);
            }
            return serde_json::from_str(&text)
                .map_err(|e| format!("IRIS menjawab JSON rusak: {e}"));
        }
        Err("IRIS login gagal".to_string())
    }

    /// `GET /api/v1/mailboxes` (authenticated probe + mailbox list).
    pub async fn mailboxes(&self) -> Result<serde_json::Value, String> {
        self.call(reqwest::Method::GET, "/api/v1/mailboxes", None)
            .await
    }

    /// `GET /api/v1/mailboxes/:mailbox_id/messages?folder&limit`.
    /// `folder` is an IRIS folder role (`inbox`, `sent`, `drafts`,
    /// `trash`); `limit` is clamped server-side.
    pub async fn list_messages(
        &self,
        folder: &str,
        limit: u32,
    ) -> Result<serde_json::Value, String> {
        let mailbox = self
            .mailbox_id()
            .ok_or_else(|| "IRIS belum dikonfigurasi".to_string())?;
        let path = format!(
            "/api/v1/mailboxes/{}/messages?folder={}&limit={}",
            mailbox, folder, limit
        );
        self.call(reqwest::Method::GET, &path, None).await
    }

    /// `GET /api/v1/mailboxes/:mailbox_id/messages/:message_id`.
    pub async fn get_message(&self, message_id: &str) -> Result<serde_json::Value, String> {
        let mailbox = self
            .mailbox_id()
            .ok_or_else(|| "IRIS belum dikonfigurasi".to_string())?;
        let path = format!("/api/v1/mailboxes/{}/messages/{}", mailbox, message_id);
        self.call(reqwest::Method::GET, &path, None).await
    }

    /// `POST /api/v1/mailboxes/:mailbox_id/send`. Returns the IRIS
    /// response verbatim: `{ pending: true, id, send_at }`. The
    /// message is queued for the 10-second undo window, not sent
    /// immediately; the caller tells the user that.
    pub async fn send(
        &self,
        to: Vec<String>,
        subject: String,
        text: String,
    ) -> Result<serde_json::Value, String> {
        let mailbox = self
            .mailbox_id()
            .ok_or_else(|| "IRIS belum dikonfigurasi".to_string())?;
        let path = format!("/api/v1/mailboxes/{}/send", mailbox);
        let body = serde_json::json!({
            "to": to,
            "subject": subject,
            "text": text,
        });
        self.call(reqwest::Method::POST, &path, Some(body)).await
    }

    /// `POST /api/v1/mailboxes/:mailbox_id/messages/:message_id/seen`.
    pub async fn set_seen(&self, message_id: &str, seen: bool) -> Result<(), String> {
        let mailbox = self
            .mailbox_id()
            .ok_or_else(|| "IRIS belum dikonfigurasi".to_string())?;
        let path = format!("/api/v1/mailboxes/{}/messages/{}/seen", mailbox, message_id);
        let body = serde_json::json!({ "seen": seen });
        self.call(reqwest::Method::POST, &path, Some(body)).await?;
        Ok(())
    }
}

/// A `GET /api/v1/mailboxes/:mailbox_id/messages` response, as the
/// server returns it: `{ messages: [MessageSummary], total,
/// position }`. The watcher and the list endpoint both parse this
/// shape; `EmailMessage` in paws-core is the typed form.
/// `total` and `position` are part of the verified IRIS shape even
/// though Paws only reads `messages` today.
#[derive(Clone, Debug, Deserialize)]
#[allow(dead_code)]
pub struct IrisListResponse {
    #[serde(default)]
    pub messages: Vec<paws_core::EmailMessage>,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub position: u32,
}

/// Parse a raw IRIS list body into `IrisListResponse`. Pure, so
/// tests can feed it a recorded payload without any network.
pub fn parse_list_body(body: &str) -> Result<IrisListResponse, String> {
    serde_json::from_str(body).map_err(|e| format!("IRIS list JSON rusak: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(vars: &[(&str, &str)]) -> HashMap<String, String> {
        vars.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn config_needs_all_three_vars() {
        let full = env(&[
            ("IRIS_API_URL", "https://mail.meowlabs.id"),
            ("IRIS_MAILBOX_ID", "mb-arya"),
            ("IRIS_EMAIL", "arya@meowlabs.id"),
            ("IRIS_MAILBOX_PASSWORD", "rahasia"),
        ]);
        let cfg = IrisConfig::from_env_vars(|k| full.get(k).cloned()).unwrap();
        assert_eq!(cfg.base_url, "https://mail.meowlabs.id");
        assert_eq!(cfg.mailbox_id, "mb-arya");
        assert_eq!(cfg.email, "arya@meowlabs.id");
        // A trailing slash on the base URL is stripped.
        let slash = env(&[
            ("IRIS_API_URL", "https://mail.meowlabs.id/"),
            ("IRIS_MAILBOX_ID", "mb-arya"),
            ("IRIS_EMAIL", "arya@meowlabs.id"),
            ("IRIS_MAILBOX_PASSWORD", "rahasia"),
        ]);
        let cfg = IrisConfig::from_env_vars(|k| slash.get(k).cloned()).unwrap();
        assert_eq!(cfg.base_url, "https://mail.meowlabs.id");
        // The base URL defaults to the public origin.
        let no_url = env(&[
            ("IRIS_MAILBOX_ID", "mb-arya"),
            ("IRIS_EMAIL", "arya@meowlabs.id"),
            ("IRIS_MAILBOX_PASSWORD", "rahasia"),
        ]);
        let cfg = IrisConfig::from_env_vars(|k| no_url.get(k).cloned()).unwrap();
        assert_eq!(cfg.base_url, DEFAULT_API_URL);
        // Missing any one of the three is "not configured".
        for missing in ["IRIS_MAILBOX_ID", "IRIS_EMAIL", "IRIS_MAILBOX_PASSWORD"] {
            let mut vars = env(&[
                ("IRIS_MAILBOX_ID", "mb-arya"),
                ("IRIS_EMAIL", "arya@meowlabs.id"),
                ("IRIS_MAILBOX_PASSWORD", "rahasia"),
            ]);
            vars.remove(missing);
            assert!(
                IrisConfig::from_env_vars(|k| vars.get(k).cloned()).is_none(),
                "{missing} missing must be unconfigured"
            );
        }
        // An empty password is not a credential.
        let empty_pass = env(&[
            ("IRIS_MAILBOX_ID", "mb-arya"),
            ("IRIS_EMAIL", "arya@meowlabs.id"),
            ("IRIS_MAILBOX_PASSWORD", ""),
        ]);
        assert!(IrisConfig::from_env_vars(|k| empty_pass.get(k).cloned()).is_none());
    }

    #[test]
    fn unconfigured_client_reports_status_without_network() {
        let client = IrisClient::new(None);
        assert!(!client.configured());
        assert!(client.mailbox_id().is_none());
    }

    #[test]
    fn parse_list_body_matches_iris_shape() {
        let body = r#"{"messages":[{"id":"m-iris-1","from":"laras@meowlabs.id","to":["arya@meowlabs.id"],"subject":"Rilis Laras 0.1.1","preview":"Linux sudah jalan.","received_at":"2026-11-21T10:00:00Z","is_read":false,"is_draft":false,"has_attachment":false,"size_bytes":1234,"is_starred":false,"labels":[],"thread_id":"t-iris-1"}],"total":1,"position":0}"#;
        let parsed = parse_list_body(body).unwrap();
        assert_eq!(parsed.total, 1);
        assert_eq!(parsed.messages.len(), 1);
        assert_eq!(parsed.messages[0].subject, "Rilis Laras 0.1.1");
        assert_eq!(parsed.messages[0].from, "laras@meowlabs.id");
        // The Paws-side mailbox id is filled in by the caller, not
        // by IRIS: it defaults to empty here.
        assert!(parsed.messages[0].mailbox_id.is_empty());
    }

    #[test]
    fn cookie_parsing_reads_set_cookie_headers() {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.append(
            reqwest::header::SET_COOKIE,
            "iris_csrf=tok123; Path=/; SameSite=Strict".parse().unwrap(),
        );
        headers.append(
            reqwest::header::SET_COOKIE,
            "iris_session=ses456; Path=/; HttpOnly; SameSite=Strict"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            cookie_from_headers(&headers, "iris_csrf").as_deref(),
            Some("tok123")
        );
        assert_eq!(
            cookie_from_headers(&headers, "iris_session").as_deref(),
            Some("ses456")
        );
        assert!(cookie_from_headers(&headers, "iris_missing").is_none());
    }

    // --- Durable session fix (22 Nov 2026): mock IRIS server ---
    //
    // A tiny local IRIS stand-in: GET /auth/csrf issues a fixed
    // CSRF cookie, POST /auth/login mints `sess-N` and records
    // whether the old session cookie was carried (rotation),
    // GET /api/v1/mailboxes answers 200 for a live session and
    // 401 otherwise (optionally failing the first call once, to
    // simulate expiry), POST /auth/logout revokes the session
    // (and counts calls missing the CSRF header, which the real
    // IRIS would reject with 403 csrf_failed). Tests never touch
    // the live server.

    use axum::{
        extract::State as AxumState,
        http::{HeaderMap as AxumHeaders, StatusCode},
        response::IntoResponse,
        routing::{get as axum_get, post as axum_post},
        Router,
    };
    use std::sync::{Arc as StdArc, Mutex as StdMutex};

    struct MockInner {
        logins: u32,
        login_old_cookies: Vec<Option<String>>,
        logouts: Vec<String>,
        logout_missing_csrf: u32,
        revoked: Vec<String>,
        valid: Vec<String>,
        next_session: u32,
        fail_first_mailbox: bool,
    }

    struct MockIris {
        inner: StdMutex<MockInner>,
    }

    impl MockIris {
        fn cookie(headers: &AxumHeaders, name: &str) -> Option<String> {
            let prefix = format!("{name}=");
            let raw = headers.get("cookie")?.to_str().ok()?;
            raw.split(';').find_map(|part| {
                let part = part.trim();
                part.strip_prefix(&prefix).map(str::to_string)
            })
        }
    }

    async fn mock_csrf() -> impl IntoResponse {
        let mut h = AxumHeaders::new();
        h.append("set-cookie", "iris_csrf=csrf-test; Path=/".parse().unwrap());
        (StatusCode::OK, h, "{}")
    }

    async fn mock_login(
        AxumState(m): AxumState<StdArc<MockIris>>,
        headers: AxumHeaders,
    ) -> impl IntoResponse {
        let old = MockIris::cookie(&headers, "iris_session");
        let mut inner = m.inner.lock().unwrap();
        inner.login_old_cookies.push(old);
        inner.next_session += 1;
        let sess = format!("sess-{}", inner.next_session);
        inner.valid.push(sess.clone());
        inner.logins += 1;
        let mut h = AxumHeaders::new();
        h.append(
            "set-cookie",
            format!("iris_session={sess}; Path=/; HttpOnly")
                .parse()
                .unwrap(),
        );
        h.append("set-cookie", "iris_csrf=csrf-test; Path=/".parse().unwrap());
        (StatusCode::OK, h, "{\"ok\":true}".to_string())
    }

    async fn mock_logout(
        AxumState(m): AxumState<StdArc<MockIris>>,
        headers: AxumHeaders,
    ) -> impl IntoResponse {
        let sess = MockIris::cookie(&headers, "iris_session");
        let csrf_ok = headers
            .get("x-csrf-token")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v == "csrf-test");
        let mut inner = m.inner.lock().unwrap();
        if !csrf_ok {
            inner.logout_missing_csrf += 1;
            return (StatusCode::FORBIDDEN, String::new());
        }
        if let Some(s) = sess {
            inner.logouts.push(s.clone());
            inner.valid.retain(|v| v != &s);
            inner.revoked.push(s);
        }
        (StatusCode::NO_CONTENT, String::new())
    }

    async fn mock_mailboxes(
        AxumState(m): AxumState<StdArc<MockIris>>,
        headers: AxumHeaders,
    ) -> impl IntoResponse {
        let sess = MockIris::cookie(&headers, "iris_session");
        let mut inner = m.inner.lock().unwrap();
        if inner.fail_first_mailbox {
            inner.fail_first_mailbox = false;
            return (
                StatusCode::UNAUTHORIZED,
                "{\"error\":\"unauthorized\"}".to_string(),
            );
        }
        let ok = sess
            .as_ref()
            .is_some_and(|s| inner.valid.contains(s) && !inner.revoked.contains(s));
        if ok {
            (StatusCode::OK, "{\"mailboxes\":[]}".to_string())
        } else {
            (
                StatusCode::UNAUTHORIZED,
                "{\"error\":\"unauthorized\"}".to_string(),
            )
        }
    }

    async fn start_mock(fail_first_mailbox: bool) -> (StdArc<MockIris>, String) {
        let mock = StdArc::new(MockIris {
            inner: StdMutex::new(MockInner {
                logins: 0,
                login_old_cookies: vec![],
                logouts: vec![],
                logout_missing_csrf: 0,
                revoked: vec![],
                valid: vec![],
                next_session: 0,
                fail_first_mailbox,
            }),
        });
        let app = Router::new()
            .route("/auth/csrf", axum_get(mock_csrf))
            .route("/auth/login", axum_post(mock_login))
            .route("/auth/logout", axum_post(mock_logout))
            .route("/api/v1/mailboxes", axum_get(mock_mailboxes))
            .with_state(mock.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (mock, format!("http://{addr}"))
    }

    async fn test_pool() -> sqlx::sqlite::SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE iris_session (id INTEGER PRIMARY KEY CHECK (id = 1), \
             session_cookie TEXT NOT NULL, csrf_token TEXT NOT NULL, \
             established_at INTEGER NOT NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    fn mock_config(base_url: String) -> IrisConfig {
        IrisConfig {
            base_url,
            mailbox_id: "mb-test".to_string(),
            email: "paws@meowlabs.id".to_string(),
            password: "secret".to_string(),
        }
    }

    /// (i) A second poll reuses the stored cookie with NO new
    /// login, and a fresh client on the same pool (a restart)
    /// loads the stored session instead of logging in again.
    #[tokio::test]
    async fn second_call_reuses_stored_cookie_no_new_login() {
        let (mock, base_url) = start_mock(false).await;
        let pool = test_pool().await;
        let client = IrisClient::with_pool(Some(mock_config(base_url.clone())), Some(pool.clone()));
        assert!(client.mailboxes().await.is_ok());
        assert!(client.mailboxes().await.is_ok());
        assert_eq!(mock.inner.lock().unwrap().logins, 1);
        // The session row is persisted (cookie + csrf only).
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM iris_session")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let row: (String, String, i64) = sqlx::query_as(
            "SELECT session_cookie, csrf_token, established_at FROM iris_session WHERE id = 1",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(row.0, "sess-1");
        assert_eq!(row.1, "csrf-test");
        assert!(row.2 > 0);
        // A fresh client on the same pool reuses the stored
        // session: still exactly one login in total.
        let restarted = IrisClient::with_pool(Some(mock_config(base_url)), Some(pool.clone()));
        assert!(restarted.mailboxes().await.is_ok());
        assert_eq!(mock.inner.lock().unwrap().logins, 1);
    }

    /// (ii)+(iii) A 401 triggers exactly one re-login, the
    /// discard attempts logout with the old cookie + CSRF (and
    /// the mock revokes that session), and the re-login carries
    /// the old cookie for IRIS-side rotation.
    #[tokio::test]
    async fn f401_triggers_one_relogin_and_logout_revokes() {
        let (mock, base_url) = start_mock(true).await;
        let pool = test_pool().await;
        let client = IrisClient::with_pool(Some(mock_config(base_url)), Some(pool.clone()));
        assert!(client.mailboxes().await.is_ok());
        let inner = mock.inner.lock().unwrap();
        assert_eq!(inner.logins, 2, "exactly one re-login after the 401");
        assert_eq!(
            inner.logouts,
            vec!["sess-1".to_string()],
            "logout attempted once"
        );
        assert_eq!(
            inner.logout_missing_csrf, 0,
            "logout carried the CSRF token"
        );
        assert!(
            inner.revoked.contains(&"sess-1".to_string()),
            "old session revoked"
        );
        assert_eq!(
            inner.login_old_cookies,
            vec![None, Some("sess-1".to_string())],
            "re-login carried the old session cookie for rotation"
        );
        drop(inner);
        // The stored row now holds the new session, and the next
        // call reuses it with no further login.
        let row: (String,) = sqlx::query_as("SELECT session_cookie FROM iris_session WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(row.0, "sess-2");
        assert!(client.mailboxes().await.is_ok());
        assert_eq!(mock.inner.lock().unwrap().logins, 2);
    }
}
