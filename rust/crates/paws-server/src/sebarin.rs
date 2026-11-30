//! Sebarin client for Paws, Phase 07.
//!
//! Everything here is verified against the live Sebarin source
//! (local unified tree `~/workspace/sebarin-unified/`, head
//! ce37d14, deployed live 20 Nov 2026): `crates/api/src/main.rs`
//! (routes), `posts.rs` (create/list/get/cancel/retry),
//! `accounts.rs` (list/connect), `auth.rs` (API key + JWT),
//! `api_keys.rs` (key creation), `crates/core/src/status.rs`
//! (post status aggregation), `crates/worker/src/main.rs` (claim
//! loop). Nothing is invented: where Sebarin cannot do something,
//! this module says so instead of faking it.
//!
//! ## Verified endpoints
//!
//! Base: the public origin `https://sebarin.meowlabs.id`; nginx
//! proxies `/api/` to the API on 127.0.0.1:8081 (API itself
//! listens on 0.0.0.0:8081). `GET /api/health` answers
//! `{"status": "ok", "service": "sebarin-api"}` (verified live
//! from the sandbox, 22 Nov 2026, no auth needed).
//!
//! - `GET /api/v1/accounts` → `{ accounts: [{ id, profile_id,
//!   platform, username, display_name, status, connected_at }] }`.
//!   Platforms: `discord`, `telegram`, `facebook`, `youtube`,
//!   `tiktok`, `threads`.
//! - `POST /api/v1/posts { profile_id?, content?, account_ids[],
//!   scheduled_at?, options?, media_ids? }` → 201
//!   `{ post_id, status: "scheduled", scheduled_at }`.
//!   `scheduled_at` omitted means "now". `account_ids` must be
//!   non-empty and belong to the caller's profile. A Threads post
//!   that breaks the 500-char / media limits is rejected here
//!   with 400 `validation`, before it ever reaches the worker.
//! - `GET /api/v1/posts` → `{ posts: [{ id, profile_id, content,
//!   status, scheduled_at, created_at, targets: [...] }] }`.
//! - `GET /api/v1/posts/{id}` → one post with its targets.
//! - `POST /api/v1/posts/{id}/cancel` → `{ status: "canceled" }`.
//! - `POST /api/v1/posts/{id}/retry` → `{ status: "scheduled" }`.
//! - Target rows: `{ id, account_id, platform, status, options,
//!   content, platform_post_id, permalink, error_message,
//!   published_at }`.
//!
//! Post status is aggregated from its targets
//! (`crates/core/src/status.rs`): `published` only when every
//! target published; `partial` when at least one published and at
//! least one failed terminally; `failed` when at least one failed
//! terminally and none published; `scheduled` otherwise (a target
//! still pending/publishing, or a retry still scheduled). Target
//! statuses: `pending`, `publishing`, `published`, `failed`,
//! `canceled`. The worker claims due targets every 5 seconds
//! (`scheduled_at <= NOW()`).
//!
//! ## Auth (verified): API key, not JWT
//!
//! `require_user_id` in `auth.rs` accepts EITHER an `x-api-key`
//! header (a `sb_live_<64 hex>` key; only its SHA-256 hash is
//! stored, in `api_keys`, joined to the key's profile) OR a
//! `Authorization: Bearer <JWT>` (24h, from
//! `POST /v1/auth/login`). Paws uses the API key: a JWT expires
//! in 24 hours and would need a login flow with a password, while
//! a key is made for exactly this server-to-server shape. Keys
//! are created with `POST /v1/api-keys { name? }` (JWT auth) and
//! shown once (`{ id, name, key, prefix }`); list with
//! `GET /v1/api-keys`, revoke with `DELETE /v1/api-keys/{id}`.
//! There is NO approval concept in Sebarin: the approval gate is
//! Paws-side (Persetujuan), and this client only ever creates a
//! post after the watcher sees an Approved draft.
//!
//! ## The blockers (read this before debugging a publish failure)
//!
//! 1. No Sebarin API key has been supplied to Paws: the server
//!    reports `configured: false` until `SEBARIN_API_KEY` is set,
//!    and the watcher never calls Sebarin without it.
//! 2. Sebarin's own prod accounts are broken: both production
//!    Discord accounts hold invalid webhook URLs (publishing
//!    fails with "token salah") and there is no Telegram account.
//!    A live publish test is impossible until Arya supplies a
//!    valid Discord webhook URL or a Telegram bot token + chat ID.
//!    The Paws-side create (`POST /v1/posts` → 201 `scheduled`)
//!    would still succeed; the worker publish would fail, the
//!    post would aggregate to `failed`, and the watcher would
//!    record Sebarin's own error text verbatim. No demo account
//!    is substituted and no access is invented.
//!
//! The API key is never logged, printed, or persisted: it lives
//! only in the process env and in memory inside this client.

