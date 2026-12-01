//! Phase 21: Slack shell + agent connections (30 Nov 2026).
//!
//! Domain types for external coding agents (T3 Code control
//! plane: Claude Code, Codex, Cursor, OpenCode, Grok Build,
//! Antigravity, Kiro, Pi, Muse Code, fx, and any ACP agent),
//! agent threads (one thread = one `agent/<slug>-<thread-id>`
//! branch + worktree), and per-turn diff review.
//!
//! Design decisions (recorded here because a later reader will
//! want to change them without thinking):
//!
//! - The static `Agent` (6 internal specialists, `&'static str`)
//!   is NOT reused for external agents. External connections
//!   are runtime-owned rows (`AgentConnection`, all `String`),
//!   because users create custom ones and the server probe
//!   rewrites their status. The Phase 09 `agent_definitions`
//!   table is a different concept (runtime definitions for the
//!   6 internal agents) and is untouched.
//! - `ExternalAgentId` is an enum, not a free string: the 11
//!   builtin slugs are fixed, anything else must be
//!   `custom:<slug>`. A plain unknown slug is rejected on
//!   parse, so a typo can never silently become an agent.
//! - `AgentConnection.cli_command` is `Option`: only the ACP
//!   commands verified in `phase23::acp_command` are seeded
//!   (adapters for Claude Code/Codex, `acp` subcommands for
//!   OpenCode/Cursor/Antigravity, `pi-acp` for Pi). Grok Build,
//!   Kiro, Muse Code, fx, and ACP generik have no verified ACP
//!   path, so they seed `None` instead of a guessed command
//!   (honest data: no invented command). `cli_args` carries the
//!   subcommand argv (`["acp"]`), spawned as argv, never a shell.
//!   Same for `default_model`: only Cursor ("Auto") and Muse
//!   Code ("Muse Spark 1.2") are verified; the rest seed
//!   `None`, and the UI shows "Model: bawaan".
//! - Seed connections start `NotLoggedIn`. Nothing claims
//!   "Tersambung" until the server probe (Fase B) verifies it.
//! - A handoff is recorded inline on the thread
//!   (`AgentThread.handoffs`), not as a fourth table: the
//!   record is thread history, it travels with the thread row
//!   through the snapshot merge, and the server builder needs
//!   no extra collection to read it.
//! - `ThreadTurn` carries the diff numbers the server measured
//!   (`files_changed`, `added`, `removed`) and the commit
//!   range (`base_commit`..`head_commit`); the UI never
//!   invents diff numbers, it renders these or the honest
//!   "belum ada repo" state when the thread has no repo.
//! - The ship gate is a pure function (`can_ship`): AskFirst
//!   needs at least one turn and every turn Approved; Bypass
//!   ships without approval. A turn leaves PendingReview only
//!   through `approve` / `reject`; approving twice is a no-op
//!   `false`, never a second transition.

use serde::{Deserialize, Serialize};

use crate::{Approval, ApprovalStatus, MemoryStore, RiskLevel};

/// The maximum turns in one thread (DESIGN.md v21: "Turn 3
/// dari 5"). The server builder enforces it in `add_thread_turn`.
pub const MAX_TURNS_PER_THREAD: u32 = 5;

/// The longest turn prompt the server accepts (Phase 22):
/// 20.000 characters. Longer prompts are refused with 400,
/// never silently truncated.
pub const MAX_TURN_PROMPT_CHARS: usize = 20_000;

/// One external coding agent, by slug. Builtin slugs are fixed;
/// a custom agent is `custom:<slug>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ExternalAgentId {
    ClaudeCode,
    Codex,
    Cursor,
    Opencode,
    GrokBuild,
    Antigravity,
    Kiro,
    Pi,
    MuseCode,
    Fx,
    AcpGeneric,
    Custom(String),
}

/// The 11 builtin slugs, in DESIGN.md card order.
pub const BUILTIN_AGENT_SLUGS: &[&str] = &[
    "claude-code",
    "codex",
    "cursor",
    "opencode",
    "grok-build",
    "antigravity",
    "kiro",
    "pi",
    "muse-code",
    "fx",
    "acp-generic",
];

impl ExternalAgentId {
    /// Parse a slug: a builtin slug, or `custom:<slug>` with a
    /// valid custom slug. Anything else is `None`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude-code" => Some(Self::ClaudeCode),
            "codex" => Some(Self::Codex),
            "cursor" => Some(Self::Cursor),
            "opencode" => Some(Self::Opencode),
            "grok-build" => Some(Self::GrokBuild),
            "antigravity" => Some(Self::Antigravity),
            "kiro" => Some(Self::Kiro),
            "pi" => Some(Self::Pi),
            "muse-code" => Some(Self::MuseCode),
            "fx" => Some(Self::Fx),
            "acp-generic" => Some(Self::AcpGeneric),
            _ => s
                .strip_prefix("custom:")
                .filter(|slug| is_valid_agent_slug(slug))
                .map(|slug| Self::Custom(slug.to_string())),
        }
    }

    /// The slug this id serializes as (`custom:<slug>` for custom).
    pub fn slug(&self) -> String {
        match self {
            Self::ClaudeCode => "claude-code".to_string(),
            Self::Codex => "codex".to_string(),
            Self::Cursor => "cursor".to_string(),
            Self::Opencode => "opencode".to_string(),
            Self::GrokBuild => "grok-build".to_string(),
            Self::Antigravity => "antigravity".to_string(),
            Self::Kiro => "kiro".to_string(),
            Self::Pi => "pi".to_string(),
            Self::MuseCode => "muse-code".to_string(),
            Self::Fx => "fx".to_string(),
            Self::AcpGeneric => "acp-generic".to_string(),
            Self::Custom(slug) => format!("custom:{slug}"),
        }
    }

    pub fn is_custom(&self) -> bool {
        matches!(self, Self::Custom(_))
    }

    pub fn is_builtin(&self) -> bool {
        !self.is_custom()
    }

    /// Display name. For a custom agent this is the slug; the
    /// connection's `name` field carries the real display name.
    pub fn display_name(&self) -> String {
        match self {
            Self::ClaudeCode => "Claude Code".to_string(),
            Self::Codex => "Codex".to_string(),
            Self::Cursor => "Cursor".to_string(),
            Self::Opencode => "OpenCode".to_string(),
            Self::GrokBuild => "Grok Build".to_string(),
            Self::Antigravity => "Antigravity".to_string(),
            Self::Kiro => "Kiro".to_string(),
            Self::Pi => "Pi".to_string(),
            Self::MuseCode => "Muse Code".to_string(),
            Self::Fx => "fx".to_string(),
            Self::AcpGeneric => "ACP apa pun".to_string(),
            Self::Custom(slug) => slug.clone(),
        }
    }

    /// The ACP command for a builtin agent, if one is known:
    /// `(command, args)`. `None` means "no verified ACP path":
    /// the server probe must not guess one. Real CLIs do not
    /// speak ACP the way Phase 21 assumed: Claude Code and Codex
    /// need their adapters, OpenCode/Cursor/Antigravity need an
    /// `acp` subcommand arg. See `phase23::acp_command`.
    pub fn acp_command(&self) -> Option<(&'static str, &'static [&'static str])> {
        crate::phase23::acp_command(self)
    }

    /// The verified default model for a builtin agent, if one is
    /// known. `None` renders as "Model: bawaan" in the UI.
    pub fn default_model(&self) -> Option<&'static str> {
        match self {
            Self::Cursor => Some("Auto"),
            Self::MuseCode => Some("Muse Spark 1.2"),
            _ => None,
        }
    }
}

impl Serialize for ExternalAgentId {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.slug())
    }
}

impl<'de> Deserialize<'de> for ExternalAgentId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        ExternalAgentId::parse(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown external agent id: {s}")))
    }
}

