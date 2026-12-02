//! Phase 09: Lark / OpenBot adoption (research 23 Nov 2026, §4.1).
//!
//! Scope is ONLY the 15 adopted items A1, A2, A3, A5, A6, A7, A8, A9,
//! A10, A11, A12, A13, A15, A16, A18. Out of scope (recorded open,
//! not built): A4, A14, A17, A19, A20, A21.
//!
//! Hard rules carried from the task: no real agent execution, no
//! model calls, no fake replies. A "run" is a queued job record, not
//! a live LLM call. No shared computer, no full access, no
//! unsandboxed shell: `run_shell` is refused by a seeded deny rule.
//! The policy gateway is fail-closed: no matching rule, or a broken
//! rule, means refuse, and the audit row is written BEFORE any
//! action (audit-before-action).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::phase13::RunnerId;
use crate::{Agent, MemoryStore};

/// First-mention handoff hop limit (regnull `MAX_BOT_HOPS`).
pub const MAX_BOT_HOPS: u32 = 20;
/// Routine schedule floor in minutes (CopilotKit guardrail).
pub const ROUTINE_MIN_MINUTES: u32 = 15;
/// Cap on enabled routines (CopilotKit guardrail).
pub const MAX_ENABLED_ROUTINES: usize = 20;
/// Consecutive failures after which a routine switches itself off.
pub const ROUTINE_MAX_FAILURES: u32 = 10;
/// Global cap on runs at a time (regnull concurrency cap).
pub const MAX_CONCURRENT_RUNS: usize = 4;
/// Risky tools: every one of these goes through the policy gateway.
pub const RISKY_TOOLS: [&str; 4] = ["send_mail", "publish_social", "send_transfer", "run_shell"];

/// SHA-256 hex of raw bytes (transfer manifest, A9).
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

fn hex_encode(digest: &[u8]) -> String {
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

// ---------------------------------------------------------------- A1

/// What kind of participant an actor is (regnull actor model).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActorKind {
    Human,
    Agent,
    External,
}

impl ActorKind {
    pub fn label(&self) -> &'static str {
        match self {
            ActorKind::Human => "Manusia",
            ActorKind::Agent => "Agent",
            ActorKind::External => "Eksternal",
        }
    }
}

/// One participant: a human member, a specialist agent, or an
/// external system. Members and agents are derived from the seed;
/// only external actors are stored (see `MemoryStore`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub id: String,
    pub kind: ActorKind,
    pub name: String,
    pub handle: String,
}

/// One persistent inbox item for an actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    pub id: String,
    pub actor_id: String,
    pub thread_id: String,
    pub text: String,
    pub kind: String,
    pub read: bool,
}

// ---------------------------------------------------------------- A2

/// Per-room handoff state: hop count plus a held handoff, if any.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomHandoff {
    pub room_id: String,
    pub hops: u32,
    pub held_from: Option<String>,
    pub held_to: Option<String>,
    pub held_text: Option<String>,
}

/// Outcome of a handoff request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandoffOutcome {
    Delivered,
    Held,
    BlockedHopLimit,
}

impl HandoffOutcome {
    pub fn label(&self) -> &'static str {
        match self {
            HandoffOutcome::Delivered => "Diserahkan",
            HandoffOutcome::Held => "Ditahan, target sibuk",
            HandoffOutcome::BlockedHopLimit => "Diblokir, hop maks 20",
        }
    }
}

// ---------------------------------------------------------------- A3

/// Who initiated a risky action (CopilotKit `initiator.*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InitiatorKind {
    Person,
    Routine,
    Agent,
}

impl InitiatorKind {
    pub fn label(&self) -> &'static str {
        match self {
            InitiatorKind::Person => "Orang",
            InitiatorKind::Routine => "Routine",
            InitiatorKind::Agent => "Agent",
        }
    }
}

/// A policy rule effect. Deny is evaluated before allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyEffect {
    Allow,
    Deny,
}

/// Outcome of a gateway evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PolicyDecision {
    Permitted,
    Refused,
    Failed,
}

impl PolicyDecision {
    pub fn label(&self) -> &'static str {
        match self {
            PolicyDecision::Permitted => "Diizinkan",
            PolicyDecision::Refused => "Ditolak",
            PolicyDecision::Failed => "Gagal (aturan rusak)",
        }
    }
}

/// One fail-closed policy rule. A rule matches when its tool matches
/// and every `Option` field it sets also matches (unset = any).
/// `pattern` is a command prefix; `project` scopes the rule to one
/// project. A rule with an empty `tool` is broken and refuses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyRule {
    pub id: String,
    pub name: String,
    pub tool: String,
    pub intent: Option<String>,
    pub agent: Option<String>,
    pub initiator: Option<InitiatorKind>,
    pub project: Option<String>,
    pub pattern: Option<String>,
    pub effect: PolicyEffect,
    /// True for an Always-allow rule created from Persetujuan (A5).
    pub always_allow: bool,
}

/// One audit row, written BEFORE the action it records.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyAudit {
    pub id: String,
    pub time: String,
    pub tool: String,
    pub intent: String,
    pub agent: String,
    pub initiator: InitiatorKind,
    pub command: String,
    pub decision: PolicyDecision,
    pub rule_id: Option<String>,
    pub reason: String,
}