use paws_core::{sebarin_status_to_social, SebarinAccount, SocialPostStatus};
use serde::{Deserialize, Serialize};

/// Sebarin API origin. Default is the public origin, whose nginx
/// proxies `/api/` to the API on 127.0.0.1:8081 (verified from
/// the live `/etc/nginx/sites-enabled/sebarin.meowlabs.id` in
/// earlier work: `/api/` → 127.0.0.1:8081).
pub const DEFAULT_API_URL: &str = "https://sebarin.meowlabs.id";

/// Config for the Sebarin client, read from the environment only.
/// No secret is ever written to code, config files, or the repo.
#[derive(Clone, Debug)]
pub struct SebarinConfig {
    pub base_url: String,
    pub api_key: String,
}

impl SebarinConfig {
    /// Reads `SEBARIN_API_URL` (default `DEFAULT_API_URL`) and
    /// `SEBARIN_API_KEY`. Returns `None` unless the key is set
    /// and non-empty: a keyless client must report "not
    /// configured", never attempt a call it cannot authenticate.
    /// `get` is injected so tests can pass a fake env.
    pub fn from_env_vars(get: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let base_url = get("SEBARIN_API_URL")
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_API_URL.to_string());
        let api_key = get("SEBARIN_API_KEY")?;
        if api_key.trim().is_empty() {
            return None;
        }
        Some(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key,
        })
    }

    pub fn from_env() -> Option<Self> {
        Self::from_env_vars(|k| std::env::var(k).ok())
    }
}

/// What `/api/social/status` reports. The key is never included.
#[derive(Clone, Debug, Serialize)]
pub struct SebarinStatus {
    pub configured: bool,
    pub reachable: bool,
    pub account_count: Option<usize>,
    pub last_error: Option<String>,
}

/// A Sebarin call failure. `Permanent` means Sebarin rejected the
/// request itself (HTTP 4xx: bad account, validation, unknown
/// post): retrying the same call will fail the same way, so the
/// watcher records the draft as Failed with the message.
/// `Transient` means the network or Sebarin itself failed (HTTP
/// 5xx, timeout, broken JSON): the watcher leaves the draft alone
/// and retries on the next poll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SebarinError {
    Permanent(String),
    Transient(String),
}

impl SebarinError {
    pub fn message(&self) -> String {
        match self {
            SebarinError::Permanent(m) | SebarinError::Transient(m) => m.clone(),
        }
    }

    pub fn is_permanent(&self) -> bool {
        matches!(self, SebarinError::Permanent(_))
    }
}

/// One target of a Sebarin post, as `GET /v1/posts/{id}` returns
/// it. Field names match Sebarin `TargetRow` exactly.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SebarinPostTarget {
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub error_message: Option<String>,
    #[serde(default)]
    pub permalink: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
}

/// One Sebarin post as `GET /v1/posts/{id}` returns it. Field
/// names match Sebarin `PostRow` + `TargetRow` exactly.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SebarinPost {
    pub id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub scheduled_at: Option<String>,
    #[serde(default)]
    pub targets: Vec<SebarinPostTarget>,
}

/// The answer to `POST /v1/posts`: 201
/// `{ post_id, status: "scheduled", scheduled_at }`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SebarinCreateResponse {
    pub post_id: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub scheduled_at: Option<String>,
}

/// The Sebarin client. `config` is `None` when the env vars are
/// absent: every call then fails fast with "not configured" and
/// the server reports that status instead of attempting a call.
pub struct SebarinClient {
    config: Option<SebarinConfig>,
    http: reqwest::Client,
    last_error: tokio::sync::Mutex<Option<String>>,
}

