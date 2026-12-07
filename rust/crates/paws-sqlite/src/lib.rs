//! SQLite store for Paws, Phase 05.
//!
//! `SqliteStore` implements the same `WorkspaceStore` trait as
//! `MemoryStore`, so the frontend and every test keep working
//! unchanged. It is a write-through cache: reads and all mutation
//! logic run against an in-memory `MemoryStore` (identical semantics,
//! including generated notifications, id counters, search ranking,
//! and backlinks), and every mutation then persists the whole
//! workspace to SQLite in one transaction. The workspace is small
//! (tens of rows per table), so whole-state persistence is cheaper
//! than per-entity change tracking and cannot drift out of sync
//! with the in-memory state.
//!
//! Schema: migrations `001`-`008` follow the BSD proposal
//! (`../docs/BSD.md`) adapted to SQLite; `009` adds the auth tables
//! (`users`, `sessions`). Document bodies live in the `documents`
//! table (BSD open question 16, answered for this phase: the DB
//! column is the source of truth, no file sync yet). Activity has
//! no table: the app derives the activity stream from tasks,
//! messages, and approvals, exactly as Phases 02-04 did.
//!
//! `SqliteStore` owns a single-threaded Tokio runtime and calls
//! `block_on` on it, because the `WorkspaceStore` trait is
//! synchronous while sqlx is async. Call it from outside a Tokio
//! runtime context (plain threads, `spawn_blocking`, tests). Calling
//! it from inside an async task panics: Tokio refuses to
//! `block_on` from within a runtime.
//!
//! A failed persist is a loud failure, not a silent one: the
//! mutation panics with the sqlx error instead of pretending the
//! data is saved. For a single-user local app that is strictly
//! safer than losing a task or a message quietly.

use std::path::{Path, PathBuf};

use paws_core::{
    A2aDirection, A2aTask, ActivityEvent, ActivityKind, Actor, ActorKind, Agent, AgentConnection,
    AgentConnectionKind, AgentConnectionStatus, AgentDefinition, AgentDto, AgentPermission,
    AgentSkill, AgentStatus, AgentThread, AgentThreadStatus, Approval, ApprovalMode,
    ChatIntentKind, ChatIntentRecord, ChatIntentStatus, ChatProcessOutcome, ClaimError,
    ClaimReceipt, CommandDef, CommandLayer, CommandResult, Delegation, Document, EmailMessage,
    ExternalAgent, ExternalAgentId, ExternalAgentStatus, HandoffOutcome, InboxItem,
    InitiatorKind, McpLoad, McpTool, Member, MemberDto,
    MemoryEntry, MemoryStore, Message, Notification, NotificationDto, NotificationKind,
    NotificationTarget, OwnerState, PolicyAudit, PolicyDecision, PolicyEffect, PolicyRule,
    Presence, Priority, ProgressCard, ProgressState, ProgressStep, ProgressStepState, Project,
    PulledFile, QueueItem, QueueStatus, RemoteAgent, ReportError, ReportOutcome, RiskLevel, Room,
    RoomHandoff, Routine, RoutineFire, RoutineRunOutcome, RunnerApprovalRequest, RunnerClaim,
    RunnerId, RunnerProgressError, RunnerRun, RunnerRunStatus, RunnerState, RunnerStateView,
    RunnerStatus, SeedCleanup, SkillDraft, SkillStatus, Snapshot, SocialPost, SocialPostStatus,
    Task, TaskOwnership, TaskStatus, ThreadHandoff, ThreadTodo, ThreadTurn, Transfer,
    TransferDirection, TransferManifest, TransferStatus, TurnStatus, WorkspaceSettings,
    WorkspaceStore, SNAPSHOT_VERSION,
};
use sqlx::{
    sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions},
    Row,
};
use tokio::runtime::Runtime;

/// The SQLite store. Open with [`SqliteStore::open`]; on an empty
/// database it starts from the same empty `MemoryStore::new()`
/// (Phase 10: system definitions only, no sample user content),
/// so the app looks identical on first boot.
pub struct SqliteStore {
    inner: MemoryStore,
    pool: SqlitePool,
    rt: Runtime,
    path: PathBuf,
}

fn bool_to_int(b: bool) -> i64 {
    i64::from(b)
}

fn row_bool(row: &sqlx::sqlite::SqliteRow, col: &str) -> bool {
    row.try_get::<i64, _>(col).unwrap_or(0) != 0
}

fn presence_from(s: &str) -> Presence {
    match s {
        "Online" => Presence::Online,
        "Working" => Presence::Working,
        "Away" => Presence::Away,
        _ => Presence::Offline,
    }
}

fn presence_str(p: Presence) -> &'static str {
    match p {
        Presence::Online => "Online",
        Presence::Working => "Working",
        Presence::Away => "Away",
        Presence::Offline => "Offline",
    }
}

fn agent_status_from(s: &str) -> AgentStatus {
    match s {
        "Active" => AgentStatus::Active,
        _ => AgentStatus::Idle,
    }
}

fn agent_status_str(s: AgentStatus) -> &'static str {
    match s {
        AgentStatus::Active => "Active",
        AgentStatus::Idle => "Idle",
    }
}

fn agent_connection_status_str(s: AgentConnectionStatus) -> &'static str {
    match s {
        AgentConnectionStatus::Connected => "Connected",
        AgentConnectionStatus::Working => "Working",
        AgentConnectionStatus::Idle => "Idle",
        AgentConnectionStatus::NotLoggedIn => "NotLoggedIn",
        AgentConnectionStatus::Unknown => "Unknown",
    }
}

fn agent_thread_status_str(s: AgentThreadStatus) -> &'static str {
    match s {
        AgentThreadStatus::Active => "Active",
        AgentThreadStatus::Done => "Done",
        AgentThreadStatus::Archived => "Archived",
    }
}

fn turn_status_str(s: TurnStatus) -> &'static str {
    match s {
        TurnStatus::PendingReview => "PendingReview",
        TurnStatus::Approved => "Approved",
        TurnStatus::Rejected => "Rejected",
    }
}

fn task_status_from(s: &str) -> TaskStatus {
    match s {
        "Todo" => TaskStatus::Todo,
        "InProgress" => TaskStatus::InProgress,
        "Review" => TaskStatus::Review,
        _ => TaskStatus::Done,
    }
}

fn task_status_str(s: TaskStatus) -> &'static str {
    match s {
        TaskStatus::Todo => "Todo",
        TaskStatus::InProgress => "InProgress",
        TaskStatus::Review => "Review",
        TaskStatus::Done => "Done",
    }
}

fn priority_from(s: &str) -> Priority {
    match s {
        "Low" => Priority::Low,
        "High" => Priority::High,
        "Urgent" => Priority::Urgent,
        _ => Priority::Medium,
    }
}

fn priority_str(p: Priority) -> &'static str {
    match p {
        Priority::Low => "Low",
        Priority::Medium => "Medium",
        Priority::High => "High",
        Priority::Urgent => "Urgent",
    }
}

fn risk_from(s: &str) -> RiskLevel {
    match s {
        "Low" => RiskLevel::Low,
        "High" => RiskLevel::High,
        _ => RiskLevel::Medium,
    }
}

fn risk_str(r: RiskLevel) -> &'static str {
    match r {
        RiskLevel::Low => "Low",
        RiskLevel::Medium => "Medium",
        RiskLevel::High => "High",
    }
}

fn approval_status_from(s: &str) -> paws_core::ApprovalStatus {
    match s {
        "Approved" => paws_core::ApprovalStatus::Approved,
        "Rejected" => paws_core::ApprovalStatus::Rejected,
        _ => paws_core::ApprovalStatus::Pending,
    }
}

fn approval_status_str(s: paws_core::ApprovalStatus) -> &'static str {
    match s {
        paws_core::ApprovalStatus::Pending => "Pending",
        paws_core::ApprovalStatus::Approved => "Approved",
        paws_core::ApprovalStatus::Rejected => "Rejected",
    }
}

fn skill_status_from(s: &str) -> SkillStatus {
    match s {
        "Tested" => SkillStatus::Tested,
        _ => SkillStatus::New,
    }
}

fn skill_status_str(s: SkillStatus) -> &'static str {
    match s {
        SkillStatus::Tested => "Tested",
        SkillStatus::New => "New",
    }
}

fn notification_kind_from(s: &str) -> NotificationKind {
    match s {
        "Mention" => NotificationKind::Mention,
        "TaskAssigned" => NotificationKind::TaskAssigned,
        "TaskCompleted" => NotificationKind::TaskCompleted,
        "TaskMoved" => NotificationKind::TaskMoved,
        "NewMail" => NotificationKind::NewMail,
        "SocialPublished" => NotificationKind::SocialPublished,
        "TransferReceived" => NotificationKind::TransferReceived,
        "TransferSent" => NotificationKind::TransferSent,
        _ => NotificationKind::RoomInvite,
    }
}

fn notification_kind_str(k: NotificationKind) -> &'static str {
    match k {
        NotificationKind::Mention => "Mention",
        NotificationKind::TaskAssigned => "TaskAssigned",
        NotificationKind::TaskCompleted => "TaskCompleted",
        NotificationKind::TaskMoved => "TaskMoved",
        NotificationKind::RoomInvite => "RoomInvite",
        NotificationKind::NewMail => "NewMail",
        NotificationKind::SocialPublished => "SocialPublished",
        NotificationKind::TransferReceived => "TransferReceived",
        NotificationKind::TransferSent => "TransferSent",
    }
}

/// Phase 07: Sebarin draft status, stored as its variant name.
/// Unknown values read back as `Draft`: a draft that cannot be
/// placed is waiting for approval, never silently published.
fn social_status_from(s: &str) -> SocialPostStatus {
    match s {
        "Approved" => SocialPostStatus::Approved,
        "Scheduled" => SocialPostStatus::Scheduled,
        "Published" => SocialPostStatus::Published,
        "Partial" => SocialPostStatus::Partial,
        "Failed" => SocialPostStatus::Failed,
        "Canceled" => SocialPostStatus::Canceled,
        "Rejected" => SocialPostStatus::Rejected,
        _ => SocialPostStatus::Draft,
    }
}

fn social_status_str(s: SocialPostStatus) -> &'static str {
    match s {
        SocialPostStatus::Draft => "Draft",
        SocialPostStatus::Approved => "Approved",
        SocialPostStatus::Scheduled => "Scheduled",
        SocialPostStatus::Published => "Published",
        SocialPostStatus::Partial => "Partial",
        SocialPostStatus::Failed => "Failed",
        SocialPostStatus::Canceled => "Canceled",
        SocialPostStatus::Rejected => "Rejected",
    }
}

/// Phase 08: Zapsend transfer status, stored as its variant
/// name. Unknown values read back as `Draft`: a transfer that
/// cannot be placed is waiting for approval, never silently
/// sent.
fn transfer_status_from(s: &str) -> TransferStatus {
    match s {
        "Approved" => TransferStatus::Approved,
        "Sent" => TransferStatus::Sent,
        "Failed" => TransferStatus::Failed,
        "Canceled" => TransferStatus::Canceled,
        "Rejected" => TransferStatus::Rejected,
        "Received" => TransferStatus::Received,
        _ => TransferStatus::Draft,
    }
}

fn transfer_status_str(s: TransferStatus) -> &'static str {
    match s {
        TransferStatus::Draft => "Draft",
        TransferStatus::Approved => "Approved",
        TransferStatus::Sent => "Sent",
        TransferStatus::Failed => "Failed",
        TransferStatus::Canceled => "Canceled",
        TransferStatus::Rejected => "Rejected",
        TransferStatus::Received => "Received",
    }
}

fn transfer_direction_from(s: &str) -> TransferDirection {
    match s {
        "Receive" => TransferDirection::Receive,
        _ => TransferDirection::Send,
    }
}

fn transfer_direction_str(d: TransferDirection) -> &'static str {
    match d {
        TransferDirection::Send => "Send",
        TransferDirection::Receive => "Receive",
    }
}

fn initiator_from(s: &str) -> InitiatorKind {
    match s {
        "Routine" => InitiatorKind::Routine,
        "Agent" => InitiatorKind::Agent,
        _ => InitiatorKind::Person,
    }
}

fn initiator_str(i: InitiatorKind) -> &'static str {
    match i {
        InitiatorKind::Person => "Person",
        InitiatorKind::Routine => "Routine",
        InitiatorKind::Agent => "Agent",
    }
}

fn policy_effect_from(s: &str) -> PolicyEffect {
    match s {
        "Deny" => PolicyEffect::Deny,
        _ => PolicyEffect::Allow,
    }
}

fn policy_effect_str(e: PolicyEffect) -> &'static str {
    match e {
        PolicyEffect::Allow => "Allow",
        PolicyEffect::Deny => "Deny",
    }
}

fn policy_decision_from(s: &str) -> PolicyDecision {
    match s {
        "Permitted" => PolicyDecision::Permitted,
        "Failed" => PolicyDecision::Failed,
        _ => PolicyDecision::Refused,
    }
}

fn policy_decision_str(d: PolicyDecision) -> &'static str {
    match d {
        PolicyDecision::Permitted => "Permitted",
        PolicyDecision::Refused => "Refused",
        PolicyDecision::Failed => "Failed",
    }
}

fn queue_status_from(s: &str) -> QueueStatus {
    match s {
        "Running" => QueueStatus::Running,
        "Paused" => QueueStatus::Paused,
        "Canceled" => QueueStatus::Canceled,
        "Done" => QueueStatus::Done,
        _ => QueueStatus::Queued,
    }
}

fn queue_status_str(q: QueueStatus) -> &'static str {
    match q {
        QueueStatus::Queued => "Queued",
        QueueStatus::Running => "Running",
        QueueStatus::Paused => "Paused",
        QueueStatus::Canceled => "Canceled",
        QueueStatus::Done => "Done",
    }
}

/// Phase 13: runner run status from its stored label. Unknown
/// labels read as Failed, never as Completed: a run must never
/// look finished on a corrupt row.
fn runner_run_status_from(s: &str) -> RunnerRunStatus {
    match s {
        "Completed" => RunnerRunStatus::Completed,
        "Running" => RunnerRunStatus::Running,
        _ => RunnerRunStatus::Failed,
    }
}

fn runner_run_status_str(s: RunnerRunStatus) -> &'static str {
    match s {
        RunnerRunStatus::Running => "Running",
        RunnerRunStatus::Completed => "Completed",
        RunnerRunStatus::Failed => "Failed",
    }
}

fn runner_status_from(s: &str) -> RunnerStatus {
    match s {
        "Active" => RunnerStatus::Active,
        _ => RunnerStatus::Idle,
    }
}

fn runner_status_str(s: RunnerStatus) -> &'static str {
    match s {
        RunnerStatus::Active => "Active",
        RunnerStatus::Idle => "Idle",
    }
}

fn owner_state_from(s: &str) -> OwnerState {
    match s {
        "Paused" => OwnerState::Paused,
        "Archived" => OwnerState::Archived,
        _ => OwnerState::Active,
    }
}

fn owner_state_str(o: OwnerState) -> &'static str {
    match o {
        OwnerState::Active => "Active",
        OwnerState::Paused => "Paused",
        OwnerState::Archived => "Archived",
    }
}

fn progress_state_from(s: &str) -> ProgressState {
    match s {
        "Paused" => ProgressState::Paused,
        "Interrupted" => ProgressState::Interrupted,
        "Done" => ProgressState::Done,
        _ => ProgressState::Running,
    }
}

fn progress_state_str(p: ProgressState) -> &'static str {
    match p {
        ProgressState::Running => "Running",
        ProgressState::Paused => "Paused",
        ProgressState::Interrupted => "Interrupted",
        ProgressState::Done => "Done",
    }
}

fn progress_step_state_from(s: &str) -> ProgressStepState {
    match s {
        "InProgress" => ProgressStepState::InProgress,
        "Done" => ProgressStepState::Done,
        _ => ProgressStepState::Pending,
    }
}

fn progress_step_state_str(p: ProgressStepState) -> &'static str {
    match p {
        ProgressStepState::Pending => "Pending",
        ProgressStepState::InProgress => "InProgress",
        ProgressStepState::Done => "Done",
    }
}

fn activity_kind_from(s: &str) -> ActivityKind {
    match s {
        "Queueing" => ActivityKind::Queueing,
        "Pickup" => ActivityKind::Pickup,
        "RunStatus" => ActivityKind::RunStatus,
        "Settlement" => ActivityKind::Settlement,
        "Handoff" => ActivityKind::Handoff,
        _ => ActivityKind::Delivery,
    }
}

fn activity_kind_str(k: ActivityKind) -> &'static str {
    match k {
        ActivityKind::Delivery => "Delivery",
        ActivityKind::Queueing => "Queueing",
        ActivityKind::Pickup => "Pickup",
        ActivityKind::RunStatus => "RunStatus",
        ActivityKind::Settlement => "Settlement",
        ActivityKind::Handoff => "Handoff",
    }
}

fn command_layer_from(s: &str) -> CommandLayer {
    match s {
        "Api" => CommandLayer::Api,
        "Raw" => CommandLayer::Raw,
        _ => CommandLayer::Shortcut,
    }
}

fn command_layer_str(l: CommandLayer) -> &'static str {
    match l {
        CommandLayer::Shortcut => "Shortcut",
        CommandLayer::Api => "Api",
        CommandLayer::Raw => "Raw",
    }
}

fn actor_kind_from(s: &str) -> ActorKind {
    match s {
        "Agent" => ActorKind::Agent,
        "External" => ActorKind::External,
        _ => ActorKind::Human,
    }
}

fn actor_kind_str(k: ActorKind) -> &'static str {
    match k {
        ActorKind::Human => "Human",
        ActorKind::Agent => "Agent",
        ActorKind::External => "External",
    }
}

/// The id counters, stored in `meta` so a reopened store hands out
/// the same next ids as before the restart.
const COUNTER_KEYS: [&str; 27] = [
    "next_task_num",
    "next_message_num",
    "next_comment_num",
    "next_checklist_num",
    "next_document_num",
    "next_project_num",
    "next_room_num",
    "next_notification_num",
    "next_delegation_num",
    "next_social_num",
    "next_transfer_num",
    "next_policy_num",
    "next_audit_num",
    "next_queue_num",
    "next_todo_num",
    "next_draft_num",
    "next_progress_num",
    "next_command_num",
    "next_activity_num",
    "next_actor_num",
    "next_inbox_num",
    "next_mail_num",
    "next_run_num",
    "next_a2a_num",
    "next_remote_agent_num",
    "next_thread_num",
    "next_external_agent_num",
];

impl SqliteStore {
    /// Open (creating parent directories and the file) and apply
    /// migrations `001`-`022`. An empty database starts from
    /// `MemoryStore::new()` (Phase 10: empty, system definitions
    /// only); a non-empty one is loaded.
    pub fn open(path: &Path) -> Result<Self, sqlx::Error> {
        let path = path.to_path_buf();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    sqlx::Error::Io(std::io::Error::new(
                        e.kind(),
                        format!("creating DB dir {}: {e}", parent.display()),
                    ))
                })?;
            }
        }
        let rt = Runtime::new()?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let pool = rt.block_on(async {
            let pool = SqlitePoolOptions::new()
                .max_connections(1)
                .connect_with(options)
                .await?;
            sqlx::migrate!("./migrations").run(&pool).await?;
            Ok::<SqlitePool, sqlx::Error>(pool)
        })?;
        let mut store = Self {
            inner: MemoryStore::new(),
            pool,
            rt,
            path,
        };
        let seeded = store.load_or_seed()?;
        if seeded {
            store.persist();
        }
        Ok(store)
    }

    /// The database file this store is backed by.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A handle to the same pool, for the server auth tables
    /// (`users`, `sessions` live in migration 009).
    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// The whole workspace as a `Snapshot` (server sync).
    pub fn snapshot(&self) -> Snapshot {
        self.inner.snapshot()
    }

    /// Replace all state with a snapshot and persist it. This is
    /// the server `/api/state` write path: the browser owns the
    /// in-memory store and pushes whole snapshots.
    ///
    /// Phase 14.1: merge the server-created collections first
    /// (see `Snapshot::merge_server_created`): a tab that loaded
    /// before the chat watcher / a runner wrote a record must
    /// not delete that record with its next push. The merge is
    /// idempotent, so calling it here as well as in
    /// `ServerStore::replace` is safe.
    ///
    /// Persist FIRST, then swap the in-memory store: if the write
    /// fails (e.g. a duplicate id), the panic leaves memory and
    /// SQLite still in agreement on the old snapshot, so the next
    /// push can succeed. Swapping first wedged the server: memory
    /// held the bad snapshot, SQLite the old one, and every later
    /// persist failed on the same bad rows (found 21 Nov 2026 by
    /// a duplicate-id curl probe; server2.log showed two panics
    /// and every later POST 500).
    pub fn replace_snapshot(&mut self, snap: Snapshot) {
        let merged = Snapshot::merge_server_created(&self.inner.snapshot(), snap);
        self.rt
            .block_on(persist_snapshot(&self.pool, &merged))
            .expect("SqliteStore persist failed: the snapshot could not be written to SQLite");
        self.inner = MemoryStore::from_snapshot(merged);
    }

    /// Returns `true` when the database was empty and got seeded.
    fn load_or_seed(&mut self) -> Result<bool, sqlx::Error> {
        let snap = self.rt.block_on(load_snapshot(&self.pool))?;
        match snap {
            Some(snap) => {
                self.inner = MemoryStore::from_snapshot(snap);
                Ok(false)
            }
            None => Ok(true),
        }
    }

    /// Persist the whole in-memory state in one transaction. Loud
    /// on failure (see the module docs): a failed write panics
    /// instead of silently dropping the user's data.
    fn persist(&self) {
        let snap = self.inner.snapshot();
        self.rt.block_on(persist_snapshot(&self.pool, &snap)).expect(
            "SqliteStore persist failed: the workspace mutation was applied in memory but could not be written to SQLite",
        );
    }
}