/// Seed policy rules. Deny rules: a routine may never send mail,
/// publish social, or send a transfer; `run_shell` is refused for
/// everyone (no unsandboxed shell in Paws). Allow rules: a person
/// may do the same actions, and may create tasks.
pub fn seed_policy_rules() -> Vec<PolicyRule> {
    let deny = |id: &str, name: &str, tool: &str, initiator: Option<InitiatorKind>| PolicyRule {
        id: id.to_string(),
        name: name.to_string(),
        tool: tool.to_string(),
        intent: None,
        agent: None,
        initiator,
        project: None,
        pattern: None,
        effect: PolicyEffect::Deny,
        always_allow: false,
    };
    let allow = |id: &str, name: &str, tool: &str| PolicyRule {
        id: id.to_string(),
        name: name.to_string(),
        tool: tool.to_string(),
        intent: None,
        agent: None,
        initiator: Some(InitiatorKind::Person),
        project: None,
        pattern: None,
        effect: PolicyEffect::Allow,
        always_allow: false,
    };
    vec![
        deny(
            "pol1",
            "Routine dilarang kirim email",
            "send_mail",
            Some(InitiatorKind::Routine),
        ),
        deny(
            "pol2",
            "Routine dilarang publish sosial",
            "publish_social",
            Some(InitiatorKind::Routine),
        ),
        deny(
            "pol3",
            "Routine dilarang kirim transfer",
            "send_transfer",
            Some(InitiatorKind::Routine),
        ),
        deny("pol4", "Shell tanpa sandbox dilarang", "run_shell", None),
        allow("pol5", "Orang boleh kirim email", "send_mail"),
        allow("pol6", "Orang boleh publish sosial", "publish_social"),
        allow("pol7", "Orang boleh kirim transfer", "send_transfer"),
        allow("pol8", "Orang boleh buat task", "create_task"),
        allow("pol9", "Orang boleh baca (daftar)", "read_only"),
        // Phase 19 (pol11): a routine may create tasks, its only
        // action; the run then delegates through the normal path.
        // pol10 is the live A2A rule (`a2a_delegate`, initiator
        // Agent), inserted into the live database out-of-band, so
        // the seed skips that number on purpose. The Routine
        // denies pol1-pol3 above still refuse `send_mail` /
        // `publish_social` / `send_transfer` for routines, and
        // `run_shell` stays denied for everyone.
        PolicyRule {
            id: "pol11".to_string(),
            name: "Routine boleh buat task".to_string(),
            tool: "create_task".to_string(),
            intent: None,
            agent: None,
            initiator: Some(InitiatorKind::Routine),
            project: None,
            pattern: None,
            effect: PolicyEffect::Allow,
            always_allow: false,
        },
    ]
}

// ---------------------------------------------------------------- A6

/// FIFO queue state per agent (nightly).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueStatus {
    Queued,
    Running,
    Paused,
    Canceled,
    Done,
}

impl QueueStatus {
    pub fn label(&self) -> &'static str {
        match self {
            QueueStatus::Queued => "Menunggu",
            QueueStatus::Running => "Berjalan",
            QueueStatus::Paused => "Dijeda",
            QueueStatus::Canceled => "Dibatalkan",
            QueueStatus::Done => "Selesai",
        }
    }
}

/// One queued job for an agent. A queued job is a record, not a live
/// LLM call: nothing here executes an agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: String,
    pub agent: String,
    pub title: String,
    pub status: QueueStatus,
    pub created_at: String,
    /// Phase 13: which external runner this item is routed to
    /// (mus / hermes), or `None` for "first runner to claim".
    #[serde(default)]
    pub runner: Option<RunnerId>,
    /// Phase 13: the board task this item was delegated from, if
    /// any. The claim uses it to mark the task In Progress/Done
    /// and to find the room for the result message + progress card.
    #[serde(default)]
    pub task_id: Option<String>,
    /// Phase 16: the remote A2A agent (`ra<N>`) this item is
    /// delegated to, when the item is routed to the `a2a` runner.
    #[serde(default)]
    pub remote_agent: Option<String>,
}

// ---------------------------------------------------------------- A7

/// Single-owner state of a delegated task (nightly shared channel).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OwnerState {
    Active,
    Paused,
    Archived,
}

impl OwnerState {
    pub fn label(&self) -> &'static str {
        match self {
            OwnerState::Active => "Aktif",
            OwnerState::Paused => "Dijeda",
            OwnerState::Archived => "Diarsipkan",
        }
    }
}

/// The one accountable owner of a task at a time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskOwnership {
    pub task_id: String,
    pub owner: String,
    pub state: OwnerState,
}

// ---------------------------------------------------------------- A12

/// One per-thread todo, shown above the Room composer (regnull
/// `todo_write` / jccrump `todo_list`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadTodo {
    pub id: String,
    pub room_id: String,
    pub text: String,
    pub done: bool,
    pub created_by: String,
}

// ---------------------------------------------------------------- A10

/// A skill draft from skill-creator: it is only saved when Arya
/// presses the save button (CopilotKit). Unsaved drafts never
/// become skills.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDraft {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub saved: bool,
}

// ---------------------------------------------------------------- A11

/// One MCP tool in the registry: names only until loaded (regnull
/// deferred loading, `defer_mcp_tools` default on).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpTool {
    pub name: String,
    pub server: String,
    pub loaded: bool,
    pub schema: Option<String>,
    /// Phase 11 (A4): per-tool approval flag. A flagged tool
    /// called by anyone but a person is refused by the policy
    /// gateway. Write tools are flagged in the seed; read tools
    /// are not.
    #[serde(default)]
    pub requires_approval: bool,
}