impl SebarinClient {
    pub fn new(config: Option<SebarinConfig>) -> Self {
        Self {
            config,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(15))
                .user_agent("paws-server/0.1 (Sebarin integration)")
                .build()
                .expect("building the Sebarin HTTP client"),
            last_error: tokio::sync::Mutex::new(None),
        }
    }

    pub fn from_env() -> Self {
        Self::new(SebarinConfig::from_env())
    }

    pub fn configured(&self) -> bool {
        self.config.is_some()
    }

    async fn set_error(&self, error: Option<String>) {
        *self.last_error.lock().await = error;
    }

    /// Current status for `/api/social/status`. When configured,
    /// `reachable` is probed with an authenticated
    /// `GET /api/v1/accounts` (cheap, no post content); the probe
    /// result, the account count, and the last error are reported,
    /// never the key.
    pub async fn status(&self) -> SebarinStatus {
        let Some(_) = self.config.clone() else {
            return SebarinStatus {
                configured: false,
                reachable: false,
                account_count: None,
                last_error: None,
            };
        };
        let mut status = SebarinStatus {
            configured: true,
            reachable: false,
            account_count: None,
            last_error: self.last_error.lock().await.clone(),
        };
        match self.accounts().await {
            Ok(accounts) => {
                status.reachable = true;
                status.account_count = Some(accounts.len());
                status.last_error = None;
                self.set_error(None).await;
            }
            Err(e) => {
                status.last_error = Some(e.message());
            }
        }
        status
    }

    /// One authenticated request. The API key rides in the
    /// `x-api-key` header on every call (verified in Sebarin
    /// `auth.rs`: the key is checked before the JWT). Sebarin
    /// errors arrive as `{"error": {"code": "...", "message":
    /// "..."}}` (or a plain `{"error": "..."}` on connect
    /// routes); the message is extracted verbatim so the Sosial
    /// page shows Sebarin's own words, never a paraphrase.
    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, SebarinError> {
        let config = self
            .config
            .clone()
            .ok_or_else(|| SebarinError::Permanent("Sebarin belum dikonfigurasi".to_string()))?;
        let url = format!("{}{}", config.base_url, path);
        let mut req = self
            .http
            .request(method, &url)
            .header("x-api-key", &config.api_key);
        if let Some(body) = &body {
            req = req.json(body);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| SebarinError::Transient(format!("Sebarin tidak terjangkau: {e}")))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let detail = error_detail(&text);
            let err = format!("Sebarin menjawab HTTP {}: {}", status.as_u16(), detail);
            self.set_error(Some(err.clone())).await;
            if status.is_client_error() {
                return Err(SebarinError::Permanent(err));
            }
            return Err(SebarinError::Transient(err));
        }
        self.set_error(None).await;
        if text.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&text)
            .map_err(|e| SebarinError::Transient(format!("Sebarin menjawab JSON rusak: {e}")))
    }

    /// `GET /api/v1/accounts` → the caller's connected accounts.
    pub async fn accounts(&self) -> Result<Vec<SebarinAccount>, SebarinError> {
        let value = self
            .call(reqwest::Method::GET, "/api/v1/accounts", None)
            .await?;
        parse_accounts_body(&value.to_string()).map_err(SebarinError::Transient)
    }

    /// `POST /api/v1/posts`. `scheduled_at` is an RFC 3339
    /// timestamp or `None` (Sebarin treats a missing time as
    /// "now"). Returns the create answer verbatim: the post is
    /// `scheduled` in Sebarin, not published yet; the worker
    /// publishes it at `scheduled_at`.
    pub async fn create_post(
        &self,
        content: &str,
        account_ids: &[String],
        scheduled_at: Option<&str>,
    ) -> Result<SebarinCreateResponse, SebarinError> {
        let mut body = serde_json::json!({
            "content": content,
            "account_ids": account_ids,
        });
        if let Some(when) = scheduled_at {
            body["scheduled_at"] = serde_json::Value::String(when.to_string());
        }
        let value = self
            .call(reqwest::Method::POST, "/api/v1/posts", Some(body))
            .await?;
        parse_create_body(&value.to_string()).map_err(|e| {
            // A 201 that does not parse is a server-side surprise:
            // transient, so the watcher retries instead of failing
            // a draft that may already exist in Sebarin.
            SebarinError::Transient(e)
        })
    }

    /// `GET /api/v1/posts/{id}` → the post with its targets.
    pub async fn get_post(&self, post_id: &str) -> Result<SebarinPost, SebarinError> {
        let path = format!("/api/v1/posts/{post_id}");
        let value = self.call(reqwest::Method::GET, &path, None).await?;
        parse_post_body(&value.to_string()).map_err(SebarinError::Transient)
    }

    /// `POST /api/v1/posts/{id}/cancel` → `{ status: "canceled" }`.
    pub async fn cancel_post(&self, post_id: &str) -> Result<(), SebarinError> {
        let path = format!("/api/v1/posts/{post_id}/cancel");
        self.call(reqwest::Method::POST, &path, None).await?;
        Ok(())
    }
}

