//! Phase 23: per-user AI accounts (BYO, ala 9Router; produk seperti
//! herdr/Orca). 1 Des 2026.
//!
//! Design: `docs/PHASE23-DESIGN.md`. The short version, recorded here
//! because a later reader will want to change it without thinking:
//!
//! - Paws does NOT provide the AI and does NOT hold one shared
//!   gateway key. Each Paws user connects their own AI account
//!   (API key, optionally their own gateway base URL), once, and
//!   the agents they run use that account. Credentials are per
//!   user, never shared between users, never in the Snapshot
//!   (which syncs to every logged-in browser), never logged.
//! - Only providers with a VERIFIED env mapping are supported:
//!   Claude Code (`ANTHROPIC_BASE_URL` without `/v1` +
//!   `ANTHROPIC_AUTH_TOKEN` + `ANTHROPIC_MODEL` / `ANTHROPIC_DEFAULT_*_MODEL`),
//!   Codex (`OPENAI_BASE_URL` with `/v1` + `OPENAI_API_KEY` +
//!   `CODEX_MODEL`), OpenCode (provider key vars only, e.g.
//!   `ANTHROPIC_API_KEY`; no base URL from env). Anything else is
//!   `None` from `ai_provider_for`, and the UI says so honestly.
//! - OAuth is NOT built here: API keys only. Subscription logins
//!   (Claude Pro/Max, ChatGPT) stay "login di VPS" until an OAuth
//!   flow exists.
//! - The ACP command for an agent is `(command, args)`, not a bare
//!   CLI name: real CLIs do not speak ACP the way Phase 21/22
//!   assumed. Claude Code and Codex need their adapters
//!   (`claude-agent-acp`, `codex-acp`); OpenCode/Cursor/Antigravity
//!   need a subcommand arg (`acp`). See `acp_command`.
//! - `UserAiAccount` is the NON-SECRET view: id, owner, provider,
//!   label, base URL, model, last-4 of the key, status. The key
//!   itself lives encrypted in `user_ai_accounts.credential_enc`
//!   (server module `user_ai`, never in this crate).

use serde::{Deserialize, Serialize};

use crate::phase24::AuthType;
use crate::ExternalAgentId;

/// An AI provider a Paws user can connect with their own account.
/// Only providers whose CLI reads credentials from environment
/// variables (verified from docs) are listed. A provider not
/// listed here has no verified env mapping and cannot be driven
/// per user yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProvider {
    ClaudeCode,
    Codex,
    Opencode,
}

impl AiProvider {
    /// The slug used in the API and the DB (`claude-code`,
    /// `codex`, `opencode`).
    pub fn slug(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude-code" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            "opencode" => Some(Self::Opencode),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Opencode => "OpenCode",
        }
    }

    /// The env var that carries this provider's API key. The
    /// base URL var is separate (`base_url_env`, `None` when the
    /// provider takes no base URL from env).
    pub fn key_env(&self) -> &'static str {
        match self {
            // Claude Code reads the gateway token from the auth
            // token var (Bearer), not the API key var.
            Self::ClaudeCode => "ANTHROPIC_AUTH_TOKEN",
            Self::Codex => "OPENAI_API_KEY",
            // OpenCode's key var depends on the model chosen
            // (see `opencode_key_env`); this is the default.
            Self::Opencode => "ANTHROPIC_API_KEY",
        }
    }

    /// The env var that carries a custom base URL, if the CLI
    /// reads one. `None` means "no base URL from env": OpenCode
    /// custom endpoints need `opencode.json` on the server, which
    /// is per OS user, not per Paws user.
    pub fn base_url_env(&self) -> Option<&'static str> {
        match self {
            Self::ClaudeCode => Some("ANTHROPIC_BASE_URL"),
            Self::Codex => Some("OPENAI_BASE_URL"),
            Self::Opencode => None,
        }
    }
}

/// The AI provider an external agent runs on, if that agent has a
/// verified per-user env mapping. `None` means the agent cannot be
/// driven with a per-user account yet (its card must say so).
pub fn ai_provider_for(agent_id: &ExternalAgentId) -> Option<AiProvider> {
    match agent_id {
        ExternalAgentId::ClaudeCode => Some(AiProvider::ClaudeCode),
        ExternalAgentId::Codex => Some(AiProvider::Codex),
        ExternalAgentId::Opencode => Some(AiProvider::Opencode),
        _ => None,
    }
}