/// Which MCP tools one agent has loaded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpLoad {
    pub agent: String,
    pub tool: String,
}

/// Seed MCP registry: names only, nothing loaded, no schemas yet.
/// Phase 11 (A4): the two write tools are flagged
/// approval-required; the read tools are not.
pub fn seed_mcp_tools() -> Vec<McpTool> {
    [
        ("linear.list_issues", "linear", false),
        ("linear.create_issue", "linear", true),
        ("notion.search", "notion", false),
        ("notion.create_page", "notion", true),
        ("github.list_prs", "github", false),
        ("github.read_file", "github", false),
        ("drive.search", "drive", false),
        ("drive.read_file", "drive", false),
    ]
    .iter()
    .map(|(name, server, requires_approval)| McpTool {
        name: name.to_string(),
        server: server.to_string(),
        loaded: false,
        schema: None,
        requires_approval: *requires_approval,
    })
    .collect()
}

// ---------------------------------------------------------------- A15

/// One step in a live progress card (Marvin ⬜ to 🔄 to ✅).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressStepState {
    Pending,
    InProgress,
    Done,
}

impl ProgressStepState {
    pub fn label(&self) -> &'static str {
        match self {
            ProgressStepState::Pending => "Menunggu",
            ProgressStepState::InProgress => "Berjalan",
            ProgressStepState::Done => "Selesai",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressStep {
    pub label: String,
    pub state: ProgressStepState,
}

/// Run state of a progress card. Interrupt keeps the full context
/// (steps + context text) so resume continues where it stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgressState {
    Running,
    Paused,
    Interrupted,
    Done,
}

impl ProgressState {
    pub fn label(&self) -> &'static str {
        match self {
            ProgressState::Running => "Berjalan",
            ProgressState::Paused => "Dijeda",
            ProgressState::Interrupted => "Diinterupsi",
            ProgressState::Done => "Selesai",
        }
    }
}

/// A live progress card for one agent run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressCard {
    pub id: String,
    pub agent: String,
    pub room_id: String,
    pub title: String,
    pub steps: Vec<ProgressStep>,
    pub state: ProgressState,
    /// Full context, preserved across interrupt/resume.
    pub context: String,
}

// ---------------------------------------------------------------- A16

/// Three command layers (larksuite/cli).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommandLayer {
    Shortcut,
    Api,
    Raw,
}

impl CommandLayer {
    pub fn label(&self) -> &'static str {
        match self {
            CommandLayer::Shortcut => "Shortcut",
            CommandLayer::Api => "API",
            CommandLayer::Raw => "Raw",
        }
    }
}

/// One command definition. `dry_run` on the definition means it
/// only ever previews.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDef {
    pub id: String,
    pub name: String,
    pub layer: CommandLayer,
    pub command: String,
    pub dry_run: bool,
    pub domain: String,
    pub skill_pack: String,
}

/// Structured JSON envelope `{ok, data, meta}` (larksuite/cli).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandResult {
    pub ok: bool,
    pub data: String,
    pub meta: String,
}

/// Seed commands plus their per-domain SKILL.md packs.
pub fn seed_commands() -> Vec<CommandDef> {
    vec![
        CommandDef {
            id: "cmd1".to_string(),
            name: "task.list".to_string(),
            layer: CommandLayer::Api,
            command: "tasks.list".to_string(),
            dry_run: false,
            domain: "tasks".to_string(),
            skill_pack: "tasks/SKILL.md".to_string(),
        },
        CommandDef {
            id: "cmd2".to_string(),
            name: "task.create".to_string(),
            layer: CommandLayer::Shortcut,
            command: "task.create".to_string(),
            dry_run: false,
            domain: "tasks".to_string(),
            skill_pack: "tasks/SKILL.md".to_string(),
        },
        CommandDef {
            id: "cmd3".to_string(),
            name: "room.summary".to_string(),
            layer: CommandLayer::Shortcut,
            command: "room.summary".to_string(),
            dry_run: true,
            domain: "rooms".to_string(),
            skill_pack: "rooms/SKILL.md".to_string(),
        },
    ]
}

// ---------------------------------------------------------------- A13

/// Activity event kinds (regnull "why is this thread not
/// progressing?").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActivityKind {
    Delivery,
    Queueing,
    Pickup,
    RunStatus,
    Settlement,
    Handoff,
}

impl ActivityKind {
    pub fn label(&self) -> &'static str {
        match self {
            ActivityKind::Delivery => "Terkirim",
            ActivityKind::Queueing => "Diantrekan",
            ActivityKind::Pickup => "Diambil",
            ActivityKind::RunStatus => "Status run",
            ActivityKind::Settlement => "Selesai",
            ActivityKind::Handoff => "Serah terima",
        }
    }
}

/// One activity log row, queryable per thread, bot, or run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityEvent {
    pub id: String,
    pub thread_id: String,
    pub actor: String,
    pub kind: ActivityKind,
    pub text: String,
    pub time: String,
    pub run_id: Option<String>,
}

// ---------------------------------------------------------------- A9

/// Transfer manifest (nightly `.openbot-transfer.json`): ownership,
/// recipients, size, SHA-256. Computed on send/receive, verified on
/// receipt; a mismatch fails the transfer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferManifest {
    pub owner: String,
    pub recipients: Vec<String>,
    pub size_bytes: u64,
    pub sha256: String,
}

