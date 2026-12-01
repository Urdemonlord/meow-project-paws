//! Phase 24: OAuth flows (contek 9Router, design
//! `docs/PHASE24-OAUTH-DESIGN.md` §5-§7).
//!
//! What lives here:
//!
//! - `oauth_flows` CRUD: single-use server-side flows. The
//!   browser only holds `flow_id`; `state` and
//!   `code_verifier` never leave the server, are never
//!   logged, and the row is deleted after use.
//! - Code exchange per provider (Claude JSON, Codex form),
//!   token mapping (Claude profile email, Codex JWT claims),
//!   device-code for Codex, lazy refresh with a per-account
//!   mutex + atomic token replacement, and the per-turn
//!   runtime (`ANTHROPIC_AUTH_TOKEN` env for Claude,
//!   `$CODEX_HOME/auth.json` temp dir for Codex).
//! - The HTTP client is `reqwest` (already a dependency);
//!   no `curl` subprocess. Token requests time out after 30
//!   s, profile after 10 s. Provider error bodies are
//!   truncated to 300 characters before they reach any error
//!   string, and never logged with a token.
//!
//! What this does NOT do: it never returns a token to the
//! caller (every function that touches tokens returns them
//! only to other server functions, in memory), and it never
//! decides the HTTP status: the handlers in `main.rs` map
//! `RefreshError`/`RuntimeError` to 409/502/503.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use paws_core::phase23::{env_for_account, AiProvider};
use paws_core::phase24::{
    extract_codex_account, extract_email_from_jwt, is_permanent_refresh_error, should_refresh,
    AuthType, OAuthConfig, OAuthMethod,
};
use rand::RngCore;
use serde_json::json;
use sqlx::sqlite::SqlitePool;
use tokio::sync::Mutex as AsyncMutex;

use crate::user_ai::{self, OAuthTokens};

const FLOW_TTL_SECS: i64 = 600;
const TOKEN_TIMEOUT_SECS: u64 = 30;
const PROFILE_TIMEOUT_SECS: u64 = 10;

/// The per-account refresh locks (`AppState`). One mutex per
/// (username, provider): two turns racing a Codex refresh
/// must wait for the same result, not fire two refreshes —
/// a rotated refresh token reused revokes the whole OpenAI
/// session (9Router `withCredentialRefreshLock`).
pub type OAuthRefreshLocks =
    Arc<AsyncMutex<HashMap<(String, String), Arc<AsyncMutex<()>>>>>;

pub fn new_refresh_locks() -> OAuthRefreshLocks {
    Arc::new(AsyncMutex::new(HashMap::new()))
}

async fn refresh_lock_for(
    locks: &OAuthRefreshLocks,
    username: &str,
    provider: AiProvider,
) -> Arc<AsyncMutex<()>> {
    let mut map = locks.lock().await;
    map.entry((
        username.to_lowercase(),
        provider.slug().to_string(),
    ))
    .or_insert_with(|| Arc::new(AsyncMutex::new(())))
    .clone()
}

/// Test/mock override: `PAWS_OAUTH_MOCK_BASE_URL`
/// (`http://127.0.0.1:<port>`) rewrites every provider
/// endpoint at its origin (see `OAuthConfig::with_mock_base`).
/// Absent in production. The value is only ever a base URL,
/// never a credential.
pub fn mock_base_from_env() -> Option<String> {
    std::env::var("PAWS_OAUTH_MOCK_BASE_URL")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// The production (or mock-overridden) config for a provider.
pub fn config_for(provider: AiProvider, mock_base: Option<&str>) -> Option<OAuthConfig> {
    let config = OAuthConfig::for_provider(provider)?;
    Some(match mock_base {
        Some(base) => config.with_mock_base(base),
        None => config,
    })
}

fn now_unix() -> i64 {
    paws_core::now_unix() as i64
}

fn truncate_provider_error(text: &str) -> String {
    text.chars().take(300).collect()
}

fn http_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .expect("reqwest client builds")
}

// ---------------------------------------------------------------------------
// Flows
// ---------------------------------------------------------------------------

/// One stored flow row (never serialized to a client).
#[derive(Clone, Debug)]
pub struct OAuthFlow {
    pub id: String,
    pub username: String,
    pub provider: AiProvider,
    pub state: String,
    pub code_verifier: Option<String>,
    pub redirect_uri: String,
    pub auth_method: OAuthMethod,
    pub device_code: Option<String>,
    /// The `user_code` the user types in the browser (device
    /// flow only): the upstream poll body is
    /// `{device_auth_id, user_code}`, so both halves must be
    /// stored server-side.
    pub device_user_code: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
}

fn row_to_flow(
    id: String,
    username: String,
    provider: String,
    state: String,
    code_verifier: Option<String>,
    redirect_uri: String,
    auth_method: String,
    device_code: Option<String>,
    device_user_code: Option<String>,
    created_at: i64,
    expires_at: i64,
) -> Option<OAuthFlow> {
    Some(OAuthFlow {
        id,
        username,
        provider: AiProvider::parse(&provider)?,
        state,
        code_verifier,
        redirect_uri,
        auth_method: OAuthMethod::parse(&auth_method)?,
        device_code,
        device_user_code,
        created_at,
        expires_at,
    })
}

type FlowRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    Option<String>,
    Option<String>,
    i64,
    i64,
);

fn flow_from_row(row: FlowRow) -> Option<OAuthFlow> {
    let (id, username, provider, state, code_verifier, redirect_uri, auth_method, device_code, device_user_code, created_at, expires_at) =
        row;
    row_to_flow(
        id,
        username,
        provider,
        state,
        code_verifier,
        redirect_uri,
        auth_method,
        device_code,
        device_user_code,
        created_at,
        expires_at,
    )
}

/// Delete expired rows for this user (lazy sweep, run when a
/// new flow starts). Returns nothing on DB error: a failed
/// sweep must not block starting a flow.
pub async fn sweep_expired_flows(pool: &SqlitePool, username: &str) {
    let _ = sqlx::query(
        "DELETE FROM oauth_flows WHERE LOWER(username) = LOWER(?) AND expires_at <= ?",
    )
    .bind(username)
    .bind(now_unix())
    .execute(pool)
    .await;
}

