//! Phase 24: OAuth for "Your AI account" (contek 9Router).
//!
//! Design: `docs/PHASE24-OAUTH-DESIGN.md`. This module is the
//! provider-constant + pure-function half: no HTTP, no DB, no
//! secrets leave this crate's callers. What it holds, quoted
//! from the 9Router source it was read from (repo
//! `decolua/9router`, clone read-only di `/tmp/9router`,
//! dibaca 2 Des 2026, tidak dijalankan, tidak disalin):
//!
//! - Registry constants (`open-sse/providers/registry/{id}.js`):
//!   Claude `claude.js:71-88` (clientId
//!   `9d1c250a-e61b-44d9-88ed-5944d1962f5e`, authorize
//!   `https://claude.ai/oauth/authorize`, token
//!   `https://api.anthropic.com/v1/oauth/token`, scopes
//!   `org:create_api_key user:profile user:inference`, S256,
//!   `refreshLeadMs` 14400000 = 4 jam, refresh encoding JSON);
//!   Codex `codex.js:105-130` (clientId
//!   `app_EMoamEEZ73f0CkXaXp7hrann`, authorize
//!   `https://auth.openai.com/oauth/authorize`, token
//!   `https://auth.openai.com/oauth/token`, scope
//!   `openid profile email offline_access`, S256, `fixedPort`
//!   1455, `callbackPath` `/auth/callback`, extraParams
//!   `id_token_add_organizations=true`,
//!   `codex_cli_simplified_flow=true`,
//!   `originator=codex_cli_rs`, `refreshLeadMs` 600000 = 10
//!   menit, refresh encoding form, `maxRefreshAgeMs`
//!   691200000 = 8 hari, `trackRefreshAt: true`).
//! - PKCE (`src/lib/oauth/utils/pkce.js`): verifier 32 byte
//!   acak base64url, challenge `base64url(SHA256(verifier))`,
//!   state 32 byte acak base64url.
//! - Claude exchange (`src/lib/oauth/providers/claude.js:19-50`):
//!   body JSON `{code, state, grant_type, client_id,
//!   redirect_uri, code_verifier}`; `code` dipisah di `#`
//!   (`code#state`, format callback console Anthropic).
//! - Codex exchange (`src/lib/oauth/providers/codex.js:25-44`):
//!   body form-urlencoded `{grant_type, client_id, code,
//!   redirect_uri, code_verifier}`.
//! - Codex claims (`src/lib/oauth/providerHelpers.js:76-86`):
//!   payload JWT, klaim `https://api.openai.com/auth`
//!   (`chatgpt_account_id`, `chatgpt_plan_type`, fallback
//!   `account_id`/`plan_type` payload), email dari
//!   `payload.email`, fallback email dari access token
//!   (`email`/`preferred_username`/`sub`).
//! - Refresh permanen
//!   (`open-sse/services/tokenRefresh/providers.js:249-254`):
//!   `refresh_token_expired`, `refresh_token_reused`,
//!   `refresh_token_invalidated`, `invalid_grant`.
//! - Refresh Codex berbentuk JSON
//!   (`tokenRefresh/providers.js:refreshCodexToken`), walau
//!   registry menulis refresh encoding "form" untuk Codex:
//!   yang dipakai adalah bentuk fungsi refresh-nya, bukan
//!   registry. Claude refresh JSON, Google refresh form.
//!
//! Differences from 9Router, recorded here (design §3):
//!
//! - `codeVerifier` TIDAK PERNAH dikembalikan ke browser:
//!   disimpan server-side di `oauth_flows`, browser hanya
//!   memegang `flow_id` acak.
//! - Token TIDAK plaintext: semua token terenkripsi
//!   ChaCha20-Poly1305 (Fase 23) sebelum masuk DB.
//! - Redirect loopback tidak bisa dipakai dari HP: mode yang
//!   diandalkan adalah manual paste (authorize URL memakai
//!   redirect yang dikenal provider: Claude
//!   `https://console.anthropic.com/oauth/code/callback`,
//!   Codex `http://localhost:1455/auth/callback`).
//! - Device-code Codex BUKAN dari 9Router (9Router tidak
//!   memakainya di modal web): dari riset komunitas atas
//!   `openai/codex` (`codex-rs/login/src/device_code_auth.rs`,
//!   dikuatkan tiga sumber independen, lihat
//!   `PHASE24-OAUTH-AUDIT.md`): `POST
//!   {issuer}/api/accounts/deviceauth/usercode` body
//!   `{client_id}` -> `{user_code, device_auth_id, interval,
//!   expires_in}`, verifikasi di `{issuer}/codex/device`,
//!   poll `POST {issuer}/api/accounts/deviceauth/token` body
//!   `{device_auth_id, user_code}`. Bentuk respons poll
//!   berbeda antar sumber (authorization_code +
//!   code_verifier, atau token langsung), jadi pemanggil
//!   harus menangani keduanya (lihat `oauth.rs`).