/// The ACP command for an agent: `(command, args)`. Verified from
/// Harness Notes (`harnessnotes.com/acp`, checked against the
/// versions named there) and the ACP registry write-ups:
///
/// - Claude Code has NO ACP mode of its own: the adapter
///   `claude-agent-acp` (`@agentclientprotocol/claude-agent-acp`).
/// - Codex has NO ACP mode of its own: the adapter `codex-acp`
///   (`@agentclientprotocol/codex-acp`, runs `codex app-server`).
/// - OpenCode is native: `opencode acp`.
/// - Cursor Agent is native: `cursor-agent acp`.
/// - Antigravity is native: `agy acp`.
/// - Pi needs the community adapter `pi-acp` (runs `pi --mode rpc`).
/// - Kiro, Muse Code, fx, ACP generik: no verified ACP path, so
///   `None` (never a guessed command).
///
/// `None` also means "no verified command": the probe must not
/// guess one.
pub fn acp_command(agent_id: &ExternalAgentId) -> Option<(&'static str, &'static [&'static str])> {
    match agent_id {
        ExternalAgentId::ClaudeCode => Some(("claude-agent-acp", &[])),
        ExternalAgentId::Codex => Some(("codex-acp", &[])),
        ExternalAgentId::Cursor => Some(("cursor-agent", &["acp"])),
        ExternalAgentId::Opencode => Some(("opencode", &["acp"])),
        ExternalAgentId::Antigravity => Some(("agy", &["acp"])),
        ExternalAgentId::Pi => Some(("pi-acp", &[])),
        _ => None,
    }
}

/// Status of one user AI account, as last tested by its owner.
/// Only the server writes this; the UI never invents it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiAccountStatus {
    Unknown,
    Connected,
    Failed,
}

impl AiAccountStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Unknown => "Belum terverifikasi",
            Self::Connected => "Tersambung",
            Self::Failed => "Gagal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "Unknown" => Some(Self::Unknown),
            "Connected" => Some(Self::Connected),
            "Failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// One user's AI account: the NON-SECRET view. The API key itself
/// is never in this struct: it lives encrypted in
/// `user_ai_accounts.credential_enc` and only the server module
/// `user_ai` ever decrypts it, in memory, for the spawn that needs
/// it. `last4` lets the owner recognise the key (`....abcd`)
/// without the server ever sending it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserAiAccount {
    /// `uaa-<n>`, server-assigned.
    pub id: String,
    /// Owner username, canonical case as stored in `users`.
    pub username: String,
    pub provider: AiProvider,
    /// Owner-chosen label ("Akun Claude pribadi").
    pub label: String,
    /// The user's own gateway/provider base URL, if any. Empty
    /// means the provider's official API. Stored verbatim: the
    /// server never adds or strips a `/v1` (Claude Code wants
    /// the root, Codex wants `/v1`; the probe proves the form).
    pub base_url: Option<String>,
    /// Model for this account (`kr/claude-sonnet-4.5` on the
    /// user's own 9Router, `claude-sonnet-4-5` direct, ...).
    /// Empty means the CLI's own default.
    pub model: Option<String>,
    /// Last 4 characters of the key, for display only.
    pub last4: String,
    /// Phase 24: how the account authenticates. `ApiKey` rows
    /// (Fase 23) have no OAuth columns; `OAuth` rows have
    /// `credential_enc` NULL and carry the tokens in the new
    /// encrypted columns instead. `#[serde(default)]` so older
    /// stored JSON still parses.
    #[serde(default)]
    pub auth_type: AuthType,
    /// Phase 24: the account's email from the OAuth
    /// profile/id_token (display only, never a key).
    #[serde(default)]
    pub email: Option<String>,
    pub status: AiAccountStatus,
    /// Unix seconds of the last test, `None` when never tested.
    pub last_checked: Option<i64>,
    /// Unix seconds of creation.
    pub created_at: i64,
}

/// The last 4 characters of a key, for display (`....abcd`).
/// A key shorter than 4 characters shows as `....` (validation
/// refuses such short keys anyway).
pub fn key_last4(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() < 4 {
        return String::new();
    }
    chars[chars.len() - 4..].iter().collect()
}