/// Store a new flow. The caller generated PKCE/state and the
/// redirect URI; this only persists them.
pub async fn create_flow(
    pool: &SqlitePool,
    flow: &OAuthFlow,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO oauth_flows (id, username, provider, state, code_verifier, redirect_uri, auth_method, device_code, device_user_code, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&flow.id)
    .bind(&flow.username)
    .bind(flow.provider.slug())
    .bind(&flow.state)
    .bind(&flow.code_verifier)
    .bind(&flow.redirect_uri)
    .bind(flow.auth_method.slug())
    .bind(&flow.device_code)
    .bind(&flow.device_user_code)
    .bind(flow.created_at)
    .bind(flow.expires_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub fn flow_ttl_secs() -> i64 {
    FLOW_TTL_SECS
}

/// One flow by id, only for this username. `None` covers
/// "no such flow", "someone else's flow", and "expired"
/// alike; the handler answers 404 for all three.
pub async fn get_flow_by_id(
    pool: &SqlitePool,
    username: &str,
    flow_id: &str,
) -> Result<Option<OAuthFlow>, sqlx::Error> {
    let row = sqlx::query_as::<_, FlowRow>(
        "SELECT id, username, provider, state, code_verifier, redirect_uri, auth_method, device_code, device_user_code, created_at, expires_at FROM oauth_flows WHERE id = ? AND LOWER(username) = LOWER(?)",
    )
    .bind(flow_id)
    .bind(username)
    .fetch_optional(pool)
    .await?;
    let flow = row.and_then(flow_from_row);
    Ok(flow.filter(|f| f.expires_at > now_unix()))
}

/// One flow by state (the redirect callback route). The
/// state is a 256-bit random secret, so possession of the
/// callback URL is the credential here; the handler still
/// prefers the session user when one is present and checks
/// the flow belongs to them.
pub async fn get_flow_by_state(
    pool: &SqlitePool,
    state: &str,
) -> Result<Option<OAuthFlow>, sqlx::Error> {
    let row = sqlx::query_as::<_, FlowRow>(
        "SELECT id, username, provider, state, code_verifier, redirect_uri, auth_method, device_code, device_user_code, created_at, expires_at FROM oauth_flows WHERE state = ?",
    )
    .bind(state)
    .fetch_optional(pool)
    .await?;
    let flow = row.and_then(flow_from_row);
    Ok(flow.filter(|f| f.expires_at > now_unix()))
}

/// Delete a flow (single-use: called after exchange success
/// AND failure, and when the user abandons it). `false` when
/// there was nothing to delete.
pub async fn delete_flow(pool: &SqlitePool, flow_id: &str) -> Result<bool, sqlx::Error> {
    let done = sqlx::query("DELETE FROM oauth_flows WHERE id = ?")
        .bind(flow_id)
        .execute(pool)
        .await?;
    Ok(done.rows_affected() > 0)
}

// ---------------------------------------------------------------------------
// Token exchange
// ---------------------------------------------------------------------------

/// The raw token response from a provider's token endpoint.
/// Only the server ever holds this.
#[derive(Clone, Debug)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expires_in: Option<i64>,
}

fn parse_token_set(body: &serde_json::Value) -> Result<TokenSet, String> {
    let access_token = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "token endpoint tidak mengembalikan access_token".to_string())?
        .to_string();
    Ok(TokenSet {
        access_token,
        refresh_token: body
            .get("refresh_token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        id_token: body
            .get("id_token")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        expires_in: body.get("expires_in").and_then(|v| v.as_i64()),
    })
}

/// Exchange an authorization code at the provider's token
/// endpoint. Claude sends JSON
/// (`{code, state, grant_type, client_id, redirect_uri,
/// code_verifier}`), Codex sends a form body
/// (`{grant_type, client_id, code, redirect_uri,
/// code_verifier}`) — both verbatim from 9Router's provider
/// modules. A provider refusal becomes a 502 upstream with
/// the provider's message truncated, never the code or a
/// token.
pub async fn exchange_code(
    config: &OAuthConfig,
    code: &str,
    redirect_uri: &str,
    code_verifier: Option<&str>,
    state: &str,
) -> Result<TokenSet, String> {
    let client = http_client(TOKEN_TIMEOUT_SECS);
    let response = if config.exchange_json {
        let mut body = json!({
            "code": code,
            "state": state,
            "grant_type": "authorization_code",
            "client_id": config.client_id,
            "redirect_uri": redirect_uri,
        });
        if let Some(verifier) = code_verifier {
            body["code_verifier"] = json!(verifier);
        }
        client
            .post(&config.token_url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
    } else {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("client_id", config.client_id),
            ("code", code),
            ("redirect_uri", redirect_uri),
        ];
        if let Some(verifier) = code_verifier {
            form.push(("code_verifier", verifier));
        }
        client
            .post(&config.token_url)
            .header("Accept", "application/json")
            .form(&form)
            .send()
            .await
    };
    let response = response.map_err(|e| format!("tidak bisa menghubungi token endpoint: {e}"))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| format!("tidak bisa membaca respons token endpoint: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "provider menolak penukaran code (HTTP {}): {}",
            status.as_u16(),
            truncate_provider_error(&text)
        ));
    }
    let body: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| "token endpoint mengembalikan JSON yang tidak dikenal".to_string())?;
    parse_token_set(&body)
}