/// Load the workspace from the database. `None` when the database
/// is empty (no members yet): the caller seeds instead.
async fn load_snapshot(pool: &SqlitePool) -> Result<Option<Snapshot>, sqlx::Error> {
    let member_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM members")
        .fetch_one(pool)
        .await?;
    if member_count == 0 {
        return Ok(None);
    }
    let mut counters = [0u32; COUNTER_KEYS.len()];
    for (i, key) in COUNTER_KEYS.iter().enumerate() {
        let value: Option<String> = sqlx::query_scalar("SELECT value FROM meta WHERE key = ?")
            .bind(key)
            .fetch_optional(pool)
            .await?;
        counters[i] = value.and_then(|v| v.parse().ok()).unwrap_or(0);
    }

    let members: Vec<MemberDto> =
        sqlx::query("SELECT id, name, role, color, presence FROM members ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| MemberDto {
                id: r.get("id"),
                name: r.get("name"),
                role: r.get("role"),
                color: r.get("color"),
                presence: presence_from(&r.get::<String, _>("presence")),
            })
            .collect();

    let agents: Vec<AgentDto> = sqlx::query(
        "SELECT id, name, specialty, color, status, responsibilities_json, tools_json, current_task, progress FROM agents ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| {
        let responsibilities: [String; 3] =
            serde_json::from_str(&r.get::<String, _>("responsibilities_json"))
                .unwrap_or_default();
        let tools: Vec<String> =
            serde_json::from_str(&r.get::<String, _>("tools_json")).unwrap_or_default();
        AgentDto {
            id: r.get("id"),
            name: r.get("name"),
            specialty: r.get("specialty"),
            color: r.get("color"),
            status: agent_status_from(&r.get::<String, _>("status")),
            responsibilities,
            tools,
            current_task: r.get("current_task"),
            progress: r.try_get::<Option<i64>, _>("progress").ok().flatten().map(|v| v as u8),
        }
    })
    .collect();

    let projects: Vec<Project> = sqlx::query(
        "SELECT id, name, owner, status, progress, todo, done, rooms FROM projects ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Project {
        id: r.get("id"),
        name: r.get("name"),
        owner: r.get("owner"),
        status: r.get("status"),
        progress: r.get::<i64, _>("progress") as u8,
        todo: r.get::<i64, _>("todo") as u32,
        done: r.get::<i64, _>("done") as u32,
        rooms: r.get::<i64, _>("rooms") as u32,
    })
    .collect();

    let rooms: Vec<Room> = sqlx::query("SELECT id, project_id, name FROM rooms ORDER BY rowid")
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| Room {
            id: r.get("id"),
            project_id: r.get("project_id"),
            name: r.get("name"),
        })
        .collect();

    let mut tasks: Vec<Task> = Vec::new();
    for r in sqlx::query(
        "SELECT id, project_id, title, tag, assignee, status, due, description, priority, related_doc, related_room, related_email FROM tasks ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    {
        let id: String = r.get("id");
        let checklist = sqlx::query(
            "SELECT item_id, text, done FROM task_checklist_items WHERE task_id = ? ORDER BY position",
        )
        .bind(&id)
        .fetch_all(pool)
        .await?
        .iter()
        .map(|c| paws_core::ChecklistItem {
            id: c.get("item_id"),
            text: c.get("text"),
            done: row_bool(c, "done"),
        })
        .collect();
        let comments = sqlx::query(
            "SELECT comment_id, author, text, time, created_at FROM task_comments WHERE task_id = ? ORDER BY position",
        )
        .bind(&id)
        .fetch_all(pool)
        .await?
        .iter()
        .map(|c| paws_core::TaskComment {
            id: c.get("comment_id"),
            author: c.get("author"),
            text: c.get("text"),
            time: c.get("time"),
            // Rows written before migration 028 have no
            // `created_at` (DEFAULT 0): 0 means "unknown", never
            // a backfilled guess.
            created_at: c.try_get::<i64, _>("created_at").unwrap_or(0),
        })
        .collect();
        tasks.push(Task {
            id,
            project_id: r.get("project_id"),
            title: r.get("title"),
            tag: r.get("tag"),
            assignee: r.get("assignee"),
            status: task_status_from(&r.get::<String, _>("status")),
            due: r.get("due"),
            description: r.get("description"),
            priority: priority_from(&r.get::<String, _>("priority")),
            checklist,
            comments,
            related_doc: r.try_get::<Option<String>, _>("related_doc").ok().flatten(),
            related_room: r.try_get::<Option<String>, _>("related_room").ok().flatten(),
            related_email: r.try_get::<Option<String>, _>("related_email").ok().flatten(),
        });
    }

    let messages: Vec<Message> = sqlx::query(
        "SELECT id, room_id, sender, sender_color, is_agent, text, time, created_at, reply_to, pinned, saved FROM messages ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Message {
        id: r.get("id"),
        room_id: r.get("room_id"),
        sender: r.get("sender"),
        sender_color: r.get("sender_color"),
        is_agent: row_bool(r, "is_agent"),
        text: r.get("text"),
        time: r.get("time"),
        // Rows written before migration 028 have no `created_at`
        // (DEFAULT 0): 0 means "unknown", never a backfilled guess.
        created_at: r.try_get::<i64, _>("created_at").unwrap_or(0),
        reply_to: r.try_get::<Option<String>, _>("reply_to").ok().flatten(),
        pinned: row_bool(r, "pinned"),
        saved: row_bool(r, "saved"),
    })
    .collect();

    let documents: Vec<Document> = sqlx::query(
        "SELECT id, project_id, title, owner, updated, status, tag, body FROM documents ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Document {
        id: r.get("id"),
        project_id: r.get("project_id"),
        title: r.get("title"),
        owner: r.get("owner"),
        updated: r.get("updated"),
        status: r.get("status"),
        tag: r.get("tag"),
        body: r.get("body"),
    })
    .collect();

    let notifications: Vec<NotificationDto> = sqlx::query(
        "SELECT id, kind, title, body, target_json, read, grp FROM notifications ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| NotificationDto {
        id: r.get("id"),
        kind: notification_kind_from(&r.get::<String, _>("kind")),
        title: r.get("title"),
        body: r.get("body"),
        target: serde_json::from_str(&r.get::<String, _>("target_json"))
            .unwrap_or(NotificationTarget::Page("/".to_string())),
        read: row_bool(r, "read"),
        group: r.get("grp"),
    })
    .collect();

    let approvals: Vec<Approval> = sqlx::query(
        "SELECT id, agent, time, title, reason, risk, status, decided, command FROM approvals ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Approval {
        id: r.get("id"),
        agent: r.get("agent"),
        time: r.get("time"),
        title: r.get("title"),
        reason: r.get("reason"),
        risk: risk_from(&r.get::<String, _>("risk")),
        status: approval_status_from(&r.get::<String, _>("status")),
        decided: r.get("decided"),
        command: r.get("command"),
    })
    .collect();

    let routines: Vec<Routine> = sqlx::query(
        "SELECT id, name, description, agent, initials, schedule, last_run, next_run, enabled, schedule_minutes, failure_count, last_failure, diagnosis, next_due_epoch FROM routines ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Routine {
        id: r.get("id"),
        name: r.get("name"),
        description: r.get("description"),
        agent: r.get("agent"),
        initials: r.get("initials"),
        schedule: r.get("schedule"),
        last_run: r.get("last_run"),
        next_run: r.get("next_run"),
        enabled: row_bool(r, "enabled"),
        schedule_minutes: r.get::<i64, _>("schedule_minutes") as u32,
        failure_count: r.get::<i64, _>("failure_count") as u32,
        last_failure: r.try_get::<Option<String>, _>("last_failure").ok().flatten(),
        diagnosis: r.try_get::<Option<String>, _>("diagnosis").ok().flatten(),
        // Phase 19: `try_get` so a database that predates
        // migration 021 still loads (its rows get `None`, and
        // the watcher initialises them on the first tick).
        next_due_epoch: r.try_get::<Option<i64>, _>("next_due_epoch").ok().flatten(),
    })
    .collect();

    let skills: Vec<AgentSkill> = sqlx::query(
        "SELECT id, name, agent, learned_from, used_count, status, version FROM agent_skills ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| AgentSkill {
        id: r.get("id"),
        name: r.get("name"),
        agent: r.get("agent"),
        learned_from: r.get("learned_from"),
        used_count: r.get::<i64, _>("used_count") as u32,
        status: skill_status_from(&r.get::<String, _>("status")),
        version: r.get::<i64, _>("version") as u32,
    })
    .collect();

    let memories: Vec<MemoryEntry> =
        sqlx::query("SELECT id, text, source, reviewed FROM memories ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| MemoryEntry {
                id: r.get("id"),
                text: r.get("text"),
                source: r.get("source"),
                reviewed: row_bool(r, "reviewed"),
            })
            .collect();

    let permissions: Vec<AgentPermission> = sqlx::query(
        "SELECT agent_id, move_todo, prioritize, send_without_approval, delete_task FROM agent_permissions ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| AgentPermission {
        agent_id: r.get("agent_id"),
        move_todo: row_bool(r, "move_todo"),
        prioritize: row_bool(r, "prioritize"),
        send_without_approval: row_bool(r, "send_without_approval"),
        delete_task: row_bool(r, "delete_task"),
    })
    .collect();

    let delegations: Vec<Delegation> =
        sqlx::query("SELECT id, agent, task_title, time, result FROM delegations ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| Delegation {
                id: r.get("id"),
                agent: r.get("agent"),
                task_title: r.get("task_title"),
                time: r.get("time"),
                result: r.get("result"),
            })
            .collect();

    // Phase 06: IRIS message metadata only, never bodies.
    let emails: Vec<EmailMessage> = sqlx::query(
        "SELECT id, mailbox_id, from_addr, to_json, subject, preview, received_at, is_read, is_draft, has_attachment, size_bytes, is_starred, labels_json, thread_id FROM emails ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| EmailMessage {
        id: r.get("id"),
        mailbox_id: r.get("mailbox_id"),
        from: r.get("from_addr"),
        to: serde_json::from_str(&r.get::<String, _>("to_json")).unwrap_or_default(),
        subject: r.get("subject"),
        preview: r.get("preview"),
        received_at: r.get("received_at"),
        is_read: row_bool(r, "is_read"),
        is_draft: row_bool(r, "is_draft"),
        has_attachment: row_bool(r, "has_attachment"),
        size_bytes: r.get::<i64, _>("size_bytes") as u64,
        is_starred: row_bool(r, "is_starred"),
        labels: serde_json::from_str(&r.get::<String, _>("labels_json")).unwrap_or_default(),
        thread_id: r.try_get::<Option<String>, _>("thread_id").ok().flatten(),
    })
    .collect();

    // Phase 07: Sebarin social drafts. No API key or account
    // token is stored: only Paws-side data plus the Sebarin post
    // id.
    let social_posts: Vec<SocialPost> = sqlx::query(
        "SELECT id, content, account_ids_json, platforms_json, scheduled_at, sebarin_post_id, status, error, approval_id, created_at FROM social_posts ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| SocialPost {
        id: r.get("id"),
        content: r.get("content"),
        account_ids: serde_json::from_str(&r.get::<String, _>("account_ids_json"))
            .unwrap_or_default(),
        platforms: serde_json::from_str(&r.get::<String, _>("platforms_json"))
            .unwrap_or_default(),
        scheduled_at: r.try_get::<Option<String>, _>("scheduled_at").ok().flatten(),
        sebarin_post_id: r.try_get::<Option<String>, _>("sebarin_post_id").ok().flatten(),
        status: social_status_from(&r.get::<String, _>("status")),
        error: r.try_get::<Option<String>, _>("error").ok().flatten(),
        approval_id: r.get("approval_id"),
        created_at: r.get("created_at"),
    })
    .collect();

    // Phase 08: Zapsend file transfers. No PIN, fingerprint, or
    // host secret is stored: only Paws-side data.
    let transfers: Vec<Transfer> = sqlx::query(
        "SELECT id, file_name, size_bytes, direction, target_host, status, error, approval_id, created_at, received_at, manifest_json, pull_filter FROM transfers ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| Transfer {
        id: r.get("id"),
        file_name: r.get("file_name"),
        size_bytes: r
            .try_get::<Option<i64>, _>("size_bytes")
            .ok()
            .flatten()
            .map(|n| n as u64),
        direction: transfer_direction_from(&r.get::<String, _>("direction")),
        target_host: r.try_get::<Option<String>, _>("target_host").ok().flatten(),
        status: transfer_status_from(&r.get::<String, _>("status")),
        error: r.try_get::<Option<String>, _>("error").ok().flatten(),
        approval_id: r.get("approval_id"),
        created_at: r.get("created_at"),
        received_at: r.try_get::<Option<String>, _>("received_at").ok().flatten(),
        manifest: r
            .try_get::<Option<String>, _>("manifest_json")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok()),
        pull_filter: r.try_get::<Option<String>, _>("pull_filter").ok().flatten(),
    })
    .collect();

    // Phase 09: Lark / OpenBot collections.
    let external_actors: Vec<Actor> =
        sqlx::query("SELECT id, kind, name, handle FROM external_actors ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| Actor {
                id: r.get("id"),
                kind: actor_kind_from(&r.get::<String, _>("kind")),
                name: r.get("name"),
                handle: r.get("handle"),
            })
            .collect();

    let inbox_items: Vec<InboxItem> = sqlx::query(
        "SELECT id, actor_id, thread_id, text, kind, read FROM inbox_items ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| InboxItem {
        id: r.get("id"),
        actor_id: r.get("actor_id"),
        thread_id: r.get("thread_id"),
        text: r.get("text"),
        kind: r.get("kind"),
        read: row_bool(r, "read"),
    })
    .collect();

    let handoffs: Vec<RoomHandoff> = sqlx::query(
        "SELECT room_id, hops, held_from, held_to, held_text FROM room_handoffs ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| RoomHandoff {
        room_id: r.get("room_id"),
        hops: r.get::<i64, _>("hops") as u32,
        held_from: r.try_get::<Option<String>, _>("held_from").ok().flatten(),
        held_to: r.try_get::<Option<String>, _>("held_to").ok().flatten(),
        held_text: r.try_get::<Option<String>, _>("held_text").ok().flatten(),
    })
    .collect();

    let policy_rules: Vec<PolicyRule> = sqlx::query(
        "SELECT id, name, tool, intent, agent, initiator, project, pattern, effect, always_allow FROM policy_rules ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| PolicyRule {
        id: r.get("id"),
        name: r.get("name"),
        tool: r.get("tool"),
        intent: r.try_get::<Option<String>, _>("intent").ok().flatten(),
        agent: r.try_get::<Option<String>, _>("agent").ok().flatten(),
        initiator: r
            .try_get::<Option<String>, _>("initiator")
            .ok()
            .flatten()
            .map(|v| initiator_from(&v)),
        project: r.try_get::<Option<String>, _>("project").ok().flatten(),
        pattern: r.try_get::<Option<String>, _>("pattern").ok().flatten(),
        effect: policy_effect_from(&r.get::<String, _>("effect")),
        always_allow: row_bool(r, "always_allow"),
    })
    .collect();

    let policy_audit: Vec<PolicyAudit> = sqlx::query(
        "SELECT id, time, tool, intent, agent, initiator, command, decision, rule_id, reason FROM policy_audit ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| PolicyAudit {
        id: r.get("id"),
        time: r.get("time"),
        tool: r.get("tool"),
        intent: r.get("intent"),
        agent: r.get("agent"),
        initiator: initiator_from(&r.get::<String, _>("initiator")),
        command: r.get("command"),
        decision: policy_decision_from(&r.get::<String, _>("decision")),
        rule_id: r.try_get::<Option<String>, _>("rule_id").ok().flatten(),
        reason: r.get("reason"),
    })
    .collect();

    let queue_items: Vec<QueueItem> = sqlx::query(
        "SELECT id, agent, title, status, created_at, runner, task_id, remote_agent FROM queue_items ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| QueueItem {
        id: r.get("id"),
        agent: r.get("agent"),
        title: r.get("title"),
        status: queue_status_from(&r.get::<String, _>("status")),
        created_at: r.get("created_at"),
        runner: r
            .try_get::<Option<String>, _>("runner")
            .ok()
            .flatten()
            .and_then(|s| RunnerId::parse(&s)),
        task_id: r.try_get::<Option<String>, _>("task_id").ok().flatten(),
        remote_agent: r
            .try_get::<Option<String>, _>("remote_agent")
            .ok()
            .flatten(),
    })
    .collect();

    let task_owners: Vec<TaskOwnership> =
        sqlx::query("SELECT task_id, owner, state FROM task_owners ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| TaskOwnership {
                task_id: r.get("task_id"),
                owner: r.get("owner"),
                state: owner_state_from(&r.get::<String, _>("state")),
            })
            .collect();

    let thread_todos: Vec<ThreadTodo> =
        sqlx::query("SELECT id, room_id, text, done, created_by FROM thread_todos ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| ThreadTodo {
                id: r.get("id"),
                room_id: r.get("room_id"),
                text: r.get("text"),
                done: row_bool(r, "done"),
                created_by: r.get("created_by"),
            })
            .collect();

    let skill_drafts: Vec<SkillDraft> =
        sqlx::query("SELECT id, name, agent, saved FROM skill_drafts ORDER BY rowid")
            .fetch_all(pool)
            .await?
            .iter()
            .map(|r| SkillDraft {
                id: r.get("id"),
                name: r.get("name"),
                agent: r.get("agent"),
                saved: row_bool(r, "saved"),
            })
            .collect();

    let skill_revisions: Vec<AgentSkill> = sqlx::query(
        "SELECT id, name, agent, learned_from, used_count, status, version FROM skill_revisions ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| AgentSkill {
        id: r.get("id"),
        name: r.get("name"),
        agent: r.get("agent"),
        learned_from: r.get("learned_from"),
        used_count: r.get::<i64, _>("used_count") as u32,
        status: skill_status_from(&r.get::<String, _>("status")),
        version: r.get::<i64, _>("version") as u32,
    })
    .collect();

    let mcp_tools: Vec<McpTool> = sqlx::query(
        "SELECT name, server, loaded, schema_json, requires_approval FROM mcp_tools ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| McpTool {
        name: r.get("name"),
        server: r.get("server"),
        loaded: row_bool(r, "loaded"),
        schema: r.try_get::<Option<String>, _>("schema_json").ok().flatten(),
        requires_approval: row_bool(r, "requires_approval"),
    })
    .collect();

    let mcp_loads: Vec<McpLoad> = sqlx::query("SELECT agent, tool FROM mcp_loads ORDER BY rowid")
        .fetch_all(pool)
        .await?
        .iter()
        .map(|r| McpLoad {
            agent: r.get("agent"),
            tool: r.get("tool"),
        })
        .collect();

    let progress_cards: Vec<ProgressCard> = sqlx::query(
        "SELECT id, agent, room_id, title, steps_json, state, context FROM progress_cards ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| {
        let steps: Vec<(String, String)> =
            serde_json::from_str(&r.get::<String, _>("steps_json")).unwrap_or_default();
        ProgressCard {
            id: r.get("id"),
            agent: r.get("agent"),
            room_id: r.get("room_id"),
            title: r.get("title"),
            steps: steps
                .into_iter()
                .map(|(label, state)| ProgressStep {
                    label,
                    state: progress_step_state_from(&state),
                })
                .collect(),
            state: progress_state_from(&r.get::<String, _>("state")),
            context: r.get("context"),
        }
    })
    .collect();

    let commands: Vec<CommandDef> = sqlx::query(
        "SELECT id, name, layer, command, dry_run, domain, skill_pack FROM commands ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| CommandDef {
        id: r.get("id"),
        name: r.get("name"),
        layer: command_layer_from(&r.get::<String, _>("layer")),
        command: r.get("command"),
        dry_run: row_bool(r, "dry_run"),
        domain: r.get("domain"),
        skill_pack: r.get("skill_pack"),
    })
    .collect();

    let activity_events: Vec<ActivityEvent> = sqlx::query(
        "SELECT id, thread_id, actor, kind, text, time, run_id FROM activity_events ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| ActivityEvent {
        id: r.get("id"),
        thread_id: r.get("thread_id"),
        actor: r.get("actor"),
        kind: activity_kind_from(&r.get::<String, _>("kind")),
        text: r.get("text"),
        time: r.get("time"),
        run_id: r.try_get::<Option<String>, _>("run_id").ok().flatten(),
    })
    .collect();

    let agent_definitions: Vec<AgentDefinition> = sqlx::query(
        "SELECT agent_id, runtime, workspace_path, tools_json, pose, colour, instructions, repo_instructions, capabilities_json FROM agent_definitions ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| AgentDefinition {
        agent_id: r.get("agent_id"),
        runtime: r.get("runtime"),
        workspace_path: r.get("workspace_path"),
        tools: serde_json::from_str(&r.get::<String, _>("tools_json")).unwrap_or_default(),
        pose: r.get("pose"),
        colour: r.get("colour"),
        instructions: r.get("instructions"),
        repo_instructions: r.get("repo_instructions"),
        capabilities: r
            .try_get::<String, _>("capabilities_json")
            .ok()
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default(),
    })
    .collect();

    // Phase 13: runner claims, runs, and heartbeat state. A
    // database written before Phase 13 has no rows here (the
    // migration creates the tables empty); a claim that was live
    // when the server died reloads with its old lease, so the
    // reaper frees it on the next claim/queue read instead of
    // holding the item forever.
    let runner_claims: Vec<RunnerClaim> = sqlx::query(
        "SELECT queue_id, runner, claimed_at, lease_until, heartbeat_at FROM runner_claims ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| RunnerClaim {
        queue_id: r.get("queue_id"),
        runner: RunnerId::parse(&r.get::<String, _>("runner")).unwrap_or(RunnerId::Mus),
        claimed_at: r.get::<i64, _>("claimed_at") as u64,
        lease_until: r.get::<i64, _>("lease_until") as u64,
        heartbeat_at: r.get::<i64, _>("heartbeat_at") as u64,
    })
    .collect();

    let runner_runs: Vec<RunnerRun> = sqlx::query(
        "SELECT id, queue_id, runner, status, started_at, finished_at, summary, error, approval_id FROM runner_runs ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| RunnerRun {
        id: r.get("id"),
        queue_id: r.get("queue_id"),
        runner: RunnerId::parse(&r.get::<String, _>("runner")).unwrap_or(RunnerId::Mus),
        status: runner_run_status_from(&r.get::<String, _>("status")),
        started_at: r.get::<i64, _>("started_at") as u64,
        finished_at: r
            .try_get::<Option<i64>, _>("finished_at")
            .ok()
            .flatten()
            .map(|v| v as u64),
        summary: r.get("summary"),
        error: r.try_get::<Option<String>, _>("error").ok().flatten(),
        approval_id: r.try_get::<Option<String>, _>("approval_id").ok().flatten(),
    })
    .collect();

    let runner_states: Vec<RunnerState> = sqlx::query(
        "SELECT runner, status, last_seen, last_task, last_error FROM runner_state ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| RunnerState {
        runner: RunnerId::parse(&r.get::<String, _>("runner")).unwrap_or(RunnerId::Mus),
        status: runner_status_from(&r.get::<String, _>("status")),
        last_seen: r.get::<i64, _>("last_seen") as u64,
        last_task: r.try_get::<Option<String>, _>("last_task").ok().flatten(),
        last_error: r.try_get::<Option<String>, _>("last_error").ok().flatten(),
    })
    .collect();

    // Phase 14: processed Room chat intents (dedupe records).
    // A database written before Phase 14 has no rows here.
    let chat_intents: Vec<ChatIntentRecord> = sqlx::query(
        "SELECT message_id, room_id, intent, status, task_id, queue_id, reply_message_id FROM chat_intents ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| ChatIntentRecord {
        message_id: r.get("message_id"),
        room_id: r.get("room_id"),
        intent: ChatIntentKind::parse(&r.get::<String, _>("intent"))
            .unwrap_or(ChatIntentKind::Ignored),
        status: ChatIntentStatus::parse(&r.get::<String, _>("status"))
            .unwrap_or(ChatIntentStatus::Ignored),
        task_id: r.try_get::<Option<String>, _>("task_id").ok().flatten(),
        queue_id: r.try_get::<Option<String>, _>("queue_id").ok().flatten(),
        reply_message_id: r
            .try_get::<Option<String>, _>("reply_message_id")
            .ok()
            .flatten(),
    })
    .collect();

    // Phase 16: A2A task rows + remote agents. A database
    // written before Phase 16 has no rows here. `auth_token` is
    // read back into the row (server-side only; it never
    // serializes into a snapshot).
    let a2a_tasks: Vec<A2aTask> = sqlx::query(
        "SELECT id, context_id, queue_id, paws_task_id, direction, agent_id, remote_agent_id, remote_task_id, state, approval_id, result_text, error, history_json FROM a2a_tasks ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| A2aTask {
        id: r.get("id"),
        context_id: r.get("context_id"),
        queue_id: r.try_get::<Option<String>, _>("queue_id").ok().flatten(),
        paws_task_id: r
            .try_get::<Option<String>, _>("paws_task_id")
            .ok()
            .flatten(),
        direction: match r.get::<String, _>("direction").as_str() {
            "out" => A2aDirection::Out,
            _ => A2aDirection::In,
        },
        agent_id: r.get("agent_id"),
        remote_agent_id: r
            .try_get::<Option<String>, _>("remote_agent_id")
            .ok()
            .flatten(),
        remote_task_id: r
            .try_get::<Option<String>, _>("remote_task_id")
            .ok()
            .flatten(),
        state: r.get("state"),
        approval_id: r
            .try_get::<Option<String>, _>("approval_id")
            .ok()
            .flatten(),
        history_json: r.get("history_json"),
        result_text: r
            .try_get::<Option<String>, _>("result_text")
            .ok()
            .flatten(),
        error: r.try_get::<Option<String>, _>("error").ok().flatten(),
    })
    .collect();

    let remote_agents: Vec<RemoteAgent> = sqlx::query(
        "SELECT id, name, card_url, card_json, endpoint_url, protocol_binding, tenant, auth_token FROM a2a_remote_agents ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| {
        let auth_token: Option<String> =
            r.try_get::<Option<String>, _>("auth_token").ok().flatten();
        RemoteAgent {
            id: r.get("id"),
            name: r.get("name"),
            card_url: r.get("card_url"),
            card_json: r.get("card_json"),
            endpoint_url: r.get("endpoint_url"),
            protocol_binding: r.get("protocol_binding"),
            tenant: r.try_get::<Option<String>, _>("tenant").ok().flatten(),
            has_token: auth_token.as_ref().map(|t| !t.is_empty()).unwrap_or(false),
            auth_token,
        }
    })
    .collect();

    // Phase 31: invited external agents. The token hash rides
    // along in memory (auth needs it) but never serializes into
    // a snapshot (`#[serde(skip)]` on the field). A row whose
    // status does not parse is treated as Revoked (fail-closed:
    // the column is server-written, so an unknown value can only
    // come from a hand edit, and a mistyped status must lock the
    // agent out, never silently keep it working).
    let external_agents: Vec<ExternalAgent> = sqlx::query(
        "SELECT id, name, token_hash, rooms_json, tenants_json, status, require_approval, created_at FROM external_agents ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|r| {
        let rooms: Vec<String> = r
            .try_get::<Option<String>, _>("rooms_json")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let tenants: Vec<String> = r
            .try_get::<Option<String>, _>("tenants_json")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        ExternalAgent {
            id: r.get("id"),
            name: r.get("name"),
            token_hash: r.get("token_hash"),
            rooms,
            tenants,
            status: match r.get::<String, _>("status").as_str() {
                "pending" => ExternalAgentStatus::Pending,
                "active" => ExternalAgentStatus::Active,
                "revoked" => ExternalAgentStatus::Revoked,
                _ => ExternalAgentStatus::Revoked,
            },
            require_approval: r.get::<i64, _>("require_approval") != 0,
            created_at: r.get::<i64, _>("created_at").max(0) as u64,
        }
    })
    .collect();

    // Phase 21: agent connections, threads, and turns. A
    // database written before Phase 21 has no rows here, and
    // `from_snapshot` seeds the 11 builtin connections. A row
    // whose `agent_id` does not parse (only possible through a
    // hand-edited database: every write path validates it) is
    // skipped, never stored under a wrong agent.
    let agent_connections: Vec<AgentConnection> = sqlx::query(
        "SELECT id, agent_id, name, kind, cli_command, cli_args_json, acp_endpoint, default_model, status, last_checked, login_hint FROM agent_connections ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .filter_map(|r| {
        let agent_id = ExternalAgentId::parse(&r.get::<String, _>("agent_id"))?;
        let cli_args: Vec<String> = r
            .try_get::<Option<String>, _>("cli_args_json")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Some(AgentConnection {
            id: r.get("id"),
            agent_id,
            name: r.get("name"),
            kind: match r.get::<String, _>("kind").as_str() {
                "Builtin" => AgentConnectionKind::Builtin,
                _ => AgentConnectionKind::Custom,
            },
            cli_command: r.try_get::<Option<String>, _>("cli_command").ok().flatten(),
            cli_args,
            acp_endpoint: r.try_get::<Option<String>, _>("acp_endpoint").ok().flatten(),
            default_model: r.try_get::<Option<String>, _>("default_model").ok().flatten(),
            status: AgentConnectionStatus::parse(&r.get::<String, _>("status"))
                .unwrap_or(AgentConnectionStatus::NotLoggedIn),
            last_checked: r.try_get::<Option<i64>, _>("last_checked").ok().flatten(),
            login_hint: r.try_get::<Option<String>, _>("login_hint").ok().flatten(),
        })
    })
    .collect();

    let agent_threads: Vec<AgentThread> = sqlx::query(
        "SELECT id, channel_room_id, project_id, agent_id, title, branch, worktree_path, turn_count, max_turns, status, approval_mode, handoff_json FROM agent_threads ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .filter_map(|r| {
        let agent_id = ExternalAgentId::parse(&r.get::<String, _>("agent_id"))?;
        let handoffs: Vec<ThreadHandoff> =
            serde_json::from_str(&r.get::<String, _>("handoff_json")).unwrap_or_default();
        Some(AgentThread {
            id: r.get("id"),
            channel_room_id: r.get("channel_room_id"),
            project_id: r.get("project_id"),
            agent_id,
            title: r.get("title"),
            branch: r.get("branch"),
            worktree_path: r.try_get::<Option<String>, _>("worktree_path").ok().flatten(),
            turn_count: r.get::<i64, _>("turn_count") as u32,
            max_turns: r.get::<i64, _>("max_turns") as u32,
            status: AgentThreadStatus::parse(&r.get::<String, _>("status"))
                .unwrap_or(AgentThreadStatus::Active),
            approval_mode: ApprovalMode::parse(&r.get::<String, _>("approval_mode"))
                .unwrap_or(ApprovalMode::AskFirst),
            // Phase 22: running state is memory-only and is
            // never read from the database (see 023).
            running_turn: None,
            handoffs,
        })
    })
    .collect();

    let thread_turns: Vec<ThreadTurn> = sqlx::query(
        "SELECT id, thread_id, n, agent_id, prompt, summary, files_changed, added, removed, base_commit, head_commit, status FROM thread_turns ORDER BY rowid",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .filter_map(|r| {
        let agent_id = ExternalAgentId::parse(&r.get::<String, _>("agent_id"))?;
        Some(ThreadTurn {
            id: r.get("id"),
            thread_id: r.get("thread_id"),
            n: r.get::<i64, _>("n") as u32,
            agent_id,
            // Phase 22: a database written before 023 has no
            // `prompt` column; `try_get` falls back to "".
            prompt: r.try_get::<String, _>("prompt").unwrap_or_default(),
            summary: r.get("summary"),
            files_changed: r.get::<i64, _>("files_changed") as u32,
            added: r.get::<i64, _>("added") as u32,
            removed: r.get::<i64, _>("removed") as u32,
            base_commit: r.try_get::<Option<String>, _>("base_commit").ok().flatten(),
            head_commit: r.try_get::<Option<String>, _>("head_commit").ok().flatten(),
            status: TurnStatus::parse(&r.get::<String, _>("status"))
                .unwrap_or(TurnStatus::PendingReview),
        })
    })
    .collect();

    // Phase 10 workspace settings: five boolean keys, defaulting
    // to `WorkspaceSettings::default()` when a row is missing.
    // Phase 20 adds `routine_watcher_enabled`; a DB written
    // before Phase 20 has no such row, so it stays `true`
    // (the default), and the watcher keeps running.
    let mut settings = WorkspaceSettings::default();
    let setting_rows: Vec<(String, String)> =
        sqlx::query_as("SELECT key, value FROM workspace_settings")
            .fetch_all(pool)
            .await?;
    for (key, value) in setting_rows {
        let on = value == "1";
        match key.as_str() {
            "guest_read_public" => settings.guest_read_public = on,
            "new_member_needs_approval" => settings.new_member_needs_approval = on,
            "agent_move_todo" => settings.agent_move_todo = on,
            "agent_send_without_approval" => settings.agent_send_without_approval = on,
            "routine_watcher_enabled" => settings.routine_watcher_enabled = on,
            _ => {}
        }
    }

    Ok(Some(Snapshot {
        // Loaded from the server-owned database, so it is stamped
        // with the current wire version (Phase 14.1).
        snapshot_version: SNAPSHOT_VERSION,
        projects,
        rooms,
        tasks,
        messages,
        documents,
        members,
        agents,
        notifications,
        approvals,
        routines,
        skills,
        memories,
        permissions,
        delegations,
        emails,
        social_posts,
        transfers,
        external_actors,
        inbox_items,
        handoffs,
        policy_rules,
        policy_audit,
        queue_items,
        task_owners,
        thread_todos,
        skill_drafts,
        skill_revisions,
        mcp_tools,
        mcp_loads,
        progress_cards,
        commands,
        activity_events,
        agent_definitions,
        runner_claims,
        runner_runs,
        runner_states,
        chat_intents,
        a2a_tasks,
        remote_agents,
        external_agents,
        agent_connections,
        agent_threads,
        thread_turns,
        settings,
        next_task_num: counters[0],
        next_message_num: counters[1],
        next_comment_num: counters[2],
        next_checklist_num: counters[3],
        next_document_num: counters[4],
        next_project_num: counters[5],
        next_room_num: counters[6],
        next_notification_num: counters[7],
        next_delegation_num: counters[8],
        next_social_num: counters[9],
        next_transfer_num: counters[10],
        next_policy_num: counters[11],
        next_audit_num: counters[12],
        next_queue_num: counters[13],
        next_todo_num: counters[14],
        next_draft_num: counters[15],
        next_progress_num: counters[16],
        next_command_num: counters[17],
        next_activity_num: counters[18],
        next_actor_num: counters[19],
        next_inbox_num: counters[20],
        next_mail_num: counters[21],
        next_run_num: counters[22],
        next_a2a_num: counters[23],
        next_remote_agent_num: counters[24],
        next_thread_num: counters[25],
        next_external_agent_num: counters[26],
    }))
}