use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::phase23::AiProvider;

/// How one user AI account authenticates: an API key (Fase 23)
/// or an OAuth subscription login (Fase 24). Stored in
/// `user_ai_accounts.auth_type`; an API-key row never gains
/// OAuth columns and vice versa.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthType {
    ApiKey,
    OAuth,
}

impl AuthType {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ApiKey => "API key",
            Self::OAuth => "OAuth",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "api_key" => Some(Self::ApiKey),
            "oauth" => Some(Self::OAuth),
            _ => None,
        }
    }

    pub fn slug(&self) -> &'static str {
        match self {
            Self::ApiKey => "api_key",
            Self::OAuth => "oauth",
        }
    }
}

impl Default for AuthType {
    fn default() -> Self {
        Self::ApiKey
    }
}

/// The OAuth method a flow uses. `paste` is the relied-on mode
/// (design §3.1): the user opens the authorize URL and pastes
/// the callback URL back. `redirect` is the best-effort Paws
/// callback route. `device` is Codex-only device code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OAuthMethod {
    Paste,
    Redirect,
    Device,
}

impl OAuthMethod {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "paste" => Some(Self::Paste),
            "redirect" => Some(Self::Redirect),
            "device" => Some(Self::Device),
            _ => None,
        }
    }

    pub fn slug(&self) -> &'static str {
        match self {
            Self::Paste => "paste",
            Self::Redirect => "redirect",
            Self::Device => "device",
        }
    }
}

/// One provider's OAuth constants (design §1.1, quoted above),
/// plus the endpoint overrides a test mock injects. The
/// exchange/refresh functions take this struct: provider URLs
/// are never hardcoded inside them (design §10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthConfig {
    pub provider: AiProvider,
    pub client_id: &'static str,
    pub authorize_url: String,
    pub token_url: String,
    /// Scopes as one space-joined string (Claude) or the
    /// provider's scope string (Codex).
    pub scope: &'static str,
    /// JSON body (Claude) or form body (Codex) for the token
    /// exchange.
    pub exchange_json: bool,
    /// JSON body (Claude, Codex) or form body (Google) for the
    /// refresh grant.
    pub refresh_json: bool,
    /// Refresh when `expires_at - now < refresh_lead_ms`
    /// (9Router `shouldRefreshCredentials`).
    pub refresh_lead_ms: i64,
    /// Codex only: force a refresh when `last_refresh_at` is
    /// older than this (9Router `maxRefreshAgeMs`, 8 days).
    pub max_refresh_age_ms: Option<i64>,
    /// Redirect URI the authorize URL carries in paste mode:
    /// the loopback/console URI the provider knows.
    pub paste_redirect_uri: &'static str,
    /// Claude only: profile endpoint for the account email.
    pub profile_url: Option<String>,
    /// Codex only: device-code endpoints + verification URI.
    pub device_usercode_url: Option<String>,
    pub device_token_url: Option<String>,
    pub verification_uri: Option<String>,
    /// Codex authorize extra params (`id_token_add_organizations`,
    /// `codex_cli_simplified_flow`, `originator`).
    pub extra_params: &'static [(&'static str, &'static str)],
}