// ---------------------------------------------------------------- A18

/// Three-layer bot definition (Larkway): runtime, identity, repo
/// instructions. `Computer` in the profile is the shared VPS
/// folder + tools, explicitly NOT one computer per agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDefinition {
    pub agent_id: String,
    pub runtime: String,
    pub workspace_path: String,
    /// Phase 10: editable capabilities (default: the seed agent's
    /// responsibilities). Stored per agent; empty in old rows.
    #[serde(default)]
    pub capabilities: Vec<String>,
    pub tools: Vec<String>,
    pub pose: String,
    pub colour: String,
    pub instructions: String,
    pub repo_instructions: String,
}

/// Default 3-layer definition built from the seed agent. Stored
/// definitions override this; nothing is stored until Arya edits it.
pub fn default_agent_definition(agent: &Agent) -> AgentDefinition {
    let pose = match agent.id {
        "task-agent" => "blob-teal",
        "research-agent" => "blob-cyan",
        "code-agent" => "blob-green",
        "knowledge-agent" => "blob-orange",
        "pm-agent" => "blob-pink",
        "qa-agent" => "blob-black",
        _ => "blob-teal",
    };
    AgentDefinition {
        agent_id: agent.id.to_string(),
        runtime: "VPS bersama Meow Labs (runtime.yaml)".to_string(),
        workspace_path: format!("/home/meowlabs/paws/agents/{}", agent.id),
        capabilities: agent
            .responsibilities
            .iter()
            .map(|t| t.to_string())
            .collect(),
        tools: agent.tools.iter().map(|t| t.to_string()).collect(),
        pose: pose.to_string(),
        colour: agent.color.to_string(),
        instructions: format!(
            "Instruksi {}: {}. Kerjakan hanya yang didelegasikan, jangan ambil tugas sendiri.",
            agent.name, agent.specialty
        ),
        repo_instructions: "Lihat AGENTS.md proyek: ikuti aturan repo, jangan comot kode berlisensi lain, jangan merge tanpa CI hijau dan review."
            .to_string(),
    }
}

// ---------------------------------------------------------------- helpers

/// Numeric suffix of an id like `pol12` after `pol`, else 0.
fn id_suffix(id: &str, prefix: &str) -> u32 {
    id.strip_prefix(prefix)
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(0)
}

/// Clamp a stored counter so it never re-issues an id that already
/// exists in a snapshot loaded from an older shape.
pub fn clamp_counter(counter: u32, ids: &[String], prefix: &str) -> u32 {
    let max = ids
        .iter()
        .map(|id| id_suffix(id, prefix))
        .max()
        .unwrap_or(0);
    counter.max(max + 1).max(1)
}

// ---------------------------------------------------------------- MemoryStore helpers

impl MemoryStore {
    /// Next id for a Phase 09 collection, skipping ids already in use.
    pub(crate) fn p9_id(&self, prefix: &str, counter: u32, existing: &[String]) -> (String, u32) {
        let mut n = counter.max(1);
        loop {
            let id = format!("{prefix}{n}");
            if !existing.iter().any(|e| e == &id) {
                return (id, n + 1);
            }
            n += 1;
        }
    }

    /// Is this agent busy with a run right now (running queue item
    /// or running progress card)? One run at a time per agent.
    pub fn agent_busy(&self, agent: &str) -> bool {
        self.queue_items
            .iter()
            .any(|q| q.agent == agent && q.status == QueueStatus::Running)
            || self
                .progress_cards
                .iter()
                .any(|p| p.agent == agent && matches!(p.state, ProgressState::Running))
    }

    /// Running runs across all agents (queue + progress cards).
    pub fn running_run_count(&self) -> usize {
        self.queue_items
            .iter()
            .filter(|q| q.status == QueueStatus::Running)
            .count()
            + self
                .progress_cards
                .iter()
                .filter(|p| p.state == ProgressState::Running)
                .count()
    }

    /// All actors: human members, specialist agents, external actors.
    pub fn all_actors(&self) -> Vec<Actor> {
        let mut out: Vec<Actor> = Vec::new();
        for m in &self.members {
            out.push(Actor {
                id: m.id.to_string(),
                kind: if m.role == "Founder" {
                    ActorKind::Human
                } else {
                    ActorKind::Agent
                },
                name: m.name.to_string(),
                handle: format!("@{}", m.name.to_lowercase().replace(' ', "")),
            });
        }
        for a in &self.agents {
            out.push(Actor {
                id: a.id.to_string(),
                kind: ActorKind::Agent,
                name: a.name.to_string(),
                handle: format!("@{}", a.name.to_lowercase().replace(' ', "")),
            });
        }
        out.extend(self.external_actors.clone());
        out
    }

    /// Does a rule match this evaluation? Unset fields match anything.
    pub(crate) fn rule_matches(
        rule: &PolicyRule,
        tool: &str,
        intent: Option<&str>,
        agent: &str,
        initiator: InitiatorKind,
        command: &str,
        project: Option<&str>,
    ) -> bool {
        if rule.tool != tool {
            return false;
        }
        if let Some(want) = &rule.intent {
            if Some(want.as_str()) != intent {
                return false;
            }
        }
        if let Some(want) = &rule.agent {
            if want != agent {
                return false;
            }
        }
        if let Some(want) = rule.initiator {
            if want != initiator {
                return false;
            }
        }
        if let Some(want) = &rule.project {
            if Some(want.as_str()) != project {
                return false;
            }
        }
        if let Some(prefix) = &rule.pattern {
            if !command.starts_with(prefix.as_str()) {
                return false;
            }
        }
        true
    }
}