/// Pull Sebarin's own error text out of a failure body:
/// `{"error": {"code": "...", "message": "..."}}` prefers the
/// message, then the code; `{"error": "..."}` is used as-is;
/// anything else is truncated raw text. Pure, so tests can feed
/// it recorded bodies.
pub fn error_detail(body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        if let Some(err) = value.get("error") {
            if let Some(message) = err.get("message").and_then(|v| v.as_str()) {
                return message.to_string();
            }
            if let Some(code) = err.get("code").and_then(|v| v.as_str()) {
                return code.to_string();
            }
            if let Some(text) = err.as_str() {
                return text.to_string();
            }
        }
    }
    body.chars().take(200).collect()
}

/// Parse a `GET /api/v1/accounts` body (`{ accounts: [...] }`)
/// into `SebarinAccount`s. Pure, so tests can feed it a recorded
/// payload without any network.
pub fn parse_accounts_body(body: &str) -> Result<Vec<SebarinAccount>, String> {
    let value: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("Sebarin accounts JSON rusak: {e}"))?;
    let accounts = value
        .get("accounts")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    serde_json::from_value(accounts).map_err(|e| format!("Sebarin accounts tidak cocok: {e}"))
}

/// Parse a `POST /v1/posts` answer into `SebarinCreateResponse`.
/// Pure, so tests can feed it a recorded payload.
pub fn parse_create_body(body: &str) -> Result<SebarinCreateResponse, String> {
    serde_json::from_str(body).map_err(|e| format!("Sebarin create JSON rusak: {e}"))
}

/// Parse a `GET /api/v1/posts/{id}` body into `SebarinPost`.
/// Pure, so tests can feed it a recorded payload.
pub fn parse_post_body(body: &str) -> Result<SebarinPost, String> {
    serde_json::from_str(body).map_err(|e| format!("Sebarin post JSON rusak: {e}"))
}

/// The first failed target's error text, if any: the watcher
/// records it on the draft so the Sosial page shows why Sebarin
/// failed, in Sebarin's own words.
pub fn first_target_error(post: &SebarinPost) -> Option<String> {
    post.targets
        .iter()
        .find(|t| t.status == "failed")
        .and_then(|t| t.error_message.clone())
}