impl OAuthConfig {
    /// The production constants for an OAuth provider, from
    /// the 9Router registry (§1.1). `None` when the provider
    /// has no OAuth flow in Fase 24 (OpenCode: API key only).
    pub fn for_provider(provider: AiProvider) -> Option<Self> {
        match provider {
            AiProvider::ClaudeCode => Some(Self {
                provider,
                client_id: "9d1c250a-e61b-44d9-88ed-5944d1962f5e",
                authorize_url: "https://claude.ai/oauth/authorize".to_string(),
                token_url: "https://api.anthropic.com/v1/oauth/token".to_string(),
                scope: "org:create_api_key user:profile user:inference",
                exchange_json: true,
                refresh_json: true,
                refresh_lead_ms: 14_400_000,
                max_refresh_age_ms: None,
                paste_redirect_uri: "https://console.anthropic.com/oauth/code/callback",
                profile_url: Some("https://api.anthropic.com/api/oauth/profile".to_string()),
                device_usercode_url: None,
                device_token_url: None,
                verification_uri: None,
                extra_params: &[],
            }),
            AiProvider::Codex => Some(Self {
                provider,
                client_id: "app_EMoamEEZ73f0CkXaXp7hrann",
                authorize_url: "https://auth.openai.com/oauth/authorize".to_string(),
                token_url: "https://auth.openai.com/oauth/token".to_string(),
                scope: "openid profile email offline_access",
                exchange_json: false,
                refresh_json: true,
                refresh_lead_ms: 600_000,
                max_refresh_age_ms: Some(691_200_000),
                paste_redirect_uri: "http://localhost:1455/auth/callback",
                profile_url: None,
                device_usercode_url: Some(
                    "https://auth.openai.com/api/accounts/deviceauth/usercode".to_string(),
                ),
                device_token_url: Some(
                    "https://auth.openai.com/api/accounts/deviceauth/token".to_string(),
                ),
                verification_uri: Some("https://auth.openai.com/codex/device".to_string()),
                extra_params: &[
                    ("id_token_add_organizations", "true"),
                    ("codex_cli_simplified_flow", "true"),
                    ("originator", "codex_cli_rs"),
                ],
            }),
            AiProvider::Opencode => None,
        }
    }

    /// Test-only override: point every endpoint at a mock
    /// server base (`http://127.0.0.1:<port>`), keeping the
    /// client id, scopes, encodings and lead times. The mock
    /// serves `/mock/<slug>/authorize`, `/mock/<slug>/token`,
    /// `/mock/<slug>/profile`,
    /// `/mock/codex/deviceauth/usercode`,
    /// `/mock/codex/deviceauth/token`, and
    /// `/mock/codex/device` as the verification URI. This is
    /// the only place a base URL is rewritten; the exchange
    /// functions never know a mock exists.
    pub fn with_mock_base(mut self, mock_base: &str) -> Self {
        let base = mock_base.trim_end_matches('/');
        let slug = self.provider.slug();
        self.authorize_url = format!("{base}/mock/{slug}/authorize");
        self.token_url = format!("{base}/mock/{slug}/token");
        if self.profile_url.is_some() {
            self.profile_url = Some(format!("{base}/mock/{slug}/profile"));
        }
        if self.device_usercode_url.is_some() {
            self.device_usercode_url =
                Some(format!("{base}/mock/{slug}/deviceauth/usercode"));
        }
        if self.device_token_url.is_some() {
            self.device_token_url = Some(format!("{base}/mock/{slug}/deviceauth/token"));
        }
        if self.verification_uri.is_some() {
            self.verification_uri = Some(format!("{base}/mock/{slug}/device"));
        }
        self
    }

    /// The Paws callback URI for `redirect` mode
    /// (`/api/ai-accounts/oauth/callback/<provider>`).
    /// Best-effort only: public clients almost certainly
    /// reject it as unregistered (design §3.1).
    pub fn paws_callback_uri(&self, paws_origin: &str) -> String {
        format!(
            "{}/api/ai-accounts/oauth/callback/{}",
            paws_origin.trim_end_matches('/'),
            self.provider.slug()
        )
    }
}