/// Claude profile email, best-effort: a failed lookup leaves
/// the email empty and the account still saves (design §5.4).
/// The profile URL is `https://api.anthropic.com/api/oauth/profile`
/// (9Router registry `claude.js:57`).
pub async fn fetch_claude_profile_email(
    config: &OAuthConfig,
    access_token: &str,
) -> Option<String> {
    let url = config.profile_url.as_ref()?;
    let client = http_client(PROFILE_TIMEOUT_SECS);
    let response = client
        .get(url)
        .header("Authorization", format!("Bearer {access_token}"))
        .header("Accept", "application/json")
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body: serde_json::Value = response.json().await.ok()?;
    body.get("email")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            body.get("user")
                .and_then(|u| u.get("email"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
}

/// Map a raw token set to the stored shape: `expires_at`,
/// email, provider data. Claude's email comes from the
/// profile call (passed in); Codex's comes from the
/// `id_token` JWT claims, with the access token as fallback
/// (9Router `mapTokens`).
pub fn map_tokens(
    provider: AiProvider,
    tokens: TokenSet,
    claude_email: Option<String>,
    now: i64,
) -> OAuthTokens {
    let expires_at = tokens.expires_in.map(|secs| now + secs);
    match provider {
        AiProvider::ClaudeCode => OAuthTokens {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            id_token: tokens.id_token,
            expires_at,
            last_refresh_at: Some(now),
            email: claude_email,
            provider_data_json: None,
        },
        AiProvider::Codex => {
            let info = tokens
                .id_token
                .as_deref()
                .and_then(extract_codex_account)
                .unwrap_or_default();
            let email = info
                .email
                .or_else(|| extract_email_from_jwt(&tokens.access_token));
            let provider_data_json =
                if info.chatgpt_account_id.is_some() || info.chatgpt_plan_type.is_some() {
                    Some(
                        json!({
                            "chatgpt_account_id": info.chatgpt_account_id,
                            "chatgpt_plan_type": info.chatgpt_plan_type,
                        })
                        .to_string(),
                    )
                } else {
                    None
                };
            OAuthTokens {
                access_token: tokens.access_token,
                refresh_token: tokens.refresh_token,
                id_token: tokens.id_token,
                expires_at,
                last_refresh_at: Some(now),
                email,
                provider_data_json,
            }
        }
        AiProvider::Opencode => OAuthTokens {
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            id_token: tokens.id_token,
            expires_at,
            last_refresh_at: Some(now),
            email: None,
            provider_data_json: None,
        },
    }
}

// ---------------------------------------------------------------------------
// Device code (Codex only)
// ---------------------------------------------------------------------------

/// The device-code grant, from the Codex CLI's own flow
/// (`codex-rs/login/src/device_code_auth.rs`, via community
/// research — NOT 9Router, NOT OpenAI docs). Upstream field
/// names: `device_auth_id` (not `device_code`),
/// `verification_uri` is `{issuer}/codex/device`.
#[derive(Clone, Debug)]
pub struct DeviceCode {
    pub device_auth_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval_secs: u64,
    pub expires_in_secs: u64,
}

pub async fn request_device_code(config: &OAuthConfig) -> Result<DeviceCode, String> {
    let url = config
        .device_usercode_url
        .as_ref()
        .ok_or_else(|| "provider ini tidak mendukung device code".to_string())?;
    let client = http_client(TOKEN_TIMEOUT_SECS);
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&json!({ "client_id": config.client_id }))
        .send()
        .await
        .map_err(|e| format!("tidak bisa menghubungi device-code endpoint: {e}"))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| format!("tidak bisa membaca respons device-code: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "provider menolak device code (HTTP {}): {}",
            status.as_u16(),
            truncate_provider_error(&text)
        ));
    }
    let body: serde_json::Value = serde_json::from_str(&text)
        .map_err(|_| "device-code endpoint mengembalikan JSON yang tidak dikenal".to_string())?;
    let device_auth_id = body
        .get("device_auth_id")
        .and_then(|v| v.as_str())
        .or_else(|| body.get("device_code").and_then(|v| v.as_str()))
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "device-code endpoint tidak mengembalikan device_auth_id".to_string())?
        .to_string();
    let user_code = body
        .get("user_code")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "device-code endpoint tidak mengembalikan user_code".to_string())?
        .to_string();
    Ok(DeviceCode {
        device_auth_id,
        user_code,
        verification_uri: body
            .get("verification_uri")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| config.verification_uri.clone())
            .unwrap_or_default(),
        interval_secs: body
            .get("interval")
            .and_then(|v| v.as_u64())
            .unwrap_or(5)
            .max(1),
        expires_in_secs: body
            .get("expires_in")
            .and_then(|v| v.as_u64())
            .unwrap_or(900),
    })
}

/// What one device-code poll returned.
#[derive(Clone, Debug)]
pub enum DevicePoll {
    /// Still waiting (`authorization_pending` / `slow_down`).
    Pending,
    /// The user denied, or the code expired.
    Denied(String),
    /// An authorization code (+ the PKCE verifier the
    /// device endpoint returned, when it did): exchange it
    /// at the token endpoint like a paste code.
    Code {
        authorization_code: String,
        code_verifier: Option<String>,
    },
    /// Tokens directly (the other shape community sources
    /// report for this endpoint): no exchange needed.
    Tokens(TokenSet),
}

pub async fn poll_device_code(
    config: &OAuthConfig,
    device_auth_id: &str,
    user_code: &str,
) -> Result<DevicePoll, String> {
    let url = config
        .device_token_url
        .as_ref()
        .ok_or_else(|| "provider ini tidak mendukung device code".to_string())?;
    let client = http_client(TOKEN_TIMEOUT_SECS);
    let response = client
        .post(url)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .json(&json!({ "device_auth_id": device_auth_id, "user_code": user_code }))
        .send()
        .await
        .map_err(|e| format!("tidak bisa menghubungi device-token endpoint: {e}"))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| format!("tidak bisa membaca respons device-token: {e}"))?;
    let body: serde_json::Value = serde_json::from_str(&text).unwrap_or(json!({}));
    // The endpoint answers 4xx while the user has not
    // authorized yet; the error string says which.
    if !status.is_success() {
        let error = body
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_lowercase();
        return match error.as_str() {
            "authorization_pending" | "slow_down" => Ok(DevicePoll::Pending),
            "expired_token" => Ok(DevicePoll::Denied(
                "kode device sudah kedaluwarsa, mulai lagi dari awal".to_string(),
            )),
            "access_denied" => Ok(DevicePoll::Denied(
                "otorisasi ditolak di browser".to_string(),
            )),
            _ => Err(format!(
                "device-token endpoint gagal (HTTP {}): {}",
                status.as_u16(),
                truncate_provider_error(&text)
            )),
        };
    }
    if let Some(code) = body
        .get("authorization_code")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        return Ok(DevicePoll::Code {
            authorization_code: code.to_string(),
            code_verifier: body
                .get("code_verifier")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        });
    }
    // Tokens straight from the poll (the other reported shape).
    match parse_token_set(&body) {
        Ok(tokens) => Ok(DevicePoll::Tokens(tokens)),
        Err(_) => Ok(DevicePoll::Pending),
    }
}

// ---------------------------------------------------------------------------
// Refresh
// ---------------------------------------------------------------------------

/// Why a refresh failed. The handler maps `Permanent` to 409
/// ("sambungkan ulang") and `Transient` to 502/503 ("coba
/// lagi"); `NoAccount` is a 404 and `Decrypt` a 503.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefreshError {
    Permanent(String),
    Transient(String),
    NoAccount,
    Decrypt(String),
}