fn is_http_url(url: &str) -> bool {
    if url.chars().any(char::is_whitespace) {
        return false;
    }
    let after_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = after_scheme else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Reject userinfo (`http://user:pass@host/`): the authority
    // before the first `/` must be a bare host, never credentials.
    // A base URL with credentials would be stored and handed to
    // the CLI as `*_BASE_URL` and shown in the non-secret account
    // view.
    !host.is_empty() && !host.contains('@')
}

/// Validate a new AI account from the form. Returns the reason
/// the form must refuse, or `Ok(())`.
///
/// - provider must be known (the caller parses it first);
/// - label must be non-blank;
/// - key must be 8..=4096 characters, no surrounding whitespace
///   (a pasted key with a trailing newline is refused, not
///   silently trimmed into a wrong key);
/// - base URL, when given, must be http(s) with a host;
/// - OpenCode takes no base URL from env (its custom endpoints
///   need `opencode.json` on the server), so one is refused;
/// - model, when given, must be one token (no whitespace).
pub fn validate_ai_account(
    provider: AiProvider,
    label: &str,
    base_url: Option<&str>,
    model: Option<&str>,
    api_key: &str,
) -> Result<(), String> {
    if label.trim().is_empty() {
        return Err("Label akun tidak boleh kosong.".to_string());
    }
    if api_key.len() < 8 || api_key.len() > 4096 {
        return Err("API key terlalu pendek atau terlalu panjang.".to_string());
    }
    if api_key.trim() != api_key {
        return Err("API key tidak boleh diawali atau diakhiri spasi.".to_string());
    }
    if let Some(url) = base_url.map(str::trim).filter(|u| !u.is_empty()) {
        if provider == AiProvider::Opencode {
            return Err(
                "OpenCode tidak memakai base URL dari env; endpoint custom butuh opencode.json di server."
                    .to_string(),
            );
        }
        if !is_http_url(url) {
            return Err(format!(
                "Base URL tidak valid: {url}. Pakai URL http(s) dengan host."
            ));
        }
    }
    if let Some(m) = model.map(str::trim).filter(|m| !m.is_empty()) {
        if m.chars().any(char::is_whitespace) {
            return Err(format!("Model tidak valid: {m}. Pakai satu token tanpa spasi."));
        }
    }
    Ok(())
}

/// The key env var for an OpenCode account, from the model the
/// account names. OpenCode picks its provider from the model
/// prefix (`anthropic/...`, `openai/...`, `google/...`); a model
/// without a known prefix (or no model) falls back to
/// `ANTHROPIC_API_KEY`, OpenCode's default provider. This fallback
/// is a GUESS, recorded as one: if the model names another
/// provider, the turn fails honestly with the CLI's own error.
pub fn opencode_key_env(model: Option<&str>) -> &'static str {
    match model.map(|m| m.split('/').next().unwrap_or("")) {
        Some("openai") => "OPENAI_API_KEY",
        Some("google") => "GOOGLE_GENERATIVE_AI_API_KEY",
        _ => "ANTHROPIC_API_KEY",
    }
}