/// True when this provider has an OAuth flow in Fase 24.
pub fn supports_oauth(provider: AiProvider) -> bool {
    OAuthConfig::for_provider(provider).is_some()
}

/// Base64url without padding (RFC 4648 §5): the alphabet
/// OAuth/PKCE uses. Hand-rolled so this crate needs no
/// `base64` dependency; both directions are unit-tested.
pub fn base64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/// Base64url decode (unpadded or padded). `None` on any bad
/// character or bad length; never panics on hostile input.
pub fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut values = Vec::with_capacity(input.len());
    for c in input.chars() {
        let v = match c {
            'A'..='Z' => c as u8 - b'A',
            'a'..='z' => c as u8 - b'a' + 26,
            '0'..='9' => c as u8 - b'0' + 52,
            '-' => 62,
            '_' => 63,
            '=' => break,
            _ => return None,
        };
        values.push(v);
    }
    if values.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(values.len() * 3 / 4);
    for chunk in values.chunks(4) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let b3 = *chunk.get(3).unwrap_or(&0) as u32;
        let n = (b0 << 18) | (b1 << 12) | (b2 << 6) | b3;
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// PKCE pair + state, as 9Router generates them: 32 random
/// bytes each, base64url. The verifier is 43 characters
/// (32 bytes -> 43 base64url chars, no padding), inside the
/// RFC 7636 range 43..=128.
pub fn generate_pkce() -> (String, String, String) {
    let mut verifier_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut verifier_bytes);
    let mut state_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut state_bytes);
    let verifier = base64url_encode(&verifier_bytes);
    let challenge = base64url_encode(&Sha256::digest(verifier.as_bytes()));
    let state = base64url_encode(&state_bytes);
    (verifier, challenge, state)
}

/// One random id for a flow row (`flow-<unix>-<rand>`), same
/// shape as the Fase 23 account ids. Not a secret, but
/// unguessable enough that a flow id alone proves nothing:
/// the exchange still checks the owning username.
pub fn new_flow_id(now_unix: i64) -> String {
    let mut rand_bytes = [0u8; 4];
    rand::rngs::OsRng.fill_bytes(&mut rand_bytes);
    format!("flow-{now_unix}-{:08x}", u32::from_be_bytes(rand_bytes))
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return None;
                }
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
                let byte = u8::from_str_radix(hex, 16).ok()?;
                out.push(byte);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Build the authorize URL for a flow: `response_type=code`,