/// The raw refresh grant. Claude and Codex both refresh with
/// a JSON body (`{client_id, grant_type: refresh_token,
/// refresh_token}`) — Codex's dedicated refresh function in
/// 9Router (`refreshCodexToken`), not the registry's "form"
/// note. A provider refusal is classified permanent vs
/// transient by the same markers 9Router uses.
pub async fn refresh_tokens(
    config: &OAuthConfig,
    refresh_token: &str,
) -> Result<TokenSet, RefreshError> {
    let client = http_client(TOKEN_TIMEOUT_SECS);
    let body = json!({
        "client_id": config.client_id,
        "grant_type": "refresh_token",
        "refresh_token": refresh_token,
    });
    let response = if config.refresh_json {
        client
            .post(&config.token_url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json")
            .json(&body)
            .send()
            .await
    } else {
        client
            .post(&config.token_url)
            .header("Accept", "application/json")
            .form(&[
                ("client_id", config.client_id),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ])
            .send()
            .await
    };
    let response = response.map_err(|e| {
        RefreshError::Transient(format!("tidak bisa menghubungi token endpoint: {e}"))
    })?;
    let status = response.status();
    let text = response.text().await.map_err(|e| {
        RefreshError::Transient(format!("tidak bisa membaca respons token endpoint: {e}"))
    })?;
    if !status.is_success() {
        let message = format!(
            "provider menolak refresh (HTTP {}): {}",
            status.as_u16(),
            truncate_provider_error(&text)
        );
        if is_permanent_refresh_error(&text) {
            return Err(RefreshError::Permanent(message));
        }
        return Err(RefreshError::Transient(message));
    }
    let parsed: serde_json::Value = serde_json::from_str(&text).map_err(|_| {
        RefreshError::Transient(
            "token endpoint mengembalikan JSON yang tidak dikenal".to_string(),
        )
    })?;
    parse_token_set(&parsed).map_err(RefreshError::Transient)
}

/// Refresh one OAuth account's tokens, under its per-account
/// lock. `force` skips the lead-window check (the "Perbarui
/// token" button); otherwise a fresh token is returned
/// untouched. The new tokens replace the old ones in ONE
/// UPDATE (`update_oauth_tokens`): a refresh response that
/// brings no new refresh token keeps the old one, and
/// `expires_at`/`last_refresh_at` move together with the
/// tokens, so no reader ever sees a new access token with
/// an old expiry. A permanent failure marks the account
/// `Failed` in the same step.
pub async fn refresh_account(
    pool: &SqlitePool,
    key: &[u8],
    locks: &OAuthRefreshLocks,
    username: &str,
    provider: AiProvider,
    config: &OAuthConfig,
    force: bool,
) -> Result<OAuthTokens, RefreshError> {
    let lock = refresh_lock_for(locks, username, provider).await;
    let _guard = lock.lock().await;
    let now = now_unix();
    let Some(tokens) = user_ai::get_oauth_tokens(pool, key, username, provider)
        .await
        .map_err(RefreshError::Decrypt)?
    else {
        return Err(RefreshError::NoAccount);
    };
    if !force && !should_refresh(config, tokens.expires_at, tokens.last_refresh_at, now) {
        return Ok(tokens);
    }
    let Some(refresh_token) = tokens.refresh_token.clone() else {
        mark_account_failed(pool, username, provider).await;
        return Err(RefreshError::Permanent(
            "akun ini tidak punya refresh token, sambungkan ulang".to_string(),
        ));
    };
    let fresh = refresh_tokens(config, &refresh_token).await;
    let fresh = match fresh {
        Ok(fresh) => fresh,
        Err(RefreshError::Permanent(message)) => {
            mark_account_failed(pool, username, provider).await;
            return Err(RefreshError::Permanent(message));
        }
        Err(other) => return Err(other),
    };
    // Merge like 9Router: keep the old refresh/id token when
    // the response brings none.
    let merged = OAuthTokens {
        access_token: fresh.access_token,
        refresh_token: fresh.refresh_token.or(tokens.refresh_token),
        id_token: fresh.id_token.or(tokens.id_token),
        expires_at: fresh.expires_in.map(|secs| now + secs),
        last_refresh_at: Some(now),
        email: tokens.email,
        provider_data_json: tokens.provider_data_json,
    };
    let updated = user_ai::update_oauth_tokens(
        pool,
        key,
        username,
        provider,
        &merged,
        paws_core::phase23::AiAccountStatus::Connected,
    )
    .await
    .map_err(RefreshError::Decrypt)?;
    if !updated {
        return Err(RefreshError::NoAccount);
    }
    Ok(merged)
}

async fn mark_account_failed(pool: &SqlitePool, username: &str, provider: AiProvider) {
    let _ = sqlx::query(
        "UPDATE user_ai_accounts SET status = 'Failed', last_checked = ? WHERE LOWER(username) = LOWER(?) AND provider = ?",
    )
    .bind(now_unix())
    .bind(username)
    .bind(provider.slug())
    .execute(pool)
    .await;
}

// ---------------------------------------------------------------------------
// Per-turn runtime
// ---------------------------------------------------------------------------

/// A temporary `$CODEX_HOME` directory, removed when dropped.
/// The `auth.json` inside is mode 0600, the directory 0700,
/// and both live under the OS temp dir — never in a worktree,
/// never in a log. Every exit path drops the guard: normal
/// turn end, timeout, and error.
pub struct CodexHome {
    path: PathBuf,
}

impl CodexHome {
    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

impl Drop for CodexHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Unix seconds -> `2023-11-14T22:13:20Z` (Howard Hinnant's
/// civil-from-days algorithm; the Codex `auth.json`
/// `last_refresh` field is an RFC 3339 timestamp, and there
/// is no date crate in this binary's dependency set to borrow
/// one from).
pub fn unix_to_iso8601(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (h, m, s) = (
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60,
    );
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{year:04}-{month:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

/// Render one Codex subscription login as a temporary
/// `$CODEX_HOME/auth.json` (schema from
/// `codex-rs/core/src/auth/storage.rs`, via the design §7.2):
/// `{"OPENAI_API_KEY": null, "tokens": {"id_token",
/// "access_token", "refresh_token", "account_id"},
/// "last_refresh": ISO}`. The caller holds the returned
/// guard for the whole spawn and drops it after.
pub fn render_codex_home(tokens: &OAuthTokens) -> Result<CodexHome, String> {
    let mut rand_bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut rand_bytes);
    let dir = std::env::temp_dir().join(format!(
        "paws-codex-{:016x}",
        u64::from_be_bytes(rand_bytes)
    ));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("tidak bisa membuat CODEX_HOME sementara: {e}"))?;
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir(&dir)
            .map_err(|e| format!("tidak bisa membuat CODEX_HOME sementara: {e}"))?;
    }
    let account_id = tokens
        .provider_data_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
        .and_then(|v| {
            v.get("chatgpt_account_id")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        });
    let last_refresh = tokens
        .last_refresh_at
        .map(unix_to_iso8601)
        .unwrap_or_else(|| unix_to_iso8601(now_unix()));
    let auth_json = json!({
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": tokens.id_token,
            "access_token": tokens.access_token,
            "refresh_token": tokens.refresh_token,
            "account_id": account_id,
        },
        "last_refresh": last_refresh,
    });
    let file = dir.join("auth.json");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)
            .map_err(|e| {
                let _ = std::fs::remove_dir_all(&dir);
                format!("tidak bisa menulis auth.json sementara: {e}")
            })?;
        f.write_all(auth_json.to_string().as_bytes())
            .map_err(|e| {
                let _ = std::fs::remove_dir_all(&dir);
                format!("tidak bisa menulis auth.json sementara: {e}")
            })?;
    }
    #[cfg(not(unix))]
    {
        if std::fs::write(&file, auth_json.to_string()).is_err() {
            let _ = std::fs::remove_dir_all(&dir);
            return Err("tidak bisa menulis auth.json sementara".to_string());
        }
    }
    Ok(CodexHome { path: dir })
}