/// The environment for spawning an agent CLI with one user's
/// account: `(name, value)` pairs, in spawn order. Only the
/// verified mappings from the design doc. The values are the
/// account's own: base URL verbatim, key verbatim, model verbatim.
///
/// - Claude Code: base URL root (no `/v1`, Claude appends
///   `/v1/messages`), auth token, model into `ANTHROPIC_MODEL`
///   plus the three `ANTHROPIC_DEFAULT_*_MODEL` aliases and
///   `CLAUDE_CODE_SUBAGENT_MODEL` (subagents/background tasks ask
///   for the aliases, and a missing alias fails "model not found"
///   on a gateway).
/// - Codex: base URL (with `/v1`), key, model into `CODEX_MODEL`
///   when the account names one.
/// - OpenCode: key only, into the var for the account's model
///   provider; no base URL from env.
pub fn env_for_account(
    provider: AiProvider,
    base_url: Option<&str>,
    api_key: &str,
    model: Option<&str>,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = Vec::new();
    let base = base_url.map(str::trim).filter(|u| !u.is_empty());
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    match provider {
        AiProvider::ClaudeCode => {
            if let Some(url) = base {
                env.push(("ANTHROPIC_BASE_URL".to_string(), url.to_string()));
            }
            env.push(("ANTHROPIC_AUTH_TOKEN".to_string(), api_key.to_string()));
            if let Some(m) = model {
                env.push(("ANTHROPIC_MODEL".to_string(), m.to_string()));
                for var in [
                    "ANTHROPIC_DEFAULT_OPUS_MODEL",
                    "ANTHROPIC_DEFAULT_SONNET_MODEL",
                    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
                    "CLAUDE_CODE_SUBAGENT_MODEL",
                ] {
                    env.push((var.to_string(), m.to_string()));
                }
            }
        }
        AiProvider::Codex => {
            if let Some(url) = base {
                env.push(("OPENAI_BASE_URL".to_string(), url.to_string()));
            }
            env.push(("OPENAI_API_KEY".to_string(), api_key.to_string()));
            if let Some(m) = model {
                env.push(("CODEX_MODEL".to_string(), m.to_string()));
            }
        }
        AiProvider::Opencode => {
            env.push((
                opencode_key_env(model).to_string(),
                api_key.to_string(),
            ));
        }
    }
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_slugs_round_trip() {
        for p in [AiProvider::ClaudeCode, AiProvider::Codex, AiProvider::Opencode] {
            assert_eq!(AiProvider::parse(p.slug()), Some(p));
        }
        assert_eq!(AiProvider::parse("cursor"), None);
    }

    #[test]
    fn ai_provider_for_maps_only_verified_agents() {
        assert_eq!(
            ai_provider_for(&ExternalAgentId::ClaudeCode),
            Some(AiProvider::ClaudeCode)
        );
        assert_eq!(
            ai_provider_for(&ExternalAgentId::Codex),
            Some(AiProvider::Codex)
        );
        assert_eq!(
            ai_provider_for(&ExternalAgentId::Opencode),
            Some(AiProvider::Opencode)
        );
        assert_eq!(ai_provider_for(&ExternalAgentId::Cursor), None);
        assert_eq!(ai_provider_for(&ExternalAgentId::Antigravity), None);
        assert_eq!(ai_provider_for(&ExternalAgentId::Pi), None);
        assert_eq!(ai_provider_for(&ExternalAgentId::Kiro), None);
        assert_eq!(ai_provider_for(&ExternalAgentId::MuseCode), None);
    }

    #[test]
    fn acp_command_is_adapter_or_subcommand_never_bare_cli() {
        // The Phase 21/22 assumption (spawn the bare CLI and speak
        // ACP to it) is wrong for real CLIs: Claude Code and Codex
        // need adapters, OpenCode/Cursor/Antigravity need an `acp`
        // subcommand arg.
        assert_eq!(
            acp_command(&ExternalAgentId::ClaudeCode),
            Some(("claude-agent-acp", &[][..]))
        );
        assert_eq!(
            acp_command(&ExternalAgentId::Codex),
            Some(("codex-acp", &[][..]))
        );
        assert_eq!(
            acp_command(&ExternalAgentId::Opencode),
            Some(("opencode", &["acp"][..]))
        );
        assert_eq!(
            acp_command(&ExternalAgentId::Cursor),
            Some(("cursor-agent", &["acp"][..]))
        );
        assert_eq!(
            acp_command(&ExternalAgentId::Antigravity),
            Some(("agy", &["acp"][..]))
        );
        assert_eq!(
            acp_command(&ExternalAgentId::Pi),
            Some(("pi-acp", &[][..]))
        );
        assert_eq!(acp_command(&ExternalAgentId::Kiro), None);
        assert_eq!(acp_command(&ExternalAgentId::MuseCode), None);
        assert_eq!(acp_command(&ExternalAgentId::Fx), None);
        assert_eq!(acp_command(&ExternalAgentId::AcpGeneric), None);
        assert_eq!(acp_command(&ExternalAgentId::GrokBuild), None);
    }

    #[test]
    fn key_last4_shows_only_the_tail() {
        assert_eq!(key_last4("test-api-key-abcdefgh"), "efgh");
        assert_eq!(key_last4("abc"), "");
    }

    #[test]
    fn validate_ai_account_refuses_bad_input() {
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            None,
            None,
            "test-api-key-12345678"
        )
        .is_ok());
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            " ",
            None,
            None,
            "test-api-key-12345678"
        )
        .is_err());
        assert!(validate_ai_account(AiProvider::ClaudeCode, "Akun", None, None, "pendek").is_err());
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            None,
            None,
            "test-api-key-12345678 "
        )
        .is_err());
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            Some("bukan-url"),
            None,
            "test-api-key-12345678"
        )
        .is_err());
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            Some("http://127.0.0.1:20129"),
            Some("kr/claude-sonnet-4.5"),
            "test-api-key-12345678"
        )
        .is_ok());
        // OpenCode takes no base URL from env.
        assert!(validate_ai_account(
            AiProvider::Opencode,
            "Akun",
            Some("http://127.0.0.1:20129"),
            None,
            "test-api-key-12345678"
        )
        .is_err());
        // Model must be one token.
        assert!(validate_ai_account(
            AiProvider::Codex,
            "Akun",
            None,
            Some("dua kata"),
            "test-api-key-12345678"
        )
        .is_err());
        // A base URL with userinfo is refused: credentials in the
        // URL would be stored and handed to the CLI as *_BASE_URL.
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            Some("http://user:pass@127.0.0.1:20129"),
            None,
            "test-api-key-12345678"
        )
        .is_err());
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            Some("https://user@gateway.example.com"),
            None,
            "test-api-key-12345678"
        )
        .is_err());
        // A plain host, with or without port/path, is still fine.
        assert!(validate_ai_account(
            AiProvider::ClaudeCode,
            "Akun",
            Some("http://127.0.0.1:20129/v1/messages"),
            None,
            "test-api-key-12345678"
        )
        .is_ok());
    }

    #[test]
    fn env_for_claude_code_is_root_url_plus_token_plus_model_aliases() {
        let env = env_for_account(
            AiProvider::ClaudeCode,
            Some("http://127.0.0.1:20129"),
            "key-123",
            Some("kr/claude-sonnet-4.5"),
        );
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        // Root, no /v1: Claude appends /v1/messages itself.
        assert_eq!(get("ANTHROPIC_BASE_URL"), Some("http://127.0.0.1:20129"));
        assert_eq!(get("ANTHROPIC_AUTH_TOKEN"), Some("key-123"));
        assert_eq!(get("ANTHROPIC_MODEL"), Some("kr/claude-sonnet-4.5"));
        assert_eq!(
            get("ANTHROPIC_DEFAULT_OPUS_MODEL"),
            Some("kr/claude-sonnet-4.5")
        );
        assert_eq!(
            get("ANTHROPIC_DEFAULT_SONNET_MODEL"),
            Some("kr/claude-sonnet-4.5")
        );
        assert_eq!(
            get("ANTHROPIC_DEFAULT_HAIKU_MODEL"),
            Some("kr/claude-sonnet-4.5")
        );
        assert_eq!(
            get("CLAUDE_CODE_SUBAGENT_MODEL"),
            Some("kr/claude-sonnet-4.5")
        );
        // No model: no model vars at all (CLI default applies).
        let env = env_for_account(AiProvider::ClaudeCode, None, "key-123", None);
        assert!(env.iter().all(|(n, _)| !n.contains("MODEL")));
        assert_eq!(env.len(), 1);
    }

    #[test]
    fn env_for_codex_is_v1_url_plus_key_plus_model() {
        let env = env_for_account(
            AiProvider::Codex,
            Some("https://gateway.example.com/v1"),
            "key-456",
            Some("cx/gpt-5.5"),
        );
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(
            get("OPENAI_BASE_URL"),
            Some("https://gateway.example.com/v1")
        );
        assert_eq!(get("OPENAI_API_KEY"), Some("key-456"));
        assert_eq!(get("CODEX_MODEL"), Some("cx/gpt-5.5"));
    }

    #[test]
    fn env_for_opencode_is_key_only_by_model_provider() {
        let env = env_for_account(AiProvider::Opencode, None, "key-789", Some("openai/gpt-5"));
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].0, "OPENAI_API_KEY");
        let env = env_for_account(AiProvider::Opencode, None, "key-789", None);
        assert_eq!(env[0].0, "ANTHROPIC_API_KEY");
    }

    #[test]
    fn base_url_is_stored_verbatim_never_mangled() {
        // Codex wants /v1, Claude wants the root: the server never
        // adds or strips it. The probe proves the form per CLI.
        let env = env_for_account(
            AiProvider::Codex,
            Some("http://127.0.0.1:20129"),
            "k-12345678",
            None,
        );
        assert_eq!(
            env.iter().find(|(n, _)| n == "OPENAI_BASE_URL").unwrap().1,
            "http://127.0.0.1:20129"
        );
    }
}