/// A custom agent slug: lowercase letters, digits, hyphens;
/// at least one character, no leading or trailing hyphen, and
/// never one of the builtin slugs.
pub fn is_valid_agent_slug(s: &str) -> bool {
    !s.is_empty()
        && !BUILTIN_AGENT_SLUGS.contains(&s)
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The branch a thread works on: `agent/<slug>-<thread-id>`,
/// where the slug is the builtin slug or the bare custom slug
/// (no `custom:` prefix: branch names carry no such prefix).
/// One branch per thread (Arya, 30 Nov 2026): two threads of
/// the same agent get different branches and can run in
/// parallel worktrees without colliding.
pub fn thread_branch(agent_id: &ExternalAgentId, thread_id: &str) -> String {
    match agent_id {
        ExternalAgentId::Custom(slug) => format!("agent/{slug}-{thread_id}"),
        _ => format!("agent/{}-{thread_id}", agent_id.slug()),
    }
}

/// Login / liveness status of one agent connection. Only the
/// server probe writes this; the UI never invents it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentConnectionStatus {
    Connected,
    Working,
    Idle,
    NotLoggedIn,
    Unknown,
}

impl AgentConnectionStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Connected => "Tersambung",
            Self::Working => "Kerja",
            Self::Idle => "Idle",
            Self::NotLoggedIn => "Belum login",
            Self::Unknown => "Belum terverifikasi",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "Connected" => Some(Self::Connected),
            "Working" => Some(Self::Working),
            "Idle" => Some(Self::Idle),
            "NotLoggedIn" => Some(Self::NotLoggedIn),
            "Unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// Builtin (one of the 11 seed agents) or Custom (added through
/// the form, ACP or CLI).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentConnectionKind {
    Builtin,
    Custom,
}

/// One external coding agent known to Paws: a builtin seed row
/// or a custom agent added through the form.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentConnection {
    /// `ac-<slug>` for builtin, `ac-<slug>` for custom (the slug
    /// is unique across both: validation rejects a custom slug
    /// that collides with a builtin one).
    pub id: String,
    pub agent_id: ExternalAgentId,
    pub name: String,
    pub kind: AgentConnectionKind,
    /// The CLI command to probe and spawn (the ACP command, see
    /// `acp_command`). `None` when no verified command is known
    /// (never a guess).
    pub cli_command: Option<String>,
    /// Argv for the ACP command (`["acp"]` for OpenCode/Cursor/
    /// Antigravity, empty for adapters). Spawned as argv, never
    /// through a shell.
    #[serde(default)]
    pub cli_args: Vec<String>,
    /// ACP endpoint for a custom ACP agent. `None` for CLI agents.
    pub acp_endpoint: Option<String>,
    /// Only the verified models (Cursor "Auto", Muse Code
    /// "Muse Spark 1.2"); `None` renders as "Model: bawaan".
    pub default_model: Option<String>,
    /// Server-probe status. Seed value is always `NotLoggedIn`.
    pub status: AgentConnectionStatus,
    /// Unix seconds of the last probe, `None` when never probed.
    pub last_checked: Option<i64>,
    /// What the probe learned about logging in, if anything.
    pub login_hint: Option<String>,
}

/// The 11 builtin connections + the ACP generik card, in DESIGN.md
/// card order. Status is always `NotLoggedIn`: nothing claims
/// "Tersambung" until the probe verifies it.
pub fn seed_agent_connections() -> Vec<AgentConnection> {
    BUILTIN_AGENT_SLUGS
        .iter()
        .map(|slug| {
            let agent_id = ExternalAgentId::parse(slug).expect("builtin slug");
            let (cli_command, cli_args) = match agent_id.acp_command() {
                Some((cmd, args)) => (
                    Some(cmd.to_string()),
                    args.iter().map(|a| a.to_string()).collect(),
                ),
                None => (None, Vec::new()),
            };
            AgentConnection {
                id: format!("ac-{slug}"),
                name: agent_id.display_name(),
                kind: AgentConnectionKind::Builtin,
                cli_command,
                cli_args,
                acp_endpoint: None,
                default_model: agent_id.default_model().map(str::to_string),
                status: AgentConnectionStatus::NotLoggedIn,
                last_checked: None,
                login_hint: None,
                agent_id,
            }
        })
        .collect()
}

/// Whether a shell metacharacter (or whitespace) appears: a CLI
/// command must be exactly one token, so any of these rejects it.
/// `/` and `.` are allowed: a command may be an absolute path.
fn has_shell_metachar(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            ';' | '&'
                | '|'
                | '<'
                | '>'
                | '$'
                | '`'
                | '"'
                | '\''
                | '\\'
                | '('
                | ')'
                | '{'
                | '}'
                | '*'
                | '?'
                | '~'
                | '#'
                | '!'
        )
}

/// Validate a custom agent from the form. Returns the reason the
/// form must refuse, or `Ok(())`.
///
/// - name must be non-blank;
/// - slug must be a valid custom slug (see `is_valid_agent_slug`);
/// - exactly one contact must be given: a single-token CLI
///   command without shell metacharacters, OR an http(s) URL
///   endpoint with a host. Both missing is refused; a command
///   with a metacharacter and a non-http(s) URL are refused.
/// - CLI args, when given, must each be one token without shell
///   metacharacters (they are spawned as argv, never a shell);
///   args are only meaningful with a CLI command.
pub fn validate_custom_agent(
    name: &str,
    slug: &str,
    cli_command: Option<&str>,
    cli_args: &[String],
    acp_endpoint: Option<&str>,
) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("Nama agent tidak boleh kosong.".to_string());
    }
    if !is_valid_agent_slug(slug) {
        return Err(format!(
            "Slug tidak valid: {slug}. Pakai huruf kecil, angka, dan tanda hubung, bukan slug builtin."
        ));
    }
    for arg in cli_args {
        if arg.is_empty() || arg.chars().any(has_shell_metachar) {
            return Err(format!(
                "Argumen CLI tidak valid: {arg}. Pakai satu token tanpa spasi dan tanpa karakter shell."
            ));
        }
    }
    let cli = cli_command.map(str::trim).filter(|c| !c.is_empty());
    let endpoint = acp_endpoint.map(str::trim).filter(|e| !e.is_empty());
    match (cli, endpoint) {
        (None, None) => Err("Isi perintah CLI atau endpoint ACP.".to_string()),
        (Some(cmd), _) => {
            if cmd.starts_with('-') {
                return Err(format!(
                    "Perintah CLI tidak valid: {cmd}. Perintah tidak boleh diawali tanda hubung."
                ));
            }
            if cmd.chars().any(has_shell_metachar) {
                return Err(format!(
                    "Perintah CLI tidak valid: {cmd}. Pakai satu token tanpa spasi dan tanpa karakter shell."
                ));
            }
            Ok(())
        }
        (None, Some(url)) => {
            if !cli_args.is_empty() {
                return Err(
                    "Argumen CLI butuh perintah CLI; endpoint ACP tidak memakai argumen."
                        .to_string(),
                );
            }
            if !is_http_url(url) {
                return Err(format!(
                    "Endpoint ACP tidak valid: {url}. Pakai URL http(s) dengan host."
                ));
            }
            Ok(())
        }
    }
}

/// Minimal http(s) URL check, std only: scheme `http://` or
/// `https://`, a non-empty host before the first `/`, `?`, or
/// `#`, and no whitespace anywhere.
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
    !host.is_empty()
}

/// Ask first (default: every action needs Setujui) or Bypass
/// (opt-in per thread: the agent runs without asking, with a
/// visible warning, and it can be switched off again).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalMode {
    #[default]
    AskFirst,
    Bypass,
}