/// The spawn environment for one account, plus the Codex
/// temp-home guard when the account needs one. The guard
/// must be held across the whole spawn and dropped after:
/// dropping it deletes the directory.
pub struct AccountRuntime {
    pub env: Vec<(String, String)>,
    /// Never read on purpose: holding this field IS the
    /// cleanup. Dropping the runtime deletes the temp home.
    #[allow(dead_code)]
    pub codex_home: Option<CodexHome>,
}

/// Why resolving the spawn environment failed. The handler
/// maps `Permanent` to 409, `Transient` to 502, `Decrypt`
/// to 503, and `NoAccount` to 409 (no account for this
/// provider).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    Permanent(String),
    Transient(String),
    Decrypt(String),
    NoAccount,
}

/// Resolve the spawn environment for the caller's account of
/// this provider, refreshing OAuth tokens lazily first
/// (design §6a-b). API-key accounts resolve exactly as Fase
/// 23. Claude OAuth resolves to the §7.1 env (access token
/// as `ANTHROPIC_AUTH_TOKEN`). Codex OAuth resolves to env
/// `CODEX_HOME=<temp dir>` and the guard that deletes it
/// (design §7.2); `OPENAI_API_KEY` is deliberately NOT set,
/// because it would override the subscription login.
pub async fn resolve_account_runtime(
    pool: &SqlitePool,
    key: &[u8],
    locks: &OAuthRefreshLocks,
    username: &str,
    provider: AiProvider,
    config: Option<&OAuthConfig>,
) -> Result<Option<AccountRuntime>, RuntimeError> {
    let accounts = user_ai::list_accounts(pool, username)
        .await
        .map_err(|e| RuntimeError::Decrypt(e.to_string()))?;
    let Some(account) = accounts.into_iter().find(|a| a.provider == provider) else {
        return Ok(None);
    };
    if account.auth_type != AuthType::OAuth {
        let env = user_ai::account_env(pool, key, username, provider)
            .await
            .map_err(RuntimeError::Decrypt)?;
        return Ok(env.map(|env| AccountRuntime {
            env,
            codex_home: None,
        }));
    }
    let Some(config) = config else {
        return Err(RuntimeError::Transient(
            "provider ini belum mendukung OAuth di Paws".to_string(),
        ));
    };
    let tokens = refresh_account(pool, key, locks, username, provider, config, false)
        .await
        .map_err(|e| match e {
            RefreshError::Permanent(message) => RuntimeError::Permanent(message),
            RefreshError::Transient(message) => RuntimeError::Transient(message),
            RefreshError::NoAccount => RuntimeError::NoAccount,
            RefreshError::Decrypt(message) => RuntimeError::Decrypt(message),
        })?;
    match provider {
        AiProvider::ClaudeCode => {
            let env = env_for_account(
                provider,
                account.base_url.as_deref(),
                &tokens.access_token,
                account.model.as_deref(),
            );
            Ok(Some(AccountRuntime {
                env,
                codex_home: None,
            }))
        }
        AiProvider::Codex => {
            let home = render_codex_home(&tokens).map_err(RuntimeError::Transient)?;
            let dir = home.path().to_string_lossy().to_string();
            Ok(Some(AccountRuntime {
                env: vec![("CODEX_HOME".to_string(), dir)],
                codex_home: Some(home),
            }))
        }
        AiProvider::Opencode => Err(RuntimeError::Transient(
            "OpenCode tidak mendukung OAuth di Paws".to_string(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::phase24::{generate_pkce, parse_callback_url};
    use paws_sqlite::SqliteStore;

    const FAKE_ACCESS: &str = "fake-access-token-aaaabbbb";
    const FAKE_ACCESS_2: &str = "fake-access-token-ccccdddd";
    const FAKE_REFRESH: &str = "fake-refresh-token-11112222";
    const FAKE_REFRESH_2: &str = "fake-refresh-token-33334444";

    fn test_key() -> Vec<u8> {
        vec![7u8; 32]
    }

    async fn test_pool() -> SqlitePool {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("oauth.db");
        let _ = Box::leak(Box::new(dir));
        tokio::task::spawn_blocking(move || {
            let store = SqliteStore::open(&path).unwrap();
            store.pool().clone()
        })
        .await
        .unwrap()
    }

    fn fake_id_token() -> String {
        // JWT palsu: header {"alg":"none"}, payload dengan
        // email + klaim https://api.openai.com/auth. Bukan
        // token asli siapa pun.
        let payload = serde_json::json!({
            "email": "fake-user@example.com",
            "https://api.openai.com/auth": {
                "chatgpt_account_id": "acc-fake-1",
                "chatgpt_plan_type": "plus",
            }
        });
        let b64 = paws_core::phase24::base64url_encode(payload.to_string().as_bytes());
        format!("eyJhbGciOiJub25lIn0.{b64}.c2ln")
    }

    fn mock_config(provider: AiProvider, base: &str) -> OAuthConfig {
        OAuthConfig::for_provider(provider)
            .unwrap()
            .with_mock_base(base)
    }

    /// A tiny mock OAuth provider (axum, ephemeral port):
    /// `/mock/<slug>/token` (exchange + refresh),
    /// `/mock/claude/profile`, `/mock/codex/deviceauth/*`.
    /// It only ever returns clearly-fake tokens.
    async fn start_mock() -> (String, tokio::task::JoinHandle<()>) {
        use axum::routing::{get, post};
        use axum::{Json, Router};
        async fn token(
            axum::extract::Path(slug): axum::extract::Path<String>,
            body: String,
        ) -> (axum::http::StatusCode, Json<serde_json::Value>) {
            let _ = slug;
            // A wrong code is refused the way a provider
            // would: HTTP 400 with a short error.
            if body.contains("code=bad-code") || body.contains("\"code\":\"bad-code\"") {
                return (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(json!({"error": "invalid_grant", "error_description": "fake bad code"})),
                );
            }
            if body.contains("grant_type=refresh_token")
                || body.contains("\"grant_type\":\"refresh_token\"")
            {
                if body.contains(FAKE_REFRESH) {
                    // Refresh succeeds but brings NO new
                    // refresh token: the old one must survive.
                    return (
                        axum::http::StatusCode::OK,
                        Json(json!({
                            "access_token": FAKE_ACCESS_2,
                            "expires_in": 3600,
                        })),
                    );
                }
                if body.contains("fake-refresh-permanent") {
                    return (
                        axum::http::StatusCode::BAD_REQUEST,
                        Json(json!({"error": "invalid_grant"})),
                    );
                }
                return (
                    axum::http::StatusCode::OK,
                    Json(json!({
                        "access_token": FAKE_ACCESS_2,
                        "refresh_token": FAKE_REFRESH_2,
                        "expires_in": 3600,
                    })),
                );
            }
            (
                axum::http::StatusCode::OK,
                Json(json!({
                    "access_token": FAKE_ACCESS,
                    "refresh_token": FAKE_REFRESH,
                    "id_token": "ID_TOKEN_PLACEHOLDER",
                    "expires_in": 3600,
                })),
            )
        }
        async fn profile() -> Json<serde_json::Value> {
            Json(json!({"email": "fake-user@example.com"}))
        }
        async fn usercode() -> Json<serde_json::Value> {
            Json(json!({
                "device_auth_id": "fake-device-auth-1",
                "user_code": "FAKE-CODE-1",
                "verification_uri": "http://127.0.0.1/mock/codex/device",
                "interval": 1,
                "expires_in": 900,
            }))
        }
        async fn device_token(
            body: String,
        ) -> (axum::http::StatusCode, Json<serde_json::Value>) {
            if body.contains("fake-device-pending") {
                return (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(json!({"error": "authorization_pending"})),
                );
            }
            if body.contains("fake-device-denied") {
                return (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(json!({"error": "access_denied"})),
                );
            }
            (
                axum::http::StatusCode::OK,
                Json(json!({
                    "authorization_code": "fake-device-auth-code",
                    "code_verifier": "fake-device-code-verifier",
                })),
            )
        }
        let app = Router::new()
            .route("/mock/{slug}/token", post(token))
            .route("/mock/{slug}/profile", get(profile))
            .route("/mock/codex/deviceauth/usercode", post(usercode))
            .route("/mock/codex/deviceauth/token", post(device_token));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn unix_to_iso8601_matches_known_timestamps() {
        assert_eq!(unix_to_iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(unix_to_iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(unix_to_iso8601(1_800_000_000), "2027-01-15T08:00:00Z");
    }

    #[tokio::test]
    async fn flows_are_single_use_and_scoped() {
        let pool = test_pool().await;
        let (verifier, challenge, state) = generate_pkce();
        let _ = challenge;
        let flow = OAuthFlow {
            id: paws_core::phase24::new_flow_id(now_unix()),
            username: "Arya".to_string(),
            provider: AiProvider::ClaudeCode,
            state: state.clone(),
            code_verifier: Some(verifier),
            redirect_uri: "https://console.anthropic.com/oauth/code/callback".to_string(),
            auth_method: OAuthMethod::Paste,
            device_code: None,
            device_user_code: None,
            created_at: now_unix(),
            expires_at: now_unix() + FLOW_TTL_SECS,
        };
        create_flow(&pool, &flow).await.unwrap();
        // Owner finds it by id and by state; another user
        // does not (404 either way, upstream).
        assert!(get_flow_by_id(&pool, "arya", &flow.id).await.unwrap().is_some());
        assert!(get_flow_by_id(&pool, "Budi", &flow.id).await.unwrap().is_none());
        assert!(get_flow_by_state(&pool, &state).await.unwrap().is_some());
        // Single-use: delete, then it is gone everywhere.
        assert!(delete_flow(&pool, &flow.id).await.unwrap());
        assert!(get_flow_by_id(&pool, "Arya", &flow.id).await.unwrap().is_none());
        assert!(get_flow_by_state(&pool, &state).await.unwrap().is_none());
        assert!(!delete_flow(&pool, &flow.id).await.unwrap());
        // Expired flows are invisible (and swept lazily).
        let mut expired = flow.clone();
        expired.id = paws_core::phase24::new_flow_id(now_unix());
        expired.state = "expired-state-fake".to_string();
        expired.expires_at = now_unix() - 1;
        create_flow(&pool, &expired).await.unwrap();
        assert!(get_flow_by_id(&pool, "Arya", &expired.id).await.unwrap().is_none());
        sweep_expired_flows(&pool, "Arya").await;
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM oauth_flows")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn exchange_maps_claude_tokens_and_profile_email() {
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::ClaudeCode, &base);
        let tokens = exchange_code(
            &config,
            "fake-auth-code",
            config.paste_redirect_uri,
            Some("fake-code-verifier"),
            "fake-state",
        )
        .await
        .unwrap();
        assert_eq!(tokens.access_token, FAKE_ACCESS);
        assert_eq!(tokens.refresh_token.as_deref(), Some(FAKE_REFRESH));
        assert_eq!(tokens.expires_in, Some(3600));
        let email = fetch_claude_profile_email(&config, &tokens.access_token).await;
        assert_eq!(email.as_deref(), Some("fake-user@example.com"));
        let mapped = map_tokens(AiProvider::ClaudeCode, tokens, email, now_unix());
        assert_eq!(mapped.email.as_deref(), Some("fake-user@example.com"));
        // A bad code is refused, with the provider's short
        // error and no token anywhere in the message.
        let err = exchange_code(
            &config,
            "bad-code",
            config.paste_redirect_uri,
            Some("fake-code-verifier"),
            "fake-state",
        )
        .await
        .unwrap_err();
        assert!(err.contains("HTTP 400"));
        assert!(!err.contains(FAKE_ACCESS));
    }

    #[tokio::test]
    async fn exchange_maps_codex_tokens_from_the_id_token() {
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::Codex, &base);
        let tokens = exchange_code(
            &config,
            "fake-auth-code",
            config.paste_redirect_uri,
            Some("fake-code-verifier"),
            "fake-state",
        )
        .await
        .unwrap();
        // The mock's placeholder id_token is not a JWT; swap
        // in the fake JWT to prove claim extraction.
        let tokens = TokenSet {
            id_token: Some(fake_id_token()),
            ..tokens
        };
        let mapped = map_tokens(AiProvider::Codex, tokens, None, now_unix());
        assert_eq!(mapped.email.as_deref(), Some("fake-user@example.com"));
        assert!(mapped
            .provider_data_json
            .as_deref()
            .unwrap()
            .contains("acc-fake-1"));
    }

    #[tokio::test]
    async fn full_oauth_flow_stores_encrypted_tokens_and_refreshes() {
        let pool = test_pool().await;
        let key = test_key();
        let locks = new_refresh_locks();
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::ClaudeCode, &base);
        // Start -> exchange -> upsert, the way the handler
        // does it: parse the pasted callback URL, check the
        // state against the flow, exchange, store, delete.
        let (verifier, _challenge, state) = generate_pkce();
        let flow = OAuthFlow {
            id: paws_core::phase24::new_flow_id(now_unix()),
            username: "Arya".to_string(),
            provider: AiProvider::ClaudeCode,
            state: state.clone(),
            code_verifier: Some(verifier.clone()),
            redirect_uri: config.paste_redirect_uri.to_string(),
            auth_method: OAuthMethod::Paste,
            device_code: None,
            device_user_code: None,
            created_at: now_unix(),
            expires_at: now_unix() + FLOW_TTL_SECS,
        };
        create_flow(&pool, &flow).await.unwrap();
        let callback = format!(
            "https://console.anthropic.com/oauth/code/callback?code=fake-auth-code&state={state}"
        );
        let (code, parsed_state) = parse_callback_url(&callback).unwrap();
        assert_eq!(parsed_state.as_deref(), Some(state.as_str()));
        let stored = get_flow_by_id(&pool, "Arya", &flow.id).await.unwrap().unwrap();
        assert_eq!(stored.state, state);
        let tokens = exchange_code(
            &config,
            &code,
            &stored.redirect_uri,
            stored.code_verifier.as_deref(),
            &stored.state,
        )
        .await
        .unwrap();
        let email = fetch_claude_profile_email(&config, &tokens.access_token).await;
        let mapped = map_tokens(AiProvider::ClaudeCode, tokens, email, now_unix());
        let id = user_ai::upsert_oauth_account(
            &pool,
            &key,
            "Arya",
            AiProvider::ClaudeCode,
            "Akun Claude",
            None,
            &mapped,
        )
        .await
        .unwrap();
        delete_flow(&pool, &flow.id).await.unwrap();
        // The flow is gone (single-use); the account lists
        // with email + OAuth type and last4 of the ACCESS
        // token, never the token itself.
        assert!(get_flow_by_id(&pool, "Arya", &flow.id).await.unwrap().is_none());
        let accounts = user_ai::list_accounts(&pool, "Arya").await.unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, id);
        assert_eq!(accounts[0].auth_type, AuthType::OAuth);
        assert_eq!(accounts[0].email.as_deref(), Some("fake-user@example.com"));
        assert_eq!(accounts[0].last4, "bbbb");
        // The DB file bytes never contain a plaintext token.
        let raw: String = sqlx::query_scalar(
            "SELECT access_token_enc || '|' || COALESCE(refresh_token_enc,'') FROM user_ai_accounts WHERE id = ?",
        )
        .bind(&id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(!raw.contains(FAKE_ACCESS));
        assert!(!raw.contains(FAKE_REFRESH));
        // Refresh inside the lead window is a no-op (the
        // token is fresh); force a refresh and the access
        // token rotates while the OLD refresh token survives
        // (the mock refresh brings no new one).
        let before = user_ai::get_oauth_tokens(&pool, &key, "Arya", AiProvider::ClaudeCode)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(before.access_token, FAKE_ACCESS);
        let refreshed = refresh_account(
            &pool,
            &key,
            &locks,
            "Arya",
            AiProvider::ClaudeCode,
            &config,
            true,
        )
        .await
        .unwrap();
        assert_eq!(refreshed.access_token, FAKE_ACCESS_2);
        assert_eq!(refreshed.refresh_token.as_deref(), Some(FAKE_REFRESH));
        // The stored row agrees (atomic update).
        let after = user_ai::get_oauth_tokens(&pool, &key, "Arya", AiProvider::ClaudeCode)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after.access_token, FAKE_ACCESS_2);
        assert_eq!(after.refresh_token.as_deref(), Some(FAKE_REFRESH));
        // Re-login of the same account UPDATES the row
        // (no second row, same id).
        let id2 = user_ai::upsert_oauth_account(
            &pool,
            &key,
            "Arya",
            AiProvider::ClaudeCode,
            "Akun Claude",
            Some("claude-sonnet-5"),
            &OAuthTokens {
                access_token: FAKE_ACCESS.to_string(),
                refresh_token: Some(FAKE_REFRESH.to_string()),
                id_token: None,
                expires_at: Some(now_unix() + 3600),
                last_refresh_at: Some(now_unix()),
                email: Some("fake-user@example.com".to_string()),
                provider_data_json: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(id2, id);
        assert_eq!(user_ai::list_accounts(&pool, "Arya").await.unwrap().len(), 1);
        // Disconnect deletes the row; the tokens are gone.
        assert!(user_ai::delete_account(&pool, "Arya", &id).await.unwrap());
        assert!(user_ai::get_oauth_tokens(&pool, &key, "Arya", AiProvider::ClaudeCode)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn permanent_refresh_fails_the_account() {
        let pool = test_pool().await;
        let key = test_key();
        let locks = new_refresh_locks();
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::ClaudeCode, &base);
        let tokens = OAuthTokens {
            access_token: FAKE_ACCESS.to_string(),
            refresh_token: Some("fake-refresh-permanent".to_string()),
            id_token: None,
            expires_at: Some(now_unix() - 10),
            last_refresh_at: Some(now_unix() - 100),
            email: None,
            provider_data_json: None,
        };
        let id = user_ai::upsert_oauth_account(
            &pool,
            &key,
            "Arya",
            AiProvider::ClaudeCode,
            "Akun",
            None,
            &tokens,
        )
        .await
        .unwrap();
        let err = refresh_account(
            &pool,
            &key,
            &locks,
            "Arya",
            AiProvider::ClaudeCode,
            &config,
            true,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, RefreshError::Permanent(_)));
        let account = user_ai::get_account(&pool, "Arya", &id).await.unwrap().unwrap();
        assert_eq!(
            account.status,
            paws_core::phase23::AiAccountStatus::Failed
        );
    }

    #[tokio::test]
    async fn device_code_flow_returns_code_then_tokens() {
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::Codex, &base);
        let device = request_device_code(&config).await.unwrap();
        assert_eq!(device.device_auth_id, "fake-device-auth-1");
        assert_eq!(device.user_code, "FAKE-CODE-1");
        assert_eq!(device.interval_secs, 1);
        // Pending first, then the code.
        let pending = poll_device_code(&config, "fake-device-pending", "FAKE-CODE-1")
            .await
            .unwrap();
        assert!(matches!(pending, DevicePoll::Pending));
        let denied = poll_device_code(&config, "fake-device-denied", "FAKE-CODE-1")
            .await
            .unwrap();
        assert!(matches!(denied, DevicePoll::Denied(_)));
        let done = poll_device_code(&config, &device.device_auth_id, &device.user_code)
            .await
            .unwrap();
        let (code, verifier) = match done {
            DevicePoll::Code {
                authorization_code,
                code_verifier,
            } => (authorization_code, code_verifier),
            other => panic!("expected Code, got {other:?}"),
        };
        assert_eq!(code, "fake-device-auth-code");
        assert_eq!(verifier.as_deref(), Some("fake-device-code-verifier"));
        // The code exchanges at the token endpoint like a
        // paste code (the mock token route answers it).
        let tokens = exchange_code(
            &config,
            &code,
            config.paste_redirect_uri,
            verifier.as_deref(),
            "fake-state",
        )
        .await
        .unwrap();
        assert_eq!(tokens.access_token, FAKE_ACCESS);
    }

    #[tokio::test]
    async fn codex_runtime_renders_auth_json_and_cleans_up() {
        let pool = test_pool().await;
        let key = test_key();
        let locks = new_refresh_locks();
        let tokens = OAuthTokens {
            access_token: FAKE_ACCESS.to_string(),
            refresh_token: Some(FAKE_REFRESH.to_string()),
            id_token: Some(fake_id_token()),
            expires_at: Some(now_unix() + 3600),
            last_refresh_at: Some(now_unix()),
            email: Some("fake-user@example.com".to_string()),
            provider_data_json: Some(
                json!({"chatgpt_account_id": "acc-fake-1", "chatgpt_plan_type": "plus"})
                    .to_string(),
            ),
        };
        let id = user_ai::upsert_oauth_account(
            &pool,
            &key,
            "Arya",
            AiProvider::Codex,
            "Akun Codex",
            None,
            &tokens,
        )
        .await
        .unwrap();
        let _ = id;
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::Codex, &base);
        let runtime = resolve_account_runtime(
            &pool,
            &key,
            &locks,
            "Arya",
            AiProvider::Codex,
            Some(&config),
        )
        .await
        .unwrap()
        .expect("codex account exists");
        // Env carries ONLY CODEX_HOME: never OPENAI_API_KEY
        // (it would override the subscription login).
        assert_eq!(runtime.env.len(), 1);
        assert_eq!(runtime.env[0].0, "CODEX_HOME");
        let dir = PathBuf::from(&runtime.env[0].1);
        let auth_path = dir.join("auth.json");
        let raw = std::fs::read_to_string(&auth_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(parsed.get("OPENAI_API_KEY").unwrap().is_null());
        assert_eq!(
            parsed["tokens"]["access_token"].as_str(),
            Some(FAKE_ACCESS)
        );
        assert_eq!(
            parsed["tokens"]["account_id"].as_str(),
            Some("acc-fake-1")
        );
        assert!(parsed["last_refresh"].as_str().unwrap().ends_with('Z'));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&auth_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
        // Dropping the runtime deletes the whole directory.
        drop(runtime);
        assert!(!dir.exists());
    }

    #[tokio::test]
    async fn claude_runtime_is_env_only_and_refreshes_lazily() {
        let pool = test_pool().await;
        let key = test_key();
        let locks = new_refresh_locks();
        let (base, _handle) = start_mock().await;
        let config = mock_config(AiProvider::ClaudeCode, &base);
        // Expired token: resolving must refresh lazily
        // (inside the lead window rule) before returning env.
        let tokens = OAuthTokens {
            access_token: FAKE_ACCESS.to_string(),
            refresh_token: Some(FAKE_REFRESH.to_string()),
            id_token: None,
            expires_at: Some(now_unix() - 5),
            last_refresh_at: Some(now_unix() - 100),
            email: Some("fake-user@example.com".to_string()),
            provider_data_json: None,
        };
        user_ai::upsert_oauth_account(
            &pool,
            &key,
            "Arya",
            AiProvider::ClaudeCode,
            "Akun",
            Some("claude-sonnet-5"),
            &tokens,
        )
        .await
        .unwrap();
        let runtime = resolve_account_runtime(
            &pool,
            &key,
            &locks,
            "Arya",
            AiProvider::ClaudeCode,
            Some(&config),
        )
        .await
        .unwrap()
        .expect("claude account exists");
        assert!(runtime.codex_home.is_none());
        let get = |k: &str| {
            runtime
                .env
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.as_str())
        };
        // The refreshed access token reached the env, with
        // the model aliases Fase 23 already provides.
        assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some(FAKE_ACCESS_2));
        assert_eq!(get("ANTHROPIC_MODEL"), Some("claude-sonnet-5"));
        // No account at all: None, not an error.
        let none = resolve_account_runtime(
            &pool,
            &key,
            &locks,
            "Arya",
            AiProvider::Codex,
            Some(&config),
        )
        .await
        .unwrap();
        assert!(none.is_none());
    }
}