/// client, redirect, scope, `code_challenge` S256, provider
/// extra params, `state`. The caller supplies the redirect
/// URI (paste loopback/console, or the Paws callback).
pub fn build_auth_url(
    config: &OAuthConfig,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> String {
    let mut params: Vec<(String, String)> = vec![
        ("response_type".to_string(), "code".to_string()),
        ("client_id".to_string(), config.client_id.to_string()),
        ("redirect_uri".to_string(), redirect_uri.to_string()),
        ("scope".to_string(), config.scope.to_string()),
        ("code_challenge".to_string(), code_challenge.to_string()),
        ("code_challenge_method".to_string(), "S256".to_string()),
    ];
    for (k, v) in config.extra_params {
        params.push((k.to_string(), v.to_string()));
    }
    params.push(("state".to_string(), state.to_string()));
    let query = params
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    format!("{}?{query}", config.authorize_url)
}

/// The `code` + `state` from a pasted callback URL (or a bare
/// `code#state` string, the shape 9Router's Claude exchange
/// splits). Accepts:
/// - a full URL (`https://...?code=...&state=...`, fragment
///   after `#` counts as the state when no `state` query
///   param is present);
/// - a bare `CODE#STATE` string (Claude console paste);
/// - a bare `CODE` string (state then comes from the flow,
///   and the caller must not accept it blindly: the exchange
///   handler only accepts a bare code when the flow was
///   started for that provider and the caller passes the
///   flow's own state — see `oauth.rs`).
///
/// Returns `(code, Option<state>)`. A URL without `code` is
/// an error, never an empty code.
pub fn parse_callback_url(input: &str) -> Result<(String, Option<String>), String> {
    let input = input.trim();
    if input.is_empty() {
        return Err("URL callback kosong.".to_string());
    }
    // Bare code, optionally `CODE#STATE` (no `?`, no `://`).
    if !input.contains("://") && !input.contains('?') {
        let (code, state) = match input.split_once('#') {
            Some((c, s)) => (c, Some(s.to_string())),
            None => (input, None),
        };
        if code.is_empty() {
            return Err("URL callback tidak mengandung code.".to_string());
        }
        return Ok((code.to_string(), state.filter(|s| !s.is_empty())));
    }
    // Full URL: split off the fragment first (`#...` is never
    // part of the query), then read the query pairs.
    let (before_fragment, fragment) = match input.split_once('#') {
        Some((b, f)) => (b, Some(f)),
        None => (input, None),
    };
    let query = match before_fragment.split_once('?') {
        Some((_, q)) => q,
        None => {
            return Err("URL callback tidak mengandung code.".to_string());
        }
    };
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    for pair in query.split('&') {
        let (k, v) = match pair.split_once('=') {
            Some((k, v)) => (k, v),
            None => continue,
        };
        let key = percent_decode(k).unwrap_or_else(|| k.to_string());
        let value = percent_decode(v).unwrap_or_else(|| v.to_string());
        match key.as_str() {
            "code" => code = Some(value),
            "state" => state = Some(value),
            _ => {}
        }
    }
    let mut code = code.ok_or_else(|| "URL callback tidak mengandung code.".to_string())?;
    // A `code` value that itself carries `#state` (the shape
    // the Anthropic console produces when pasted raw): split
    // it the way 9Router's Claude exchange does.
    if let Some((c, s)) = code.split_once('#') {
        let (c, s) = (c.to_owned(), s.to_owned());
        code = c;
        if state.is_none() && !s.is_empty() {
            state = Some(s);
        }
    }
    if code.is_empty() {
        return Err("URL callback tidak mengandung code.".to_string());
    }
    if state.is_none() {
        if let Some(f) = fragment.filter(|f| !f.is_empty()) {
            state = Some(f.to_string());
        }
    }
    Ok((code, state))
}

/// The account info inside a Codex `id_token` (JWT, payload
/// only, NO signature verification — the token comes from the
/// provider's own token endpoint over TLS, and only its
/// display claims are read, exactly like 9Router's
/// `extractCodexAccountInfo`). Returns `None` when the token
/// is not a three-part JWT with a JSON payload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodexAccountInfo {
    pub email: Option<String>,
    pub chatgpt_account_id: Option<String>,
    pub chatgpt_plan_type: Option<String>,
}