impl ApprovalMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::AskFirst => "Tanya dulu",
            Self::Bypass => "Bypass",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "AskFirst" => Some(Self::AskFirst),
            "Bypass" => Some(Self::Bypass),
            _ => None,
        }
    }
}

/// Lifecycle of one agent thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentThreadStatus {
    Active,
    Done,
    Archived,
}

impl AgentThreadStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Active => "Aktif",
            Self::Done => "Selesai",
            Self::Archived => "Diarsipkan",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "Active" => Some(Self::Active),
            "Done" => Some(Self::Done),
            "Archived" => Some(Self::Archived),
            _ => None,
        }
    }
}

/// One agent handoff inside a thread: the agent changed, the
/// thread (branch, turns, history) stayed. `at_turn` is the
/// turn count at the moment of the handoff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadHandoff {
    pub from_agent: ExternalAgentId,
    pub to_agent: ExternalAgentId,
    pub at_turn: u32,
}

/// One unit of agent work inside one channel: one branch +
/// one worktree, up to `max_turns` turns, one approval mode.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentThread {
    /// `th<N>`.
    pub id: String,
    pub channel_room_id: String,
    pub project_id: String,
    pub agent_id: ExternalAgentId,
    pub title: String,
    /// `agent/<slug>-<thread-id>` (see `thread_branch`):
    /// one branch per thread, so two threads of the same agent
    /// never share a branch.
    pub branch: String,
    /// Worktree path under the project repo, `None` when the
    /// project has no repo linked (chat-only thread: the diff
    /// honestly shows "belum ada repo yang ditautkan").
    pub worktree_path: Option<String>,
    pub turn_count: u32,
    pub max_turns: u32,
    pub status: AgentThreadStatus,
    pub approval_mode: ApprovalMode,
    /// Phase 22: the turn number currently running on this
    /// thread, `None` when idle. Memory-only state: the
    /// server sets it in `try_start_turn` and clears it when
    /// the run ends (or fails); the SQLite load always reads
    /// `None`, so a restarted server never inherits a stuck
    /// "running" flag from a dead agent process. A stale
    /// snapshot push cannot resurrect it either: the merge
    /// keeps the server copy on collision.
    #[serde(default)]
    pub running_turn: Option<u32>,
    /// Handoff history, in order. Empty when the thread never
    /// changed agent.
    #[serde(default)]
    pub handoffs: Vec<ThreadHandoff>,
}

/// Review state of one turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TurnStatus {
    PendingReview,
    Approved,
    Rejected,
}

impl TurnStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::PendingReview => "Menunggu persetujuan",
            Self::Approved => "Disetujui",
            Self::Rejected => "Ditolak",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "PendingReview" => Some(Self::PendingReview),
            "Approved" => Some(Self::Approved),
            "Rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// One turn of agent work: ends with one commit on the thread
/// branch; the turn diff is the diff between `base_commit` and
/// `head_commit`. `prompt` (Phase 22) is the user prompt that
/// started the turn, stored verbatim so the Diff page can show
/// what was asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadTurn {
    /// `<thread-id>-turn-<n>`.
    pub id: String,
    pub thread_id: String,
    pub n: u32,
    pub agent_id: ExternalAgentId,
    /// The user prompt for this turn (Phase 22).
    #[serde(default)]
    pub prompt: String,
    pub summary: String,
    pub files_changed: u32,
    pub added: u32,
    pub removed: u32,
    pub base_commit: Option<String>,
    pub head_commit: Option<String>,
    pub status: TurnStatus,
}

impl ThreadTurn {
    /// Approve only from PendingReview. Approving an already
    /// decided turn is a no-op `false`, never a second transition.
    pub fn approve(&mut self) -> bool {
        if self.status == TurnStatus::PendingReview {
            self.status = TurnStatus::Approved;
            true
        } else {
            false
        }
    }

    /// Reject only from PendingReview, same rule as `approve`.
    pub fn reject(&mut self) -> bool {
        if self.status == TurnStatus::PendingReview {
            self.status = TurnStatus::Rejected;
            true
        } else {
            false
        }
    }
}

/// The ship gate (commit + push + open PR): in Bypass mode the
/// agent runs without approval, so the gate is open; in AskFirst
/// mode there must be at least one turn and every turn must be
/// Approved. A single Rejected or PendingReview turn blocks it.
pub fn can_ship(approval_mode: ApprovalMode, turns: &[ThreadTurn]) -> bool {
    match approval_mode {
        ApprovalMode::Bypass => true,
        ApprovalMode::AskFirst => {
            !turns.is_empty() && turns.iter().all(|t| t.status == TurnStatus::Approved)
        }
    }
}

// ---------------------------------------------------------------- store methods

impl MemoryStore {
    /// All agent connections, seed order first (builtin in
    /// DESIGN.md card order), then custom in creation order.
    pub fn agent_connections(&self) -> Vec<AgentConnection> {
        self.agent_connections.clone()
    }

    pub fn agent_connection(&self, id: &str) -> Option<AgentConnection> {
        self.agent_connections.iter().find(|c| c.id == id).cloned()
    }