/// Outcome of a routine firing check (A8). `Run` means the routine
/// may run; it does not execute anything by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoutineFire {
    Run,
    SkippedBusy,
    SkippedUnavailable,
    Disabled,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkspaceStore;

    #[test]
    fn phase09_policy_gateway_fail_closed_and_initiator_aware() {
        let mut store = MemoryStore::new();
        // Routine-initiated send_mail is refused by seeded pol1.
        let d = store.evaluate_and_audit(
            "send_mail",
            None,
            "Research Agent",
            InitiatorKind::Routine,
            "kirim email ringkasan ke 3 prospek",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        // The same action from a person is permitted by pol5.
        let d = store.evaluate_and_audit(
            "send_mail",
            None,
            "Arya",
            InitiatorKind::Person,
            "kirim email ringkasan ke 3 prospek",
            None,
        );
        assert_eq!(d, PolicyDecision::Permitted);
        // Unknown tool: no rule at all, fail-closed.
        let (d, rule) = store.evaluate_policy(
            "pay_invoice",
            None,
            "Arya",
            InitiatorKind::Person,
            "bayar",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        assert!(rule.is_none());
        // run_shell is denied for everyone.
        let d = store.evaluate_and_audit(
            "run_shell",
            None,
            "Arya",
            InitiatorKind::Person,
            "rm -rf /",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        // Audit-before-action: one row per evaluation, in order.
        let audit = store.policy_audit();
        assert_eq!(audit.len(), 3);
        assert_eq!(audit[0].decision, PolicyDecision::Refused);
        assert_eq!(audit[0].rule_id.as_deref(), Some("pol1"));
        assert_eq!(audit[1].decision, PolicyDecision::Permitted);
        assert_eq!(audit[1].rule_id.as_deref(), Some("pol5"));
        // A broken rule (empty tool) fails rather than opens.
        store.add_policy_rule("rusak", "", PolicyEffect::Allow, None, None, None);
        let (d, _) = store.evaluate_policy(
            "send_mail",
            None,
            "Arya",
            InitiatorKind::Person,
            "kirim",
            None,
        );
        assert_eq!(d, PolicyDecision::Failed);
    }

    #[test]
    fn phase09_always_allow_deny_still_wins() {
        let mut store = MemoryStore::new();
        // Always-allow for a person pattern...
        store.set_always_allow("send_mail", "kirim laporan", "paws-rewrite");
        let (d, _) = store.evaluate_policy(
            "send_mail",
            None,
            "Arya",
            InitiatorKind::Person,
            "kirim laporan mingguan",
            Some("paws-rewrite"),
        );
        assert_eq!(d, PolicyDecision::Permitted);
        // ...but the routine deny still wins for a routine.
        let (d, _) = store.evaluate_policy(
            "send_mail",
            None,
            "Research Agent",
            InitiatorKind::Routine,
            "kirim laporan mingguan",
            Some("paws-rewrite"),
        );
        assert_eq!(d, PolicyDecision::Refused);
        // Project scoping: an always-allow for a tool with no
        // blanket allow rule permits only in its project.
        store.set_always_allow("delete_task", "hapus draf", "paws-rewrite");
        let (d, _) = store.evaluate_policy(
            "delete_task",
            None,
            "Arya",
            InitiatorKind::Person,
            "hapus draf lama",
            Some("paws-rewrite"),
        );
        assert_eq!(d, PolicyDecision::Permitted);
        let (d, _) = store.evaluate_policy(
            "delete_task",
            None,
            "Arya",
            InitiatorKind::Person,
            "hapus draf lama",
            Some("waras-fase-4"),
        );
        assert_eq!(d, PolicyDecision::Refused);
    }

    #[test]
    fn phase09_handoff_hop_limit_and_held() {
        let mut store = MemoryStore::new();
        // Target busy: start a run for Research Agent, handoff held.
        let run = store.start_progress(
            "Research Agent",
            "paws-rewrite",
            "Riset",
            vec!["Langkah 1".to_string()],
            "konteks riset",
        );
        assert!(run.is_some());
        let out = store.request_handoff(
            "paws-rewrite",
            "Task Agent",
            "Research Agent",
            "lanjutkan riset",
        );
        assert_eq!(out, HandoffOutcome::Held);
        let held = store.handoff_for_room("paws-rewrite").unwrap();
        assert_eq!(held.held_to.as_deref(), Some("Research Agent"));
        assert_eq!(held.hops, 0);
        // Free the target (interrupt the run), release the held one.
        assert!(store.interrupt_progress(&run.unwrap()));
        assert!(store.release_held_handoff("paws-rewrite"));
        assert_eq!(store.handoff_for_room("paws-rewrite").unwrap().hops, 1);
        // Hop limit: 19 more deliveries reach 20, the next blocks.
        for _ in 0..19 {
            let out = store.request_handoff("paws-rewrite", "Arya", "Task Agent", "x");
            assert_eq!(out, HandoffOutcome::Delivered);
        }
        assert_eq!(store.handoff_for_room("paws-rewrite").unwrap().hops, 20);
        let out = store.request_handoff("paws-rewrite", "Arya", "Task Agent", "x");
        assert_eq!(out, HandoffOutcome::BlockedHopLimit);
        // A human message resets the hop count.
        store.add_message("paws-rewrite", "Arya", "Lanjut.", None);
        assert_eq!(store.handoff_for_room("paws-rewrite").unwrap().hops, 0);
    }

    #[test]
    fn phase09_fifo_queue_pause_resume_cancel_and_one_run() {
        let mut store = MemoryStore::new();
        let q1 = store.enqueue("Task Agent", "Tugas satu");
        let q2 = store.enqueue("Task Agent", "Tugas dua");
        assert_eq!(store.queue_for_agent("Task Agent").len(), 2);
        // Pause then resume the first item.
        assert!(store.pause_queue_item(&q1));
        assert!(store.resume_queue_item(&q1));
        // Start it: one run at a time, the second cannot start.
        let started = store.start_next_queued("Task Agent");
        assert_eq!(started.as_deref(), Some(q1.as_str()));
        assert!(store.start_next_queued("Task Agent").is_none());
        // Cancel the second while the first runs.
        assert!(store.cancel_queue_item(&q2));
        assert_eq!(
            store
                .queue_for_agent("Task Agent")
                .into_iter()
                .find(|q| q.id == q2)
                .unwrap()
                .status,
            QueueStatus::Canceled
        );
        // Delegate enqueues instead of pretending instant execution.
        let task = store.add_task("paws-rewrite", "Tugas delegasi");
        assert!(store.delegate_task(&task, "Code Agent"));
        assert_eq!(store.queue_for_agent("Code Agent").len(), 1);
        assert_eq!(
            store.task_owner(&task).unwrap().owner,
            "Code Agent".to_string()
        );
    }

    #[test]
    fn phase09_single_owner_stop_resume_reassign_archive() {
        let mut store = MemoryStore::new();
        let task = store.add_task("paws-rewrite", "Tugas pemilik");
        assert!(store.delegate_task(&task, "Task Agent"));
        assert!(store.stop_task(&task));
        assert_eq!(store.task_owner(&task).unwrap().state, OwnerState::Paused);
        assert!(store.resume_task(&task));
        assert!(store.reassign_task(&task, "QA Agent"));
        assert_eq!(store.task_owner(&task).unwrap().owner, "QA Agent");
        assert_eq!(store.task(&task).unwrap().assignee, "QA Agent");
        assert!(store.archive_task(&task));
        assert_eq!(store.task_owner(&task).unwrap().state, OwnerState::Archived);
        assert!(!store.reassign_task("tidak-ada", "QA Agent"));
    }

    #[test]
    fn phase09_routine_guardrails_floor_cap_auto_off() {
        let mut store = MemoryStore::new();
        // Floor: shorter than 15 minutes is rejected.
        assert!(store
            .add_routine("Terlalu cepat", "Task Agent", 10)
            .is_err());
        let first = store.add_routine("Pas", "Task Agent", 15).unwrap();
        // Cap: 20 enabled routines, then enabling one more is refused.
        for i in 0..19 {
            let id = store
                .add_routine(&format!("Extra {i}"), "Task Agent", 15)
                .unwrap();
            assert!(store.set_routine_enabled(&id, true));
        }
        // 1 + 19 = 20 enabled now; one more fails.
        let extra = store.add_routine("Satu lagi", "Task Agent", 15).unwrap();
        assert!(!store.set_routine_enabled(&extra, true));
        // Auto-off after 10 consecutive failures, with a log entry.
        for _ in 0..9 {
            assert!(store.record_routine_failure(&first, "timeout"));
        }
        assert!(
            store
                .routines()
                .into_iter()
                .find(|r| r.id == first)
                .unwrap()
                .enabled
        );
        assert!(store.record_routine_failure(&first, "timeout"));
        let r1 = store
            .routines()
            .into_iter()
            .find(|r| r.id == first)
            .unwrap();
        assert!(!r1.enabled);
        assert_eq!(r1.failure_count, 10);
        assert!(store
            .activity_events()
            .iter()
            .any(|e| e.text.contains("dimatikan otomatis")));
        // A success resets the counter.
        let second = store.routines()[1].id.clone();
        assert!(store.record_routine_success(&second));
        assert_eq!(
            store
                .routines()
                .into_iter()
                .find(|r| r.id == second)
                .unwrap()
                .failure_count,
            0
        );
        // A routine never interrupts a running turn. Free one slot
        // first: the cap is full (20 enabled) after the loop above,
        // so a new routine would be created disabled.
        let spare = store.routines()[1].id.clone();
        assert!(store.set_routine_enabled(&spare, false));
        let _run = store.start_progress(
            "Knowledge Agent",
            "room-1",
            "Ringkasan",
            vec!["A".to_string()],
            "",
        );
        assert_eq!(store.routine_fire(&first), RoutineFire::Disabled);
        let ka_routine = store
            .add_routine("Ringkasan", "Knowledge Agent", 60)
            .unwrap();
        assert_eq!(store.routine_fire(&ka_routine), RoutineFire::SkippedBusy);
        // Research Agent is free, so its routine runs.
        let ra_routine = store.add_routine("Riset", "Research Agent", 60).unwrap();
        assert_eq!(store.routine_fire(&ra_routine), RoutineFire::Run);
    }

    #[test]
    fn phase09_thread_todo_and_activity_log() {
        let mut store = MemoryStore::new();
        let id = store.add_thread_todo("paws-rewrite", "Cek PR #42", "Arya");
        assert_eq!(store.thread_todos("paws-rewrite").len(), 1);
        assert!(store.toggle_thread_todo(&id));
        assert!(store.thread_todos("paws-rewrite")[0].done);
        // Activity is queryable per thread, bot, and run.
        let run = store.start_progress(
            "Task Agent",
            "paws-rewrite",
            "Kerja",
            vec!["A".to_string()],
            "ctx",
        );
        let run = run.unwrap();
        let by_thread = store.activity_for_thread("paws-rewrite");
        assert!(!by_thread.is_empty());
        assert!(store
            .activity_for_agent("Task Agent")
            .iter()
            .any(|e| e.run_id.as_deref() == Some(run.as_str())));
        assert_eq!(store.activity_for_run(&run).len(), 1);
    }

    #[test]
    fn phase09_skill_version_guard_and_draft_save_button() {
        let mut store = MemoryStore::new();
        let sid = store.add_skill("Ringkasan PDF", "Knowledge Agent");
        assert_eq!(
            store
                .agent_skills()
                .into_iter()
                .find(|s| s.id == sid)
                .unwrap()
                .version,
            1
        );
        // Stale version is refused.
        let err = store
            .revise_skill(&sid, 99, "Ringkasan PDF v2")
            .unwrap_err();
        assert!(err.contains("tidak cocok"), "{err}");
        assert_eq!(
            store
                .agent_skills()
                .into_iter()
                .find(|s| s.id == sid)
                .unwrap()
                .version,
            1
        );
        // Correct version revises and keeps the old copy.
        assert!(store.revise_skill(&sid, 1, "Ringkasan PDF v2").is_ok());
        let s1 = store
            .agent_skills()
            .into_iter()
            .find(|s| s.id == sid)
            .unwrap();
        assert_eq!(s1.version, 2);
        assert_eq!(store.skill_revisions(&sid).len(), 1);
        assert_eq!(store.skill_revisions(&sid)[0].version, 1);
        // Updating the library does not silently update the installed
        // copy: installing the old revision restores v1.
        assert!(store.install_skill_revision(&sid, 1));
        assert_eq!(
            store
                .agent_skills()
                .into_iter()
                .find(|s| s.id == sid)
                .unwrap()
                .version,
            1
        );
        // A draft is not a skill until Arya presses save.
        let draft = store.create_skill_draft("Skill draf", "Task Agent");
        assert_eq!(store.skill_drafts().len(), 1);
        assert!(store.agent_skills().iter().all(|s| s.id != draft));
        assert!(store.save_skill_draft(&draft));
        assert!(store.agent_skills().iter().any(|s| s.id == draft));
        assert!(!store.save_skill_draft(&draft));
    }

    #[test]
    fn phase09_deferred_mcp_loading() {
        let mut store = MemoryStore::new();
        assert!(store.mcp_tools().iter().all(|t| !t.loaded));
        let loaded = store.load_mcp_tools_for_agent("Research Agent", "linear");
        assert_eq!(loaded, vec!["linear.list_issues", "linear.create_issue"]);
        assert_eq!(
            store.loaded_mcp_tools("Research Agent"),
            vec!["linear.list_issues", "linear.create_issue"]
        );
        // The other agent loaded nothing; loading again is a no-op.
        assert!(store.loaded_mcp_tools("Task Agent").is_empty());
        assert_eq!(
            store.load_mcp_tools_for_agent("Research Agent", "linear"),
            vec!["linear.list_issues", "linear.create_issue"]
        );
        assert_eq!(store.loaded_mcp_tools("Research Agent").len(), 2);
        assert!(store
            .mcp_tools()
            .iter()
            .find(|t| t.name == "linear.list_issues")
            .unwrap()
            .schema
            .is_some());
    }

    #[test]
    fn phase09_progress_card_interrupt_resume_keeps_context() {
        let mut store = MemoryStore::new();
        let id = store
            .start_progress(
                "Task Agent",
                "paws-rewrite",
                "Kerja panjang",
                vec!["Satu".to_string(), "Dua".to_string(), "Tiga".to_string()],
                "konteks penuh, jangan hilang",
            )
            .unwrap();
        assert!(store.advance_progress(&id));
        assert!(store.interrupt_progress(&id));
        let card = store.progress_for_room("paws-rewrite")[0].clone();
        assert_eq!(card.state, ProgressState::Interrupted);
        assert_eq!(card.context, "konteks penuh, jangan hilang");
        assert_eq!(card.steps[0].state, ProgressStepState::Done);
        assert_eq!(card.steps[1].state, ProgressStepState::InProgress);
        // Resume continues where it stopped, steps preserved.
        assert!(store.resume_progress(&id));
        assert!(store.advance_progress(&id));
        assert!(store.advance_progress(&id));
        assert_eq!(
            store.progress_for_room("paws-rewrite")[0].state,
            ProgressState::Done
        );
        // One run at a time per agent, global cap enforced.
        let _a = store.start_progress("Task Agent", "paws-rewrite", "A", vec!["x".into()], "");
        assert!(store
            .start_progress("Task Agent", "paws-rewrite", "B", vec!["x".into()], "")
            .is_none());
    }

    #[test]
    fn phase09_three_layer_commands_envelope_and_dry_run() {
        let mut store = MemoryStore::new();
        assert_eq!(store.commands().len(), 3);
        // Dry-run previews, never executes.
        let before = store.tasks().len();
        let out = store.run_command(
            "cmd2",
            true,
            "{\"title\": \"X\", \"project\": \"paws-rewrite\"}",
        );
        assert!(out.ok);
        assert!(out.data.contains("Pratinjau"));
        assert_eq!(store.tasks().len(), before);
        // Real run goes through the policy gateway and creates.
        let out = store.run_command(
            "cmd2",
            false,
            "{\"title\": \"Tugas perintah\", \"project\": \"paws-rewrite\"}",
        );
        assert!(out.ok, "{}", out.data);
        assert_eq!(store.tasks().len(), before + 1);
        assert!(out.meta.contains("task.create"));
        // list returns real store data in the envelope.
        let out = store.run_command("cmd1", false, "{}");
        assert!(out.ok);
        assert!(out.data.contains("task"));
    }

    #[test]
    fn phase09_transfer_manifest_verify_real() {
        let mut store = MemoryStore::new();
        let bytes = b"laporan fase 09\n";
        let digest = sha256_hex(bytes);
        // Known SHA-256 of b"laporan fase 09\n" is computed here, not
        // hardcoded: the check below is self-consistency plus length.
        assert_eq!(digest.len(), 64);
        assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
        let id = store.record_received_file_with_manifest(
            "laporan-p9.txt",
            bytes.len() as u64,
            &digest,
            "Arya",
            vec!["Task Agent".to_string()],
        );
        assert!(!id.is_empty());
        let manifest = store.transfer_manifest(&id).unwrap();
        assert_eq!(manifest.sha256, digest);
        assert_eq!(manifest.owner, "Arya");
        assert_eq!(
            store.transfer(&id).unwrap().status,
            crate::TransferStatus::Received
        );
        // A wrong checksum fails the transfer and logs it.
        let bad = store.record_received_file_with_manifest(
            "laporan-p9-bad.txt",
            bytes.len() as u64,
            &digest,
            "Arya",
            vec![],
        );
        assert!(!bad.is_empty());
        // verify with a different digest than the manifest's.
        assert!(!store.verify_transfer_manifest(&bad, &"0".repeat(64)));
        assert_eq!(
            store.transfer(&bad).unwrap().status,
            crate::TransferStatus::Failed
        );
        // Snapshot JSON carries the manifest.
        let json = serde_json::to_string(&store.snapshot()).unwrap();
        assert!(json.contains(&digest), "manifest missing from snapshot");
        let restored = MemoryStore::from_snapshot(serde_json::from_str(&json).unwrap());
        assert_eq!(restored.transfer_manifest(&id).unwrap().sha256, digest);
    }

    #[test]
    fn phase09_actor_inbox_and_definition_three_layers() {
        let mut store = MemoryStore::new();
        let actors = store.actors();
        assert!(actors
            .iter()
            .any(|a| a.name == "Arya" && a.kind == ActorKind::Human));
        assert!(actors
            .iter()
            .any(|a| a.name == "Task Agent" && a.kind == ActorKind::Agent));
        let ext = store.add_external_actor("CI Bot", "@ci");
        assert_eq!(store.external_actors().len(), 1);
        store.post_to_inbox(&ext, "paws-rewrite", "Build hijau.", "message");
        assert_eq!(store.inbox_count(&ext), 1);
        assert_eq!(store.inbox_for_actor(&ext).len(), 1);
        // 3-layer definition: runtime, identity, repo instructions.
        let def = store.agent_definition("research-agent");
        assert!(def.runtime.contains("VPS bersama"));
        assert_eq!(def.pose, "blob-cyan");
        assert!(def.workspace_path.contains("research-agent"));
        assert!(def.repo_instructions.contains("AGENTS.md"));
        assert!(store.update_agent_definition(
            "research-agent",
            "VPS bersama Meow Labs (runtime.yaml)",
            "/home/meowlabs/paws/agents/research-agent",
            "Riset dulu, jawab kemudian.",
            "Lihat AGENTS.md proyek."
        ));
        assert_eq!(
            store.agent_definition("research-agent").instructions,
            "Riset dulu, jawab kemudian."
        );
    }

    #[test]
    fn phase09_snapshot_round_trip_keeps_new_collections() {
        let mut store = MemoryStore::new();
        store.enqueue("QA Agent", "Uji rilis");
        store.add_thread_todo("paws-rewrite", "Cek PR", "Arya");
        store.start_progress("QA Agent", "paws-rewrite", "Uji", vec!["A".into()], "ctx");
        let json = serde_json::to_string(&store.snapshot()).unwrap();
        let restored = MemoryStore::from_snapshot(serde_json::from_str(&json).unwrap());
        assert_eq!(restored.queue_for_agent("QA Agent").len(), 1);
        assert_eq!(restored.thread_todos("paws-rewrite").len(), 1);
        assert_eq!(restored.progress_for_room("paws-rewrite").len(), 1);
        assert_eq!(restored.policy_rules().len(), 10);
        assert_eq!(restored.mcp_tools().len(), 8);
        assert_eq!(restored.commands().len(), 3);
        assert_eq!(restored.thread_todos("paws-rewrite")[0].text, "Cek PR");
    }
}