pub fn extract_codex_account(id_token: &str) -> Option<CodexAccountInfo> {
    let payload = decode_jwt_payload(id_token)?;
    let email = payload
        .get("email")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let auth = payload.get("https://api.openai.com/auth");
    let chatgpt_account_id = auth
        .and_then(|a| a.get("chatgpt_account_id"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .or_else(|| {
            payload
                .get("account_id")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        });
    let chatgpt_plan_type = auth
        .and_then(|a| a.get("chatgpt_plan_type"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .or_else(|| {
            payload
                .get("plan_type")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        });
    Some(CodexAccountInfo {
        email,
        chatgpt_account_id,
        chatgpt_plan_type,
    })
}

/// `email` / `preferred_username` / `sub` from any JWT
/// payload (the access-token fallback 9Router uses when the
/// id token carries no email). `None` when undecodable.
pub fn extract_email_from_jwt(token: &str) -> Option<String> {
    let payload = decode_jwt_payload(token)?;
    for key in ["email", "preferred_username", "sub"] {
        if let Some(v) = payload.get(key).and_then(|v| v.as_str()) {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

fn decode_jwt_payload(token: &str) -> Option<serde_json::Map<String, serde_json::Value>> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    if parts.next().is_none() {
        return None;
    }
    let bytes = base64url_decode(payload_b64)?;
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()?
        .as_object()
        .cloned()
}

/// True when a refresh failure is permanent: the account must
/// log in again, not retry. The markers are 9Router's
/// (`classifyOAuthRefreshError`): `refresh_token_expired`,
/// `refresh_token_reused`, `refresh_token_invalidated`,
/// `invalid_grant`, matched case-insensitively anywhere in
/// the provider's error code + description. Anything else
/// (5xx, timeout, malformed JSON) is transient.
pub fn is_permanent_refresh_error(error_text: &str) -> bool {
    const MARKERS: [&str; 4] = [
        "refresh_token_expired",
        "refresh_token_reused",
        "refresh_token_invalidated",
        "invalid_grant",
    ];
    let lower = error_text.to_lowercase();
    MARKERS.iter().any(|m| lower.contains(m))
}

/// True when the stored tokens should be refreshed before use
/// (9Router `shouldRefreshCredentials`): inside the lead
/// window before expiry, or (Codex) when the last refresh is
/// older than `maxRefreshAgeMs`. `expires_at`/`last_refresh_at`
/// are unix seconds, `now` is unix seconds.
pub fn should_refresh(
    config: &OAuthConfig,
    expires_at: Option<i64>,
    last_refresh_at: Option<i64>,
    now: i64,
) -> bool {
    if let Some(exp) = expires_at {
        if exp.saturating_sub(now) * 1000 < config.refresh_lead_ms {
            return true;
        }
    }
    if let Some(max_age) = config.max_refresh_age_ms {
        if let Some(last) = last_refresh_at {
            if now.saturating_sub(last) * 1000 > max_age {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_jwt(payload_json: &str) -> String {
        format!(
            "eyJhbGciOiJub25lIn0.{}.c2ln",
            base64url_encode(payload_json.as_bytes())
        )
    }

    #[test]
    fn oauth_constants_match_the_9router_registry() {
        // Quoted from /tmp/9router/open-sse/providers/registry:
        // claude.js:71-88, codex.js:105-130. If 9Router moves
        // these, this test is the tripwire: update the constant
        // AND the audit note, never silently.
        let claude = OAuthConfig::for_provider(AiProvider::ClaudeCode).unwrap();
        assert_eq!(claude.client_id, "9d1c250a-e61b-44d9-88ed-5944d1962f5e");
        assert_eq!(claude.authorize_url, "https://claude.ai/oauth/authorize");
        assert_eq!(claude.token_url, "https://api.anthropic.com/v1/oauth/token");
        assert_eq!(claude.scope, "org:create_api_key user:profile user:inference");
        assert!(claude.exchange_json);
        assert!(claude.refresh_json);
        assert_eq!(claude.refresh_lead_ms, 14_400_000);
        assert_eq!(claude.max_refresh_age_ms, None);
        assert_eq!(
            claude.paste_redirect_uri,
            "https://console.anthropic.com/oauth/code/callback"
        );
        assert_eq!(
            claude.profile_url.as_deref(),
            Some("https://api.anthropic.com/api/oauth/profile")
        );
        let codex = OAuthConfig::for_provider(AiProvider::Codex).unwrap();
        assert_eq!(codex.client_id, "app_EMoamEEZ73f0CkXaXp7hrann");
        assert_eq!(codex.authorize_url, "https://auth.openai.com/oauth/authorize");
        assert_eq!(codex.token_url, "https://auth.openai.com/oauth/token");
        assert_eq!(codex.scope, "openid profile email offline_access");
        assert!(!codex.exchange_json);
        assert!(codex.refresh_json);
        assert_eq!(codex.refresh_lead_ms, 600_000);
        assert_eq!(codex.max_refresh_age_ms, Some(691_200_000));
        assert_eq!(codex.paste_redirect_uri, "http://localhost:1455/auth/callback");
        assert_eq!(
            codex.extra_params,
            &[
                ("id_token_add_organizations", "true"),
                ("codex_cli_simplified_flow", "true"),
                ("originator", "codex_cli_rs"),
            ]
        );
        assert_eq!(
            codex.device_usercode_url.as_deref(),
            Some("https://auth.openai.com/api/accounts/deviceauth/usercode")
        );
        assert_eq!(
            codex.device_token_url.as_deref(),
            Some("https://auth.openai.com/api/accounts/deviceauth/token")
        );
        assert_eq!(
            codex.verification_uri.as_deref(),
            Some("https://auth.openai.com/codex/device")
        );
        // OpenCode has no OAuth flow in Fase 24.
        assert_eq!(OAuthConfig::for_provider(AiProvider::Opencode), None);
        assert!(!supports_oauth(AiProvider::Opencode));
    }

    #[test]
    fn pkce_verifier_is_43_chars_and_challenge_is_sha256() {
        let (verifier, challenge, state) = generate_pkce();
        assert_eq!(verifier.len(), 43);
        assert_eq!(state.len(), 43);
        assert!(verifier
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
        let expected = base64url_encode(&Sha256::digest(verifier.as_bytes()));
        assert_eq!(challenge, expected);
        // Two generations never collide on the verifier.
        let (v2, _, _) = generate_pkce();
        assert_ne!(verifier, v2);
    }

    #[test]
    fn base64url_round_trip() {
        for bytes in [&b""[..], b"a", b"ab", b"abc", b"abcd", &[0, 255, 128, 1]] {
            let enc = base64url_encode(bytes);
            assert!(!enc.contains(['+', '/', '=']));
            assert_eq!(base64url_decode(&enc).unwrap(), bytes);
        }
        assert_eq!(base64url_decode("!!!"), None);
        assert_eq!(base64url_decode("A"), None);
    }

    #[test]
    fn auth_url_carries_challenge_state_and_extras() {
        let config = OAuthConfig::for_provider(AiProvider::Codex).unwrap();
        let url = build_auth_url(&config, config.paste_redirect_uri, "state-123", "chal-456");
        assert!(url.starts_with("https://auth.openai.com/oauth/authorize?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=app_EMoamEEZ73f0CkXaXp7hrann"));
        assert!(url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback"));
        assert!(url.contains("scope=openid%20profile%20email%20offline_access"));
        assert!(url.contains("code_challenge=chal-456"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("originator=codex_cli_rs"));
        assert!(url.contains("state=state-123"));
    }

    #[test]
    fn parse_callback_url_variants() {
        // Full URL with query state.
        let (code, state) = parse_callback_url(
            "https://console.anthropic.com/oauth/code/callback?code=code-abc&state=state-123",
        )
        .unwrap();
        assert_eq!(code, "code-abc");
        assert_eq!(state.as_deref(), Some("state-123"));
        // Fragment carries the state (the shape a pasted
        // console URL takes when the state was appended after
        // `#`).
        let (code, state) = parse_callback_url(
            "https://console.anthropic.com/oauth/code/callback?code=code-abc#state-123",
        )
        .unwrap();
        assert_eq!(code, "code-abc");
        assert_eq!(state.as_deref(), Some("state-123"));
        // Bare `CODE#STATE` (9Router's Claude split).
        let (code, state) = parse_callback_url("code-abc#state-123").unwrap();
        assert_eq!(code, "code-abc");
        assert_eq!(state.as_deref(), Some("state-123"));
        // Bare code alone: state is the caller's job.
        let (code, state) = parse_callback_url("code-abc").unwrap();
        assert_eq!(code, "code-abc");
        assert_eq!(state, None);
        // Percent-encoded code survives.
        let (code, _) = parse_callback_url(
            "http://localhost:1455/auth/callback?code=code%2Fabc%3D&state=s",
        )
        .unwrap();
        assert_eq!(code, "code/abc=");
        // No code at all is an error, never an empty code.
        assert!(parse_callback_url("https://example.com/callback?state=s").is_err());
        assert!(parse_callback_url("").is_err());
        assert!(parse_callback_url("https://example.com/callback").is_err());
    }

    #[test]
    fn extract_codex_account_reads_the_openai_claim() {
        let token = fake_jwt(
            r#"{"email":"fake-user@example.com","https://api.openai.com/auth":{"chatgpt_account_id":"acc-fake-1","chatgpt_plan_type":"plus"}}"#,
        );
        let info = extract_codex_account(&token).unwrap();
        assert_eq!(info.email.as_deref(), Some("fake-user@example.com"));
        assert_eq!(info.chatgpt_account_id.as_deref(), Some("acc-fake-1"));
        assert_eq!(info.chatgpt_plan_type.as_deref(), Some("plus"));
        // Fallbacks: payload-level account_id/plan_type.
        let token = fake_jwt(r#"{"account_id":"acc-fake-2","plan_type":"pro"}"#);
        let info = extract_codex_account(&token).unwrap();
        assert_eq!(info.email, None);
        assert_eq!(info.chatgpt_account_id.as_deref(), Some("acc-fake-2"));
        assert_eq!(info.chatgpt_plan_type.as_deref(), Some("pro"));
        // Not a JWT: None, never a panic.
        assert_eq!(extract_codex_account("not-a-jwt"), None);
        assert_eq!(extract_codex_account("a.b"), None);
        assert_eq!(extract_email_from_jwt(&fake_jwt(r#"{"sub":"user-fake-9"}"#)).as_deref(), Some("user-fake-9"));
        assert_eq!(extract_email_from_jwt("garbage"), None);
    }

    #[test]
    fn refresh_error_classification_matches_9router_markers() {
        for marker in [
            "refresh_token_expired",
            "refresh_token_reused",
            "refresh_token_invalidated",
            "invalid_grant",
            "INVALID_GRANT: token revoked",
            "{\"error\":\"invalid_grant\",\"error_description\":\"x\"}",
        ] {
            assert!(is_permanent_refresh_error(marker), "{marker}");
        }
        for transient in [
            "internal server error",
            "timeout",
            "invalid_client",
            "temporarily_unavailable",
            "",
        ] {
            assert!(!is_permanent_refresh_error(transient), "{transient}");
        }
    }

    #[test]
    fn should_refresh_uses_lead_window_and_max_age() {
        let claude = OAuthConfig::for_provider(AiProvider::ClaudeCode).unwrap();
        let now = 1_700_000_000i64;
        // Far from expiry: no refresh.
        assert!(!should_refresh(&claude, Some(now + 10 * 3600), Some(now), now));
        // Inside the 4h lead: refresh.
        assert!(should_refresh(&claude, Some(now + 3 * 3600), Some(now), now));
        // Already expired: refresh.
        assert!(should_refresh(&claude, Some(now - 10), Some(now), now));
        // No expiry known: no refresh (nothing to compare).
        assert!(!should_refresh(&claude, None, Some(now), now));
        let codex = OAuthConfig::for_provider(AiProvider::Codex).unwrap();
        // Codex: 10-minute lead, plus 8-day max age.
        assert!(!should_refresh(&codex, Some(now + 3600), Some(now), now));
        assert!(should_refresh(&codex, Some(now + 3600), Some(now - 9 * 86400), now));
        assert!(should_refresh(&codex, Some(now + 3600), Some(now - 8 * 86400 - 1), now));
    }

    #[test]
    fn mock_base_rewrites_only_the_origins() {
        let config = OAuthConfig::for_provider(AiProvider::Codex)
            .unwrap()
            .with_mock_base("http://127.0.0.1:18099");
        assert_eq!(config.token_url, "http://127.0.0.1:18099/mock/codex/token");
        assert_eq!(
            config.device_usercode_url.as_deref(),
            Some("http://127.0.0.1:18099/mock/codex/deviceauth/usercode")
        );
        assert_eq!(
            config.verification_uri.as_deref(),
            Some("http://127.0.0.1:18099/mock/codex/device")
        );
        // Client id, scopes and lead times survive the rewrite.
        assert_eq!(config.client_id, "app_EMoamEEZ73f0CkXaXp7hrann");
        assert_eq!(config.refresh_lead_ms, 600_000);
    }

    #[test]
    fn flow_ids_are_unique_and_shaped() {
        let a = new_flow_id(1_700_000_000);
        let b = new_flow_id(1_700_000_000);
        assert_ne!(a, b);
        assert!(a.starts_with("flow-1700000000-"));
    }
}