/// Persist a whole snapshot in one transaction: delete every row,
/// then re-insert in snapshot order (`rowid` order is the read
/// order, so a reload returns the same order).
async fn persist_snapshot(pool: &SqlitePool, snap: &Snapshot) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    for table in [
        "task_checklist_items",
        "task_comments",
        "tasks",
        "messages",
        "documents",
        "notifications",
        "approvals",
        "routines",
        "agent_skills",
        "memories",
        "agent_permissions",
        "delegations",
        "emails",
        "social_posts",
        "transfers",
        "external_actors",
        "inbox_items",
        "room_handoffs",
        "policy_rules",
        "policy_audit",
        "queue_items",
        "task_owners",
        "thread_todos",
        "skill_drafts",
        "skill_revisions",
        "mcp_tools",
        "mcp_loads",
        "progress_cards",
        "commands",
        "activity_events",
        "agent_definitions",
        "runner_claims",
        "runner_runs",
        "runner_state",
        "chat_intents",
        "a2a_tasks",
        "a2a_remote_agents",
        "external_agents",
        "thread_turns",
        "agent_threads",
        "agent_connections",
        "workspace_settings",
        "agents",
        "rooms",
        "projects",
        "members",
        "meta",
    ] {
        sqlx::query(&format!("DELETE FROM {table}"))
            .execute(&mut *tx)
            .await?;
    }
    for m in &snap.members {
        sqlx::query("INSERT INTO members (id, name, role, color, presence) VALUES (?, ?, ?, ?, ?)")
            .bind(&m.id)
            .bind(&m.name)
            .bind(&m.role)
            .bind(&m.color)
            .bind(presence_str(m.presence))
            .execute(&mut *tx)
            .await?;
    }
    for a in &snap.agents {
        sqlx::query(
            "INSERT INTO agents (id, name, specialty, color, status, responsibilities_json, tools_json, current_task, progress) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&a.id)
        .bind(&a.name)
        .bind(&a.specialty)
        .bind(&a.color)
        .bind(agent_status_str(a.status))
        .bind(serde_json::to_string(&a.responsibilities).unwrap_or_default())
        .bind(serde_json::to_string(&a.tools).unwrap_or_default())
        .bind(&a.current_task)
        .bind(a.progress.map(i64::from))
        .execute(&mut *tx)
        .await?;
    }
    for p in &snap.projects {
        sqlx::query(
            "INSERT INTO projects (id, name, owner, status, progress, todo, done, rooms) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&p.id)
        .bind(&p.name)
        .bind(&p.owner)
        .bind(&p.status)
        .bind(i64::from(p.progress))
        .bind(i64::from(p.todo))
        .bind(i64::from(p.done))
        .bind(i64::from(p.rooms))
        .execute(&mut *tx)
        .await?;
    }
    for r in &snap.rooms {
        sqlx::query("INSERT INTO rooms (id, project_id, name) VALUES (?, ?, ?)")
            .bind(&r.id)
            .bind(&r.project_id)
            .bind(&r.name)
            .execute(&mut *tx)
            .await?;
    }
    for t in &snap.tasks {
        sqlx::query(
            "INSERT INTO tasks (id, project_id, title, tag, assignee, status, due, description, priority, related_doc, related_room, related_email) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(&t.project_id)
        .bind(&t.title)
        .bind(&t.tag)
        .bind(&t.assignee)
        .bind(task_status_str(t.status))
        .bind(&t.due)
        .bind(&t.description)
        .bind(priority_str(t.priority))
        .bind(&t.related_doc)
        .bind(&t.related_room)
        .bind(&t.related_email)
        .execute(&mut *tx)
        .await?;
        for (pos, item) in t.checklist.iter().enumerate() {
            sqlx::query(
                "INSERT INTO task_checklist_items (task_id, item_id, text, done, position) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(&t.id)
            .bind(&item.id)
            .bind(&item.text)
            .bind(bool_to_int(item.done))
            .bind(pos as i64)
            .execute(&mut *tx)
            .await?;
        }
        for (pos, comment) in t.comments.iter().enumerate() {
            sqlx::query(
                "INSERT INTO task_comments (task_id, comment_id, author, text, time, created_at, position) VALUES (?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(&t.id)
            .bind(&comment.id)
            .bind(&comment.author)
            .bind(&comment.text)
            .bind(&comment.time)
            .bind(comment.created_at)
            .bind(pos as i64)
            .execute(&mut *tx)
            .await?;
        }
    }
    for m in &snap.messages {
        sqlx::query(
            "INSERT INTO messages (id, room_id, sender, sender_color, is_agent, text, time, created_at, reply_to, pinned, saved) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&m.id)
        .bind(&m.room_id)
        .bind(&m.sender)
        .bind(&m.sender_color)
        .bind(bool_to_int(m.is_agent))
        .bind(&m.text)
        .bind(&m.time)
        .bind(m.created_at)
        .bind(&m.reply_to)
        .bind(bool_to_int(m.pinned))
        .bind(bool_to_int(m.saved))
        .execute(&mut *tx)
        .await?;
    }
    for d in &snap.documents {
        sqlx::query(
            "INSERT INTO documents (id, project_id, title, owner, updated, status, tag, body) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&d.id)
        .bind(&d.project_id)
        .bind(&d.title)
        .bind(&d.owner)
        .bind(&d.updated)
        .bind(&d.status)
        .bind(&d.tag)
        .bind(&d.body)
        .execute(&mut *tx)
        .await?;
    }
    for n in &snap.notifications {
        sqlx::query(
            "INSERT INTO notifications (id, kind, title, body, target_json, read, grp) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&n.id)
        .bind(notification_kind_str(n.kind))
        .bind(&n.title)
        .bind(&n.body)
        .bind(serde_json::to_string(&n.target).unwrap_or_default())
        .bind(bool_to_int(n.read))
        .bind(&n.group)
        .execute(&mut *tx)
        .await?;
    }
    for a in &snap.approvals {
        sqlx::query(
            "INSERT INTO approvals (id, agent, time, title, reason, risk, status, decided, command) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&a.id)
        .bind(&a.agent)
        .bind(&a.time)
        .bind(&a.title)
        .bind(&a.reason)
        .bind(risk_str(a.risk))
        .bind(approval_status_str(a.status))
        .bind(&a.decided)
        .bind(&a.command)
        .execute(&mut *tx)
        .await?;
    }
    for r in &snap.routines {
        sqlx::query(
            "INSERT INTO routines (id, name, description, agent, initials, schedule, last_run, next_run, enabled, schedule_minutes, failure_count, last_failure, diagnosis, next_due_epoch) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(&r.name)
        .bind(&r.description)
        .bind(&r.agent)
        .bind(&r.initials)
        .bind(&r.schedule)
        .bind(&r.last_run)
        .bind(&r.next_run)
        .bind(bool_to_int(r.enabled))
        .bind(i64::from(r.schedule_minutes))
        .bind(i64::from(r.failure_count))
        .bind(&r.last_failure)
        .bind(&r.diagnosis)
        .bind(r.next_due_epoch)
        .execute(&mut *tx)
        .await?;
    }
    for s in &snap.skills {
        sqlx::query(
            "INSERT INTO agent_skills (id, name, agent, learned_from, used_count, status, version) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&s.id)
        .bind(&s.name)
        .bind(&s.agent)
        .bind(&s.learned_from)
        .bind(i64::from(s.used_count))
        .bind(skill_status_str(s.status))
        .bind(i64::from(s.version))
        .execute(&mut *tx)
        .await?;
    }
    for m in &snap.memories {
        sqlx::query("INSERT INTO memories (id, text, source, reviewed) VALUES (?, ?, ?, ?)")
            .bind(&m.id)
            .bind(&m.text)
            .bind(&m.source)
            .bind(bool_to_int(m.reviewed))
            .execute(&mut *tx)
            .await?;
    }
    for p in &snap.permissions {
        sqlx::query(
            "INSERT INTO agent_permissions (agent_id, move_todo, prioritize, send_without_approval, delete_task) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&p.agent_id)
        .bind(bool_to_int(p.move_todo))
        .bind(bool_to_int(p.prioritize))
        .bind(bool_to_int(p.send_without_approval))
        .bind(bool_to_int(p.delete_task))
        .execute(&mut *tx)
        .await?;
    }
    for d in &snap.delegations {
        sqlx::query(
            "INSERT INTO delegations (id, agent, task_title, time, result) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&d.id)
        .bind(&d.agent)
        .bind(&d.task_title)
        .bind(&d.time)
        .bind(&d.result)
        .execute(&mut *tx)
        .await?;
    }
    for e in &snap.emails {
        sqlx::query(
            "INSERT INTO emails (id, mailbox_id, from_addr, to_json, subject, preview, received_at, is_read, is_draft, has_attachment, size_bytes, is_starred, labels_json, thread_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&e.id)
        .bind(&e.mailbox_id)
        .bind(&e.from)
        .bind(serde_json::to_string(&e.to).unwrap_or_default())
        .bind(&e.subject)
        .bind(&e.preview)
        .bind(&e.received_at)
        .bind(bool_to_int(e.is_read))
        .bind(bool_to_int(e.is_draft))
        .bind(bool_to_int(e.has_attachment))
        .bind(e.size_bytes as i64)
        .bind(bool_to_int(e.is_starred))
        .bind(serde_json::to_string(&e.labels).unwrap_or_default())
        .bind(&e.thread_id)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 07: Sebarin social drafts.
    for p in &snap.social_posts {
        sqlx::query(
            "INSERT INTO social_posts (id, content, account_ids_json, platforms_json, scheduled_at, sebarin_post_id, status, error, approval_id, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&p.id)
        .bind(&p.content)
        .bind(serde_json::to_string(&p.account_ids).unwrap_or_default())
        .bind(serde_json::to_string(&p.platforms).unwrap_or_default())
        .bind(&p.scheduled_at)
        .bind(&p.sebarin_post_id)
        .bind(social_status_str(p.status))
        .bind(&p.error)
        .bind(&p.approval_id)
        .bind(&p.created_at)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 08: Zapsend file transfers.
    for t in &snap.transfers {
        sqlx::query(
            "INSERT INTO transfers (id, file_name, size_bytes, direction, target_host, status, error, approval_id, created_at, received_at, manifest_json, pull_filter) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(&t.file_name)
        .bind(t.size_bytes.map(|n| n as i64))
        .bind(transfer_direction_str(t.direction))
        .bind(&t.target_host)
        .bind(transfer_status_str(t.status))
        .bind(&t.error)
        .bind(&t.approval_id)
        .bind(&t.created_at)
        .bind(&t.received_at)
        .bind(
            t.manifest
                .as_ref()
                .map(|m| serde_json::to_string(m).unwrap_or_default()),
        )
        .bind(&t.pull_filter)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 09: Lark / OpenBot collections.
    for a in &snap.external_actors {
        sqlx::query("INSERT INTO external_actors (id, kind, name, handle) VALUES (?, ?, ?, ?)")
            .bind(&a.id)
            .bind(actor_kind_str(a.kind))
            .bind(&a.name)
            .bind(&a.handle)
            .execute(&mut *tx)
            .await?;
    }
    for i in &snap.inbox_items {
        sqlx::query(
            "INSERT INTO inbox_items (id, actor_id, thread_id, text, kind, read) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&i.id)
        .bind(&i.actor_id)
        .bind(&i.thread_id)
        .bind(&i.text)
        .bind(&i.kind)
        .bind(bool_to_int(i.read))
        .execute(&mut *tx)
        .await?;
    }
    for h in &snap.handoffs {
        sqlx::query(
            "INSERT INTO room_handoffs (room_id, hops, held_from, held_to, held_text) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&h.room_id)
        .bind(i64::from(h.hops))
        .bind(&h.held_from)
        .bind(&h.held_to)
        .bind(&h.held_text)
        .execute(&mut *tx)
        .await?;
    }
    for r in &snap.policy_rules {
        sqlx::query(
            "INSERT INTO policy_rules (id, name, tool, intent, agent, initiator, project, pattern, effect, always_allow) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(&r.name)
        .bind(&r.tool)
        .bind(&r.intent)
        .bind(&r.agent)
        .bind(r.initiator.map(initiator_str))
        .bind(&r.project)
        .bind(&r.pattern)
        .bind(policy_effect_str(r.effect))
        .bind(bool_to_int(r.always_allow))
        .execute(&mut *tx)
        .await?;
    }
    for a in &snap.policy_audit {
        sqlx::query(
            "INSERT INTO policy_audit (id, time, tool, intent, agent, initiator, command, decision, rule_id, reason) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&a.id)
        .bind(&a.time)
        .bind(&a.tool)
        .bind(&a.intent)
        .bind(&a.agent)
        .bind(initiator_str(a.initiator))
        .bind(&a.command)
        .bind(policy_decision_str(a.decision))
        .bind(&a.rule_id)
        .bind(&a.reason)
        .execute(&mut *tx)
        .await?;
    }
    for q in &snap.queue_items {
        sqlx::query(
            "INSERT INTO queue_items (id, agent, title, status, created_at, runner, task_id, remote_agent) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&q.id)
        .bind(&q.agent)
        .bind(&q.title)
        .bind(queue_status_str(q.status))
        .bind(&q.created_at)
        .bind(q.runner.map(|r| r.label()))
        .bind(&q.task_id)
        .bind(&q.remote_agent)
        .execute(&mut *tx)
        .await?;
    }
    for o in &snap.task_owners {
        sqlx::query("INSERT INTO task_owners (task_id, owner, state) VALUES (?, ?, ?)")
            .bind(&o.task_id)
            .bind(&o.owner)
            .bind(owner_state_str(o.state))
            .execute(&mut *tx)
            .await?;
    }
    for t in &snap.thread_todos {
        sqlx::query(
            "INSERT INTO thread_todos (id, room_id, text, done, created_by) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(&t.room_id)
        .bind(&t.text)
        .bind(bool_to_int(t.done))
        .bind(&t.created_by)
        .execute(&mut *tx)
        .await?;
    }
    for d in &snap.skill_drafts {
        sqlx::query("INSERT INTO skill_drafts (id, name, agent, saved) VALUES (?, ?, ?, ?)")
            .bind(&d.id)
            .bind(&d.name)
            .bind(&d.agent)
            .bind(bool_to_int(d.saved))
            .execute(&mut *tx)
            .await?;
    }
    for s in &snap.skill_revisions {
        sqlx::query(
            "INSERT INTO skill_revisions (id, name, agent, learned_from, used_count, status, version) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&s.id)
        .bind(&s.name)
        .bind(&s.agent)
        .bind(&s.learned_from)
        .bind(i64::from(s.used_count))
        .bind(skill_status_str(s.status))
        .bind(i64::from(s.version))
        .execute(&mut *tx)
        .await?;
    }
    for t in &snap.mcp_tools {
        sqlx::query("INSERT INTO mcp_tools (name, server, loaded, schema_json, requires_approval) VALUES (?, ?, ?, ?, ?)")
            .bind(&t.name)
            .bind(&t.server)
            .bind(bool_to_int(t.loaded))
            .bind(&t.schema)
            .bind(bool_to_int(t.requires_approval))
            .execute(&mut *tx)
            .await?;
    }
    for l in &snap.mcp_loads {
        sqlx::query("INSERT INTO mcp_loads (agent, tool) VALUES (?, ?)")
            .bind(&l.agent)
            .bind(&l.tool)
            .execute(&mut *tx)
            .await?;
    }
    for p in &snap.progress_cards {
        let steps: Vec<(String, String)> = p
            .steps
            .iter()
            .map(|st| {
                (
                    st.label.clone(),
                    progress_step_state_str(st.state).to_string(),
                )
            })
            .collect();
        sqlx::query(
            "INSERT INTO progress_cards (id, agent, room_id, title, steps_json, state, context) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&p.id)
        .bind(&p.agent)
        .bind(&p.room_id)
        .bind(&p.title)
        .bind(serde_json::to_string(&steps).unwrap_or_default())
        .bind(progress_state_str(p.state))
        .bind(&p.context)
        .execute(&mut *tx)
        .await?;
    }
    for c in &snap.commands {
        sqlx::query(
            "INSERT INTO commands (id, name, layer, command, dry_run, domain, skill_pack) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&c.id)
        .bind(&c.name)
        .bind(command_layer_str(c.layer))
        .bind(&c.command)
        .bind(bool_to_int(c.dry_run))
        .bind(&c.domain)
        .bind(&c.skill_pack)
        .execute(&mut *tx)
        .await?;
    }
    for e in &snap.activity_events {
        sqlx::query(
            "INSERT INTO activity_events (id, thread_id, actor, kind, text, time, run_id) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&e.id)
        .bind(&e.thread_id)
        .bind(&e.actor)
        .bind(activity_kind_str(e.kind))
        .bind(&e.text)
        .bind(&e.time)
        .bind(&e.run_id)
        .execute(&mut *tx)
        .await?;
    }
    for d in &snap.agent_definitions {
        sqlx::query(
            "INSERT INTO agent_definitions (agent_id, runtime, workspace_path, tools_json, pose, colour, instructions, repo_instructions, capabilities_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&d.agent_id)
        .bind(&d.runtime)
        .bind(&d.workspace_path)
        .bind(serde_json::to_string(&d.tools).unwrap_or_default())
        .bind(&d.pose)
        .bind(&d.colour)
        .bind(&d.instructions)
        .bind(&d.repo_instructions)
        .bind(serde_json::to_string(&d.capabilities).unwrap_or_default())
        .execute(&mut *tx)
        .await?;
    }
    // Phase 13: runner claims, runs, and heartbeat state.
    for c in &snap.runner_claims {
        sqlx::query(
            "INSERT INTO runner_claims (queue_id, runner, claimed_at, lease_until, heartbeat_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&c.queue_id)
        .bind(c.runner.label())
        .bind(c.claimed_at as i64)
        .bind(c.lease_until as i64)
        .bind(c.heartbeat_at as i64)
        .execute(&mut *tx)
        .await?;
    }
    for r in &snap.runner_runs {
        sqlx::query(
            "INSERT INTO runner_runs (id, queue_id, runner, status, started_at, finished_at, summary, error, approval_id) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(&r.queue_id)
        .bind(r.runner.label())
        .bind(runner_run_status_str(r.status))
        .bind(r.started_at as i64)
        .bind(r.finished_at.map(|v| v as i64))
        .bind(&r.summary)
        .bind(&r.error)
        .bind(&r.approval_id)
        .execute(&mut *tx)
        .await?;
    }
    for s in &snap.runner_states {
        sqlx::query(
            "INSERT INTO runner_state (runner, status, last_seen, last_task, last_error) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(s.runner.label())
        .bind(runner_status_str(s.status))
        .bind(s.last_seen as i64)
        .bind(&s.last_task)
        .bind(&s.last_error)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 14: processed Room chat intents (dedupe records).
    for c in &snap.chat_intents {
        sqlx::query(
            "INSERT INTO chat_intents (message_id, room_id, intent, status, task_id, queue_id, reply_message_id) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&c.message_id)
        .bind(&c.room_id)
        .bind(c.intent.label())
        .bind(c.status.label())
        .bind(&c.task_id)
        .bind(&c.queue_id)
        .bind(&c.reply_message_id)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 16: A2A task rows + remote agents. The remote token
    // is written from the row (it never serializes into a
    // snapshot, but the in-memory row carries it, and the merge
    // in `replace_snapshot` keeps the server row on collision,
    // so a browser push cannot wipe a stored token).
    for t in &snap.a2a_tasks {
        sqlx::query(
            "INSERT INTO a2a_tasks (id, context_id, queue_id, paws_task_id, direction, agent_id, remote_agent_id, remote_task_id, state, approval_id, result_text, error, history_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(&t.context_id)
        .bind(&t.queue_id)
        .bind(&t.paws_task_id)
        .bind(match t.direction {
            A2aDirection::In => "in",
            A2aDirection::Out => "out",
        })
        .bind(&t.agent_id)
        .bind(&t.remote_agent_id)
        .bind(&t.remote_task_id)
        .bind(&t.state)
        .bind(&t.approval_id)
        .bind(&t.result_text)
        .bind(&t.error)
        .bind(&t.history_json)
        .execute(&mut *tx)
        .await?;
    }
    for r in &snap.remote_agents {
        sqlx::query(
            "INSERT INTO a2a_remote_agents (id, name, card_url, card_json, endpoint_url, protocol_binding, tenant, auth_token) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&r.id)
        .bind(&r.name)
        .bind(&r.card_url)
        .bind(&r.card_json)
        .bind(&r.endpoint_url)
        .bind(&r.protocol_binding)
        .bind(&r.tenant)
        .bind(&r.auth_token)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 31: invited external agents. The token hash is
    // persisted (auth needs it across restarts); the raw token
    // is never in this table. Status is written lowercase to
    // match the migration default ('pending').
    for a in &snap.external_agents {
        let rooms_json = serde_json::to_string(&a.rooms).unwrap_or_else(|_| "[]".to_string());
        let tenants_json =
            serde_json::to_string(&a.tenants).unwrap_or_else(|_| "[]".to_string());
        let status = match a.status {
            ExternalAgentStatus::Pending => "pending",
            ExternalAgentStatus::Active => "active",
            ExternalAgentStatus::Revoked => "revoked",
        };
        sqlx::query(
            "INSERT INTO external_agents (id, name, token_hash, rooms_json, tenants_json, status, require_approval, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&a.id)
        .bind(&a.name)
        .bind(&a.token_hash)
        .bind(rooms_json)
        .bind(tenants_json)
        .bind(status)
        .bind(a.require_approval as i64)
        .bind(a.created_at as i64)
        .execute(&mut *tx)
        .await?;
    }
    // Phase 21: agent connections, threads, and turns. The
    // handoff history travels as JSON on the thread row.
    for c in &snap.agent_connections {
        sqlx::query(
            "INSERT INTO agent_connections (id, agent_id, name, kind, cli_command, cli_args_json, acp_endpoint, default_model, status, last_checked, login_hint) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&c.id)
        .bind(c.agent_id.slug())
        .bind(&c.name)
        .bind(match c.kind {
            AgentConnectionKind::Builtin => "Builtin",
            AgentConnectionKind::Custom => "Custom",
        })
        .bind(&c.cli_command)
        .bind(serde_json::to_string(&c.cli_args).unwrap_or_else(|_| "[]".to_string()))
        .bind(&c.acp_endpoint)
        .bind(&c.default_model)
        .bind(agent_connection_status_str(c.status))
        .bind(c.last_checked)
        .bind(&c.login_hint)
        .execute(&mut *tx)
        .await?;
    }
    for t in &snap.agent_threads {
        sqlx::query(
            "INSERT INTO agent_threads (id, channel_room_id, project_id, agent_id, title, branch, worktree_path, turn_count, max_turns, status, approval_mode, handoff_json) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(&t.channel_room_id)
        .bind(&t.project_id)
        .bind(t.agent_id.slug())
        .bind(&t.title)
        .bind(&t.branch)
        .bind(&t.worktree_path)
        .bind(i64::from(t.turn_count))
        .bind(i64::from(t.max_turns))
        .bind(agent_thread_status_str(t.status))
        .bind(match t.approval_mode {
            ApprovalMode::AskFirst => "AskFirst",
            ApprovalMode::Bypass => "Bypass",
        })
        .bind(serde_json::to_string(&t.handoffs).unwrap_or_default())
        .execute(&mut *tx)
        .await?;
    }
    for t in &snap.thread_turns {
        sqlx::query(
            "INSERT INTO thread_turns (id, thread_id, n, agent_id, prompt, summary, files_changed, added, removed, base_commit, head_commit, status) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&t.id)
        .bind(&t.thread_id)
        .bind(i64::from(t.n))
        .bind(t.agent_id.slug())
        .bind(&t.prompt)
        .bind(&t.summary)
        .bind(i64::from(t.files_changed))
        .bind(i64::from(t.added))
        .bind(i64::from(t.removed))
        .bind(&t.base_commit)
        .bind(&t.head_commit)
        .bind(turn_status_str(t.status))
        .execute(&mut *tx)
        .await?;
    }
    // Phase 10: workspace settings, five boolean rows.
    for (key, on) in [
        ("guest_read_public", snap.settings.guest_read_public),
        (
            "new_member_needs_approval",
            snap.settings.new_member_needs_approval,
        ),
        ("agent_move_todo", snap.settings.agent_move_todo),
        (
            "agent_send_without_approval",
            snap.settings.agent_send_without_approval,
        ),
        (
            "routine_watcher_enabled",
            snap.settings.routine_watcher_enabled,
        ),
    ] {
        sqlx::query("INSERT INTO workspace_settings (key, value) VALUES (?, ?)")
            .bind(key)
            .bind(if on { "1" } else { "0" })
            .execute(&mut *tx)
            .await?;
    }
    let counters = [
        ("next_task_num", snap.next_task_num),
        ("next_message_num", snap.next_message_num),
        ("next_comment_num", snap.next_comment_num),
        ("next_checklist_num", snap.next_checklist_num),
        ("next_document_num", snap.next_document_num),
        ("next_project_num", snap.next_project_num),
        ("next_room_num", snap.next_room_num),
        ("next_notification_num", snap.next_notification_num),
        ("next_delegation_num", snap.next_delegation_num),
        ("next_social_num", snap.next_social_num),
        ("next_transfer_num", snap.next_transfer_num),
        ("next_policy_num", snap.next_policy_num),
        ("next_audit_num", snap.next_audit_num),
        ("next_queue_num", snap.next_queue_num),
        ("next_todo_num", snap.next_todo_num),
        ("next_draft_num", snap.next_draft_num),
        ("next_progress_num", snap.next_progress_num),
        ("next_command_num", snap.next_command_num),
        ("next_activity_num", snap.next_activity_num),
        ("next_actor_num", snap.next_actor_num),
        ("next_inbox_num", snap.next_inbox_num),
        ("next_mail_num", snap.next_mail_num),
        // `next_run_num` was missing from this list before Phase
        // 16 (the load reads it, the persist never wrote it, so
        // it reset to 0 on every restart and only the id clamp
        // saved it). Persist it now, with the two new counters.
        ("next_run_num", snap.next_run_num),
        ("next_a2a_num", snap.next_a2a_num),
        ("next_remote_agent_num", snap.next_remote_agent_num),
        ("next_thread_num", snap.next_thread_num),
        ("next_external_agent_num", snap.next_external_agent_num),
    ];
    for (key, value) in counters {
        sqlx::query("INSERT INTO meta (key, value) VALUES (?, ?)")
            .bind(key)
            .bind(value.to_string())
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Every mutation delegates to the in-memory store, then persists
/// the whole workspace. Reads delegate with no persistence.
macro_rules! mutate {
    ($self:ident, $expr:expr) => {{
        let out = $expr;
        $self.persist();
        out
    }};
}

impl WorkspaceStore for SqliteStore {
    fn projects(&self) -> Vec<Project> {
        self.inner.projects()
    }
    fn project(&self, id: &str) -> Option<Project> {
        self.inner.project(id)
    }
    fn rooms(&self) -> Vec<Room> {
        self.inner.rooms()
    }
    fn rooms_for_project(&self, project_id: &str) -> Vec<Room> {
        self.inner.rooms_for_project(project_id)
    }
    fn room(&self, id: &str) -> Option<Room> {
        self.inner.room(id)
    }
    fn tasks(&self) -> Vec<Task> {
        self.inner.tasks()
    }
    fn tasks_for_project(&self, project_id: &str) -> Vec<Task> {
        self.inner.tasks_for_project(project_id)
    }
    fn tasks_by_status(&self, status: TaskStatus) -> Vec<Task> {
        self.inner.tasks_by_status(status)
    }
    fn task(&self, id: &str) -> Option<Task> {
        self.inner.task(id)
    }
    fn documents(&self) -> Vec<Document> {
        self.inner.documents()
    }
    fn document(&self, id: &str) -> Option<Document> {
        self.inner.document(id)
    }
    fn messages_for_room(&self, room_id: &str) -> Vec<Message> {
        self.inner.messages_for_room(room_id)
    }
    fn message(&self, id: &str) -> Option<Message> {
        self.inner.message(id)
    }
    fn members(&self) -> Vec<Member> {
        self.inner.members()
    }
    fn agents(&self) -> Vec<Agent> {
        self.inner.agents()
    }
    fn move_task(&mut self, id: &str, new_status: TaskStatus) -> bool {
        mutate!(self, self.inner.move_task(id, new_status))
    }
    fn add_task(&mut self, project_id: &str, title: &str) -> String {
        mutate!(self, self.inner.add_task(project_id, title))
    }
    fn update_task(&mut self, id: &str, patch: paws_core::TaskUpdate) -> bool {
        mutate!(self, self.inner.update_task(id, patch))
    }
    fn add_checklist_item(&mut self, task_id: &str, text: &str) -> Option<String> {
        mutate!(self, self.inner.add_checklist_item(task_id, text))
    }
    fn toggle_checklist(&mut self, task_id: &str, item_id: &str) -> bool {
        mutate!(self, self.inner.toggle_checklist(task_id, item_id))
    }
    fn add_comment(&mut self, task_id: &str, author: &str, text: &str) -> Option<String> {
        mutate!(self, self.inner.add_comment(task_id, author, text))
    }
    fn add_message(
        &mut self,
        room_id: &str,
        sender: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> String {
        mutate!(
            self,
            self.inner.add_message(room_id, sender, text, reply_to)
        )
    }
    fn pin_message(&mut self, id: &str, pinned: bool) -> bool {
        mutate!(self, self.inner.pin_message(id, pinned))
    }
    fn save_message(&mut self, id: &str, saved: bool) -> bool {
        mutate!(self, self.inner.save_message(id, saved))
    }
    fn message_to_task(&mut self, message_id: &str, project_id: &str) -> Option<String> {
        mutate!(self, self.inner.message_to_task(message_id, project_id))
    }

    fn message_to_social_draft(&mut self, message_id: &str) -> Option<String> {
        mutate!(self, self.inner.message_to_social_draft(message_id))
    }
    fn search_documents(&self, query: &str) -> Vec<Document> {
        self.inner.search_documents(query)
    }
    fn document_backlinks(&self, doc_id: &str) -> Vec<Document> {
        self.inner.document_backlinks(doc_id)
    }
    fn add_document(&mut self, project_id: &str, title: &str) -> String {
        mutate!(self, self.inner.add_document(project_id, title))
    }
    fn update_document(&mut self, id: &str, body: &str) -> bool {
        mutate!(self, self.inner.update_document(id, body))
    }
    fn add_project(&mut self, name: &str) -> String {
        mutate!(self, self.inner.add_project(name))
    }
    fn add_room(&mut self, project_id: &str, name: &str) -> String {
        mutate!(self, self.inner.add_room(project_id, name))
    }
    fn tasks_linked_to_document(&self, doc_id: &str) -> Vec<Task> {
        self.inner.tasks_linked_to_document(doc_id)
    }
    fn notifications(&self) -> Vec<Notification> {
        self.inner.notifications()
    }
    fn unread_count(&self) -> usize {
        self.inner.unread_count()
    }
    fn mark_notification_read(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.mark_notification_read(id))
    }
    fn mark_all_notifications_read(&mut self) {
        mutate!(self, self.inner.mark_all_notifications_read())
    }
    fn global_search(&self, query: &str) -> Vec<paws_core::SearchHit> {
        self.inner.global_search(query)
    }
    fn agent(&self, id: &str) -> Option<Agent> {
        self.inner.agent(id)
    }
    fn approvals(&self) -> Vec<Approval> {
        self.inner.approvals()
    }
    fn pending_approval_count(&self) -> usize {
        self.inner.pending_approval_count()
    }
    fn decide_approval(&mut self, id: &str, approved: bool) -> bool {
        mutate!(self, self.inner.decide_approval(id, approved))
    }
    fn undo_approval(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.undo_approval(id))
    }
    fn routines(&self) -> Vec<Routine> {
        self.inner.routines()
    }
    fn set_routine_enabled(&mut self, id: &str, enabled: bool) -> bool {
        mutate!(self, self.inner.set_routine_enabled(id, enabled))
    }
    fn agent_skills(&self) -> Vec<AgentSkill> {
        self.inner.agent_skills()
    }
    fn memories(&self) -> Vec<MemoryEntry> {
        self.inner.memories()
    }
    fn mark_memory_reviewed(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.mark_memory_reviewed(id))
    }
    fn agent_permission(&self, agent_id: &str) -> Option<AgentPermission> {
        self.inner.agent_permission(agent_id)
    }
    fn set_agent_permission(
        &mut self,
        agent_id: &str,
        key: paws_core::PermissionKey,
        value: bool,
    ) -> bool {
        mutate!(self, self.inner.set_agent_permission(agent_id, key, value))
    }
    fn delegate_task(&mut self, task_id: &str, agent_name: &str) -> bool {
        mutate!(self, self.inner.delegate_task(task_id, agent_name))
    }
    fn delegate_task_with_runner(
        &mut self,
        task_id: &str,
        agent_name: &str,
        runner: Option<RunnerId>,
    ) -> bool {
        mutate!(
            self,
            self.inner
                .delegate_task_with_runner(task_id, agent_name, runner)
        )
    }
    fn delegations(&self) -> Vec<Delegation> {
        self.inner.delegations()
    }
    fn tasks_for_agent(&self, agent_name: &str) -> Vec<Task> {
        self.inner.tasks_for_agent(agent_name)
    }
    fn emails(&self) -> Vec<EmailMessage> {
        self.inner.emails()
    }
    fn email(&self, id: &str) -> Option<EmailMessage> {
        self.inner.email(id)
    }
    fn upsert_email(&mut self, message: EmailMessage) {
        mutate!(self, self.inner.upsert_email(message))
    }
    fn record_emails(&mut self, mailbox_id: &str, messages: Vec<EmailMessage>) -> Vec<String> {
        mutate!(self, self.inner.record_emails(mailbox_id, messages))
    }
    fn mark_email_read(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.mark_email_read(id))
    }
    fn email_to_task(&mut self, email_id: &str, project_id: &str) -> Option<String> {
        mutate!(self, self.inner.email_to_task(email_id, project_id))
    }
    fn tasks_linked_to_email(&self, email_id: &str) -> Vec<Task> {
        self.inner.tasks_linked_to_email(email_id)
    }

    // Phase 07: Sebarin social posts.
    fn social_posts(&self) -> Vec<SocialPost> {
        self.inner.social_posts()
    }
    fn social_post(&self, id: &str) -> Option<SocialPost> {
        self.inner.social_post(id)
    }
    fn add_social_post(
        &mut self,
        content: &str,
        account_ids: Vec<String>,
        platforms: Vec<String>,
        scheduled_at: Option<String>,
        source: &str,
    ) -> String {
        mutate!(
            self,
            self.inner
                .add_social_post(content, account_ids, platforms, scheduled_at, source)
        )
    }
    fn set_social_accounts(
        &mut self,
        id: &str,
        account_ids: Vec<String>,
        platforms: Vec<String>,
    ) -> bool {
        mutate!(
            self,
            self.inner.set_social_accounts(id, account_ids, platforms)
        )
    }

    fn set_social_schedule(&mut self, id: &str, scheduled_at: Option<String>) -> bool {
        mutate!(self, self.inner.set_social_schedule(id, scheduled_at))
    }

    fn cancel_social_draft(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.cancel_social_draft(id))
    }
    fn record_sebarin_created(
        &mut self,
        draft_id: &str,
        sebarin_post_id: &str,
        scheduled_at: &str,
    ) -> bool {
        mutate!(
            self,
            self.inner
                .record_sebarin_created(draft_id, sebarin_post_id, scheduled_at)
        )
    }
    fn record_sebarin_status(
        &mut self,
        draft_id: &str,
        status: SocialPostStatus,
        error: Option<String>,
    ) -> bool {
        mutate!(
            self,
            self.inner.record_sebarin_status(draft_id, status, error)
        )
    }

    // Phase 08: Zapsend file transfers.
    fn transfers(&self) -> Vec<Transfer> {
        self.inner.transfers()
    }
    fn transfer(&self, id: &str) -> Option<Transfer> {
        self.inner.transfer(id)
    }
    fn add_transfer(
        &mut self,
        file_name: &str,
        size_bytes: Option<u64>,
        target_host: &str,
        source: &str,
    ) -> String {
        mutate!(
            self,
            self.inner
                .add_transfer(file_name, size_bytes, target_host, source)
        )
    }
    fn cancel_transfer_draft(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.cancel_transfer_draft(id))
    }
    fn record_zapsend_sent(&mut self, transfer_id: &str, bytes: u64) -> bool {
        mutate!(self, self.inner.record_zapsend_sent(transfer_id, bytes))
    }
    fn record_zapsend_failed(&mut self, transfer_id: &str, error: String) -> bool {
        mutate!(self, self.inner.record_zapsend_failed(transfer_id, error))
    }
    fn record_received_files(&mut self, files: Vec<(String, u64)>) -> Vec<String> {
        mutate!(self, self.inner.record_received_files(files))
    }
    fn add_pull_transfer(&mut self, host: &str, file_filter: &str) -> String {
        mutate!(self, self.inner.add_pull_transfer(host, file_filter))
    }
    fn record_zapsend_pulled(&mut self, transfer_id: &str, files: Vec<PulledFile>) -> bool {
        mutate!(self, self.inner.record_zapsend_pulled(transfer_id, files))
    }
    fn record_zapsend_pull_failed(&mut self, transfer_id: &str, error: String) -> bool {
        mutate!(
            self,
            self.inner.record_zapsend_pull_failed(transfer_id, error)
        )
    }

    // Phase 09: Lark / OpenBot adoption. Same write-through rule as
    // everything else: delegate to the in-memory store, then persist
    // the whole snapshot.
    fn actors(&self) -> Vec<Actor> {
        self.inner.actors()
    }
    fn external_actors(&self) -> Vec<Actor> {
        self.inner.external_actors()
    }
    fn add_external_actor(&mut self, name: &str, handle: &str) -> String {
        mutate!(self, self.inner.add_external_actor(name, handle))
    }
    fn inbox_for_actor(&self, actor_id: &str) -> Vec<InboxItem> {
        self.inner.inbox_for_actor(actor_id)
    }
    fn inbox_count(&self, actor_id: &str) -> usize {
        self.inner.inbox_count(actor_id)
    }
    fn post_to_inbox(&mut self, actor_id: &str, thread_id: &str, text: &str, kind: &str) -> String {
        mutate!(
            self,
            self.inner.post_to_inbox(actor_id, thread_id, text, kind)
        )
    }
    fn mark_inbox_read(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.mark_inbox_read(id))
    }
    fn agent_running(&self, agent: &str) -> bool {
        self.inner.agent_running(agent)
    }
    fn handoff_for_room(&self, room_id: &str) -> Option<RoomHandoff> {
        self.inner.handoff_for_room(room_id)
    }
    fn request_handoff(
        &mut self,
        room_id: &str,
        from: &str,
        to: &str,
        text: &str,
    ) -> HandoffOutcome {
        mutate!(self, self.inner.request_handoff(room_id, from, to, text))
    }
    fn reset_hops(&mut self, room_id: &str) {
        mutate!(self, self.inner.reset_hops(room_id))
    }
    fn release_held_handoff(&mut self, room_id: &str) -> bool {
        mutate!(self, self.inner.release_held_handoff(room_id))
    }
    fn policy_rules(&self) -> Vec<PolicyRule> {
        self.inner.policy_rules()
    }
    fn policy_audit(&self) -> Vec<PolicyAudit> {
        self.inner.policy_audit()
    }
    fn add_policy_rule(
        &mut self,
        name: &str,
        tool: &str,
        effect: PolicyEffect,
        initiator: Option<InitiatorKind>,
        pattern: Option<String>,
        project: Option<String>,
    ) -> String {
        mutate!(
            self,
            self.inner
                .add_policy_rule(name, tool, effect, initiator, pattern, project)
        )
    }
    fn add_policy_rule_full(
        &mut self,
        name: &str,
        tool: &str,
        intent: Option<String>,
        agent: Option<String>,
        initiator: Option<InitiatorKind>,
        pattern: Option<String>,
        project: Option<String>,
        effect: PolicyEffect,
    ) -> Result<String, String> {
        mutate!(
            self,
            self.inner.add_policy_rule_full(
                name, tool, intent, agent, initiator, pattern, project, effect
            )
        )
    }
    fn update_policy_rule(
        &mut self,
        id: &str,
        name: &str,
        tool: &str,
        intent: Option<String>,
        agent: Option<String>,
        initiator: Option<InitiatorKind>,
        pattern: Option<String>,
        project: Option<String>,
        effect: PolicyEffect,
    ) -> Result<(), String> {
        mutate!(
            self,
            self.inner.update_policy_rule(
                id, name, tool, intent, agent, initiator, pattern, project, effect
            )
        )
    }
    fn delete_policy_rule(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_policy_rule(id))
    }
    fn evaluate_policy(
        &self,
        tool: &str,
        intent: Option<&str>,
        agent: &str,
        initiator: InitiatorKind,
        command: &str,
        project: Option<&str>,
    ) -> (PolicyDecision, Option<String>) {
        self.inner
            .evaluate_policy(tool, intent, agent, initiator, command, project)
    }
    fn evaluate_and_audit(
        &mut self,
        tool: &str,
        intent: Option<&str>,
        agent: &str,
        initiator: InitiatorKind,
        command: &str,
        project: Option<&str>,
    ) -> PolicyDecision {
        mutate!(
            self,
            self.inner
                .evaluate_and_audit(tool, intent, agent, initiator, command, project)
        )
    }
    fn set_always_allow(&mut self, tool: &str, pattern: &str, project: &str) -> String {
        mutate!(self, self.inner.set_always_allow(tool, pattern, project))
    }
    fn remove_always_allow(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.remove_always_allow(id))
    }
    fn queue_for_agent(&self, agent: &str) -> Vec<QueueItem> {
        self.inner.queue_for_agent(agent)
    }
    fn queue_items(&self) -> Vec<QueueItem> {
        self.inner.queue_items()
    }
    fn enqueue(&mut self, agent: &str, title: &str) -> String {
        mutate!(self, self.inner.enqueue(agent, title))
    }
    fn enqueue_linked(
        &mut self,
        agent: &str,
        title: &str,
        task_id: Option<String>,
        runner: Option<RunnerId>,
    ) -> String {
        mutate!(
            self,
            self.inner.enqueue_linked(agent, title, task_id, runner)
        )
    }
    fn set_queue_runner(&mut self, id: &str, runner: Option<RunnerId>) -> bool {
        mutate!(self, self.inner.set_queue_runner(id, runner))
    }
    fn pause_queue_item(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.pause_queue_item(id))
    }
    fn resume_queue_item(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.resume_queue_item(id))
    }
    fn cancel_queue_item(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.cancel_queue_item(id))
    }
    fn start_next_queued(&mut self, agent: &str) -> Option<String> {
        mutate!(self, self.inner.start_next_queued(agent))
    }
    // Phase 13: runner claim / report / progress. Each call is one
    // `mutate!` (one persist), so the claim and its run record,
    // task flip, and progress card land in SQLite together.
    fn runner_claims(&self) -> Vec<RunnerClaim> {
        self.inner.runner_claims()
    }
    fn runner_runs(&self) -> Vec<RunnerRun> {
        self.inner.runner_runs()
    }
    fn runner_states(&self) -> Vec<RunnerState> {
        self.inner.runner_states()
    }
    fn claim_queue_item(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> Result<ClaimReceipt, ClaimError> {
        mutate!(
            self,
            self.inner
                .claim_queue_item(queue_id, runner, now, lease_secs)
        )
    }
    fn reap_expired_claims(&mut self, now: u64) -> Vec<String> {
        mutate!(self, self.inner.reap_expired_claims(now))
    }
    fn touch_runner_claim(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> bool {
        mutate!(
            self,
            self.inner
                .touch_runner_claim(queue_id, runner, now, lease_secs)
        )
    }
    fn runner_heartbeat(&mut self, runner: RunnerId, status: RunnerStatus, now: u64) {
        mutate!(self, self.inner.runner_heartbeat(runner, status, now))
    }
    fn runner_status_views(&self, now: u64) -> Vec<RunnerStateView> {
        self.inner.runner_status_views(now)
    }
    fn report_runner_result(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        outcome: ReportOutcome,
        summary: &str,
        detail: &str,
        needs_approval: Option<RunnerApprovalRequest>,
        now: u64,
    ) -> Result<(), ReportError> {
        mutate!(
            self,
            self.inner.report_runner_result(
                queue_id,
                runner,
                outcome,
                summary,
                detail,
                needs_approval,
                now
            )
        )
    }
    fn report_runner_result_named(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        sender: &str,
        outcome: ReportOutcome,
        summary: &str,
        detail: &str,
        needs_approval: Option<RunnerApprovalRequest>,
        now: u64,
    ) -> Result<(), ReportError> {
        mutate!(
            self,
            self.inner.report_runner_result_named(
                queue_id,
                runner,
                sender,
                outcome,
                summary,
                detail,
                needs_approval,
                now
            )
        )
    }
    fn runner_progress(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        step_label: &str,
        now: u64,
    ) -> Result<ProgressCard, RunnerProgressError> {
        mutate!(
            self,
            self.inner
                .runner_progress(queue_id, runner, step_label, now)
        )
    }
    // Phase 14: chat-to-task trait methods delegate to the inner
    // store (write-through: `mutate!` persists after).
    fn chat_intents(&self) -> Vec<ChatIntentRecord> {
        self.inner.chat_intents()
    }
    fn process_chat_message(
        &mut self,
        message_id: &str,
        today: (i32, u32, u32),
        hermes_available: bool,
    ) -> ChatProcessOutcome {
        mutate!(
            self,
            self.inner
                .process_chat_message(message_id, today, hermes_available)
        )
    }
    fn resolve_chat_with_hermes(
        &mut self,
        message_id: &str,
        reply_text: &str,
        sender: &str,
    ) -> Option<String> {
        mutate!(
            self,
            self.inner
                .resolve_chat_with_hermes(message_id, reply_text, sender)
        )
    }
    fn apply_hermes_task(
        &mut self,
        message_id: &str,
        title: &str,
        today: (i32, u32, u32),
    ) -> Option<(String, Option<String>, String)> {
        mutate!(self, self.inner.apply_hermes_task(message_id, title, today))
    }
    // Phase 16: A2A trait methods delegate to the inner store
    // (write-through: `mutate!` persists after).
    fn a2a_tasks(&self) -> Vec<A2aTask> {
        self.inner.a2a_tasks()
    }
    fn a2a_task(&self, id: &str) -> Option<A2aTask> {
        self.inner.a2a_task(id)
    }
    fn upsert_a2a_task(&mut self, row: A2aTask) {
        mutate!(self, self.inner.upsert_a2a_task(row))
    }
    fn set_a2a_task_state(&mut self, id: &str, state: &str) -> bool {
        mutate!(self, self.inner.set_a2a_task_state(id, state))
    }
    fn take_next_a2a_num(&mut self) -> u32 {
        mutate!(self, self.inner.take_next_a2a_num())
    }
    fn take_next_remote_agent_num(&mut self) -> u32 {
        mutate!(self, self.inner.take_next_remote_agent_num())
    }
    fn remote_agents(&self) -> Vec<RemoteAgent> {
        self.inner.remote_agents()
    }
    fn remote_agent(&self, id: &str) -> Option<RemoteAgent> {
        self.inner.remote_agent(id)
    }
    fn add_remote_agent(
        &mut self,
        name: &str,
        card_url: &str,
        card_json: &str,
        endpoint_url: &str,
        protocol_binding: &str,
        tenant: Option<String>,
        token: Option<String>,
    ) -> String {
        mutate!(
            self,
            self.inner.add_remote_agent(
                name,
                card_url,
                card_json,
                endpoint_url,
                protocol_binding,
                tenant,
                token,
            )
        )
    }
    fn remove_remote_agent(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.remove_remote_agent(id))
    }
    fn delegate_task_a2a(
        &mut self,
        task_id: &str,
        agent_name: &str,
        remote_agent_id: &str,
    ) -> Option<String> {
        mutate!(
            self,
            self.inner
                .delegate_task_a2a(task_id, agent_name, remote_agent_id)
        )
    }
    fn take_next_external_agent_num(&mut self) -> u32 {
        mutate!(self, self.inner.take_next_external_agent_num())
    }
    fn external_agents(&self) -> Vec<ExternalAgent> {
        self.inner.external_agents()
    }
    fn external_agent(&self, id: &str) -> Option<ExternalAgent> {
        self.inner.external_agent(id)
    }
    fn add_external_agent(
        &mut self,
        name: &str,
        token_hash: &str,
        rooms: Vec<String>,
        tenants: Vec<String>,
        require_approval: bool,
        created_at: u64,
    ) -> String {
        mutate!(
            self,
            self.inner.add_external_agent(
                name,
                token_hash,
                rooms,
                tenants,
                require_approval,
                created_at
            )
        )
    }
    fn revoke_external_agent(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.revoke_external_agent(id))
    }
    fn activate_external_agent(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.activate_external_agent(id))
    }
    fn delegate_task_external(
        &mut self,
        task_id: &str,
        agent_name: &str,
        external_agent_id: &str,
        tenant: &str,
    ) -> Option<String> {
        mutate!(
            self,
            self.inner
                .delegate_task_external(task_id, agent_name, external_agent_id, tenant)
        )
    }
    fn requeue_queue_item(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.requeue_queue_item(id))
    }
    // Phase 21: trait methods delegate to the inner store
    // (write-through: `mutate!` persists after).
    fn agent_connections(&self) -> Vec<AgentConnection> {
        self.inner.agent_connections()
    }
    fn agent_connection(&self, id: &str) -> Option<AgentConnection> {
        self.inner.agent_connection(id)
    }
    fn add_agent_connection(
        &mut self,
        name: &str,
        slug: &str,
        cli_command: Option<String>,
        cli_args: Vec<String>,
        acp_endpoint: Option<String>,
        default_model: Option<String>,
    ) -> Result<String, String> {
        mutate!(
            self,
            self.inner.add_agent_connection(
                name,
                slug,
                cli_command,
                cli_args,
                acp_endpoint,
                default_model
            )
        )
    }
    fn remove_agent_connection(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.remove_agent_connection(id))
    }
    fn set_agent_connection_status(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
    ) -> bool {
        mutate!(
            self,
            self.inner
                .set_agent_connection_status(id, status, last_checked)
        )
    }
    fn set_agent_connection_probe(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
        login_hint: Option<String>,
    ) -> bool {
        mutate!(
            self,
            self.inner
                .set_agent_connection_probe(id, status, last_checked, login_hint)
        )
    }
    fn agent_threads(&self) -> Vec<AgentThread> {
        self.inner.agent_threads()
    }
    fn agent_thread(&self, id: &str) -> Option<AgentThread> {
        self.inner.agent_thread(id)
    }
    fn threads_for_room(&self, room_id: &str) -> Vec<AgentThread> {
        self.inner.threads_for_room(room_id)
    }
    fn add_agent_thread(
        &mut self,
        channel_room_id: &str,
        project_id: &str,
        agent_id: &ExternalAgentId,
        title: &str,
    ) -> Option<String> {
        mutate!(
            self,
            self.inner
                .add_agent_thread(channel_room_id, project_id, agent_id, title)
        )
    }
    fn set_thread_approval_mode(&mut self, id: &str, mode: ApprovalMode) -> bool {
        mutate!(self, self.inner.set_thread_approval_mode(id, mode))
    }
    fn set_thread_status(&mut self, id: &str, status: AgentThreadStatus) -> bool {
        mutate!(self, self.inner.set_thread_status(id, status))
    }
    fn handoff_thread(&mut self, id: &str, new_agent_id: &ExternalAgentId) -> bool {
        mutate!(self, self.inner.handoff_thread(id, new_agent_id))
    }
    fn thread_turns(&self, thread_id: &str) -> Vec<ThreadTurn> {
        self.inner.thread_turns(thread_id)
    }
    fn thread_turn(&self, thread_id: &str, n: u32) -> Option<ThreadTurn> {
        self.inner.thread_turn(thread_id, n)
    }
    fn add_thread_turn(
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
        mutate!(
            self,
            self.inner.add_thread_turn(
                thread_id,
                prompt,
                summary,
                files_changed,
                added,
                removed,
                base_commit,
                head_commit
            )
        )
    }
    fn approve_thread_turn(&mut self, thread_id: &str, n: u32) -> bool {
        mutate!(self, self.inner.approve_thread_turn(thread_id, n))
    }
    fn reject_thread_turn(&mut self, thread_id: &str, n: u32) -> bool {
        mutate!(self, self.inner.reject_thread_turn(thread_id, n))
    }
    fn can_ship_thread(&self, thread_id: &str) -> bool {
        self.inner.can_ship_thread(thread_id)
    }
    fn set_thread_worktree_path(&mut self, id: &str, path: &str) -> bool {
        mutate!(self, self.inner.set_thread_worktree_path(id, path))
    }
    fn try_start_turn(&mut self, thread_id: &str) -> Result<u32, &'static str> {
        mutate!(self, self.inner.try_start_turn(thread_id))
    }
    fn clear_turn_running(&mut self, thread_id: &str) -> bool {
        mutate!(self, self.inner.clear_turn_running(thread_id))
    }
    fn ensure_thread_approval(&mut self, thread_id: &str, n: u32) -> Option<String> {
        mutate!(self, self.inner.ensure_thread_approval(thread_id, n))
    }
    fn task_owner(&self, task_id: &str) -> Option<TaskOwnership> {
        self.inner.task_owner(task_id)
    }
    fn task_owners(&self) -> Vec<TaskOwnership> {
        self.inner.task_owners()
    }
    fn set_task_owner(&mut self, task_id: &str, owner: &str) -> bool {
        mutate!(self, self.inner.set_task_owner(task_id, owner))
    }
    fn reassign_task(&mut self, task_id: &str, new_owner: &str) -> bool {
        mutate!(self, self.inner.reassign_task(task_id, new_owner))
    }
    fn stop_task(&mut self, task_id: &str) -> bool {
        mutate!(self, self.inner.stop_task(task_id))
    }
    fn resume_task(&mut self, task_id: &str) -> bool {
        mutate!(self, self.inner.resume_task(task_id))
    }
    fn archive_task(&mut self, task_id: &str) -> bool {
        mutate!(self, self.inner.archive_task(task_id))
    }
    fn add_routine(
        &mut self,
        name: &str,
        agent: &str,
        schedule_minutes: u32,
    ) -> Result<String, String> {
        mutate!(self, self.inner.add_routine(name, agent, schedule_minutes))
    }
    fn record_routine_failure(&mut self, id: &str, reason: &str) -> bool {
        mutate!(self, self.inner.record_routine_failure(id, reason))
    }
    fn record_routine_success(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.record_routine_success(id))
    }
    fn routine_fire(&mut self, id: &str) -> RoutineFire {
        mutate!(self, self.inner.routine_fire(id))
    }

    fn init_routine_dues(&mut self, now: u64) -> Vec<String> {
        mutate!(self, self.inner.init_routine_dues(now))
    }

    fn execute_routine(&mut self, id: &str, now: u64) -> RoutineRunOutcome {
        mutate!(self, self.inner.execute_routine(id, now))
    }
    fn thread_todos(&self, room_id: &str) -> Vec<ThreadTodo> {
        self.inner.thread_todos(room_id)
    }
    fn add_thread_todo(&mut self, room_id: &str, text: &str, by: &str) -> String {
        mutate!(self, self.inner.add_thread_todo(room_id, text, by))
    }
    fn toggle_thread_todo(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.toggle_thread_todo(id))
    }
    fn revise_skill(&mut self, id: &str, expected_version: u32, name: &str) -> Result<(), String> {
        mutate!(self, self.inner.revise_skill(id, expected_version, name))
    }
    fn skill_revisions(&self, id: &str) -> Vec<AgentSkill> {
        self.inner.skill_revisions(id)
    }
    fn install_skill_revision(&mut self, id: &str, version: u32) -> bool {
        mutate!(self, self.inner.install_skill_revision(id, version))
    }
    fn create_skill_draft(&mut self, name: &str, agent: &str) -> String {
        mutate!(self, self.inner.create_skill_draft(name, agent))
    }
    fn save_skill_draft(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.save_skill_draft(id))
    }
    fn skill_drafts(&self) -> Vec<SkillDraft> {
        self.inner.skill_drafts()
    }
    fn mcp_tools(&self) -> Vec<McpTool> {
        self.inner.mcp_tools()
    }
    fn set_tool_approval(&mut self, tool: &str, requires_approval: bool) -> bool {
        mutate!(self, self.inner.set_tool_approval(tool, requires_approval))
    }
    fn tool_requires_approval(&self, tool: &str) -> bool {
        self.inner.tool_requires_approval(tool)
    }
    fn load_mcp_tools(&mut self, query: &str) -> Vec<String> {
        mutate!(self, self.inner.load_mcp_tools(query))
    }
    fn load_mcp_tools_for_agent(&mut self, agent: &str, query: &str) -> Vec<String> {
        mutate!(self, self.inner.load_mcp_tools_for_agent(agent, query))
    }
    fn loaded_mcp_tools(&self, agent: &str) -> Vec<String> {
        self.inner.loaded_mcp_tools(agent)
    }
    fn progress_cards(&self) -> Vec<ProgressCard> {
        self.inner.progress_cards()
    }
    fn progress_for_room(&self, room_id: &str) -> Vec<ProgressCard> {
        self.inner.progress_for_room(room_id)
    }
    fn start_progress(
        &mut self,
        agent: &str,
        room_id: &str,
        title: &str,
        steps: Vec<String>,
        context: &str,
    ) -> Option<String> {
        mutate!(
            self,
            self.inner
                .start_progress(agent, room_id, title, steps, context)
        )
    }
    fn advance_progress(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.advance_progress(id))
    }
    fn interrupt_progress(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.interrupt_progress(id))
    }
    fn resume_progress(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.resume_progress(id))
    }
    fn commands(&self) -> Vec<CommandDef> {
        self.inner.commands()
    }
    fn add_command(
        &mut self,
        name: &str,
        layer: CommandLayer,
        command: &str,
        dry_run: bool,
        domain: &str,
        skill_pack: &str,
    ) -> String {
        mutate!(
            self,
            self.inner
                .add_command(name, layer, command, dry_run, domain, skill_pack)
        )
    }
    fn run_command(&mut self, id: &str, dry_run: bool, args_json: &str) -> CommandResult {
        mutate!(self, self.inner.run_command(id, dry_run, args_json))
    }
    fn activity_events(&self) -> Vec<ActivityEvent> {
        self.inner.activity_events()
    }
    fn activity_for_thread(&self, thread_id: &str) -> Vec<ActivityEvent> {
        self.inner.activity_for_thread(thread_id)
    }
    fn activity_for_agent(&self, actor: &str) -> Vec<ActivityEvent> {
        self.inner.activity_for_agent(actor)
    }
    fn activity_for_run(&self, run_id: &str) -> Vec<ActivityEvent> {
        self.inner.activity_for_run(run_id)
    }
    fn log_activity(
        &mut self,
        thread_id: &str,
        actor: &str,
        kind: ActivityKind,
        text: &str,
        run_id: Option<String>,
    ) -> String {
        mutate!(
            self,
            self.inner
                .log_activity(thread_id, actor, kind, text, run_id)
        )
    }
    fn transfer_manifest(&self, id: &str) -> Option<TransferManifest> {
        self.inner.transfer_manifest(id)
    }
    fn set_transfer_manifest(&mut self, id: &str, manifest: TransferManifest) -> bool {
        mutate!(self, self.inner.set_transfer_manifest(id, manifest))
    }
    fn verify_transfer_manifest(&mut self, id: &str, sha256: &str) -> bool {
        mutate!(self, self.inner.verify_transfer_manifest(id, sha256))
    }
    fn record_received_file_with_manifest(
        &mut self,
        file_name: &str,
        size_bytes: u64,
        sha256: &str,
        owner: &str,
        recipients: Vec<String>,
    ) -> String {
        mutate!(
            self,
            self.inner.record_received_file_with_manifest(
                file_name, size_bytes, sha256, owner, recipients
            )
        )
    }
    fn agent_definition(&self, agent_id: &str) -> AgentDefinition {
        self.inner.agent_definition(agent_id)
    }
    fn agent_definitions(&self) -> Vec<AgentDefinition> {
        self.inner.agent_definitions()
    }
    fn update_agent_definition(
        &mut self,
        agent_id: &str,
        runtime: &str,
        workspace_path: &str,
        instructions: &str,
        repo_instructions: &str,
    ) -> bool {
        mutate!(
            self,
            self.inner.update_agent_definition(
                agent_id,
                runtime,
                workspace_path,
                instructions,
                repo_instructions
            )
        )
    }
    // Phase 10: deletes, document meta, routines/skills/memories,
    // agent profile, workspace settings, seed cleanup, mail history.
    fn delete_task(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_task(id))
    }
    fn update_message(&mut self, id: &str, text: &str) -> bool {
        mutate!(self, self.inner.update_message(id, text))
    }
    fn delete_message(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_message(id))
    }
    fn update_document_meta(
        &mut self,
        id: &str,
        title: Option<String>,
        status: Option<String>,
        tag: Option<String>,
    ) -> bool {
        mutate!(
            self,
            self.inner.update_document_meta(id, title, status, tag)
        )
    }
    fn delete_document(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_document(id))
    }
    fn delete_project(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_project(id))
    }
    fn delete_room(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_room(id))
    }
    fn delete_routine(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_routine(id))
    }
    fn set_skill_status(&mut self, id: &str, status: SkillStatus) -> bool {
        mutate!(self, self.inner.set_skill_status(id, status))
    }
    fn add_skill(&mut self, name: &str, agent: &str) -> String {
        mutate!(self, self.inner.add_skill(name, agent))
    }
    fn delete_skill(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_skill(id))
    }
    fn add_memory(&mut self, text: &str) -> String {
        mutate!(self, self.inner.add_memory(text))
    }
    fn delete_memory(&mut self, id: &str) -> bool {
        mutate!(self, self.inner.delete_memory(id))
    }
    fn update_agent_profile(
        &mut self,
        agent_id: &str,
        capabilities: Vec<String>,
        tools: Vec<String>,
        instructions: &str,
    ) -> bool {
        mutate!(
            self,
            self.inner
                .update_agent_profile(agent_id, capabilities, tools, instructions)
        )
    }
    fn workspace_settings(&self) -> WorkspaceSettings {
        self.inner.workspace_settings()
    }
    fn set_workspace_settings(&mut self, settings: WorkspaceSettings) {
        mutate!(self, self.inner.set_workspace_settings(settings))
    }
    fn clear_seed_data(&mut self) -> SeedCleanup {
        mutate!(self, self.inner.clear_seed_data())
    }
    fn record_manual_mail_send(&mut self, to: &str, subject: &str) -> String {
        mutate!(self, self.inner.record_manual_mail_send(to, subject))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::{ApprovalStatus, ChatAction, Priority, TaskUpdate};

    fn temp_path(name: &str) -> PathBuf {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        // Keep the tempdir alive by leaking it: the file must survive
        // the reopen below, and the OS cleans /tmp anyway.
        let _ = Box::leak(Box::new(dir));
        path
    }

    #[test]
    fn migrations_apply_on_empty_file_and_seed_matches_memory() {
        let path = temp_path("empty.db");
        let store = SqliteStore::open(&path).unwrap();
        assert!(path.exists());
        // Migration 015: the Phase 09 tables plus the Phase 10
        // workspace_settings table exist even on a fresh DB (same
        // regression guard as 013 above). Migration 017 (Phase
        // 12, Telegram): the three adapter tables. This guard
        // caught a real miss: `sqlx::migrate!` did not pick the
        // new file up in a cached release build of paws-sqlite,
        // so a fresh DB opened without `telegram_state` until
        // the crate was rebuilt (23 Nov 2026).
        for table in [
            "external_actors",
            "inbox_items",
            "room_handoffs",
            "policy_rules",
            "policy_audit",
            "queue_items",
            "task_owners",
            "thread_todos",
            "skill_drafts",
            "skill_revisions",
            "mcp_tools",
            "mcp_loads",
            "progress_cards",
            "commands",
            "activity_events",
            "agent_definitions",
            "workspace_settings",
            "telegram_state",
            "telegram_chats",
            "telegram_denied",
            "runner_claims",
            "runner_runs",
            "runner_state",
            "chat_intents",
            "a2a_tasks",
            "a2a_remote_agents",
            // Migration 027 (Phase 31): invited external agents.
            "external_agents",
            "user_ai_accounts",
        ] {
            let n: i64 = store
                .rt
                .block_on(async {
                    sqlx::query_scalar(
                        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
                    )
                    .bind(table)
                    .fetch_one(&store.pool)
                    .await
                })
                .unwrap();
            assert_eq!(n, 1, "missing Phase 09 table {table}");
        }
        // Migration 025 (Phase 23 follow-up): `user_ai_accounts`
        // constrains UNIQUE(username COLLATE NOCASE, provider). 024
        // created it case-sensitive; the NOCASE change lives in 025
        // because an applied migration must never be edited
        // (e1d2eaf edited 024 in place and sqlx refused it with
        // Migrate(VersionMismatch(24)) on the live database).
        let ai_sql: String = store
            .rt
            .block_on(async {
                sqlx::query_scalar(
                    "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'user_ai_accounts'",
                )
                .fetch_one(&store.pool)
                .await
            })
            .unwrap();
        assert!(
            ai_sql.contains("COLLATE NOCASE"),
            "user_ai_accounts must constrain UNIQUE(username COLLATE NOCASE, provider), got: {ai_sql}"
        );
        // Seed policy rules (9 + pol11, Phase 19) and MCP registry (8) persist too.
        assert_eq!(store.policy_rules().len(), 10);
        assert_eq!(store.mcp_tools().len(), 8);
        assert_eq!(store.commands().len(), 3);
        // Phase 10: a fresh database starts empty. System
        // definitions (3 members, 6 agents) are there; user content
        // is not.
        assert_eq!(store.projects().len(), 0);
        assert_eq!(store.tasks().len(), 0);
        assert_eq!(store.tasks_by_status(TaskStatus::Todo).len(), 0);
        assert_eq!(store.documents().len(), 0);
        assert_eq!(store.members().len(), 3);
        assert_eq!(store.agents().len(), 6);
        assert_eq!(store.approvals().len(), 0);
        assert_eq!(store.pending_approval_count(), 0);
        assert_eq!(store.routines().len(), 0);
        assert_eq!(store.agent_skills().len(), 0);
        assert_eq!(store.memories().len(), 0);
        assert_eq!(store.unread_count(), 0);
        assert_eq!(store.document_backlinks("d7").len(), 0);
        assert_eq!(store.workspace_settings(), WorkspaceSettings::default());
    }

    #[test]
    fn sqlite_round_trip_tasks_messages_approvals() {
        let path = temp_path("roundtrip.db");
        let project_id;
        let room_id;
        let task_id;
        let message_id;
        let approval_id;
        let routine_id;
        let memory_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            project_id = store.add_project("Paws Rewrite");
            room_id = store.add_room(&project_id, "paws-rewrite");
            task_id = store.add_task(&project_id, "Tugas SQLite");
            store.add_checklist_item(&task_id, "Langkah satu");
            store.add_comment(&task_id, "Arya", "Catatan");
            store.update_task(
                &task_id,
                TaskUpdate {
                    priority: Some(Priority::High),
                    ..Default::default()
                },
            );
            message_id = store.add_message(&room_id, "Arya", "Pesan SQLite @Arya", None);
            let draft_msg = store.add_message(&room_id, "Arya", "Pengumuman rilis.", None);
            let draft_id = store.message_to_social_draft(&draft_msg).unwrap();
            approval_id = store.social_post(&draft_id).unwrap().approval_id;
            assert!(store.decide_approval(&approval_id, true));
            assert!(store.delegate_task(&task_id, "Code Agent"));
            routine_id = store.add_routine("Cek harian", "Task Agent", 60).unwrap();
            assert!(store.set_routine_enabled(&routine_id, true));
            memory_id = store.add_memory("Paws pakai Rust");
            assert!(store.mark_memory_reviewed(&memory_id));
        }
        // Reopen the same file: everything must still be there.
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.projects().len(), 1);
        assert_eq!(store.project(&project_id).unwrap().name, "Paws Rewrite");
        assert_eq!(store.rooms_for_project(&project_id).len(), 1);
        let task = store.task(&task_id).unwrap();
        assert_eq!(task.title, "Tugas SQLite");
        assert_eq!(task.priority, Priority::High);
        assert_eq!(task.checklist.len(), 1);
        assert_eq!(task.checklist[0].text, "Langkah satu");
        assert_eq!(task.comments.len(), 1);
        assert_eq!(task.comments[0].author, "Arya");
        let message = store.message(&message_id).unwrap();
        assert_eq!(message.text, "Pesan SQLite @Arya");
        let approval = store
            .approvals()
            .into_iter()
            .find(|a| a.id == approval_id)
            .unwrap();
        assert_eq!(approval.status, ApprovalStatus::Approved);
        assert_eq!(store.pending_approval_count(), 0);
        assert_eq!(store.task(&task_id).unwrap().assignee, "Code Agent");
        assert_eq!(store.delegations().len(), 1);
        assert!(
            store
                .routines()
                .into_iter()
                .find(|r| r.id == routine_id)
                .unwrap()
                .enabled
        );
        assert!(
            store
                .memories()
                .into_iter()
                .find(|m| m.id == memory_id)
                .unwrap()
                .reviewed
        );
        // The mention notification and the approval-decision
        // notification were generated and persisted too.
        assert_eq!(store.unread_count(), 2);
        assert!(store
            .notifications()
            .iter()
            .any(|n| n.kind == paws_core::NotificationKind::Mention));
        // Counters survived: the next task id does not collide.
        let mut store = store;
        assert_eq!(store.add_task(&project_id, "Sesudah reopen"), "t14");
        let store = SqliteStore::open(&path).unwrap();
        assert!(store.task("t14").is_some());
        // Phase 10: deletes and settings persist across a restart.
        let mut store = store;
        assert!(store.delete_task("t14"));
        assert!(store.task("t14").is_none());
        let mut settings = store.workspace_settings();
        settings.agent_send_without_approval = true;
        store.set_workspace_settings(settings);
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert!(store.workspace_settings().agent_send_without_approval);
        assert!(store.task("t14").is_none());
    }

    #[test]
    fn sqlite_routine_due_time_round_trip_and_pol11() {
        // Phase 19: migration 021 adds `next_due_epoch` and
        // the pol11 rule; both must survive a reopen, and the
        // watcher path must work through the SqliteStore
        // (write-through `mutate!`), not only in memory.
        let path = temp_path("routine_due.db");
        let now = 1_795_478_400u64;
        let routine_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            // Fresh database: 9 seed rules + pol11.
            assert_eq!(store.policy_rules().len(), 10);
            assert!(store
                .policy_rules()
                .iter()
                .any(|r| r.id == "pol11" && r.tool == "create_task"));
            store.add_project("Paws Rewrite");
            routine_id = store.add_routine("Cek harian", "Task Agent", 60).unwrap();
            assert!(store.set_routine_enabled(&routine_id, true));
            let inited = store.init_routine_dues(now);
            assert_eq!(inited, vec![routine_id.clone()]);
            // Execute two hours later: the jittered interval (at
            // most ~66 minutes for a 60-minute routine) has
            // passed, so the routine is due. (Forcing the due
            // time through `replace_snapshot` would NOT work: the
            // Phase 19 merge keeps the server's execution fields,
            // which is the behaviour under test elsewhere.)
            let outcome = store.execute_routine(&routine_id, now + 7200);
            assert!(matches!(outcome, RoutineRunOutcome::Ran { .. }));
        }
        let store = SqliteStore::open(&path).unwrap();
        let routine = store
            .routines()
            .into_iter()
            .find(|r| r.id == routine_id)
            .unwrap();
        // Due time advanced past the execution time and
        // persisted; the task + queue item the run created
        // persisted too.
        assert!(routine.next_due_epoch.unwrap() > (now + 7200) as i64);
        assert!(routine.next_run.contains("WIB"));
        assert_eq!(routine.last_run, "baru saja");
        assert_eq!(store.tasks().len(), 1);
        assert_eq!(store.queue_items().len(), 1);
        assert_eq!(
            store.queue_items()[0].task_id.as_deref(),
            Some(store.tasks()[0].id.as_str())
        );
    }

    #[test]
    fn replace_snapshot_round_trip() {
        let path = temp_path("replace.db");
        let mut mem = MemoryStore::new();
        let pid = mem.add_project("Paws Rewrite");
        mem.add_task(&pid, "Dari snapshot");
        let snap = mem.snapshot();
        let mut store = SqliteStore::open(&path).unwrap();
        store.replace_snapshot(snap);
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.tasks().len(), 1);
        assert_eq!(store.tasks().last().unwrap().title, "Dari snapshot");
    }

    #[test]
    fn chat_intents_persist_across_reopen() {
        // Phase 14: the dedupe record + its task, queue item, and
        // agent reply survive a restart, so a processed message
        // is never processed twice after a reopen.
        let path = temp_path("chat_intents.db");
        let mut store = SqliteStore::open(&path).unwrap();
        let pid = store.add_project("Kirana");
        let rid = store.add_room(&pid, "umum");
        let mid = store.add_message(
            &rid,
            "Arya",
            "buatkan task perbaiki landing Kirana besok",
            None,
        );
        let out = store.process_chat_message(&mid, (2026, 11, 24), false);
        let task_id = match out.action {
            ChatAction::CreatedTask { task_id, .. } => task_id,
            other => panic!("unexpected {other:?}"),
        };
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        let record = store
            .chat_intents()
            .into_iter()
            .find(|r| r.message_id == mid)
            .expect("chat intent record");
        assert_eq!(record.task_id.as_deref(), Some(task_id.as_str()));
        assert!(record.queue_id.is_some());
        assert!(record.reply_message_id.is_some());
        assert!(store.task(&task_id).is_some());
        // Reprocessing after reopen still dedupes to Ignored.
        let mut store = store;
        let again = store.process_chat_message(&mid, (2026, 11, 24), false);
        assert_eq!(again.action, ChatAction::Ignored);
        assert_eq!(store.tasks().len(), 1);
    }

    #[test]
    fn phase16_a2a_collections_survive_restart() {
        use paws_core::{A2aDirection, A2aTask};
        let path = temp_path("phase16.db");
        let remote_id;
        let task_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            remote_id = store.add_remote_agent(
                "Remote",
                "https://remote.example.com/.well-known/agent-card.json",
                "{\"name\":\"Remote\"}",
                "https://remote.example.com/",
                "HTTP+JSON",
                Some("task-agent".to_string()),
                Some("token-rahasia".to_string()),
            );
            assert_eq!(remote_id, "ra1");
            // A remote delegation records the remote agent id on
            // the queue item (migration 020 column).
            let pid = store.add_project("Paws Rewrite");
            let tid = store.add_task(&pid, "Tugas remote");
            let qid = store
                .delegate_task_a2a(&tid, "Task Agent", &remote_id)
                .expect("delegate a2a");
            assert_eq!(
                store
                    .queue_items()
                    .into_iter()
                    .find(|q| q.id == qid)
                    .unwrap()
                    .remote_agent
                    .as_deref(),
                Some(remote_id.as_str())
            );
            task_id = "a2a-1-0123456789abcdef".to_string();
            store.upsert_a2a_task(A2aTask {
                id: task_id.clone(),
                context_id: "ctx-1".to_string(),
                queue_id: Some(qid),
                paws_task_id: Some(tid),
                direction: A2aDirection::Out,
                agent_id: "task-agent".to_string(),
                remote_agent_id: Some(remote_id.clone()),
                remote_task_id: Some("remote-t1".to_string()),
                state: String::new(),
                approval_id: None,
                history_json: "[]".to_string(),
                result_text: None,
                error: None,
            });
            assert!(store.set_a2a_task_state(&task_id, "input-required"));
        }
        // Reopen the same file: rows, counters, and the remote
        // token must all still be there.
        let mut store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.remote_agents().len(), 1);
        let remote = store.remote_agent(&remote_id).unwrap();
        assert_eq!(remote.name, "Remote");
        assert_eq!(remote.endpoint_url, "https://remote.example.com/");
        assert_eq!(remote.protocol_binding, "HTTP+JSON");
        assert!(remote.has_token);
        assert_eq!(remote.auth_token.as_deref(), Some("token-rahasia"));
        assert_eq!(store.a2a_tasks().len(), 1);
        let row = store.a2a_task(&task_id).unwrap();
        assert_eq!(row.state, "input-required");
        assert_eq!(row.direction, A2aDirection::Out);
        assert_eq!(row.remote_task_id.as_deref(), Some("remote-t1"));
        // Counters never re-issue ids after a restart.
        assert_eq!(
            store.add_remote_agent(
                "Remote 2",
                "https://remote2.example.com/card",
                "{}",
                "https://remote2.example.com/",
                "JSONRPC",
                None,
                None,
            ),
            "ra2"
        );
        assert_eq!(store.take_next_a2a_num(), 2);
    }

    #[test]
    fn phase31_external_agents_survive_restart() {
        let path = temp_path("phase31.db");
        let ea_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            assert_eq!(store.external_agents().len(), 0);
            ea_id = store.add_external_agent(
                "Muse Budi",
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                vec!["rm1".to_string()],
                vec!["task-agent".to_string()],
                true,
                1_700_000_000,
            );
            assert_eq!(ea_id, "ea1");
            let ea = store.external_agent(&ea_id).unwrap();
            assert_eq!(ea.status, ExternalAgentStatus::Pending);
            assert!(ea.require_approval);
            // Revoke, then reopen: the revocation must survive
            // (a restart must never resurrect a revoked agent).
            assert!(store.revoke_external_agent(&ea_id));
        }
        let mut store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.external_agents().len(), 1);
        let ea = store.external_agent(&ea_id).unwrap();
        assert_eq!(ea.name, "Muse Budi");
        assert_eq!(ea.status, ExternalAgentStatus::Revoked);
        assert_eq!(ea.rooms, vec!["rm1".to_string()]);
        assert_eq!(ea.tenants, vec!["task-agent".to_string()]);
        assert!(ea.require_approval);
        assert_eq!(ea.created_at, 1_700_000_000);
        // The hash round-trips; the raw token was never stored
        // anywhere, so there is nothing else to check for.
        assert_eq!(
            ea.token_hash,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        );
        // Counters never re-issue ids after a restart.
        let ea2 = store.add_external_agent(
            "Muse Ani",
            "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
            vec![],
            vec!["task-agent".to_string()],
            false,
            1_700_000_001,
        );
        assert_eq!(ea2, "ea2");
        // Taking the next number consumes it (the counter moves
        // to 4), so the snapshot after the take shows 4.
        assert_eq!(store.take_next_external_agent_num(), 3);
        // A snapshot written by this store keeps the rows (the
        // hash is `#[serde(skip)]`, so it is absent from the
        // JSON, but the in-memory snapshot still carries it).
        let snap = store.snapshot();
        assert_eq!(snap.external_agents.len(), 2);
        assert_eq!(snap.next_external_agent_num, 4);
    }

    #[test]
    fn phase21_collections_survive_restart() {
        use paws_core::{AgentConnectionStatus, AgentThreadStatus, ApprovalMode, ExternalAgentId};
        let path = temp_path("phase21.db");
        let thread_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            // A fresh database seeds the 11 builtin connections.
            assert_eq!(store.agent_connections().len(), 11);
            let custom = store
                .add_agent_connection(
                    "Agent Saya",
                    "agent-saya",
                    Some("agent-saya".to_string()),
                    vec![],
                    None,
                    None,
                )
                .expect("valid custom agent");
            assert_eq!(custom, "ac-agent-saya");
            assert_eq!(store.agent_connections().len(), 12);
            // Probe status is server-owned state.
            assert!(store.set_agent_connection_status(
                "ac-claude-code",
                AgentConnectionStatus::Connected,
                Some(1_795_478_400)
            ));
            let pid = store.add_project("Paws Rewrite");
            let rid = store.add_room(&pid, "umum");
            thread_id = store
                .add_agent_thread(&rid, &pid, &ExternalAgentId::ClaudeCode, "Perbaiki landing")
                .expect("thread");
            assert_eq!(thread_id, "th1");
            let turn = store
                .add_thread_turn(
                    &thread_id,
                    "Buatkan rencana",
                    "Rencana",
                    2,
                    10,
                    3,
                    None,
                    Some("abc".to_string()),
                )
                .expect("turn");
            assert_eq!(turn, "th1-turn-1");
            assert!(store.approve_thread_turn(&thread_id, 1));
            assert!(store.can_ship_thread(&thread_id));
            assert!(store.handoff_thread(&thread_id, &ExternalAgentId::Codex));
            assert!(store.set_thread_approval_mode(&thread_id, ApprovalMode::Bypass));
            assert!(store.set_thread_status(&thread_id, AgentThreadStatus::Done));
        }
        // Reopen: connections, thread, turn, handoff, mode,
        // status, and the thread counter must all still be there.
        let mut store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.agent_connections().len(), 12);
        let conn = store.agent_connection("ac-claude-code").unwrap();
        assert_eq!(conn.status, AgentConnectionStatus::Connected);
        assert_eq!(conn.last_checked, Some(1_795_478_400));
        let custom = store.agent_connection("ac-agent-saya").unwrap();
        assert_eq!(custom.cli_command.as_deref(), Some("agent-saya"));
        let thread = store.agent_thread(&thread_id).unwrap();
        assert_eq!(thread.branch, "agent/claude-code-th1");
        assert_eq!(thread.agent_id, ExternalAgentId::Codex);
        assert_eq!(thread.turn_count, 1);
        assert_eq!(thread.approval_mode, ApprovalMode::Bypass);
        assert_eq!(thread.status, AgentThreadStatus::Done);
        assert_eq!(thread.handoffs.len(), 1);
        // Phase 22: the turn prompt survives a reopen, and the
        // running flag never does (memory-only: a reopened
        // server must never inherit a stuck run).
        assert_eq!(
            store.thread_turn(&thread_id, 1).unwrap().prompt,
            "Buatkan rencana"
        );
        assert_eq!(thread.running_turn, None);
        assert_eq!(thread.handoffs[0].from_agent, ExternalAgentId::ClaudeCode);
        assert_eq!(thread.handoffs[0].to_agent, ExternalAgentId::Codex);
        let turn = store.thread_turn(&thread_id, 1).unwrap();
        assert_eq!(turn.status, paws_core::TurnStatus::Approved);
        assert_eq!(turn.head_commit.as_deref(), Some("abc"));
        // Counters never re-issue ids after a restart.
        let pid = store.projects()[0].id.clone();
        let rid = store.rooms()[0].id.clone();
        assert_eq!(
            store
                .add_agent_thread(&rid, &pid, &ExternalAgentId::Codex, "Lanjut")
                .as_deref(),
            Some("th2")
        );
    }

    #[test]
    fn replace_snapshot_preserves_phase21_probe_status() {
        // Phase 21: a stale tab push must not roll a probed
        // connection back to NotLoggedIn, wipe a thread, or roll
        // an Approved turn back to PendingReview.
        use paws_core::{AgentConnectionStatus, ExternalAgentId};
        let path = temp_path("merge21.db");
        let mut store = SqliteStore::open(&path).unwrap();
        store.set_agent_connection_status(
            "ac-claude-code",
            AgentConnectionStatus::Connected,
            Some(1_795_478_400),
        );
        let pid = store.add_project("Kirana");
        let rid = store.add_room(&pid, "umum");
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
        let mut stale = store.snapshot();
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
        store.replace_snapshot(stale);
        let conn = store.agent_connection("ac-claude-code").unwrap();
        assert_eq!(conn.status, AgentConnectionStatus::Connected);
        assert_eq!(conn.last_checked, Some(1_795_478_400));
        assert_eq!(store.agent_threads().len(), 1);
        assert_eq!(store.thread_turns(&th).len(), 1);
        assert_eq!(
            store.thread_turn(&th, 1).unwrap().status,
            paws_core::TurnStatus::Approved
        );
        // The merge survives a reopen.
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.agent_threads().len(), 1);
        assert_eq!(store.thread_turns(&th).len(), 1);
    }

    #[test]
    fn replace_snapshot_preserves_server_created_records() {
        // Phase 14.1 regression: the live reply loop. A stale
        // tab pushes a snapshot without the chat_intents /
        // queue_items the watcher just created; the merge must
        // keep them, so the next watcher tick does NOT answer
        // the same message a second time.
        let path = temp_path("merge14_1.db");
        let mut store = SqliteStore::open(&path).unwrap();
        let pid = store.add_project("Kirana");
        let rid = store.add_room(&pid, "umum");
        let mid = store.add_message(&rid, "Arya", "hai", None);
        let out = store.process_chat_message(&mid, (2026, 11, 24), false);
        let reply_id = match out.action {
            ChatAction::Replied { reply_id } => reply_id,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(store.chat_intents().len(), 1);
        // Stale push: the tab never saw the reply or the intent.
        let mut stale = store.snapshot();
        stale.chat_intents.clear();
        stale.queue_items.clear();
        stale.runner_claims.clear();
        stale.runner_runs.clear();
        stale.progress_cards.clear();
        stale.policy_audit.clear();
        stale.messages.retain(|m| m.id != reply_id);
        stale.next_message_num = 4;
        store.replace_snapshot(stale);
        assert_eq!(
            store.chat_intents().len(),
            1,
            "intent must survive the stale push"
        );
        assert_eq!(
            store.chat_intents()[0].reply_message_id.as_deref(),
            Some(reply_id.as_str())
        );
        // The watcher tick after the push still dedupes.
        let again = store.process_chat_message(&mid, (2026, 11, 24), false);
        assert_eq!(again.action, ChatAction::Ignored);
        // Honest residual, by design: the merge covers only the
        // server-created collections, not messages (a legitimate
        // message delete must keep working), so this same-version
        // stale push did wipe the reply text itself. What it can
        // never do is create a second reply: the intent survived,
        // so the watcher dedupes forever after. A real pre-14.1
        // tab cannot even reach this path: `post_state` refuses
        // its push with 409 before any write.
        assert_eq!(store.messages_for_room(&rid).len(), 1);
        // And the merge itself survives a reopen.
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.chat_intents().len(), 1);
    }

    #[test]
    fn replace_snapshot_preserves_runner_state() {
        // Phase 14.1: same merge, for the runner collections.
        let path = temp_path("merge_runner14_1.db");
        let mut store = SqliteStore::open(&path).unwrap();
        let pid = store.add_project("Kirana");
        // A room must exist: the claim only builds its progress
        // card when the task's project has a room to show it in.
        let _rid = store.add_room(&pid, "umum");
        let tid = store.add_task(&pid, "Tugas runner");
        assert!(store.delegate_task(&tid, "Task Agent"));
        let qid = store.queue_for_agent("Task Agent")[0].id.clone();
        store
            .claim_queue_item(&qid, paws_core::RunnerId::Mus, 1_700_000_000, 900)
            .expect("claim");
        assert_eq!(store.runner_claims().len(), 1);
        assert!(!store.progress_cards().is_empty());
        let mut stale = store.snapshot();
        stale.runner_claims.clear();
        stale.runner_runs.clear();
        stale.progress_cards.clear();
        stale.queue_items.clear();
        store.replace_snapshot(stale);
        assert_eq!(store.runner_claims().len(), 1);
        assert_eq!(store.runner_claims()[0].queue_id, qid);
        assert!(!store.progress_cards().is_empty());
        assert_eq!(store.queue_items().len(), 1);
    }

    #[test]
    fn phase20_replace_snapshot_re_enable_resets_failure_record_once() {
        // Phase 20 regression: the re-enable reset must survive
        // the real server path. `ServerStore::replace` used to
        // merge AND `replace_snapshot` merged again; the second
        // pass read the reset count (0) as a stale push (0 < 10)
        // and forced the routine off again, so a UI re-enable
        // never landed (found by p20 verify, probe5). The merge
        // now runs exactly once, inside `replace_snapshot`.
        let path = temp_path("merge20_reenable.db");
        let mut store = SqliteStore::open(&path).unwrap();
        let rid = store
            .add_routine("Rutin gagal", "Task Agent", 60)
            .expect("add routine");
        for _ in 0..10 {
            assert!(store.record_routine_failure(&rid, "timeout"));
        }
        let r = store.routines().into_iter().find(|r| r.id == rid).unwrap();
        assert!(!r.enabled, "auto-off after 10 failures");
        assert_eq!(r.failure_count, 10);
        // Fresh re-enable: the tab loaded after the auto-off, so
        // its snapshot carries the same count the server has.
        let mut snap = store.snapshot();
        let row = snap.routines.iter_mut().find(|r| r.id == rid).unwrap();
        row.enabled = true;
        store.replace_snapshot(snap);
        let r = store.routines().into_iter().find(|r| r.id == rid).unwrap();
        assert!(r.enabled, "re-enable lands");
        assert_eq!(r.failure_count, 0, "failure record reset");
        assert!(r.last_failure.is_none(), "last_failure cleared");
        assert!(r.diagnosis.is_none(), "diagnosis cleared");
        // And it survives a reopen (the reset was persisted).
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        let r = store.routines().into_iter().find(|r| r.id == rid).unwrap();
        assert!(r.enabled);
        assert_eq!(r.failure_count, 0);
    }

    #[test]
    fn phase06_emails_and_email_task_round_trip() {
        let path = temp_path("email.db");
        let task_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            let pid = store.add_project("Paws Rewrite");
            let msg = paws_core::EmailMessage {
                id: "m-iris-1".to_string(),
                mailbox_id: "mb-arya".to_string(),
                from: "laras@meowlabs.id".to_string(),
                to: vec!["arya@meowlabs.id".to_string()],
                subject: "Rilis Laras 0.1.1".to_string(),
                preview: "Linux sudah jalan.".to_string(),
                received_at: "2026-11-21T10:00:00Z".to_string(),
                is_read: false,
                is_draft: false,
                has_attachment: false,
                size_bytes: 1234,
                is_starred: false,
                labels: vec![],
                thread_id: Some("t-iris-1".to_string()),
            };
            let fresh = store.record_emails("mb-arya", vec![msg]);
            assert_eq!(fresh, vec!["m-iris-1".to_string()]);
            task_id = store.email_to_task("m-iris-1", &pid).unwrap();
        }
        let store = SqliteStore::open(&path).unwrap();
        let email = store.email("m-iris-1").unwrap();
        assert_eq!(email.subject, "Rilis Laras 0.1.1");
        assert_eq!(email.mailbox_id, "mb-arya");
        assert_eq!(email.thread_id.as_deref(), Some("t-iris-1"));
        let task = store.task(&task_id).unwrap();
        assert_eq!(task.title, "Rilis Laras 0.1.1");
        assert_eq!(task.related_email.as_deref(), Some("m-iris-1"));
        assert_eq!(store.tasks_linked_to_email("m-iris-1").len(), 1);
        // The NewMail notification persisted too.
        assert!(store
            .notifications()
            .iter()
            .any(|n| n.kind == paws_core::NotificationKind::NewMail));
    }

    #[test]
    fn phase07_social_posts_round_trip() {
        let path = temp_path("social.db");
        let draft_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            draft_id = store.add_social_post(
                "Draft SQLite.",
                vec!["acc-discord".to_string()],
                vec!["discord".to_string()],
                Some("2026-11-22T10:00:00Z".to_string()),
                "Komposer",
            );
            assert_eq!(draft_id, "sp1");
            assert_eq!(store.pending_approval_count(), 1);
            assert!(store.decide_approval("ap-social-sp1", true));
            assert_eq!(
                store.social_post(&draft_id).unwrap().status,
                SocialPostStatus::Approved
            );
            assert!(store.record_sebarin_created(&draft_id, "post-uuid-9", "2026-11-22T10:00:00Z"));
            assert!(store.record_sebarin_status(&draft_id, SocialPostStatus::Published, None));
        }
        let store = SqliteStore::open(&path).unwrap();
        let draft = store.social_post(&draft_id).unwrap();
        assert_eq!(draft.content, "Draft SQLite.");
        assert_eq!(draft.sebarin_post_id.as_deref(), Some("post-uuid-9"));
        assert_eq!(draft.status, SocialPostStatus::Published);
        assert_eq!(draft.approval_id, "ap-social-sp1");
        // The approval decision and the social notification
        // persisted too, and the next draft id does not restart.
        assert_eq!(store.pending_approval_count(), 0);
        assert!(store
            .notifications()
            .iter()
            .any(|n| n.kind == paws_core::NotificationKind::SocialPublished));
        let mut store = store;
        assert_eq!(
            store.add_social_post("Kedua.", vec![], vec![], None, "Komposer"),
            "sp2"
        );
    }

    #[test]
    fn phase08_transfers_round_trip() {
        let path = temp_path("transfers.db");
        let transfer_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            transfer_id = store.add_transfer("laporan.pdf", Some(2048), "laptop-arya", "Komposer");
            assert_eq!(transfer_id, "zt1");
            assert_eq!(store.pending_approval_count(), 1);
            assert!(store.decide_approval("ap-zapsend-zt1", true));
            assert_eq!(
                store.transfer(&transfer_id).unwrap().status,
                TransferStatus::Approved
            );
            assert!(store.record_zapsend_sent(&transfer_id, 2048));
            let fresh = store.record_received_files(vec![("hello.txt".to_string(), 14)]);
            assert_eq!(fresh, vec!["zt2".to_string()]);
        }
        let store = SqliteStore::open(&path).unwrap();
        let sent = store.transfer(&transfer_id).unwrap();
        assert_eq!(sent.file_name, "laporan.pdf");
        assert_eq!(sent.status, TransferStatus::Sent);
        assert_eq!(sent.size_bytes, Some(2048));
        assert_eq!(sent.approval_id, "ap-zapsend-zt1");
        let received = store.transfer("zt2").unwrap();
        assert_eq!(received.direction, paws_core::TransferDirection::Receive);
        assert_eq!(received.status, TransferStatus::Received);
        // The send and receive notifications persisted too, and
        // the next transfer id does not restart.
        assert!(store
            .notifications()
            .iter()
            .any(|n| n.kind == paws_core::NotificationKind::TransferSent));
        assert!(store
            .notifications()
            .iter()
            .any(|n| n.kind == paws_core::NotificationKind::TransferReceived));
        let mut store = store;
        assert_eq!(
            store.add_transfer("baru.zip", None, "laptop-arya", "Komposer"),
            "zt3"
        );
    }

    #[test]
    fn phase09_collections_survive_restart() {
        use paws_core::{
            InitiatorKind, PolicyDecision, ProgressState, QueueStatus, TransferManifest,
        };
        let path = temp_path("phase09.db");
        let project_id;
        let room_id;
        let todo_id;
        let queue_id;
        let progress_id;
        let transfer_id;
        let routine_id;
        let skill_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            project_id = store.add_project("Paws Rewrite");
            room_id = store.add_room(&project_id, "paws-rewrite");
            // Policy gateway: routine refused, person permitted.
            assert_eq!(
                store.evaluate_and_audit(
                    "send_mail",
                    None,
                    "Research Agent",
                    InitiatorKind::Routine,
                    "kirim email",
                    None,
                ),
                PolicyDecision::Refused
            );
            assert_eq!(store.policy_audit().len(), 1);
            // FIFO queue + single owner + thread todo + progress.
            queue_id = store.enqueue("Task Agent", "Tugas antrean");
            assert!(store.pause_queue_item(&queue_id));
            assert!(store.resume_queue_item(&queue_id));
            let task = store.add_task(&project_id, "Tugas p9");
            assert!(store.delegate_task(&task, "Task Agent"));
            assert_eq!(store.task_owner(&task).unwrap().owner, "Task Agent");
            todo_id = store.add_thread_todo(&room_id, "Cek PR #42", "Arya");
            progress_id = store
                .start_progress(
                    "QA Agent",
                    &room_id,
                    "Uji rilis",
                    vec!["Satu".to_string(), "Dua".to_string()],
                    "konteks",
                )
                .unwrap();
            assert!(store.interrupt_progress(&progress_id));
            assert!(store.resume_progress(&progress_id));
            // Routine guardrail: floor rejects, failure auto-off.
            assert!(store.add_routine("Cepat", "Task Agent", 5).is_err());
            routine_id = store.add_routine("Cek harian", "Task Agent", 60).unwrap();
            for _ in 0..10 {
                store.record_routine_failure(&routine_id, "timeout");
            }
            assert!(
                !store
                    .routines()
                    .into_iter()
                    .find(|r| r.id == routine_id)
                    .unwrap()
                    .enabled
            );
            // Skill version guard + deferred MCP + manifest.
            skill_id = store.add_skill("Ringkasan PDF", "Knowledge Agent");
            assert!(store.revise_skill(&skill_id, 99, "Baru").is_err());
            assert!(store.revise_skill(&skill_id, 1, "Ringkasan PDF v2").is_ok());
            assert_eq!(
                store.load_mcp_tools_for_agent("Research Agent", "linear"),
                vec!["linear.list_issues", "linear.create_issue"]
            );
            let digest = paws_core::sha256_hex(b"laporan fase 09\n");
            transfer_id = store.record_received_file_with_manifest(
                "laporan-p9.txt",
                16,
                &digest,
                "Arya",
                vec!["Task Agent".to_string()],
            );
            assert!(!transfer_id.is_empty());
            let manifest = TransferManifest {
                owner: "Arya".to_string(),
                recipients: vec!["Task Agent".to_string()],
                size_bytes: 16,
                sha256: digest.clone(),
            };
            assert_eq!(store.transfer_manifest(&transfer_id).unwrap(), manifest);
            // Phase 10: agent profile capabilities persist too.
            assert!(store.update_agent_profile(
                "task-agent",
                vec!["Bisa A".to_string()],
                vec!["Board".to_string()],
                "Kerjakan hanya yang didelegasikan."
            ));
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.policy_audit().len(), 1);
        assert_eq!(store.policy_rules().len(), 10);
        assert_eq!(
            store
                .queue_for_agent("Task Agent")
                .into_iter()
                .find(|q| q.id == queue_id)
                .unwrap()
                .status,
            QueueStatus::Queued
        );
        assert_eq!(store.thread_todos(&room_id).len(), 1);
        assert_eq!(store.thread_todos(&room_id)[0].id, todo_id);
        assert_eq!(
            store
                .progress_for_room(&room_id)
                .into_iter()
                .find(|c| c.id == progress_id)
                .unwrap()
                .state,
            ProgressState::Running
        );
        assert!(
            !store
                .routines()
                .into_iter()
                .find(|r| r.id == routine_id)
                .unwrap()
                .enabled
        );
        assert_eq!(
            store
                .agent_skills()
                .into_iter()
                .find(|s| s.id == skill_id)
                .unwrap()
                .version,
            2
        );
        assert_eq!(store.skill_revisions(&skill_id).len(), 1);
        assert_eq!(store.loaded_mcp_tools("Research Agent").len(), 2);
        assert!(store.transfer_manifest(&transfer_id).is_some());
        assert_eq!(
            store.transfer(&transfer_id).unwrap().status,
            paws_core::TransferStatus::Received
        );
        assert_eq!(
            store.agent_definition("task-agent").capabilities,
            vec!["Bisa A".to_string()]
        );
        // Handoff hop state survives too.
        let mut store = store;
        assert_eq!(
            store.request_handoff(&room_id, "Arya", "Task Agent", "lanjut"),
            paws_core::HandoffOutcome::Delivered
        );
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.handoff_for_room(&room_id).unwrap().hops, 1);
    }

    #[test]
    fn phase13_runner_collections_survive_restart() {
        use paws_core::{QueueStatus, ReportOutcome, RunnerId, RunnerRunStatus, RunnerStatus};
        let path = temp_path("phase13.db");
        let queue_id;
        let task_id;
        let now = 1_700_000_000;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            let project_id = store.add_project("Proyek Runner");
            let room_id = store.add_room(&project_id, "room-runner");
            task_id = store.add_task(&project_id, "Tugas runner");
            assert!(store.delegate_task_with_runner(
                &task_id,
                "Task Agent",
                Some(RunnerId::Hermes)
            ));
            queue_id = store.queue_for_agent("Task Agent")[0].id.clone();
            // Routed queue item persists its target + task link.
            let item = store
                .queue_items()
                .into_iter()
                .find(|q| q.id == queue_id)
                .unwrap();
            assert_eq!(item.runner, Some(RunnerId::Hermes));
            assert_eq!(item.task_id.as_deref(), Some(task_id.as_str()));
            // Claim as hermes, heartbeat, progress, report.
            let receipt = store
                .claim_queue_item(&queue_id, RunnerId::Hermes, now, 900)
                .expect("claim");
            assert_eq!(receipt.room_id.as_deref(), Some(room_id.as_str()));
            store.runner_heartbeat(RunnerId::Hermes, RunnerStatus::Active, now + 5);
            let card = store
                .runner_progress(&queue_id, RunnerId::Hermes, "Kerjakan", now + 6)
                .expect("progress");
            assert_eq!(
                card.steps[1].state,
                paws_core::ProgressStepState::InProgress
            );
            store
                .report_runner_result(
                    &queue_id,
                    RunnerId::Hermes,
                    ReportOutcome::Result,
                    "Selesai.",
                    "",
                    None,
                    now + 10,
                )
                .expect("report");
            assert_eq!(
                store.task(&task_id).unwrap().status,
                paws_core::TaskStatus::Done
            );
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.runner_claims().len(), 0);
        assert_eq!(store.runner_runs().len(), 1);
        assert_eq!(store.runner_runs()[0].status, RunnerRunStatus::Completed);
        assert_eq!(store.runner_runs()[0].runner, RunnerId::Hermes);
        assert_eq!(
            store
                .queue_items()
                .into_iter()
                .find(|q| q.id == queue_id)
                .unwrap()
                .status,
            QueueStatus::Done
        );
        let views = store.runner_status_views(now + 20);
        let hermes = views.iter().find(|v| v.runner == RunnerId::Hermes).unwrap();
        assert_eq!(hermes.display, "active");
        assert_eq!(hermes.last_task.as_deref(), Some("Tugas runner"));
    }

    #[test]
    fn message_created_at_round_trip_and_legacy_fallback() {
        // Migration 028: `messages.created_at` + `task_comments.created_at`
        // (epoch ms). Applies cleanly on a fresh DB, survives a reopen,
        // and leaves pre-028 rows at created_at 0 (unknown, never a
        // backfilled guess).
        let path = temp_path("msg_created_at.db");
        let mid;
        let tid;
        let room_id;
        {
            let mut store = SqliteStore::open(&path).unwrap();
            let project_id = store.add_project("Proyek Waktu");
            room_id = store.add_room(&project_id, "umum");
            mid = store.add_message(&room_id, "Arya", "Hai", None);
            tid = store.add_task(&project_id, "Tugas waktu");
            let cid = store.add_comment(&tid, "Arya", "Komentar").unwrap();
            assert!(store.message(&mid).unwrap().created_at > 1_700_000_000_000);
            assert_eq!(
                store.task(&tid).unwrap().comments[0].id,
                cid,
                "comment under test is the one just added"
            );
            assert!(store.task(&tid).unwrap().comments[0].created_at > 1_700_000_000_000);
        }
        // Migration 028 applied on the fresh DB: both columns exist.
        let store = SqliteStore::open(&path).unwrap();
        for table in ["messages", "task_comments"] {
            let n: i64 = store
                .rt
                .block_on(async {
                    sqlx::query_scalar(
                        "SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = 'created_at'",
                    )
                    .bind(table)
                    .fetch_one(&store.pool)
                    .await
                })
                .unwrap();
            assert_eq!(n, 1, "table {table} has a created_at column");
        }
        // Round trip: the real instant survives the reopen.
        assert!(store.message(&mid).unwrap().created_at > 1_700_000_000_000);
        assert!(store.task(&tid).unwrap().comments[0].created_at > 1_700_000_000_000);
        // Legacy row, as a pre-028 build wrote it: no created_at
        // (DEFAULT 0), time the frozen "baru saja" string. It must
        // load as created_at 0, not crash and not become "now".
        store
            .rt
            .block_on(async {
                sqlx::query(
                    "INSERT INTO messages (id, room_id, sender, sender_color, is_agent, text, time, reply_to, pinned, saved) VALUES ('m-legacy', ?, 'Arya', '#57534A', 0, 'pesan lama', 'baru saja', NULL, 0, 0)",
                )
                .bind(&room_id)
                .execute(&store.pool)
                .await
            })
            .unwrap();
        drop(store);
        let store = SqliteStore::open(&path).unwrap();
        let legacy = store.message("m-legacy").unwrap();
        assert_eq!(legacy.created_at, 0);
        assert_eq!(legacy.time, "baru saja");
        assert_eq!(
            paws_core::format_relative_time(legacy.created_at, paws_core::now_ms()),
            "waktu tidak tercatat"
        );
    }
}