/// Map a read-back Sebarin post to the Paws status for the draft,
/// or `None` when the status is unknown (the caller keeps the
/// current state). Thin wrapper over the core mapping, kept here
/// so the watcher reads one place.
pub fn read_back_status(post: &SebarinPost) -> Option<SocialPostStatus> {
    sebarin_status_to_social(&post.status)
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
    fn config_needs_api_key() {
        let full = env(&[
            ("SEBARIN_API_URL", "https://sebarin.meowlabs.id"),
            ("SEBARIN_API_KEY", "sb_live_abc"),
        ]);
        let cfg = SebarinConfig::from_env_vars(|k| full.get(k).cloned()).unwrap();
        assert_eq!(cfg.base_url, "https://sebarin.meowlabs.id");
        // A trailing slash on the base URL is stripped.
        let slash = env(&[
            ("SEBARIN_API_URL", "https://sebarin.meowlabs.id/"),
            ("SEBARIN_API_KEY", "sb_live_abc"),
        ]);
        let cfg = SebarinConfig::from_env_vars(|k| slash.get(k).cloned()).unwrap();
        assert_eq!(cfg.base_url, "https://sebarin.meowlabs.id");
        // The base URL defaults to the public origin.
        let no_url = env(&[("SEBARIN_API_KEY", "sb_live_abc")]);
        let cfg = SebarinConfig::from_env_vars(|k| no_url.get(k).cloned()).unwrap();
        assert_eq!(cfg.base_url, DEFAULT_API_URL);
        // Missing or empty key is "not configured".
        let missing = env(&[("SEBARIN_API_URL", "https://sebarin.meowlabs.id")]);
        assert!(SebarinConfig::from_env_vars(|k| missing.get(k).cloned()).is_none());
        let empty = env(&[("SEBARIN_API_KEY", "   ")]);
        assert!(SebarinConfig::from_env_vars(|k| empty.get(k).cloned()).is_none());
    }

    #[test]
    fn unconfigured_client_reports_without_network() {
        let client = SebarinClient::new(None);
        assert!(!client.configured());
    }

    #[test]
    fn error_detail_reads_sebarin_shapes() {
        assert_eq!(
            error_detail(
                r#"{"error":{"code":"validation","message":"Threads: teks melebihi 500 karakter"}}"#
            ),
            "Threads: teks melebihi 500 karakter"
        );
        assert_eq!(
            error_detail(r#"{"error":{"code":"unauthenticated"}}"#),
            "unauthenticated"
        );
        assert_eq!(error_detail(r#"{"error":"token salah"}"#), "token salah");
        assert_eq!(error_detail("not json at all"), "not json at all");
    }

    #[test]
    fn parse_accounts_body_matches_sebarin_shape() {
        let body = r#"{"accounts":[{"id":"acc-discord-1","profile_id":"prof-1","platform":"discord","username":null,"display_name":"Umum","status":"active","connected_at":"2026-11-20T10:00:00Z"},{"id":"acc-threads-1","profile_id":"prof-1","platform":"threads","username":"haryaafendi","display_name":null,"status":"active","connected_at":"2026-11-20T11:00:00Z"}]}"#;
        let accounts = parse_accounts_body(body).unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].platform, "discord");
        assert_eq!(accounts[0].username, None);
        assert_eq!(accounts[1].username.as_deref(), Some("haryaafendi"));
    }

    #[test]
    fn parse_create_body_matches_sebarin_shape() {
        let body = r#"{"post_id":"11111111-2222-3333-4444-555555555555","status":"scheduled","scheduled_at":"2026-11-22T10:00:00Z"}"#;
        let created = parse_create_body(body).unwrap();
        assert_eq!(created.post_id, "11111111-2222-3333-4444-555555555555");
        assert_eq!(created.status, "scheduled");
        assert_eq!(
            created.scheduled_at.as_deref(),
            Some("2026-11-22T10:00:00Z")
        );
    }

    #[test]
    fn parse_post_body_matches_sebarin_shape_and_first_error() {
        let body = r#"{"id":"11111111-2222-3333-4444-555555555555","profile_id":"prof-1","content":"Halo.","status":"failed","scheduled_at":"2026-11-22T10:00:00Z","created_at":"2026-11-22T09:00:00Z","targets":[{"id":"t-1","account_id":"acc-discord-1","platform":"discord","status":"failed","options":{},"content":"Halo.","platform_post_id":null,"permalink":null,"error_message":"token salah","published_at":null}]}"#;
        let post = parse_post_body(body).unwrap();
        assert_eq!(post.status, "failed");
        assert_eq!(read_back_status(&post), Some(SocialPostStatus::Failed));
        assert_eq!(first_target_error(&post).as_deref(), Some("token salah"));
        // The same shape with all targets published maps to Published.
        let ok = r#"{"id":"p-2","status":"published","targets":[{"platform":"discord","status":"published","platform_post_id":"123","permalink":"https://discord.com/x","published_at":"2026-11-22T10:00:00Z"}]}"#;
        let post = parse_post_body(ok).unwrap();
        assert_eq!(read_back_status(&post), Some(SocialPostStatus::Published));
        assert_eq!(first_target_error(&post), None);
        // An unknown status maps to nothing: the caller keeps the
        // current draft state instead of guessing.
        let weird = r#"{"id":"p-3","status":"misterius","targets":[]}"#;
        let post = parse_post_body(weird).unwrap();
        assert_eq!(read_back_status(&post), None);
    }
}