    /// Add a custom agent from the form. Returns the new id
    /// (`ac-<slug>`) or the validation reason. A builtin slug,
    /// a duplicate slug, and a bad CLI/endpoint are all refused.
    pub fn add_agent_connection(
        &mut self,
        name: &str,
        slug: &str,
        cli_command: Option<String>,
        cli_args: Vec<String>,
        acp_endpoint: Option<String>,
        default_model: Option<String>,
    ) -> Result<String, String> {
        validate_custom_agent(
            name,
            slug,
            cli_command.as_deref(),
            &cli_args,
            acp_endpoint.as_deref(),
        )?;
        let id = format!("ac-{slug}");
        if self.agent_connections.iter().any(|c| c.id == id) {
            return Err(format!("Agent {slug} sudah ada."));
        }
        let agent_id = ExternalAgentId::Custom(slug.to_string());
        self.agent_connections.push(AgentConnection {
            id: id.clone(),
            agent_id,
            name: name.trim().to_string(),
            kind: AgentConnectionKind::Custom,
            cli_command: cli_command
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty()),
            cli_args,
            acp_endpoint: acp_endpoint
                .map(|e| e.trim().to_string())
                .filter(|e| !e.is_empty()),
            default_model: default_model
                .map(|m| m.trim().to_string())
                .filter(|m| !m.is_empty()),
            status: AgentConnectionStatus::NotLoggedIn,
            last_checked: None,
            login_hint: None,
        });
        Ok(id)
    }

    /// Delete a custom connection. Builtin connections cannot be
    /// deleted, and a connection with live threads cannot be
    /// deleted either (the threads would lose their agent).
    /// `false` when the id is unknown, builtin, or in use.
    pub fn remove_agent_connection(&mut self, id: &str) -> bool {
        let Some(pos) = self.agent_connections.iter().position(|c| c.id == id) else {
            return false;
        };
        if self.agent_connections[pos].kind != AgentConnectionKind::Custom {
            return false;
        }
        let slug = self.agent_connections[pos].agent_id.slug();
        if self.agent_threads.iter().any(|t| t.agent_id.slug() == slug) {
            return false;
        }
        self.agent_connections.remove(pos);
        true
    }

    /// The server probe writes one connection's status (and when
    /// it checked). `false` when the id is unknown.
    pub fn set_agent_connection_status(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
    ) -> bool {
        match self.agent_connections.iter_mut().find(|c| c.id == id) {
            Some(conn) => {
                conn.status = status;
                conn.last_checked = last_checked;
                true
            }
            None => false,
        }
    }

    /// The server probe writes status + what it learned about
    /// logging in, in one step (Fase B: the plain status setter
    /// cannot carry the hint). `false` when the id is unknown.
    pub fn set_agent_connection_probe(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
        login_hint: Option<String>,
    ) -> bool {
        match self.agent_connections.iter_mut().find(|c| c.id == id) {
            Some(conn) => {
                conn.status = status;
                conn.last_checked = last_checked;
                conn.login_hint = login_hint;
                true
            }
            None => false,
        }
    }

    /// All agent threads, in creation order.
    pub fn agent_threads(&self) -> Vec<AgentThread> {
        self.agent_threads.clone()
    }

    pub fn agent_thread(&self, id: &str) -> Option<AgentThread> {
        self.agent_threads.iter().find(|t| t.id == id).cloned()
    }

    /// Threads in one channel room, in creation order.
    pub fn threads_for_room(&self, room_id: &str) -> Vec<AgentThread> {
        self.agent_threads
            .iter()
            .filter(|t| t.channel_room_id == room_id)
            .cloned()
            .collect()
    }

    /// Create a thread in a channel room, on its own
    /// `agent/<slug>-<thread-id>` branch. Returns the new id
    /// (`th<N>`), or `None` when the room does not exist, the
    /// agent connection does not exist, or the title is blank.
    pub fn add_agent_thread(
        &mut self,
        channel_room_id: &str,
        project_id: &str,
        agent_id: &ExternalAgentId,
        title: &str,
    ) -> Option<String> {
        if title.trim().is_empty() {
            return None;
        }
        if self.rooms.iter().all(|r| r.id != channel_room_id) {
            return None;
        }
        if self
            .agent_connections
            .iter()
            .all(|c| c.agent_id != *agent_id)
        {
            return None;
        }
        let ids: Vec<String> = self.agent_threads.iter().map(|t| t.id.clone()).collect();
        let (id, next) = self.p9_id("th", self.next_thread_num, &ids);
        self.next_thread_num = next;
        self.agent_threads.push(AgentThread {
            id: id.clone(),
            channel_room_id: channel_room_id.to_string(),
            project_id: project_id.to_string(),
            agent_id: agent_id.clone(),
            title: title.trim().to_string(),
            branch: thread_branch(agent_id, &id),
            worktree_path: None,
            turn_count: 0,
            max_turns: MAX_TURNS_PER_THREAD,
            status: AgentThreadStatus::Active,
            approval_mode: ApprovalMode::AskFirst,
            running_turn: None,
            handoffs: Vec::new(),
        });
        Some(id)
    }

    /// Phase 22: claim the next turn number on a thread and
    /// mark it running, in one store call, so two concurrent
    /// `POST /turns` requests cannot both start a run. `Ok(n)`
    /// is the turn number the caller must record; `Err` is
    /// `"tidak ditemukan"` (unknown thread), `"berjalan"` (a
    /// turn is already running on this thread), or
    /// `"maksimum"` (the thread is already at `max_turns`).
    /// The caller MUST clear the flag with
    /// `clear_turn_running` on every exit path (success,
    /// failure, timeout), or the thread stays locked.
    pub fn try_start_turn(&mut self, thread_id: &str) -> Result<u32, &'static str> {
        let Some(thread) = self.agent_threads.iter_mut().find(|t| t.id == thread_id) else {
            return Err("tidak ditemukan");
        };
        if thread.running_turn.is_some() {
            return Err("berjalan");
        }
        if thread.turn_count >= thread.max_turns {
            return Err("maksimum");
        }
        let n = thread.turn_count + 1;
        thread.running_turn = Some(n);
        Ok(n)
    }

    /// Phase 22: clear the running flag set by
    /// `try_start_turn`. `false` when the thread is unknown.
    /// Called on every run exit path, including timeouts.
    pub fn clear_turn_running(&mut self, thread_id: &str) -> bool {
        match self.agent_threads.iter_mut().find(|t| t.id == thread_id) {
            Some(thread) => {
                thread.running_turn = None;
                true
            }
            None => false,
        }
    }

    /// Switch a thread's approval mode (AskFirst default,
    /// Bypass opt-in). `false` when the thread is unknown.
    pub fn set_thread_approval_mode(&mut self, id: &str, mode: ApprovalMode) -> bool {
        match self.agent_threads.iter_mut().find(|t| t.id == id) {
            Some(thread) => {
                thread.approval_mode = mode;
                true
            }
            None => false,
        }
    }

    /// Set a thread's lifecycle status. `false` when unknown.
    pub fn set_thread_status(&mut self, id: &str, status: AgentThreadStatus) -> bool {
        match self.agent_threads.iter_mut().find(|t| t.id == id) {
            Some(thread) => {
                thread.status = status;
                true
            }
            None => false,
        }
    }

    /// Record the worktree path the server created for a thread
    /// (Fase B: `add_agent_thread` cannot know it yet, the
    /// worktree is created after the row). `false` when unknown.
    pub fn set_thread_worktree_path(&mut self, id: &str, path: &str) -> bool {
        match self.agent_threads.iter_mut().find(|t| t.id == id) {
            Some(thread) => {
                thread.worktree_path = Some(path.to_string());
                true
            }
            None => false,
        }
    }

    /// The approval item id for one turn's diff review:
    /// `ap-thread-<thread>-<turn>`. The same id is used by the
    /// Diff page and the Approvals queue, so there is one queue,
    /// not two.
    pub fn thread_approval_id(thread_id: &str, n: u32) -> String {
        format!("ap-thread-{thread_id}-{n}")
    }

    /// Ensure the Approvals-queue item for one turn exists
    /// (Pending), creating it from the turn when absent.
    /// Returns the item id, or `None` when the thread or the
    /// turn is unknown. Deciding the item is `decide_approval`,
    /// never done here.
    pub fn ensure_thread_approval(&mut self, thread_id: &str, n: u32) -> Option<String> {
        let id = Self::thread_approval_id(thread_id, n);
        if self.approvals.iter().any(|a| a.id == id) {
            return Some(id);
        }
        let thread = self.agent_threads.iter().find(|t| t.id == thread_id)?;
        let turn = self
            .thread_turns
            .iter()
            .find(|t| t.thread_id == thread_id && t.n == n)?;
        let summary: String = turn.summary.chars().take(120).collect();
        let command = match (&turn.base_commit, &turn.head_commit) {
            (Some(base), Some(head)) => format!("git diff {base}..{head}"),
            _ => String::new(),
        };
        self.approvals.push(Approval {
            id: id.clone(),
            agent: turn.agent_id.display_name(),
            time: "baru saja".to_string(),
            title: format!("Setujui turn {n}: {summary}"),
            reason: format!(
                "Thread {} ({}), turn {n}, {} file, +{}/-{}.",
                thread.title, thread.branch, turn.files_changed, turn.added, turn.removed
            ),
            risk: RiskLevel::Medium,
            status: ApprovalStatus::Pending,
            decided: String::new(),
            command,
        });
        Some(id)
    }

    /// Hand a thread to another agent: the agent changes, the
    /// branch / turns / history stay, and the handoff is
    /// recorded on the thread. `false` when the thread or the
    /// new agent is unknown, or the agent is already on it.
    pub fn handoff_thread(&mut self, id: &str, new_agent_id: &ExternalAgentId) -> bool {
        if self
            .agent_connections
            .iter()
            .all(|c| c.agent_id != *new_agent_id)
        {
            return false;
        }
        let Some(thread) = self.agent_threads.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        if thread.agent_id == *new_agent_id {
            return false;
        }
        let from_agent = thread.agent_id.clone();
        thread.handoffs.push(ThreadHandoff {
            from_agent,
            to_agent: new_agent_id.clone(),
            at_turn: thread.turn_count,
        });
        thread.agent_id = new_agent_id.clone();
        true
    }

    /// All turns of one thread, in turn order.
    pub fn thread_turns(&self, thread_id: &str) -> Vec<ThreadTurn> {
        self.thread_turns
            .iter()
            .filter(|t| t.thread_id == thread_id)
            .cloned()
            .collect()
    }

    pub fn thread_turn(&self, thread_id: &str, n: u32) -> Option<ThreadTurn> {
        self.thread_turns
            .iter()
            .find(|t| t.thread_id == thread_id && t.n == n)
            .cloned()
    }

    /// Record one finished turn on a thread: the next number,
    /// the thread's current agent, the prompt that started it,
    /// the diff the server measured, status PendingReview.
    /// Returns the turn id (`<thread>-turn-<n>`), or `None`
    /// when the thread is unknown or already at `max_turns`.
    /// Phase 22: the caller has already claimed the number
    /// with `try_start_turn`; this records the turn and bumps
    /// `turn_count` to that number.
    pub fn add_thread_turn(
        &mut self,
        thread_id: &str,
        prompt: &str,
        summary: &str,
        files_changed: u32,
        added: u32,
        removed: u32,
        base_commit: Option<String>,
        head_commit: Option<String>,
    ) -> Option<String> {
        let pos = self.agent_threads.iter().position(|t| t.id == thread_id)?;
        let thread = &mut self.agent_threads[pos];
        if thread.turn_count >= thread.max_turns {
            return None;
        }
        thread.turn_count += 1;
        let n = thread.turn_count;
        let turn_id = format!("{thread_id}-turn-{n}");
        let agent_id = thread.agent_id.clone();
        self.thread_turns.push(ThreadTurn {
            id: turn_id.clone(),
            thread_id: thread_id.to_string(),
            n,
            agent_id,
            prompt: prompt.to_string(),
            summary: summary.to_string(),
            files_changed,
            added,
            removed,
            base_commit,
            head_commit,
            status: TurnStatus::PendingReview,
        });
        Some(turn_id)
    }

    /// Approve one turn (only from PendingReview). `false` when
    /// the turn is unknown or already decided.
    pub fn approve_thread_turn(&mut self, thread_id: &str, n: u32) -> bool {
        match self
            .thread_turns
            .iter_mut()
            .find(|t| t.thread_id == thread_id && t.n == n)
        {
            Some(turn) => turn.approve(),
            None => false,
        }
    }

    /// Reject one turn (only from PendingReview), same rule.
    pub fn reject_thread_turn(&mut self, thread_id: &str, n: u32) -> bool {
        match self
            .thread_turns
            .iter_mut()
            .find(|t| t.thread_id == thread_id && t.n == n)
        {
            Some(turn) => turn.reject(),
            None => false,
        }
    }

    /// The ship gate for one thread (`can_ship` on its mode and
    /// turns). `false` when the thread is unknown.
    pub fn can_ship_thread(&self, thread_id: &str) -> bool {
        let Some(thread) = self.agent_threads.iter().find(|t| t.id == thread_id) else {
            return false;
        };
        let turns = self.thread_turns(thread_id);
        can_ship(thread.approval_mode, &turns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApprovalStatus, MemoryStore, Snapshot, WorkspaceStore};

    fn thread_store() -> (MemoryStore, String, String) {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Paws Rewrite");
        let rid = store.add_room(&pid, "umum");
        (store, pid, rid)
    }

    #[test]
    fn external_agent_id_parses_builtins_and_custom() {
        assert_eq!(
            ExternalAgentId::parse("claude-code"),
            Some(ExternalAgentId::ClaudeCode)
        );
        assert_eq!(
            ExternalAgentId::parse("acp-generic"),
            Some(ExternalAgentId::AcpGeneric)
        );
        assert_eq!(
            ExternalAgentId::parse("custom:agent-saya"),
            Some(ExternalAgentId::Custom("agent-saya".to_string()))
        );
        assert_eq!(ExternalAgentId::parse("custom:Claude"), None);
        assert_eq!(ExternalAgentId::parse("custom:claude-code"), None);
        assert_eq!(ExternalAgentId::parse("gpt-5"), None);
        assert_eq!(ExternalAgentId::parse(""), None);
        assert_eq!(
            ExternalAgentId::Custom("agent-saya".to_string()).slug(),
            "custom:agent-saya"
        );
        assert!(!ExternalAgentId::ClaudeCode.is_custom());
        assert!(ExternalAgentId::Custom("x".to_string()).is_custom());
    }

    #[test]
    fn external_agent_id_serializes_as_slug() {
        let json = serde_json::to_string(&ExternalAgentId::Codex).unwrap();
        assert_eq!(json, "\"codex\"");
        let back: ExternalAgentId = serde_json::from_str("\"custom:agent-saya\"").unwrap();
        assert_eq!(back, ExternalAgentId::Custom("agent-saya".to_string()));
        assert!(serde_json::from_str::<ExternalAgentId>("\"gpt-5\"").is_err());
    }

    #[test]
    fn seed_connections_are_eleven_not_logged_in_with_verified_models_only() {
        let conns = seed_agent_connections();
        assert_eq!(conns.len(), 11);
        let slugs: Vec<String> = conns.iter().map(|c| c.agent_id.slug()).collect();
        assert_eq!(
            slugs,
            BUILTIN_AGENT_SLUGS
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        );
        for conn in &conns {
            assert_eq!(conn.kind, AgentConnectionKind::Builtin);
            assert_eq!(conn.status, AgentConnectionStatus::NotLoggedIn);
            assert_eq!(conn.last_checked, None);
            assert_eq!(conn.acp_endpoint, None);
        }
        let by_slug = |slug: &str| conns.iter().find(|c| c.agent_id.slug() == slug).unwrap();
        assert_eq!(by_slug("cursor").default_model.as_deref(), Some("Auto"));
        assert_eq!(
            by_slug("muse-code").default_model.as_deref(),
            Some("Muse Spark 1.2")
        );
        for slug in [
            "claude-code",
            "codex",
            "opencode",
            "grok-build",
            "antigravity",
            "kiro",
            "pi",
            "fx",
            "acp-generic",
        ] {
            assert_eq!(
                by_slug(slug).default_model,
                None,
                "{slug} must show Model: bawaan"
            );
        }
        // Phase 23: the seeded command is the ACP entry point, not
        // the bare CLI (bare `claude`/`codex` do not speak ACP;
        // the adapters do). `cli_args` carries the `acp`
        // subcommand where the CLI needs one. Kiro has no
        // verified ACP path, so it seeds None (honest: the old
        // "kiro" implied a path that does not exist).
        assert_eq!(
            by_slug("claude-code").cli_command.as_deref(),
            Some("claude-agent-acp")
        );
        assert_eq!(by_slug("codex").cli_command.as_deref(), Some("codex-acp"));
        assert_eq!(
            by_slug("opencode").cli_command.as_deref(),
            Some("opencode")
        );
        assert_eq!(
            by_slug("opencode").cli_args,
            vec!["acp".to_string()],
            "opencode needs the acp subcommand"
        );
        assert_eq!(
            by_slug("cursor").cli_command.as_deref(),
            Some("cursor-agent")
        );
        assert_eq!(
            by_slug("cursor").cli_args,
            vec!["acp".to_string()],
            "cursor-agent needs the acp subcommand"
        );
        assert_eq!(
            by_slug("antigravity").cli_command.as_deref(),
            Some("agy")
        );
        assert_eq!(
            by_slug("antigravity").cli_args,
            vec!["acp".to_string()],
            "agy needs the acp subcommand"
        );
        assert_eq!(by_slug("pi").cli_command.as_deref(), Some("pi-acp"));
        for slug in ["claude-code", "codex", "pi"] {
            assert_eq!(
                by_slug(slug).cli_args,
                Vec::<String>::new(),
                "{slug} takes no argv"
            );
        }
        for slug in ["grok-build", "kiro", "muse-code", "fx", "acp-generic"] {
            assert_eq!(
                by_slug(slug).cli_command,
                None,
                "{slug} has no verified ACP command"
            );
            assert_eq!(
                by_slug(slug).cli_args,
                Vec::<String>::new(),
                "{slug} has no argv without a command"
            );
        }
        // The store seeds them too, and a fresh snapshot keeps them.
        let store = MemoryStore::new();
        assert_eq!(store.agent_connections().len(), 11);
        let snap = store.snapshot();
        assert_eq!(snap.agent_connections.len(), 11);
    }

    #[test]
    fn validate_custom_agent_accepts_cli_or_endpoint() {
        assert!(
            validate_custom_agent("Agent Saya", "agent-saya", Some("agent-saya"), &[], None).is_ok()
        );
        assert!(validate_custom_agent(
            "Agent Saya",
            "agent-saya",
            None,
            &[],
            Some("https://acp.example.com:8080/")
        )
        .is_ok());
        assert!(validate_custom_agent(
            "Agent Saya",
            "agent-saya",
            Some("/usr/local/bin/agent"),
            &[],
            None
        )
        .is_ok());
    }

    #[test]
    fn validate_custom_agent_rejects_bad_inputs() {
        assert!(validate_custom_agent("", "agent-saya", Some("agent-saya"), &[], None).is_err());
        assert!(validate_custom_agent("   ", "agent-saya", Some("agent-saya"), &[], None).is_err());
        for bad_slug in [
            "",
            "Agent-Saya",
            "agent_saya",
            "agent saya",
            "-agent",
            "agent-",
            "claude-code",
            "codex",
        ] {
            assert!(
                validate_custom_agent("Agent Saya", bad_slug, Some("agent-saya"), &[], None).is_err(),
                "slug {bad_slug} must be rejected"
            );
        }
        assert!(validate_custom_agent("Agent Saya", "agent-saya", None, &[], None).is_err());
        for bad_cli in [
            "agent saya",
            "agent;saya",
            "agent|saya",
            "agent&&saya",
            "agent $(saya)",
            "agent`saya`",
            "agent'saya",
            "agent\"saya",
            "agent>saya",
            "-agent",
        ] {
            assert!(
                validate_custom_agent("Agent Saya", "agent-saya", Some(bad_cli), &[], None).is_err(),
                "cli {bad_cli} must be rejected"
            );
        }
        for bad_url in [
            "acp.example.com",
            "ftp://acp.example.com",
            "https://",
            "http://",
            "https://acp.example.com/ jalur",
        ] {
            assert!(
                validate_custom_agent("Agent Saya", "agent-saya", None, &[], Some(bad_url)).is_err(),
                "url {bad_url} must be rejected"
            );
        }
    }

    #[test]
    fn thread_branch_is_per_thread() {
        assert_eq!(
            thread_branch(&ExternalAgentId::ClaudeCode, "th1"),
            "agent/claude-code-th1"
        );
        assert_eq!(
            thread_branch(&ExternalAgentId::AcpGeneric, "th2"),
            "agent/acp-generic-th2"
        );
        assert_eq!(
            thread_branch(&ExternalAgentId::Custom("agent-saya".to_string()), "th3"),
            "agent/agent-saya-th3"
        );
        // Two threads of the same agent get different branches.
        assert_ne!(
            thread_branch(&ExternalAgentId::ClaudeCode, "th1"),
            thread_branch(&ExternalAgentId::ClaudeCode, "th2")
        );
    }

    #[test]
    fn turn_approve_reject_only_from_pending_review() {
        let mut turn = ThreadTurn {
            id: "th1-turn-1".to_string(),
            thread_id: "th1".to_string(),
            n: 1,
            agent_id: ExternalAgentId::ClaudeCode,
            prompt: "Buatkan rencana".to_string(),
            summary: "Rencana".to_string(),
            files_changed: 2,
            added: 10,
            removed: 3,
            base_commit: None,
            head_commit: Some("abc".to_string()),
            status: TurnStatus::PendingReview,
        };
        assert!(turn.approve());
        assert_eq!(turn.status, TurnStatus::Approved);
        assert!(!turn.approve(), "second approve is a no-op");
        assert!(!turn.reject(), "approved turn cannot be rejected");
        let mut turn2 = ThreadTurn {
            status: TurnStatus::PendingReview,
            ..turn.clone()
        };
        assert!(turn2.reject());
        assert_eq!(turn2.status, TurnStatus::Rejected);
        assert!(!turn2.approve(), "rejected turn cannot be approved");
        assert!(!turn2.reject(), "second reject is a no-op");
    }

    #[test]
    fn can_ship_gate_ask_first_needs_all_approved_bypass_needs_none() {
        let mk = |status| ThreadTurn {
            id: "t".to_string(),
            thread_id: "th1".to_string(),
            n: 1,
            agent_id: ExternalAgentId::Codex,
            prompt: String::new(),
            summary: String::new(),
            files_changed: 0,
            added: 0,
            removed: 0,
            base_commit: None,
            head_commit: None,
            status,
        };
        assert!(
            !can_ship(ApprovalMode::AskFirst, &[]),
            "no turns, nothing to ship"
        );
        assert!(!can_ship(
            ApprovalMode::AskFirst,
            &[mk(TurnStatus::PendingReview)]
        ));
        assert!(!can_ship(
            ApprovalMode::AskFirst,
            &[mk(TurnStatus::Approved), mk(TurnStatus::Rejected)]
        ));
        assert!(can_ship(
            ApprovalMode::AskFirst,
            &[mk(TurnStatus::Approved), mk(TurnStatus::Approved)]
        ));
        assert!(can_ship(ApprovalMode::Bypass, &[]));
        assert!(can_ship(
            ApprovalMode::Bypass,
            &[mk(TurnStatus::PendingReview)]
        ));
    }

    #[test]
    fn store_add_custom_connection_thread_and_turns() {
        let (mut store, pid, rid) = thread_store();
        let err = store
            .add_agent_connection("Buruk", "claude-code", Some("x".to_string()), vec![], None, None)
            .unwrap_err();
        assert!(err.contains("Slug tidak valid"), "{err}");
        let id = store
            .add_agent_connection(
                "Agent Saya",
                "agent-saya",
                Some("agent-saya".to_string()),
                vec![],
                None,
                Some("Model X".to_string()),
            )
            .expect("valid custom agent");
        assert_eq!(id, "ac-agent-saya");
        assert!(store
            .add_agent_connection(
                "Duplikat",
                "agent-saya",
                Some("agent-saya".to_string()),
                vec![],
                None,
                None
            )
            .is_err());
        let conn = store.agent_connection(&id).unwrap();
        assert_eq!(conn.kind, AgentConnectionKind::Custom);
        assert_eq!(conn.status, AgentConnectionStatus::NotLoggedIn);
        // Builtin connections cannot be deleted; custom ones can,
        // until a thread uses them.
        assert!(!store.remove_agent_connection("ac-claude-code"));
        assert!(store.remove_agent_connection(&id));
        assert!(!store.remove_agent_connection(&id));
        let id = store
            .add_agent_connection(
                "Agent Saya",
                "agent-saya",
                Some("agent-saya".to_string()),
                vec![],
                None,
                None,
            )
            .unwrap();
        // Thread: unknown room / agent / blank title all refuse.
        assert!(store
            .add_agent_thread(
                "room-tidak-ada",
                &pid,
                &ExternalAgentId::ClaudeCode,
                "Kerja"
            )
            .is_none());
        assert!(store
            .add_agent_thread(
                &rid,
                &pid,
                &ExternalAgentId::Custom("hantu".to_string()),
                "Kerja"
            )
            .is_none());
        assert!(store
            .add_agent_thread(&rid, &pid, &ExternalAgentId::ClaudeCode, "   ")
            .is_none());
        let th = store
            .add_agent_thread(&rid, &pid, &ExternalAgentId::ClaudeCode, "Perbaiki landing")
            .expect("thread");
        assert_eq!(th, "th1");
        let thread = store.agent_thread(&th).unwrap();
        assert_eq!(thread.branch, "agent/claude-code-th1");
        assert_eq!(thread.max_turns, MAX_TURNS_PER_THREAD);
        assert_eq!(thread.approval_mode, ApprovalMode::AskFirst);
        assert_eq!(thread.status, AgentThreadStatus::Active);
        assert_eq!(thread.worktree_path, None);
        assert_eq!(store.threads_for_room(&rid).len(), 1);
        // Custom connection with a live thread cannot be deleted.
        let th2 = store
            .add_agent_thread(
                &rid,
                &pid,
                &ExternalAgentId::Custom("agent-saya".to_string()),
                "Kerja",
            )
            .unwrap();
        assert!(!store.remove_agent_connection(&id));
        // Turns: numbered, capped at max_turns, agent is the
        // thread's current agent.
        let turn1 = store
            .add_thread_turn(
                &th,
                "Buatkan rencana",
                "Rencana",
                2,
                10,
                3,
                None,
                Some("abc".to_string()),
            )
            .unwrap();
        assert_eq!(turn1, "th1-turn-1");
        let turn = store.thread_turn(&th, 1).unwrap();
        assert_eq!(turn.agent_id, ExternalAgentId::ClaudeCode);
        assert_eq!(turn.status, TurnStatus::PendingReview);
        assert_eq!(turn.head_commit.as_deref(), Some("abc"));
        assert!(!store.can_ship_thread(&th), "pending turn blocks ship");
        assert!(store.approve_thread_turn(&th, 1));
        assert!(
            !store.approve_thread_turn(&th, 1),
            "second approve is a no-op"
        );
        assert!(store.can_ship_thread(&th), "all approved ships");
        assert!(!store.approve_thread_turn(&th, 99), "unknown turn");
        assert!(
            !store.reject_thread_turn(&th, 1),
            "approved turn cannot be rejected"
        );
        for _ in 2..=MAX_TURNS_PER_THREAD {
            assert!(store
                .add_thread_turn(
                    &th,
                    "Lanjut lagi",
                    "Lanjut",
                    1,
                    1,
                    0,
                    Some("abc".to_string()),
                    Some("def".to_string())
                )
                .is_some());
        }
        assert_eq!(
            store.agent_thread(&th).unwrap().turn_count,
            MAX_TURNS_PER_THREAD
        );
        assert!(store
            .add_thread_turn(&th, "Lebih lagi", "Lebih", 0, 0, 0, None, None)
            .is_none());
        // Handoff: recorded on the thread, agent switches.
        assert!(!store.handoff_thread(&th2, &ExternalAgentId::Custom("agent-saya".to_string())));
        assert!(store.handoff_thread(&th2, &ExternalAgentId::Codex));
        let thread2 = store.agent_thread(&th2).unwrap();
        assert_eq!(thread2.agent_id, ExternalAgentId::Codex);
        assert_eq!(thread2.handoffs.len(), 1);
        assert_eq!(
            thread2.handoffs[0].from_agent,
            ExternalAgentId::Custom("agent-saya".to_string())
        );
        assert_eq!(thread2.handoffs[0].to_agent, ExternalAgentId::Codex);
        assert_eq!(thread2.handoffs[0].at_turn, 0);
        // Mode: Bypass ships with a pending turn; back to AskFirst blocks again.
        assert!(store.set_thread_approval_mode(&th, ApprovalMode::Bypass));
        assert!(store.can_ship_thread(&th));
        assert!(store.set_thread_approval_mode(&th, ApprovalMode::AskFirst));
        assert!(!store.can_ship_thread(&th), "4 of 5 turns still pending");
        assert!(!store.set_thread_approval_mode("th-tidak-ada", ApprovalMode::Bypass));
        assert!(!store.set_thread_status("th-tidak-ada", AgentThreadStatus::Done));
        assert!(store.set_thread_status(&th, AgentThreadStatus::Done));
        assert!(!store.can_ship_thread("th-tidak-ada"));
    }

    #[test]
    fn store_connection_status_is_set_by_probe_only() {
        let mut store = MemoryStore::new();
        assert!(store.set_agent_connection_status(
            "ac-claude-code",
            AgentConnectionStatus::Connected,
            Some(1_795_478_400)
        ));
        let conn = store.agent_connection("ac-claude-code").unwrap();
        assert_eq!(conn.status, AgentConnectionStatus::Connected);
        assert_eq!(conn.last_checked, Some(1_795_478_400));
        assert!(!store.set_agent_connection_status(
            "ac-tidak-ada",
            AgentConnectionStatus::Connected,
            None
        ));
    }

    #[test]
    fn store_worktree_path_and_thread_approval_item() {
        let (mut store, pid, rid) = thread_store();
        assert!(!store.set_thread_worktree_path("th-tidak-ada", "/tmp/x"));
        let th = store
            .add_agent_thread(&rid, &pid, &ExternalAgentId::ClaudeCode, "Kerja")
            .unwrap();
        assert!(store.set_thread_worktree_path(&th, "/tmp/wt/th1"));
        assert_eq!(
            store.agent_thread(&th).unwrap().worktree_path.as_deref(),
            Some("/tmp/wt/th1")
        );
        // No turn yet: no approval item to ensure.
        assert!(store.ensure_thread_approval(&th, 1).is_none());
        assert!(store.ensure_thread_approval("th-tidak-ada", 1).is_none());
        store
            .add_thread_turn(
                &th,
                "Mulai kerja",
                "Rencana awal",
                2,
                10,
                3,
                Some("aaa".to_string()),
                Some("bbb".to_string()),
            )
            .unwrap();
        let ap = store.ensure_thread_approval(&th, 1).unwrap();
        assert_eq!(ap, "ap-thread-th1-1");
        // Second call returns the same item, never a duplicate.
        assert_eq!(store.ensure_thread_approval(&th, 1).unwrap(), ap);
        assert_eq!(store.approvals().iter().filter(|a| a.id == ap).count(), 1);
        let item = store.approvals().into_iter().find(|a| a.id == ap).unwrap();
        assert_eq!(item.status, ApprovalStatus::Pending);
        assert!(item.command.contains("aaa..bbb"), "{}", item.command);
        // Deciding the item is separate: the Diff approve path
        // calls `decide_approval` after flipping the turn.
        assert!(store.approve_thread_turn(&th, 1));
        assert!(store.decide_approval(&ap, true));
        assert_eq!(
            store
                .approvals()
                .iter()
                .find(|a| a.id == ap)
                .unwrap()
                .status,
            ApprovalStatus::Approved
        );
        // Probe setter writes status + hint together.
        assert!(store.set_agent_connection_probe(
            "ac-claude-code",
            AgentConnectionStatus::Connected,
            Some(1_795_478_400),
            Some("Handshake ACP berhasil".to_string()),
        ));
        let conn = store.agent_connection("ac-claude-code").unwrap();
        assert_eq!(conn.status, AgentConnectionStatus::Connected);
        assert_eq!(conn.login_hint.as_deref(), Some("Handshake ACP berhasil"));
        assert!(!store.set_agent_connection_probe(
            "ac-tidak-ada",
            AgentConnectionStatus::Connected,
            None,
            None,
        ));
    }

    #[test]
    fn merge_server_created_keeps_probe_status_and_turns() {
        let (mut store, pid, rid) = thread_store();
        store.set_agent_connection_status(
            "ac-claude-code",
            AgentConnectionStatus::Connected,
            Some(1_795_478_400),
        );
        let th = store
            .add_agent_thread(&rid, &pid, &ExternalAgentId::ClaudeCode, "Kerja")
            .unwrap();
        store
            .add_thread_turn(
                &th,
                "Rencana kerja",
                "Rencana",
                1,
                5,
                0,
                None,
                Some("abc".to_string()),
            )
            .unwrap();
        assert!(store.approve_thread_turn(&th, 1));
        let current = store.snapshot();
        // A stale tab: loaded before the probe, the thread, and
        // the approval; pushes NotLoggedIn + no threads/turns.
        let mut stale = current.clone();
        let conn = stale
            .agent_connections
            .iter_mut()
            .find(|c| c.id == "ac-claude-code")
            .unwrap();
        conn.status = AgentConnectionStatus::NotLoggedIn;
        conn.last_checked = None;
        stale.agent_threads.clear();
        stale.thread_turns.clear();
        stale.next_thread_num = 1;
        let merged = Snapshot::merge_server_created(&current, stale);
        let conn = merged
            .agent_connections
            .iter()
            .find(|c| c.id == "ac-claude-code")
            .unwrap();
        assert_eq!(conn.status, AgentConnectionStatus::Connected);
        assert_eq!(conn.last_checked, Some(1_795_478_400));
        assert_eq!(merged.agent_threads.len(), 1);
        assert_eq!(merged.thread_turns.len(), 1);
        assert_eq!(merged.thread_turns[0].status, TurnStatus::Approved);
        assert_eq!(merged.next_thread_num, 2);
        // A stale push cannot resurrect a deleted custom
        // connection's absence: the union keeps the server row,
        // so a delete through the endpoint is NOT honoured by a
        // stale push that still carries it (accepted Phase 16
        // trade-off, same as remote_agents; the endpoint delete
        // itself works, only the stale push resurrects).
        let mut store2 = MemoryStore::new();
        store2
            .add_agent_connection(
                "Agent Saya",
                "agent-saya",
                Some("agent-saya".to_string()),
                vec![],
                None,
                None,
            )
            .unwrap();
        let current2 = store2.snapshot();
        let mut stale2 = current2.clone();
        stale2.agent_connections.retain(|c| c.id != "ac-agent-saya");
        let merged2 = Snapshot::merge_server_created(&current2, stale2);
        assert!(
            merged2
                .agent_connections
                .iter()
                .any(|c| c.id == "ac-agent-saya"),
            "union keeps the server row; a delete needs a fresh push"
        );
    }

    #[test]
    fn snapshot_roundtrip_keeps_phase21_collections() {
        let (mut store, pid, rid) = thread_store();
        let th = store
            .add_agent_thread(&rid, &pid, &ExternalAgentId::Codex, "Kerja")
            .unwrap();
        store
            .add_thread_turn(
                &th,
                "Rencana kerja",
                "Rencana",
                1,
                2,
                0,
                None,
                Some("abc".to_string()),
            )
            .unwrap();
        let snap = store.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let back: Snapshot = serde_json::from_str(&json).unwrap();
        let store2 = MemoryStore::from_snapshot(back);
        assert_eq!(store2.agent_connections().len(), 11);
        assert_eq!(store2.agent_threads().len(), 1);
        assert_eq!(store2.thread_turns(&th).len(), 1);
        assert_eq!(store2.snapshot().next_thread_num, 2);
        // Pre-21 snapshot: no phase21 keys at all. Old rows
        // still load, and the builtin connections are seeded.
        let mut old_json: serde_json::Value = serde_json::from_str(&json).unwrap();
        let obj = old_json.as_object_mut().unwrap();
        obj.remove("agent_connections");
        obj.remove("agent_threads");
        obj.remove("thread_turns");
        obj.remove("next_thread_num");
        let old: Snapshot = serde_json::from_value(old_json).unwrap();
        assert_eq!(old.agent_connections.len(), 0);
        let store3 = MemoryStore::from_snapshot(old);
        assert_eq!(store3.agent_connections().len(), 11);
        assert_eq!(store3.snapshot().next_thread_num, 1);
    }

    #[test]
    fn try_start_turn_guards_double_start_and_max_turns() {
        let (mut store, pid, rid) = thread_store();
        assert_eq!(store.try_start_turn("th-tidak-ada"), Err("tidak ditemukan"));
        assert!(!store.clear_turn_running("th-tidak-ada"));
        let th = store
            .add_agent_thread(&rid, &pid, &ExternalAgentId::ClaudeCode, "Kerja")
            .unwrap();
        assert_eq!(store.agent_thread(&th).unwrap().running_turn, None);
        // First claim succeeds and marks the thread running.
        assert_eq!(store.try_start_turn(&th), Ok(1));
        assert_eq!(store.agent_thread(&th).unwrap().running_turn, Some(1));
        // A second claim while running is refused: one turn at
        // a time per thread, even from a concurrent request.
        assert_eq!(store.try_start_turn(&th), Err("berjalan"));
        assert!(store.clear_turn_running(&th));
        assert_eq!(store.agent_thread(&th).unwrap().running_turn, None);
        // An abandoned claim records nothing: the next claim
        // is 1 again. Record turn 1, then the next claim is 2.
        assert_eq!(store.try_start_turn(&th), Ok(1));
        store
            .add_thread_turn(
                &th,
                "Kerja",
                "Rencana",
                1,
                1,
                0,
                None,
                Some("abc".to_string()),
            )
            .unwrap();
        assert!(store.clear_turn_running(&th));
        assert_eq!(store.agent_thread(&th).unwrap().turn_count, 1);
        assert_eq!(store.try_start_turn(&th), Ok(2));
        store
            .add_thread_turn(
                &th,
                "Kerja",
                "Lanjut",
                1,
                1,
                0,
                Some("abc".to_string()),
                Some("def".to_string()),
            )
            .unwrap();
        assert!(store.clear_turn_running(&th));
        // Fill the thread to max_turns: the claim then refuses.
        for n in 3..=MAX_TURNS_PER_THREAD {
            assert_eq!(store.try_start_turn(&th), Ok(n));
            store
                .add_thread_turn(
                    &th,
                    "Kerja",
                    "Lanjut",
                    1,
                    1,
                    0,
                    Some("abc".to_string()),
                    Some("def".to_string()),
                )
                .unwrap();
            assert_eq!(store.agent_thread(&th).unwrap().turn_count, n);
            assert!(store.clear_turn_running(&th));
        }
        assert_eq!(store.try_start_turn(&th), Err("maksimum"));
        // The recorded turn keeps its prompt verbatim.
        let turn = store.thread_turn(&th, 1).unwrap();
        assert_eq!(turn.prompt, "Kerja");
        assert_eq!(turn.summary, "Rencana");
    }

    #[test]
    fn old_thread_and_turn_json_load_without_phase22_fields() {
        // Pre-22 rows carry neither `running_turn` nor
        // `prompt`: both default (idle, empty prompt).
        let thread_json = serde_json::json!({
            "id": "th1", "channel_room_id": "r1", "project_id": "p1",
            "agent_id": "claude-code", "title": "Kerja",
            "branch": "agent/claude-code-th1", "worktree_path": null,
            "turn_count": 0, "max_turns": 5, "status": "Active",
            "approval_mode": "AskFirst", "handoffs": []
        });
        let thread: AgentThread = serde_json::from_value(thread_json).unwrap();
        assert_eq!(thread.running_turn, None);
        let turn_json = serde_json::json!({
            "id": "th1-turn-1", "thread_id": "th1", "n": 1,
            "agent_id": "claude-code", "summary": "Rencana",
            "files_changed": 1, "added": 2, "removed": 0,
            "base_commit": null, "head_commit": "abc",
            "status": "PendingReview"
        });
        let turn: ThreadTurn = serde_json::from_value(turn_json).unwrap();
        assert_eq!(turn.prompt, "");
    }
}
