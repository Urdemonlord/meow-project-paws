//! Shared domain types for Paws.
//!
//! These types are the single source of truth for the shapes used by the
//! Leptos frontend (`paws-app`) and, from Phase 02 on, by the Axum server
//! (`paws-server`).
//!
//! Owned vs borrowed rule (decided for Phase 02, foundation):
//! any field a user can create or edit is an owned `String`, so the
//! store can hold values created at runtime (new tasks, comments,
//! messages, edited titles and descriptions). Only data that is truly
//! static seed data stays borrowed (`&'static str`): `Member` and
//! `Agent` are fixed FigCraft seed records and are never created or
//! edited by users yet. `Task`, `Message`, and `Document` are fully
//! owned, including their ids, because Phase 02 pages create new
//! ones. `Project` and `Room` switched to owned `String` in Phase 03
//! when quick create landed (`add_project`, `add_room`).
//!
//! Persistence: Phase 05 adds it. `MemoryStore` is still the
//! in-browser store, but `MemoryStore::snapshot()` /
//! `from_snapshot()` let the server persist the whole workspace to
//! SQLite (`SqliteStore` in `crates/paws-sqlite`, behind the same
//! `WorkspaceStore` trait) and sync it to the client over
//! `/api/state`. See `STORE_CONTRACT.md`, Phase 05.

#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub mod phase09;
pub use phase09::*;
pub mod phase11;
pub use phase11::*;
pub mod phase13;
pub use phase13::*;
pub mod phase14;
pub use phase14::*;
pub mod phase16;
// Phase 16 is NOT glob re-exported: its `Task`, `Message`,
// `Part`, `Artifact`, `TaskStatus`, and `AgentSkill` collide with
// the crate-root types of the same names. Only the
// non-colliding names are re-exported; protocol types live at
// `paws_core::phase16::{...}`.
pub use phase16::{
    build_task, derive_status, paws_agent_card, A2aDirection, A2aTask, A2aTaskRow,
    AgentCapabilities, AgentCard, AgentInterface, AgentProvider, DerivedStatus, RemoteAgent,
    RemoteAgentRow, TaskState, A2A_STATE_CANCELED, A2A_STATE_FAILED, A2A_STATE_INPUT_REQUIRED,
    A2A_STATE_REJECTED,
};
pub mod phase19;
pub use phase19::*;
pub mod phase21;
pub use phase21::*;
pub mod phase23;
pub mod phase24;
pub mod phase31;
pub use phase31::*;
pub mod seed;

/// A workspace member: a human founder or an agent identity.
///
/// Identity colors come from the FigCraft tokens: Arya #B45309,
/// mus #0B7285, Meow #C84870.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: &'static str,
    pub name: &'static str,
    pub role: &'static str,
    /// Hex identity color, used for avatars and name text.
    pub color: &'static str,
    pub presence: Presence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Presence {
    Online,
    Working,
    Away,
    Offline,
}

impl Presence {
    pub fn label(&self) -> &'static str {
        match self {
            Presence::Online => "Online",
            Presence::Working => "In a room",
            Presence::Away => "Away",
            Presence::Offline => "Offline",
        }
    }
}

/// One of the six specialist agents from the FigCraft Agent Directory.
///
/// Note: this struct derives `Serialize` only. `tools` is a borrowed
/// slice, which serde cannot deserialize, and Phase 01 has no JSON input
/// for agents. It switches to owned data with the rest of the seed
/// types when the server starts serving agents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Agent {
    pub id: &'static str,
    pub name: &'static str,
    pub specialty: &'static str,
    /// Hex identity color for the agent card edge and avatar.
    pub color: &'static str,
    pub status: AgentStatus,
    pub responsibilities: [&'static str; 3],
    pub tools: &'static [&'static str],
    pub current_task: &'static str,
    /// 0 to 100 for active agents, None for idle agents.
    pub progress: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentStatus {
    Active,
    Idle,
}

impl AgentStatus {
    pub fn label(&self) -> &'static str {
        match self {
            AgentStatus::Active => "Active",
            AgentStatus::Idle => "Idle",
        }
    }
}

/// A project in the workspace.
///
/// All fields are owned `String`s since Phase 03: users create
/// projects at runtime (`add_project`), so seed projects are built
/// with `String` values in `seed.rs` just like tasks and documents.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub owner: String,
    pub status: String,
    pub progress: u8,
    pub todo: u32,
    pub done: u32,
    pub rooms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskStatus {
    Todo,
    InProgress,
    Review,
    Done,
}

impl TaskStatus {
    pub fn label(&self) -> &'static str {
        match self {
            TaskStatus::Todo => "Todo",
            TaskStatus::InProgress => "In Progress",
            TaskStatus::Review => "Review",
            TaskStatus::Done => "Done",
        }
    }
}

/// Task priority. FigCraft shows no priority per task, so every seed
/// task is `Medium` (the neutral default) until a page worker changes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Priority {
    Low,
    #[default]
    Medium,
    High,
    Urgent,
}

impl Priority {
    pub fn label(&self) -> &'static str {
        match self {
            Priority::Low => "Low",
            Priority::Medium => "Medium",
            Priority::High => "High",
            Priority::Urgent => "Urgent",
        }
    }
}

/// One checklist line on a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistItem {
    pub id: String,
    pub text: String,
    pub done: bool,
}

/// One comment on a task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskComment {
    pub id: String,
    pub author: String,
    pub text: String,
    /// Legacy display time ("HH:MM" WIB at creation). Kept for
    /// backward compatibility; the frontend renders `created_at`
    /// instead and never reads this.
    pub time: String,
    /// Creation instant, epoch milliseconds. `0` means unknown
    /// (written before this field existed; cannot be backfilled).
    #[serde(default)]
    pub created_at: i64,
}

/// A task. Board and List show the same tasks from one source (Phase 02).
///
/// All fields are owned `String`s: users create tasks, edit titles and
/// descriptions, and add checklist items and comments at runtime.
/// `project_id` scopes the task to its project; the 12 FigCraft seed
/// tasks are all drawn on the Paws Rewrite board, so they all carry
/// project `paws-rewrite`. `related_doc` and `related_room` hold the id
/// of a linked document or room, or `None` when there is no relation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub tag: String,
    pub assignee: String,
    pub status: TaskStatus,
    pub due: String,
    /// Markdown description. Empty for all seed tasks: the FigCraft
    /// frames show no task descriptions, so none were invented.
    pub description: String,
    pub priority: Priority,
    pub checklist: Vec<ChecklistItem>,
    pub comments: Vec<TaskComment>,
    pub related_doc: Option<String>,
    pub related_room: Option<String>,
    /// IRIS message id this task was converted from (Phase 06),
    /// or `None` for tasks that did not come from mail. The link
    /// back to the message lives here; the body never stores mail.
    pub related_email: Option<String>,
}

/// A discussion room inside a project.
///
/// All fields are owned `String`s since Phase 03: users create rooms
/// at runtime (`add_room`), so seed rooms are built with `String`
/// values in `seed.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub project_id: String,
    pub name: String,
}

/// Current time as epoch milliseconds. `0` when the clock is
/// unavailable or before the epoch: callers treat 0 as "unknown",
/// never as a real instant, so a broken clock degrades to the
/// honest "time not recorded" fallback instead of a fake time.
///
/// On wasm32 `SystemTime::now()` panics ("time not implemented on
/// this platform"), and this crate compiles into the browser:
/// `add_message` stamps `created_at` through here, so the panic
/// killed every composer send before the draft was cleared
/// (found 12 Dec 2026, live p38). The browser clock is
/// `js_sys::Date::now()`, the same read `paws-app` already uses
/// for its relative-time tick.
pub fn now_ms() -> i64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now() as i64
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

/// Wall-clock "HH:MM" in WIB (UTC+7) for an epoch-ms instant.
///
/// Only the legacy `Message.time` / `TaskComment.time` display
/// string uses this. The real timestamp is `created_at` (epoch
/// ms, timezone-free); the relative label is computed from it.
/// WIB is hardcoded because Paws runs on a WIB server for a WIB
/// user; nothing else should read wall-clock time from here.
pub fn wall_clock_hhmm_wib(epoch_ms: i64) -> String {
    let secs = epoch_ms.div_euclid(1000) + 7 * 3600;
    let secs_of_day = secs.rem_euclid(86_400);
    format!("{:02}:{:02}", secs_of_day / 3600, (secs_of_day % 3600) / 60)
}

/// Relative age label for a message or comment, in Bahasa
/// Indonesia. Pure function of two epoch-ms instants, so it needs
/// no timezone and is unit-testable: the client passes its own
/// clock as `now_ms`, and a 30-second tick re-renders the label
/// as it ages.
///
/// `created_at_ms <= 0` means the instant was never recorded
/// (every message written before `created_at` existed): the
/// honest fallback is "time not recorded", not a backfilled
/// guess. A future instant (client/server clock skew) reads as
/// "just now", never a negative age.
pub fn format_relative_time(created_at_ms: i64, now_ms: i64) -> String {
    if created_at_ms <= 0 {
        return "time not recorded".to_string();
    }
    let diff = now_ms.saturating_sub(created_at_ms);
    if diff < 60_000 {
        "just now".to_string()
    } else if diff < 3_600_000 {
        format!("{} min ago", diff / 60_000)
    } else if diff < 86_400_000 {
        format!("{}h ago", diff / 3_600_000)
    } else if diff < 7 * 86_400_000 {
        format!("{}d ago", diff / 86_400_000)
    } else if diff < 30 * 86_400_000 {
        format!("{}w ago", diff / (7 * 86_400_000))
    } else if diff < 365 * 86_400_000 {
        format!("{}mo ago", diff / (30 * 86_400_000))
    } else {
        format!("{}y ago", diff / (365 * 86_400_000))
    }
}

/// One chat message. Agent messages are always cards with an AGENT tag.
///
/// All fields are owned: users send messages and pin or save them at
/// runtime. `room_id` scopes the message to its room; the 3 FigCraft
/// seed messages are all in room `paws-rewrite`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub room_id: String,
    pub sender: String,
    pub sender_color: String,
    pub is_agent: bool,
    pub text: String,
    /// Legacy display time ("HH:MM" WIB at creation). Kept for
    /// backward compatibility with old snapshots and DB rows; the
    /// frontend renders `created_at` instead and never reads this.
    pub time: String,
    /// Creation instant, epoch milliseconds. `0` means unknown:
    /// every message written before this field existed (all live
    /// messages at the time of the fix) has no recorded instant,
    /// and its true time cannot be backfilled.
    #[serde(default)]
    pub created_at: i64,
    /// Id of the message this one replies to, or `None` for a top-level
    /// message. Threads are built by following this field.
    pub reply_to: Option<String>,
    pub pinned: bool,
    pub saved: bool,
}

/// A Markdown document (Nether, local-first in later phases).
///
/// All fields are owned: users create and edit documents at runtime.
/// `body` is Markdown and may contain wiki links of the form
/// `[[Document Title]]`. `project_id` scopes the document; the 6
/// FigCraft seed documents all belong to project `paws-rewrite`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub owner: String,
    pub updated: String,
    pub status: String,
    pub tag: String,
    pub body: String,
}

/// Partial update for a task. Every field is optional: `None` means
/// "leave this field unchanged". Passed to
/// `WorkspaceStore::update_task`.
///
/// The relation fields are doubly optional: `None` leaves the
/// relation unchanged, `Some(None)` clears it, and `Some(Some(id))`
/// sets it to that document or room id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskUpdate {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<Priority>,
    pub due: Option<String>,
    pub assignee: Option<String>,
    pub related_doc: Option<Option<String>>,
    pub related_room: Option<Option<String>>,
    /// Doubly optional like the other relations: `None` leaves it,
    /// `Some(None)` clears it, `Some(Some(id))` sets the IRIS
    /// message id (Phase 06).
    pub related_email: Option<Option<String>>,
}

/// Kind of a workspace notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationKind {
    Mention,
    TaskAssigned,
    TaskCompleted,
    TaskMoved,
    RoomInvite,
    /// A new message arrived in the IRIS mailbox (Phase 06).
    NewMail,
    /// A Sebarin post changed state (scheduled, published, or
    /// failed) after the server watcher heard back from Sebarin
    /// (Phase 07).
    SocialPublished,
    /// A file landed in the Zapsend inbox directory and the server
    /// watcher recorded it (Phase 08).
    TransferReceived,
    /// An approved Zapsend send finished: the CLI reported the
    /// file delivered to the target host (Phase 08).
    TransferSent,
}

/// What a notification points at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotificationTarget {
    Task(String),
    Document(String),
    Room(String),
    Page(String),
    /// An IRIS message id: opens the Mail page (Phase 06).
    Email(String),
}

/// One notification in the topbar bell list.
///
/// `group` is a display bucket such as `"Today"` or `"Yesterday"`.
/// Seed notifications have an empty `body`; generated ones carry the
/// message text (Mention) or the task title (TaskCompleted) in `body`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub target: NotificationTarget,
    pub read: bool,
    pub group: &'static str,
}

/// Kind of a global search hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchKind {
    Task,
    Document,
    Room,
    Message,
    Agent,
    Member,
}

/// One global search hit. `title` is the task or document title, the
/// room, agent, or member name, or the message text. `subtitle` is a
/// short context line, for example `"Task, Paws Rewrite"` or
/// `"Dokumen, Arsitektur"`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub kind: SearchKind,
    pub id: String,
    pub title: String,
    pub subtitle: String,
}

/// Risk level of a pending approval (FigCraft v8: Rendah, Sedang,
/// Tinggi). The level names are the design's own words; whether a
/// rejection needs a reason or a queue item expires is still open
/// (AFD open question 7), so neither is modelled here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
}

impl RiskLevel {
    pub fn label(&self) -> &'static str {
        match self {
            RiskLevel::Low => "Low",
            RiskLevel::Medium => "Medium",
            RiskLevel::High => "High",
        }
    }
}

/// Decision state of an approval queue item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalStatus {
    Pending,
    Approved,
    Rejected,
}

impl ApprovalStatus {
    pub fn label(&self) -> &'static str {
        match self {
            ApprovalStatus::Pending => "Pending",
            ApprovalStatus::Approved => "Approved",
            ApprovalStatus::Rejected => "Rejected",
        }
    }
}

/// One item in the Persetujuan queue (FigCraft v8). Pending items
/// carry the agent, the time asked, the action, the reason, and the
/// risk. Decided items keep their decision date in `decided` and
/// form the decision history on the same page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub id: String,
    pub agent: String,
    pub time: String,
    pub title: String,
    pub reason: String,
    pub risk: RiskLevel,
    pub status: ApprovalStatus,
    /// Decision date label (for example `"21 Nov 2026"`), empty while pending.
    pub decided: String,
    /// Phase 09 (A5): the exact command the approver sees on the card.
    #[serde(default)]
    pub command: String,
}

/// One scheduled agent routine (FigCraft v8). Routines run from a
/// schedule only; event-based routines ("Setiap rilis") stay off by
/// design, and no routine ever sends, deletes, or pays without
/// approval: risky actions stop in Persetujuan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    pub id: String,
    pub name: String,
    pub description: String,
    pub agent: String,
    pub initials: String,
    pub schedule: String,
    pub last_run: String,
    pub next_run: String,
    pub enabled: bool,
    /// Phase 09 (A8): schedule in minutes; the 15-minute floor is
    /// enforced by `add_routine`.
    #[serde(default)]
    pub schedule_minutes: u32,
    /// Phase 09 (A8): consecutive failures; 10 switches it off.
    #[serde(default)]
    pub failure_count: u32,
    /// Phase 11 (A17): the last recorded failure reason, if any.
    #[serde(default)]
    pub last_failure: Option<String>,
    /// Phase 11 (A17): auto-diagnosis of `last_failure`, if any.
    #[serde(default)]
    pub diagnosis: Option<String>,
    /// Phase 19 (D1): durable due time, Unix seconds. `None`
    /// means never scheduled (routine created before the watcher
    /// existed, or pushed in by an old snapshot); the watcher
    /// initialises it to now + the jittered interval. The
    /// display strings `last_run` / `next_run` are derived from
    /// runs and due times, never the other way round.
    #[serde(default)]
    pub next_due_epoch: Option<i64>,
}

/// Review state of an agent skill (FigCraft v8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillStatus {
    Tested,
    New,
}

impl SkillStatus {
    pub fn label(&self) -> &'static str {
        match self {
            SkillStatus::Tested => "Tested",
            SkillStatus::New => "New",
        }
    }
}

fn default_skill_version() -> u32 {
    1
}

/// One skill an agent wrote from experience (FigCraft v8). Tested
/// skills can be used by routines; new ones are marked as such.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSkill {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub learned_from: String,
    pub used_count: u32,
    pub status: SkillStatus,
    /// Phase 09 (A10): revision guard. `revise_skill` requires the
    /// version the reviser read; old versions are kept in
    /// `skill_revisions`.
    #[serde(default = "default_skill_version")]
    pub version: u32,
}

/// One Markdown memory entry (FigCraft v8). Unreviewed memory is
/// marked as not used for decisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: String,
    pub text: String,
    pub source: String,
    pub reviewed: bool,
}

/// The four permission toggles from the Task Agent profile
/// (FigCraft v5/v8). Only the Founder may change them; the store
/// records the values, the page enforces the note. Defaults match
/// the profile frame: move and prioritize on, send without approval
/// and delete off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPermission {
    pub agent_id: String,
    pub move_todo: bool,
    pub prioritize: bool,
    pub send_without_approval: bool,
    pub delete_task: bool,
}

/// Which permission toggle a `set_agent_permission` call changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionKey {
    MoveTodo,
    Prioritize,
    SendWithoutApproval,
    DeleteTask,
}

/// One delegation, for the execution log (FigCraft v3, panel
/// "Delegate a task" + Log eksekusi). Assignment and working
/// status only: no agent reply text is ever fabricated.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delegation {
    pub id: String,
    pub agent: String,
    pub task_title: String,
    pub time: String,
    pub result: String,
}

/// One IRIS message, metadata only (Phase 06).
///
/// Field names match the IRIS webmail API's `MessageSummary`
/// exactly (verified 21 Nov 2026 from
/// `crates/mail/src/lib.rs` in the IRIS source and the
/// `GET /api/v1/mailboxes/:mailbox_id/messages` handler in
/// `apps/api/src/main.rs`): the Paws server deserializes the IRIS
/// response straight into this struct, and the Paws SQLite store
/// records only these fields plus the IRIS message id. Bodies and
/// attachments are never stored: they are fetched live from IRIS
/// when a message is opened. No mailbox password is ever stored
/// anywhere in Paws.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailMessage {
    /// IRIS message id (opaque, JMAP-issued).
    pub id: String,
    /// Paws-side mailbox id (the IRIS `:mailbox_id` path segment).
    /// IRIS never sends this field, so it defaults to empty and
    /// the caller fills it in from the request path.
    #[serde(default)]
    pub mailbox_id: String,
    pub from: String,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub preview: String,
    #[serde(default)]
    pub received_at: String,
    #[serde(default)]
    pub is_read: bool,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub has_attachment: bool,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub is_starred: bool,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
}

/// One IRIS attachment as reported by `MessageDetail` (Phase 06).
/// Field names match IRIS `Attachment` exactly. Downloads always
/// go through IRIS with the caller's session; Paws never stores
/// the bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailAttachment {
    #[serde(default)]
    pub part_id: String,
    #[serde(default)]
    pub blob_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub disposition: Option<String>,
}

/// One IRIS message read in full (Phase 06).
///
/// `GET /api/v1/mailboxes/:mailbox_id/messages/:message_id`
/// returns `{ "message": <MessageDetail> }`; the detail flattens
/// the summary and adds the body fields below. Field names match
/// IRIS `MessageDetail` exactly. Only `text_body` is rendered in
/// Paws: `html_body` is shown as a note that HTML is not rendered,
/// so unsanitized mail HTML never reaches the page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailDetail {
    #[serde(flatten)]
    pub summary: EmailMessage,
    #[serde(default)]
    pub text_body: Option<String>,
    #[serde(default)]
    pub html_body: Option<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub references: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<EmailAttachment>,
    #[serde(default)]
    pub body_source: String,
}

/// The title and description an email converts into on the board
/// (Phase 06, shared by `email_to_task` and its tests, so the
/// mapping is one function, not two copies). The title is the
/// subject, or "(tanpa subjek)" when it is empty. The description
/// carries sender, date, preview, and a link back to the message
/// in Paws (`/mail`, message id) so the task always points at the
/// mail it came from.
pub fn email_task_content(email: &EmailMessage) -> (String, String) {
    let title = if email.subject.trim().is_empty() {
        "(tanpa subjek)".to_string()
    } else {
        email.subject.clone()
    };
    let description = format!(
        "Dari: {}\nTanggal: {}\n\n{}\n\nEmail IRIS: /mail (mailbox {}, pesan {})",
        email.from, email.received_at, email.preview, email.mailbox_id, email.id
    );
    (title, description)
}

/// Phase 07: Sebarin social posts. A `SocialPost` is a draft
/// created in Paws (from the Sosial composer or from a Room
/// message) that must pass the Persetujuan queue before the server
/// creates it in Sebarin. The store records only Paws-side data
/// plus the Sebarin post id: the Sebarin API key and account tokens
/// never live here. The linked approval id follows the convention
/// `ap-social-<draft id>`; `decide_approval` flips the draft when
/// the approval is decided, so no page needs to know the linkage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SocialPostStatus {
    /// Waiting for a Persetujuan decision.
    Draft,
    /// Approved, waiting for the server watcher to create it in
    /// Sebarin. Nothing is sent to Sebarin before this state.
    Approved,
    /// Created in Sebarin (`sebarin_post_id` set); Sebarin's
    /// worker publishes it at `scheduled_at`.
    Scheduled,
    /// Every Sebarin target published.
    Published,
    /// At least one target published and at least one failed.
    Partial,
    /// No target published; at least one failed terminally.
    Failed,
    /// Canceled in Sebarin (or locally, before it was sent).
    Canceled,
    /// The Persetujuan queue rejected the draft.
    Rejected,
}

impl SocialPostStatus {
    pub fn label(&self) -> &'static str {
        match self {
            SocialPostStatus::Draft => "Pending approval",
            SocialPostStatus::Approved => "Approved",
            SocialPostStatus::Scheduled => "Scheduled",
            SocialPostStatus::Published => "Published",
            SocialPostStatus::Partial => "Partly published",
            SocialPostStatus::Failed => "Failed",
            SocialPostStatus::Canceled => "Canceled",
            SocialPostStatus::Rejected => "Rejected",
        }
    }

    /// Terminal states never change again (the watcher stops
    /// refreshing them, and `undo_approval` refuses them).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            SocialPostStatus::Published
                | SocialPostStatus::Partial
                | SocialPostStatus::Failed
                | SocialPostStatus::Canceled
                | SocialPostStatus::Rejected
        )
    }
}

/// Map a Sebarin post status string (verified from
/// `crates/core/src/status.rs` in the Sebarin source: the worker
/// aggregates `scheduled`, `published`, `partial`, `failed`,
/// `canceled`) to a Paws `SocialPostStatus`. `None` for anything
/// unknown: the caller keeps the current state instead of
/// guessing.
pub fn sebarin_status_to_social(status: &str) -> Option<SocialPostStatus> {
    match status {
        "scheduled" => Some(SocialPostStatus::Scheduled),
        "published" => Some(SocialPostStatus::Published),
        "partial" => Some(SocialPostStatus::Partial),
        "failed" => Some(SocialPostStatus::Failed),
        "canceled" => Some(SocialPostStatus::Canceled),
        _ => None,
    }
}

/// One social draft/post in Paws (Phase 07).
///
/// `account_ids` are Sebarin account UUIDs (from
/// `GET /v1/accounts`); `platforms` are their platform names
/// (`discord`, `threads`, ...) for display. `scheduled_at` is an
/// RFC 3339 timestamp or `None` (Sebarin treats a missing time as
/// "now"). `sebarin_post_id` is set only after the server watcher
/// creates the post in Sebarin; before that the draft has no
/// Sebarin identity at all. `error` carries Sebarin's own failure
/// text (for example a Threads 500-char validation message).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SocialPost {
    pub id: String,
    pub content: String,
    #[serde(default)]
    pub account_ids: Vec<String>,
    #[serde(default)]
    pub platforms: Vec<String>,
    pub scheduled_at: Option<String>,
    pub sebarin_post_id: Option<String>,
    pub status: SocialPostStatus,
    pub error: Option<String>,
    /// The linked Persetujuan item, `ap-social-<id>`.
    pub approval_id: String,
    pub created_at: String,
}

/// One Sebarin account as `GET /v1/accounts` returns it (Phase
/// 07). Field names match Sebarin `AccountRow` exactly; the
/// server parses this shape and the Sosial page reads it back.
/// `username`/`display_name` are `None` for accounts connected
/// without a name (Discord webhooks carry no username by default).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SebarinAccount {
    pub id: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub status: String,
}

/// Phase 08: Zapsend file transfers. A `Transfer` is one file
/// moving in one direction. Outbound (Send) starts as a `Draft`
/// in Paws, must pass the Persetujuan queue (linked approval
/// `ap-zapsend-<id>`, agent "Zapsend", risk Medium), and is only
/// then executed by the server watcher through the `zapsend` CLI
/// (`--json send`, target host by trusted name). Inbound
/// (Receive) is never a draft: the watcher scans the Zapsend
/// inbox directory and records each new file directly as
/// `Received`, with a notification. The store records only
/// Paws-side data: file name, size, direction, target host name,
/// status, and the CLI's own error text. No PIN, fingerprint, or
/// host secret ever lives here (those stay in the zapsend hosts
/// file, `ZAPSEND_CONFIG`, managed by the CLI itself).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferDirection {
    Send,
    Receive,
}

impl TransferDirection {
    pub fn label(&self) -> &'static str {
        match self {
            TransferDirection::Send => "Send",
            TransferDirection::Receive => "Receive",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferStatus {
    /// Outbound draft, waiting for a Persetujuan decision.
    Draft,
    /// Approved, waiting for the server watcher to send it.
    /// Nothing leaves Paws before this state.
    Approved,
    /// The CLI reported the file delivered to the target host.
    Sent,
    /// The CLI refused or failed the send; `error` carries the
    /// CLI's own words.
    Failed,
    /// Canceled in Paws before it was sent.
    Canceled,
    /// The Persetujuan queue rejected the draft.
    Rejected,
    /// Inbound file recorded from the inbox directory.
    Received,
}

impl TransferStatus {
    pub fn label(&self) -> &'static str {
        match self {
            TransferStatus::Draft => "Pending approval",
            TransferStatus::Approved => "Approved",
            TransferStatus::Sent => "Sent",
            TransferStatus::Failed => "Failed",
            TransferStatus::Canceled => "Canceled",
            TransferStatus::Rejected => "Rejected",
            TransferStatus::Received => "Received",
        }
    }

    /// Terminal states never change again (the watcher stops
    /// touching them, and `undo_approval` refuses them).
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            TransferStatus::Sent
                | TransferStatus::Failed
                | TransferStatus::Canceled
                | TransferStatus::Rejected
                | TransferStatus::Received
        )
    }
}

/// One Zapsend transfer in Paws (Phase 08).
///
/// `file_name` is a bare file name, never a path: the watcher
/// joins it onto the configured outbox directory for sends and
/// onto the inbox directory for receives (see
/// `valid_transfer_file_name`). `size_bytes` is `None` when the
/// size was not known at draft time (the watcher fills it from
/// the CLI answer on send, and from the directory entry on
/// receive). `target_host` is a trusted-host name from
/// `zapsend hosts` (`--to`); received files have none. The
/// linked Persetujuan item is `ap-zapsend-<id>` for sends and
/// `ap-zapsend-pull-<id>` for pulls, and an empty string for
/// receives (no approval exists for a file that arrived on its
/// own). A pull draft is a `Receive` transfer with a
/// `target_host` (the trusted host to pull from) and an optional
/// `pull_filter` (only pull files whose name contains it); a
/// plain inbox receive has neither.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    pub id: String,
    pub file_name: String,
    pub size_bytes: Option<u64>,
    pub direction: TransferDirection,
    pub target_host: Option<String>,
    pub status: TransferStatus,
    pub error: Option<String>,
    pub approval_id: String,
    pub created_at: String,
    pub received_at: Option<String>,
    /// Phase 09 (A9): transfer manifest (owner, recipients, size,
    /// SHA-256), computed on send/receive, verified on receipt.
    #[serde(default)]
    pub manifest: Option<TransferManifest>,
    /// Phase 11: pull filter for a pull draft (the `--file`
    /// filter passed to `zapsend pull`), `None` means pull
    /// everything the host shares. `None` on sends and on plain
    /// inbox receives.
    #[serde(default)]
    pub pull_filter: Option<String>,
}

/// One trusted Zapsend host, as `zapsend --json hosts` returns it
/// (Phase 08). Field names match the CLI output exactly
/// (`pinSet`, not `pin_set`); `pin_set` only says a PIN is
/// stored, the PIN itself is never exposed. The list also
/// contains address-keyed TOFU entries (`127.0.0.1:53400`) the
/// CLI creates on first sight; those are real hosts too, and the
/// Transfer page shows them as-is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZapsendHost {
    pub name: String,
    pub ip: String,
    pub port: u16,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub pin_set: bool,
}

/// A file name the transfer store will accept: a bare name, no
/// directory separators, no parent traversal, no NUL, at most 255
/// bytes. The watcher joins it onto the outbox/inbox directory,
/// so a name that could escape the directory must never reach
/// the store. Names come from the server's own directory
/// listings, which cannot contain `/`, but the check is the
/// second line of defence and the server re-checks before every
/// send.
pub fn valid_transfer_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && name != "."
        && name != ".."
}

/// One file a `zapsend pull` brought in (Phase 11): the name as
/// the CLI reported it, the size, and the SHA-256 the Paws
/// watcher computed from the bytes on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PulledFile {
    pub file_name: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// Phase 05: a whole-workspace snapshot. This is the shape the
/// server syncs (`GET`/`POST /api/state`), the shape `SqliteStore`
/// loads and saves, and the unit of the last-writer-wins rule: two
/// clients pushing at the same time resolve to whichever snapshot
/// the server stored last. There is no per-field merge.
///
/// `Member`, `Agent`, and `Notification` carry borrowed
/// (`&'static str`) fields, so they travel as owned DTOs
/// (`MemberDto`, `AgentDto`, `NotificationDto`) and convert back on
/// load. The strings involved are seed data that never changes
/// through the store API (only `Agent.status` mutates, and it is a
/// `Copy` enum), so leaking the owned strings back to `&'static str`
/// on load is bounded by the seed size, not by user data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberDto {
    pub id: String,
    pub name: String,
    pub role: String,
    pub color: String,
    pub presence: Presence,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDto {
    pub id: String,
    pub name: String,
    pub specialty: String,
    pub color: String,
    pub status: AgentStatus,
    pub responsibilities: [String; 3],
    pub tools: Vec<String>,
    pub current_task: String,
    pub progress: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationDto {
    pub id: String,
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub target: NotificationTarget,
    pub read: bool,
    pub group: String,
}

/// Phase 14.1: wire format version of `Snapshot`.
///
/// A build that predates this field deserialises it as 0
/// (`#[serde(default)]` on the field). The server refuses a push
/// with a version below this one with 409 (see `post_state`):
/// such a build does not know about `chat_intents` (Phase 14),
/// so accepting its whole-snapshot replace would delete the
/// dedupe records the chat watcher just wrote and the watcher
/// would answer the same message again on the next tick. Bump
/// this whenever a new server-created collection is added to
/// `Snapshot`, or a field changes meaning.
///
/// Version 2 (Phase 19): `Routine.next_due_epoch` plus the
/// field-wise routine merge below. A version 1 build pushes
/// routines without a due time; the server keeps its own, so
/// the merge would still be safe, but the bump makes the old
/// build reload instead of pushing rows it cannot display.
///
/// Version 3 (Phase 21): `agent_connections`, `agent_threads`,
/// `thread_turns`, and `next_thread_num`. A version 2 build
/// pushes snapshots without them; the merge would keep the
/// server rows, but the bump makes the old build reload
/// instead of pushing rows it cannot display.
/// Version 4 (Phase 22, 30 Nov 2026): `ThreadTurn` carries the
/// user `prompt`, and `AgentThread` carries the memory-only
/// `running_turn` flag.
/// Version 5 (Phase 23, 1 Des 2026): `AgentConnection` carries
/// `cli_args` (the ACP argv: adapters and `acp` subcommands, not
/// bare CLI names), and `user_ai_accounts` exists server-side
/// (never in the snapshot).
pub const SNAPSHOT_VERSION: u32 = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Wire format version (see `SNAPSHOT_VERSION`). 0 means a
    /// build from before Phase 14.1, which never sent the field.
    #[serde(default)]
    pub snapshot_version: u32,
    pub projects: Vec<Project>,
    pub rooms: Vec<Room>,
    pub tasks: Vec<Task>,
    pub messages: Vec<Message>,
    pub documents: Vec<Document>,
    pub members: Vec<MemberDto>,
    pub agents: Vec<AgentDto>,
    pub notifications: Vec<NotificationDto>,
    pub approvals: Vec<Approval>,
    pub routines: Vec<Routine>,
    pub skills: Vec<AgentSkill>,
    pub memories: Vec<MemoryEntry>,
    pub permissions: Vec<AgentPermission>,
    pub delegations: Vec<Delegation>,
    /// IRIS message metadata cached in Paws (Phase 06). Bodies
    /// are never stored here; see `EmailMessage`.
    pub emails: Vec<EmailMessage>,
    /// Sebarin social drafts/posts (Phase 07). The linked
    /// Persetujuan item travels in `approvals` with id
    /// `ap-social-<draft id>`.
    pub social_posts: Vec<SocialPost>,
    /// Zapsend file transfers (Phase 08). Outbound drafts travel
    /// with their linked Persetujuan item `ap-zapsend-<id>`;
    /// received files have no approval.
    pub transfers: Vec<Transfer>,
    /// Phase 09 collections (Lark/OpenBot adoption). All default
    /// to empty for snapshots written before Phase 09.
    #[serde(default)]
    pub external_actors: Vec<Actor>,
    #[serde(default)]
    pub inbox_items: Vec<InboxItem>,
    #[serde(default)]
    pub handoffs: Vec<RoomHandoff>,
    #[serde(default)]
    pub policy_rules: Vec<PolicyRule>,
    #[serde(default)]
    pub policy_audit: Vec<PolicyAudit>,
    #[serde(default)]
    pub queue_items: Vec<QueueItem>,
    #[serde(default)]
    pub task_owners: Vec<TaskOwnership>,
    #[serde(default)]
    pub thread_todos: Vec<ThreadTodo>,
    #[serde(default)]
    pub skill_drafts: Vec<SkillDraft>,
    #[serde(default)]
    pub skill_revisions: Vec<AgentSkill>,
    #[serde(default)]
    pub mcp_tools: Vec<McpTool>,
    #[serde(default)]
    pub mcp_loads: Vec<McpLoad>,
    #[serde(default)]
    pub progress_cards: Vec<ProgressCard>,
    #[serde(default)]
    pub commands: Vec<CommandDef>,
    #[serde(default)]
    pub activity_events: Vec<ActivityEvent>,
    #[serde(default)]
    pub agent_definitions: Vec<AgentDefinition>,
    /// Phase 13: runner claims, runs, and heartbeat state. All
    /// default to empty for snapshots written before Phase 13.
    #[serde(default)]
    pub runner_claims: Vec<RunnerClaim>,
    #[serde(default)]
    pub runner_runs: Vec<RunnerRun>,
    #[serde(default)]
    pub runner_states: Vec<RunnerState>,
    /// Phase 14: processed Room chat intents (dedupe records for
    /// chat-to-task). Defaults to empty for older snapshots.
    #[serde(default)]
    pub chat_intents: Vec<ChatIntentRecord>,
    /// Phase 16: A2A task rows + remote agents. Server-created
    /// collections (see `merge_server_created`); default to empty
    /// for snapshots written before Phase 16.
    #[serde(default)]
    pub a2a_tasks: Vec<A2aTask>,
    #[serde(default)]
    pub remote_agents: Vec<RemoteAgent>,
    /// Phase 31: invited external agents (runner-relay).
    /// Server-created collection (see `merge_server_created`);
    /// defaults to empty for snapshots written before Phase 31.
    /// The rows' `token_hash` is `#[serde(skip)]`, so it never
    /// leaves the server in a snapshot.
    #[serde(default)]
    pub external_agents: Vec<ExternalAgent>,
    /// Phase 21: external agent connections, agent threads, and
    /// thread turns. Server-created collections (see
    /// `merge_server_created`); default to empty for snapshots
    /// written before Phase 21.
    #[serde(default)]
    pub agent_connections: Vec<AgentConnection>,
    #[serde(default)]
    pub agent_threads: Vec<AgentThread>,
    #[serde(default)]
    pub thread_turns: Vec<ThreadTurn>,
    /// Phase 10: workspace settings (one row) + the mail-approval
    /// counter (`ap-mail-<n>`). Both default for old snapshots.
    #[serde(default)]
    pub settings: WorkspaceSettings,
    #[serde(default)]
    pub next_mail_num: u32,
    #[serde(default)]
    pub next_run_num: u32,
    /// Phase 16: A2A task ids (`a2a-<n>-<hex>`) + remote agent
    /// ids (`ra<N>`). Both seed at 1.
    #[serde(default)]
    pub next_a2a_num: u32,
    #[serde(default)]
    pub next_remote_agent_num: u32,
    /// Phase 31: external agent ids (`ea<N>`). Seeds at 1.
    #[serde(default)]
    pub next_external_agent_num: u32,
    /// Phase 21: agent thread ids (`th<N>`). Seeds at 1.
    #[serde(default)]
    pub next_thread_num: u32,
    pub next_task_num: u32,
    pub next_message_num: u32,
    pub next_comment_num: u32,
    pub next_checklist_num: u32,
    pub next_document_num: u32,
    pub next_project_num: u32,
    pub next_room_num: u32,
    pub next_notification_num: u32,
    pub next_delegation_num: u32,
    pub next_social_num: u32,
    pub next_transfer_num: u32,
    #[serde(default)]
    pub next_policy_num: u32,
    #[serde(default)]
    pub next_audit_num: u32,
    #[serde(default)]
    pub next_queue_num: u32,
    #[serde(default)]
    pub next_todo_num: u32,
    #[serde(default)]
    pub next_draft_num: u32,
    #[serde(default)]
    pub next_progress_num: u32,
    #[serde(default)]
    pub next_command_num: u32,
    #[serde(default)]
    pub next_activity_num: u32,
    #[serde(default)]
    pub next_actor_num: u32,
    #[serde(default)]
    pub next_inbox_num: u32,
}

impl Snapshot {
    /// Phase 14.1: merge the server-created collections of the
    /// current server snapshot into a pushed snapshot, instead
    /// of letting the push replace them.
    ///
    /// The browser pushes whole snapshots, and a tab that loaded
    /// before the server created a record does not have it: a
    /// plain replace would delete it. That is the Phase 14 reply
    /// loop: an old tab pushed a snapshot without `chat_intents`,
    /// the watcher saw the message as unprocessed again, and
    /// answered it again. The collections merged here are only
    /// ever written by the server (watchers / runners), never by
    /// the browser UI, so the server copy is authoritative:
    ///
    /// - union by id (key in brackets), keeping the current
    ///   server record on a collision (it is newer: e.g. a
    ///   `PendingHermes` intent resolved to `Answered` must not
    ///   be rolled back to `PendingHermes` by a stale push) and
    ///   appending only records the server does not have yet;
    /// - `chat_intents` [message_id], `runner_claims` [queue_id],
    ///   `runner_runs` [id], `runner_states` [runner],
    ///   `queue_items` [id], `progress_cards` [id],
    ///   `policy_audit` [id], `a2a_tasks` [id],
    ///   `remote_agents` [id], `external_agents` [id],
    ///   `agent_connections` [id], `agent_threads` [id],
    ///   `thread_turns` [id];
    /// - `agent_connections` are unioned whole-row (Phase 21):
    ///   the probe status (`status`, `last_checked`) is
    ///   server-owned, and connections have no edit path, so the
    ///   server row winning on collision can never roll back a
    ///   user edit. Accepted trade-off, same as `remote_agents`:
    ///   a custom connection deleted through the server endpoint
    ///   is resurrected by a stale push that still carries it;
    ///   the delete itself works, only the stale push undoes it.
    ///   Threads and turns are unioned the same way: a stale
    ///   push must never wipe a thread the server just created,
    ///   roll a turn back from Approved to PendingReview, or
    ///   lose a handoff recorded on the thread row.
    /// - `tasks` is NOT unioned: only a server task the push
    ///   never saw is restored (linked on the server by a
    ///   queue item's `task_id` or an a2a row's `paws_task_id`,
    ///   and neither the task nor any link to it is in the
    ///   push). See the code below for why that shape, and only
    ///   that shape, means "stale push" rather than "delete".
    /// - `routines` is merged field-wise, not unioned (Phase
    ///   19): the server copy of the execution fields
    ///   (`next_due_epoch`, `last_run`, `next_run`,
    ///   `failure_count`, `last_failure`, `diagnosis`) wins, the
    ///   push keeps the user-owned fields, and a stale push
    ///   predating an auto-off may not re-enable the routine.
    ///   Routines only in the push are kept; routines only on
    ///   the server are dropped, so a delete still works.
    /// - every `next_*` counter takes the max: counters only
    ///   grow, so a stale push must never rewind one and re-issue
    ///   an id the server already handed out.
    ///
    /// Everything else (projects, messages, ...) is left
    /// exactly as pushed: those are user content the browser
    /// owns, including legitimate deletes, and merging them
    /// would resurrect deleted rows. Stale pushes of user content
    /// from a pre-14.1 build are stopped one layer up, by the
    /// 409 version gate in `post_state`.
    pub fn merge_server_created(current: &Snapshot, mut incoming: Snapshot) -> Snapshot {
        // Bug hunt 26 Dec 2026: server-created rows are
        // server-only. A pushed row the server does not have is
        // dropped, never adopted: adopting it let any session
        // plant an agent_connection with a chosen CLI command
        // (skipping validate_custom_agent), a fake thread or
        // turn, or a resurrected external agent. Legitimate
        // creation goes through the server endpoints, which
        // write the row before the browser ever pushes it back.
        fn union_by_key<T: Clone, K: PartialEq>(
            current: &[T],
            _incoming: &[T],
            _key: impl Fn(&T) -> K,
        ) -> Vec<T> {
            current.to_vec()
        }
        // Phase 16 defect 1: which board tasks the PUSH itself
        // knows about. Read before the unions below rewrite
        // `incoming.queue_items` / `incoming.a2a_tasks`: a push
        // that predates a server-created task omits the task AND
        // its links, while a legitimate Board delete omits the
        // task but still carries its queue item / a2a row
        // (`delete_task` removes the task and its owners only).
        // That difference is what tells the two apart.
        let pushed_linked: std::collections::HashSet<String> = incoming
            .queue_items
            .iter()
            .filter_map(|q| q.task_id.clone())
            .chain(
                incoming
                    .a2a_tasks
                    .iter()
                    .filter_map(|r| r.paws_task_id.clone()),
            )
            .collect();
        incoming.chat_intents = union_by_key(&current.chat_intents, &incoming.chat_intents, |r| {
            r.message_id.clone()
        });
        incoming.runner_claims =
            union_by_key(&current.runner_claims, &incoming.runner_claims, |r| {
                r.queue_id.clone()
            });
        incoming.runner_runs = union_by_key(&current.runner_runs, &incoming.runner_runs, |r| {
            r.id.clone()
        });
        incoming.runner_states =
            union_by_key(&current.runner_states, &incoming.runner_states, |r| {
                r.runner
            });
        incoming.queue_items = union_by_key(&current.queue_items, &incoming.queue_items, |r| {
            r.id.clone()
        });
        incoming.progress_cards =
            union_by_key(&current.progress_cards, &incoming.progress_cards, |r| {
                r.id.clone()
            });
        incoming.policy_audit = union_by_key(&current.policy_audit, &incoming.policy_audit, |r| {
            r.id.clone()
        });
        incoming.a2a_tasks =
            union_by_key(&current.a2a_tasks, &incoming.a2a_tasks, |r| r.id.clone());
        incoming.remote_agents =
            union_by_key(&current.remote_agents, &incoming.remote_agents, |r| {
                r.id.clone()
            });
        // Phase 31: external agents are server-created too, and
        // the union is load-bearing for security, not just
        // freshness: the server copy carries the token hash
        // (`#[serde(skip)]`, so a browser push never has it) and
        // the current status. Without this union a stale push
        // would wipe the hashes (locking every agent out) or
        // resurrect a revoked agent.
        incoming.external_agents = union_by_key(
            &current.external_agents,
            &incoming.external_agents,
            |r| r.id.clone(),
        );
        // Phase 21: connections (probe status is server-owned),
        // threads, and turns are server-created: union by id,
        // server copy wins on collision.
        incoming.agent_connections = union_by_key(
            &current.agent_connections,
            &incoming.agent_connections,
            |r| r.id.clone(),
        );
        incoming.agent_threads =
            union_by_key(&current.agent_threads, &incoming.agent_threads, |r| {
                r.id.clone()
            });
        incoming.thread_turns = union_by_key(&current.thread_turns, &incoming.thread_turns, |r| {
            r.id.clone()
        });
        // Bug hunt 26 Dec 2026: approval decisions are
        // server-only. Existing approvals keep the server row
        // whole, so a pushed snapshot cannot flip Pending to
        // Approved and make the Sebarin or Zapsend watcher act
        // without the decide endpoint. A brand-new approval may
        // arrive with a client-created draft, but only as
        // Pending with no decision label.
        {
            let mut approvals = current.approvals.clone();
            for row in &incoming.approvals {
                if !approvals.iter().any(|r| r.id == row.id)
                    && row.status == ApprovalStatus::Pending
                    && row.decided.is_empty()
                {
                    approvals.push(row.clone());
                }
            }
            incoming.approvals = approvals;
        }
        // Drafts follow the same rule: new social posts and
        // transfers arrive as Draft whatever the push claims,
        // and once the server row leaves Draft the whole row is
        // frozen, so approved content cannot be swapped under
        // the watcher.
        // One push carrying the same id twice keeps the first
        // copy only; duplicates would double-count in the UI
        // and confuse the watcher lookups by id.
        {
            let mut seen = std::collections::HashSet::new();
            incoming.social_posts.retain(|r| seen.insert(r.id.clone()));
            let mut seen = std::collections::HashSet::new();
            incoming.transfers.retain(|r| seen.insert(r.id.clone()));
        }
        for row in incoming.social_posts.iter_mut() {
            match current.social_posts.iter().find(|r| r.id == row.id) {
                Some(server) if server.status != SocialPostStatus::Draft => {
                    *row = server.clone();
                }
                Some(server) => row.status = server.status.clone(),
                None => row.status = SocialPostStatus::Draft,
            }
        }
        for row in incoming.transfers.iter_mut() {
            match current.transfers.iter().find(|r| r.id == row.id) {
                Some(server) if server.status != TransferStatus::Draft => {
                    *row = server.clone();
                }
                Some(server) => row.status = server.status.clone(),
                None => row.status = TransferStatus::Draft,
            }
        }
        // A push that omits a row the server already moved out
        // of Draft (stale tab, or a delete attempt) must not
        // erase it: the watcher may already have published or
        // sent it, and dropping the row loses that record and
        // could let the same draft be recreated and sent twice.
        // Draft rows stay deletable by omission.
        for server in &current.social_posts {
            if server.status != SocialPostStatus::Draft
                && !incoming.social_posts.iter().any(|r| r.id == server.id)
            {
                incoming.social_posts.push(server.clone());
            }
        }
        for server in &current.transfers {
            if server.status != TransferStatus::Draft
                && !incoming.transfers.iter().any(|r| r.id == server.id)
            {
                incoming.transfers.push(server.clone());
            }
        }
        // Policy rules have server endpoints; a push may not
        // add, edit, or delete them.
        incoming.policy_rules = current.policy_rules.clone();
        // Phase 19: routines are split-ownership. The browser
        // owns the user fields (name, description, agent,
        // initials, schedule, schedule_minutes, enabled); the
        // server owns the execution fields (next_due_epoch,
        // last_run, next_run, failure_count, last_failure,
        // diagnosis), because only the watcher writes them. A
        // stale tab push must never rewind a due time the
        // watcher just set, roll back a failure count, or
        // resurrect a routine the watcher auto-switched off.
        // One exception: a legitimate re-enable. A tab that
        // loaded AFTER the auto-off carries the same
        // failure_count the server has, so its enabled=true is
        // honoured. A stale tab predating the auto-off carries a
        // smaller failure_count, so its enabled=true is
        // ignored. (A manual disable by another tab has no such
        // monotonic evidence and keeps the general lost-update
        // behaviour of all user content; only the auto-off, a
        // server transition, gets the guard.)
        //
        // Phase 20: a fresh re-enable also RESETS the failure
        // record (count 0, last_failure + diagnosis cleared).
        // Before this, one more failure after re-enable auto-
        // switched the routine off again (count 10 to 11), so a
        // fixed routine could never come back. The reset lives
        // HERE, not in `set_routine_enabled`: a local reset
        // would push failure_count 0, and the stale guard above
        // would read 0 < 10 and force the routine off again.
        // Only the merge can tell a fresh re-enable (count equal
        // to the server's) from a stale push (count smaller).
        for row in incoming.routines.iter_mut() {
            let Some(server) = current.routines.iter().find(|r| r.id == row.id) else {
                continue;
            };
            let incoming_failure_count = row.failure_count;
            row.next_due_epoch = server.next_due_epoch;
            row.last_run = server.last_run.clone();
            row.next_run = server.next_run.clone();
            row.failure_count = server.failure_count;
            row.last_failure = server.last_failure.clone();
            row.diagnosis = server.diagnosis.clone();
            if !server.enabled
                && server.failure_count >= ROUTINE_MAX_FAILURES
                && incoming_failure_count < server.failure_count
            {
                row.enabled = false;
            } else if !server.enabled
                && server.failure_count >= ROUTINE_MAX_FAILURES
                && row.enabled
                && incoming_failure_count == server.failure_count
            {
                // Fresh re-enable of an auto-offed routine: the
                // failure record starts over. The due time is NOT
                // reset (it is already past, so the routine fires
                // on the next watcher tick: the documented Phase
                // 19 meaning of "aktifkan lagi").
                row.failure_count = 0;
                row.last_failure = None;
                row.diagnosis = None;
            }
        }
        // Phase 16 defect 1: preserve a server task the push
        // never saw. A stale tab push (serialised before the
        // server created the task, still in flight when the task
        // landed) would delete the board task while its queue
        // item + a2a row survive the unions above, leaving them
        // orphaned. Restore ONLY a task that is linked on the
        // server (a surviving queue item's `task_id` or an
        // a2a row's `paws_task_id`) AND that the push shows no
        // knowledge of at all (it carries neither the task nor
        // any link to it). A legitimate delete keeps working:
        // an ordinary task has no server link, and a deleted
        // linked task still has its queue item / a2a row in the
        // push, so neither is restored. The server copy wins:
        // the push has no copy of the task to prefer. A push
        // that DOES carry the task keeps today's semantics (the
        // pushed fields win, including a stale status: that
        // lost-update case is unchanged by this fix).
        let server_linked: std::collections::HashSet<String> = current
            .queue_items
            .iter()
            .filter_map(|q| q.task_id.clone())
            .chain(
                current
                    .a2a_tasks
                    .iter()
                    .filter_map(|r| r.paws_task_id.clone()),
            )
            .collect();
        for task in &current.tasks {
            if !incoming.tasks.iter().any(|t| t.id == task.id)
                && server_linked.contains(&task.id)
                && !pushed_linked.contains(&task.id)
            {
                incoming.tasks.push(task.clone());
            }
        }
        macro_rules! max_counter {
            ($field:ident) => {
                incoming.$field = incoming.$field.max(current.$field)
            };
        }
        max_counter!(next_mail_num);
        max_counter!(next_run_num);
        max_counter!(next_task_num);
        max_counter!(next_message_num);
        max_counter!(next_comment_num);
        max_counter!(next_checklist_num);
        max_counter!(next_document_num);
        max_counter!(next_project_num);
        max_counter!(next_room_num);
        max_counter!(next_notification_num);
        max_counter!(next_delegation_num);
        max_counter!(next_social_num);
        max_counter!(next_transfer_num);
        max_counter!(next_policy_num);
        max_counter!(next_audit_num);
        max_counter!(next_queue_num);
        max_counter!(next_todo_num);
        max_counter!(next_draft_num);
        max_counter!(next_progress_num);
        max_counter!(next_command_num);
        max_counter!(next_activity_num);
        max_counter!(next_actor_num);
        max_counter!(next_inbox_num);
        max_counter!(next_a2a_num);
        max_counter!(next_remote_agent_num);
        max_counter!(next_external_agent_num);
        max_counter!(next_thread_num);
        incoming.snapshot_version = SNAPSHOT_VERSION;
        incoming
    }
}

/// Leak an owned string into a `&'static str`. Only used when
/// rebuilding the seed-shaped `Member`/`Agent`/`Notification` values
/// from a `Snapshot`; see the `Snapshot` docs.
fn leak_str(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}

fn leak_strs<const N: usize>(arr: &[String; N]) -> [&'static str; N] {
    std::array::from_fn(|i| leak_str(&arr[i]))
}

/// Phase 20: the routine watcher runs while this is true.
/// The serde default is `true` (not `false` like the other
/// booleans): snapshots written before Phase 20 carry no such
/// key, and the watcher must keep its old always-on behaviour
/// for them instead of silently switching off on upgrade.
fn default_routine_watcher_enabled() -> bool {
    true
}

/// Phase 10: workspace-wide settings, persisted in the store
/// (SQLite `workspace_settings`, one row) and synced in the snapshot.
/// `agent_move_todo` / `agent_send_without_approval` mirror the
/// global agent defaults; changing them applies to every agent's
/// permission record too (Settings does that).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSettings {
    pub guest_read_public: bool,
    pub new_member_needs_approval: bool,
    pub agent_move_todo: bool,
    pub agent_send_without_approval: bool,
    /// Phase 20: `false` pauses the routine watcher (D1) without
    /// stopping the server. Persisted like the other settings, so
    /// it survives restarts (unlike the Hermes/A2A toggles, which
    /// are in-memory only). Default `true`: pre-Phase-20
    /// behaviour, the watcher always runs.
    #[serde(default = "default_routine_watcher_enabled")]
    pub routine_watcher_enabled: bool,
}

impl Default for WorkspaceSettings {
    fn default() -> Self {
        Self {
            guest_read_public: false,
            new_member_needs_approval: true,
            agent_move_todo: true,
            agent_send_without_approval: false,
            routine_watcher_enabled: true,
        }
    }
}

/// How many rows `clear_seed_data` removed, per collection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedCleanup {
    pub projects: usize,
    pub rooms: usize,
    pub tasks: usize,
    pub messages: usize,
    pub documents: usize,
    pub notifications: usize,
    pub approvals: usize,
    pub routines: usize,
    pub skills: usize,
    pub memories: usize,
}

/// The workspace store: the one API Phase 02 page workers use.
///
/// Reads return owned clones, so a page can hold the value without
/// borrowing the store. Mutations take `&mut self` and return `true`
/// (or `Some`) when the target existed, `false` (or `None`) when the
/// id was not found. In Leptos, pages mutate through
/// `RwSignal<MemoryStore>` from context (see `STORE_CONTRACT.md`):
/// `store.update(|s| s.move_task("t13", TaskStatus::Done))`, which
/// notifies every subscriber and re-renders.
pub trait WorkspaceStore {
    // Reads.
    fn projects(&self) -> Vec<Project>;
    fn project(&self, id: &str) -> Option<Project>;
    fn rooms(&self) -> Vec<Room>;
    fn rooms_for_project(&self, project_id: &str) -> Vec<Room>;
    fn room(&self, id: &str) -> Option<Room>;
    fn tasks(&self) -> Vec<Task>;
    fn tasks_for_project(&self, project_id: &str) -> Vec<Task>;
    fn tasks_by_status(&self, status: TaskStatus) -> Vec<Task>;
    fn task(&self, id: &str) -> Option<Task>;
    fn documents(&self) -> Vec<Document>;
    fn document(&self, id: &str) -> Option<Document>;
    fn messages_for_room(&self, room_id: &str) -> Vec<Message>;
    fn message(&self, id: &str) -> Option<Message>;
    fn members(&self) -> Vec<Member>;
    fn agents(&self) -> Vec<Agent>;

    // Task mutations.
    fn move_task(&mut self, id: &str, new_status: TaskStatus) -> bool;
    /// Creates a task with default status `Todo`, priority `Medium`,
    /// empty description, checklist, comments, and relations, and no
    /// assignee or due date. Returns the new task id (`t13`, `t14`, ...).
    fn add_task(&mut self, project_id: &str, title: &str) -> String;
    fn update_task(&mut self, id: &str, patch: TaskUpdate) -> bool;
    /// Phase 10: deletes the task and its single-owner record.
    /// Queue rows keep only a title, so they are left alone.
    /// Returns `true` when the id existed.
    fn delete_task(&mut self, id: &str) -> bool;
    fn add_checklist_item(&mut self, task_id: &str, text: &str) -> Option<String>;
    fn toggle_checklist(&mut self, task_id: &str, item_id: &str) -> bool;
    fn add_comment(&mut self, task_id: &str, author: &str, text: &str) -> Option<String>;

    // Message mutations.
    /// Sends a message into a room. `reply_to` is the id of the message
    /// being replied to, or `None`. Returns the new message id
    /// (`m4`, `m5`, ...). The sender color and agent flag are resolved
    /// from the members and agents seed data, plus the invited
    /// external agents (Phase 31); unknown senders get the
    /// ink-2 color `#57534A` and `is_agent` false.
    fn add_message(
        &mut self,
        room_id: &str,
        sender: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> String;
    fn pin_message(&mut self, id: &str, pinned: bool) -> bool;
    fn save_message(&mut self, id: &str, saved: bool) -> bool;
    /// Phase 10: edits the text of a message (own messages only;
    /// the UI hides the button for agent messages).
    fn update_message(&mut self, id: &str, text: &str) -> bool;
    /// Phase 10: deletes a message. Replies to it keep a dangling
    /// `reply_to`, which renders as no parent (safe by design).
    fn delete_message(&mut self, id: &str) -> bool;
    /// Creates a board task from a room message. The task title is the
    /// message text (first line, truncated to 80 characters), the
    /// description is the full message text, and `related_room` keeps
    /// the id of the room the message came from. Returns the new task
    /// id, or `None` when the message does not exist.
    fn message_to_task(&mut self, message_id: &str, project_id: &str) -> Option<String>;

    /// Phase 07: turns a Room message into a social draft (no
    /// accounts, no schedule yet: both are picked on the Sosial
    /// page while the draft is still `Draft`). Returns the new
    /// draft id (`sp1`, `sp2`, ...), or `None` when the message
    /// does not exist. The draft goes through Persetujuan like
    /// every other draft: nothing is published before approval.
    fn message_to_social_draft(&mut self, message_id: &str) -> Option<String>;

    // Document queries.
    /// Case-insensitive substring search over title, body, tag, and owner.
    fn search_documents(&self, query: &str) -> Vec<Document>;
    /// Documents whose body contains a `[[Title]]` wiki link to the
    /// document with the given id. The link matches on the target
    /// document title, not its id.
    fn document_backlinks(&self, doc_id: &str) -> Vec<Document>;

    // Document mutations.
    /// Creates a document in a project. New documents start as status
    /// `"Draft"`, tag `"Catatan"`, owner `"Arya"`, empty body, and
    /// updated `"baru saja"`. Returns the new document id (`d7`, `d8`, ...).
    fn add_document(&mut self, project_id: &str, title: &str) -> String;
    /// Replaces a document body and marks it updated `"baru saja"`.
    /// Returns `true` when the id existed, `false` otherwise.
    fn update_document(&mut self, id: &str, body: &str) -> bool;
    /// Phase 10: edits title / status / tag (`None` leaves the
    /// field unchanged) and marks the document updated.
    fn update_document_meta(
        &mut self,
        id: &str,
        title: Option<String>,
        status: Option<String>,
        tag: Option<String>,
    ) -> bool;
    /// Phase 10: deletes the document and clears `related_doc` on
    /// every task that pointed at it (backlinks then read "(belum ada)").
    fn delete_document(&mut self, id: &str) -> bool;

    // Project and room creation (Phase 03 quick create).
    /// Creates a project owned by `"Arya"`, status `"Active"`, with
    /// zero progress, todo, done, and rooms. Returns the new project
    /// id (`p4`, `p5`, ...).
    fn add_project(&mut self, name: &str) -> String;
    /// Creates a room in a project. Returns the new room id
    /// (`room-5`, `room-6`, ...), or an empty string when the project
    /// does not exist.
    fn add_room(&mut self, project_id: &str, name: &str) -> String;
    /// Phase 15.1: the persistent 1:1 channel room for one agent.
    /// Returns the room id, creating the room the first time. The
    /// id is deterministic (`channel-<agent-id>`) in `MemoryStore`;
    /// the trait default falls back to a name lookup + `add_room`,
    /// so `SqliteStore` (write-through) stays idempotent without
    /// its own override. Empty when the project does not exist.
    fn ensure_channel_room(
        &mut self,
        project_id: &str,
        agent_id: &str,
        agent_name: &str,
    ) -> String {
        let want = format!("channel-{agent_id}");
        if let Some(room) = self
            .rooms()
            .into_iter()
            .find(|r| r.project_id == project_id && r.id == want)
        {
            return room.id;
        }
        if let Some(room) = self
            .rooms()
            .into_iter()
            .find(|r| r.project_id == project_id && r.name == agent_name)
        {
            return room.id;
        }
        self.add_room(project_id, agent_name)
    }
    /// Phase 10: deletes the project and everything inside it
    /// (tasks + owners, rooms + messages + handoffs/todos/progress,
    /// documents). Returns `true` when the id existed.
    fn delete_project(&mut self, id: &str) -> bool;
    /// Phase 10: deletes the room and its messages, handoff state,
    /// thread todos, and progress cards.
    fn delete_room(&mut self, id: &str) -> bool;
    /// Tasks whose `related_doc` is the given document id.
    fn tasks_linked_to_document(&self, doc_id: &str) -> Vec<Task>;

    // Notifications (Phase 03).
    fn notifications(&self) -> Vec<Notification>;
    fn unread_count(&self) -> usize;
    /// Marks one notification read. Returns `true` when the id
    /// existed, `false` otherwise.
    fn mark_notification_read(&mut self, id: &str) -> bool;
    fn mark_all_notifications_read(&mut self);

    // Global search (Phase 03).
    /// Case-insensitive substring search across tasks, documents,
    /// rooms, messages, agents, and members. An empty or blank query
    /// returns an empty vec. Within each kind, title or name
    /// starts-with matches rank before contains matches. Kind order:
    /// Task, Document, Room, Message, Agent, Member.
    fn global_search(&self, query: &str) -> Vec<SearchHit>;

    // Phase 04: agent profiles, delegation, approvals, routines,
    // skills and memory. All state stays in-memory, like the rest of
    // the store; no DB, auth, or realtime layer is added here.
    fn agent(&self, id: &str) -> Option<Agent>;
    fn approvals(&self) -> Vec<Approval>;
    fn pending_approval_count(&self) -> usize;
    /// Decides a pending approval. Returns `false` when the id does
    /// not exist or the item is already decided.
    fn decide_approval(&mut self, id: &str, approved: bool) -> bool;
    /// Returns a decided approval to Pending (the undo step). Returns
    /// `false` when the id does not exist or the item is still pending.
    fn undo_approval(&mut self, id: &str) -> bool;
    fn routines(&self) -> Vec<Routine>;
    fn set_routine_enabled(&mut self, id: &str, enabled: bool) -> bool;
    /// Phase 10: deletes a routine.
    fn delete_routine(&mut self, id: &str) -> bool;
    fn agent_skills(&self) -> Vec<AgentSkill>;
    fn memories(&self) -> Vec<MemoryEntry>;
    /// Marks a memory entry reviewed. Returns `false` when the id
    /// does not exist.
    fn mark_memory_reviewed(&mut self, id: &str) -> bool;
    /// Phase 10: Founder marks a skill Teruji/Baru (persisted).
    fn set_skill_status(&mut self, id: &str, status: SkillStatus) -> bool;
    /// Phase 10: creates a skill (status Baru, version 1).
    /// Returns the new id (`s5`, `s6`, ...).
    fn add_skill(&mut self, name: &str, agent: &str) -> String;
    /// Phase 10: deletes a skill (and its stored revisions).
    fn delete_skill(&mut self, id: &str) -> bool;
    /// Phase 10: adds a memory entry (unreviewed, source "Arya").
    /// Returns the new id (`mem5`, `mem6`, ...).
    fn add_memory(&mut self, text: &str) -> String;
    /// Phase 10: deletes a memory entry.
    fn delete_memory(&mut self, id: &str) -> bool;
    fn agent_permission(&self, agent_id: &str) -> Option<AgentPermission>;
    fn set_agent_permission(&mut self, agent_id: &str, key: PermissionKey, value: bool) -> bool;
    /// Assigns a task to an agent by name, flips that agent to
    /// Active, appends a delegation log row and a TaskAssigned
    /// notification. Assignment and status only: no agent reply is
    /// generated. Returns `false` when the task id does not exist.
    fn delegate_task(&mut self, task_id: &str, agent_name: &str) -> bool;
    /// Phase 13: like `delegate_task`, but the queued job is
    /// routed to one runner (`None` = first runner to claim).
    fn delegate_task_with_runner(
        &mut self,
        task_id: &str,
        agent_name: &str,
        runner: Option<RunnerId>,
    ) -> bool;
    fn delegations(&self) -> Vec<Delegation>;
    fn tasks_for_agent(&self, agent_name: &str) -> Vec<Task>;

    // Phase 06: IRIS mail. The store records message metadata
    // only (see `EmailMessage`); bodies are fetched live from IRIS
    // and never stored. No mailbox password is ever stored.
    fn emails(&self) -> Vec<EmailMessage>;
    fn email(&self, id: &str) -> Option<EmailMessage>;
    /// Upserts one message's metadata without notifying. The Mail
    /// page uses this for a message it just opened live from IRIS,
    /// so `email_to_task` can find it afterwards.
    fn upsert_email(&mut self, message: EmailMessage);
    /// Records a mailbox listing, upserting each message by id.
    /// Returns the ids that were new: the caller (the server mail
    /// watcher) turns each into a `NewMail` notification. The
    /// browser list fetch does NOT call this, so opening the inbox
    /// never spams notifications for mail already seen.
    fn record_emails(&mut self, mailbox_id: &str, messages: Vec<EmailMessage>) -> Vec<String>;
    /// Marks one cached message read locally. This only flips the
    /// cached flag; the IRIS read state is set through the server
    /// `/api/mail/messages/:id/seen` endpoint.
    fn mark_email_read(&mut self, id: &str) -> bool;
    /// Converts an email into a board task: title from the subject,
    /// description from `email_task_content` (sender, date, preview,
    /// link back to the message), `related_email` set to the IRIS
    /// message id. Returns the new task id, or `None` when the
    /// email is not in the store.
    fn email_to_task(&mut self, email_id: &str, project_id: &str) -> Option<String>;
    /// Tasks converted from the given IRIS message.
    fn tasks_linked_to_email(&self, email_id: &str) -> Vec<Task>;

    // Phase 07: Sebarin social posts. The approval gate is the
    // whole point: a draft is never sent to Sebarin before its
    // linked Persetujuan item is Approved. The server watcher is
    // the only caller that talks to Sebarin; the browser only
    // creates drafts and decides approvals.
    fn social_posts(&self) -> Vec<SocialPost>;
    fn social_post(&self, id: &str) -> Option<SocialPost>;
    /// Creates a draft AND its linked Persetujuan item
    /// (`ap-social-<id>`, agent "Sebarin", risk Medium) in one
    /// step, so a draft can never exist without its approval.
    /// `scheduled_at` is an RFC 3339 timestamp or `None` (Sebarin
    /// treats a missing time as "now"). `source` names where the
    /// draft came from ("Komposer" or "Room <id>"). Returns the
    /// new draft id (`sp1`, `sp2`, ...).
    fn add_social_post(
        &mut self,
        content: &str,
        account_ids: Vec<String>,
        platforms: Vec<String>,
        scheduled_at: Option<String>,
        source: &str,
    ) -> String;
    /// Changes the target accounts of a draft that is still
    /// waiting for approval. Returns `false` when the draft does
    /// not exist or already left `Draft` (after approval the
    /// accounts are fixed: the approved text is what gets
    /// published).
    fn set_social_accounts(
        &mut self,
        id: &str,
        account_ids: Vec<String>,
        platforms: Vec<String>,
    ) -> bool;
    /// Changes the scheduled time of a draft that is still
    /// waiting for approval. Returns `false` when the draft does
    /// not exist or already left `Draft`. `None` clears the
    /// schedule (Sebarin then treats it as "now" once approved).
    fn set_social_schedule(&mut self, id: &str, scheduled_at: Option<String>) -> bool;
    /// Cancels a draft that Sebarin has not seen yet (`Draft` or
    /// `Approved`). The linked approval is rejected too, so the
    /// queue stops asking. Returns `false` when the draft does not
    /// exist or already left Paws (Scheduled or beyond: cancel
    /// those through the server cancel endpoint instead).
    fn cancel_social_draft(&mut self, id: &str) -> bool;
    /// Records a successful Sebarin create (server watcher only):
    /// stores the Sebarin post id, the scheduled time Sebarin
    /// answered with, and flips the draft to `Scheduled`, plus a
    /// notification. Returns `false` when the draft does not exist
    /// or is not `Approved` (the watcher must never create the
    /// same draft twice).
    fn record_sebarin_created(
        &mut self,
        draft_id: &str,
        sebarin_post_id: &str,
        scheduled_at: &str,
    ) -> bool;
    /// Records a status read back from Sebarin (server watcher
    /// only): moves a `Scheduled` draft to `Published`, `Partial`,
    /// `Failed`, or `Canceled`, with Sebarin's error text when
    /// there is one, plus a notification on terminal states.
    /// Returns `false` when the draft does not exist or is not
    /// `Scheduled` (terminal states never change again).
    fn record_sebarin_status(
        &mut self,
        draft_id: &str,
        status: SocialPostStatus,
        error: Option<String>,
    ) -> bool;

    // Phase 08: Zapsend file transfers. The approval gate is the
    // whole point for sends: a file never leaves Paws before its
    // linked Persetujuan item is Approved. The server watcher is
    // the only caller that runs the `zapsend` CLI; the browser
    // only creates drafts and decides approvals. Receives need no
    // approval: the watcher records files that arrived in the
    // inbox directory on its own.
    fn transfers(&self) -> Vec<Transfer>;
    fn transfer(&self, id: &str) -> Option<Transfer>;
    /// Creates an outbound draft AND its linked Persetujuan item
    /// (`ap-zapsend-<id>`, agent "Zapsend", risk Medium) in one
    /// step, so a draft can never exist without its approval.
    /// `file_name` must be a bare name (see
    /// `valid_transfer_file_name`); `size_bytes` is the outbox
    /// listing size or `None` when unknown. `target_host` is a
    /// trusted-host name from `zapsend hosts`. `source` names
    /// where the draft came from ("Komposer"). Returns the new
    /// draft id (`zt1`, `zt2`, ...), or an empty string when the
    /// file name is invalid.
    fn add_transfer(
        &mut self,
        file_name: &str,
        size_bytes: Option<u64>,
        target_host: &str,
        source: &str,
    ) -> String;
    /// Cancels an outbound draft Zapsend has not sent yet
    /// (`Draft` or `Approved`). The linked approval is rejected
    /// too, so the queue stops asking. Returns `false` when the
    /// transfer does not exist or already left Paws (Sent or
    /// beyond).
    fn cancel_transfer_draft(&mut self, id: &str) -> bool;
    /// Records a successful CLI send (server watcher only):
    /// flips an `Approved` transfer to `Sent`, stores the
    /// delivered byte count, plus a notification. Returns `false`
    /// when the transfer does not exist or is not `Approved` (the
    /// watcher must never send the same draft twice).
    fn record_zapsend_sent(&mut self, transfer_id: &str, bytes: u64) -> bool;
    /// Records a failed CLI send (server watcher only): flips an
    /// `Approved` transfer to `Failed` with the CLI's own error
    /// text, plus a notification. Returns `false` when the
    /// transfer does not exist or is not `Approved`.
    fn record_zapsend_failed(&mut self, transfer_id: &str, error: String) -> bool;
    /// Records files the inbox watcher found in the Zapsend inbox
    /// directory (server watcher only). Each `(file_name,
    /// size_bytes)` pair becomes a `Received` transfer with no
    /// approval, plus a `TransferReceived` notification, unless a
    /// transfer with the same name and size already exists (the
    /// watcher scans the same directory every poll, so dedup is
    /// the whole point). Returns the ids that were new.
    fn record_received_files(&mut self, files: Vec<(String, u64)>) -> Vec<String>;
    /// Phase 11: creates an inbound pull draft AND its linked
    /// Persetujuan item (`ap-zapsend-pull-<id>`, agent "Zapsend",
    /// risk Medium) in one step, so a pull can never run without
    /// its approval. `host` is a trusted-host name from `zapsend
    /// hosts`; `file_filter` is the `--file` filter (empty means
    /// pull everything the host shares). The draft is a `Receive`
    /// transfer in `Draft` until Persetujuan approves it; only
    /// then does the server watcher run `zapsend pull`. Returns
    /// the new draft id (`zt1`, `zt2`, ...), or an empty string
    /// when the host is blank.
    fn add_pull_transfer(&mut self, host: &str, file_filter: &str) -> String;
    /// Phase 11: records a finished CLI pull (server watcher
    /// only): flips an `Approved` pull draft to `Received`,
    /// stores the total bytes, and attaches the single-file
    /// manifest when exactly one file arrived (so the checksum
    /// is verifiable with `verify_transfer_manifest`); a
    /// multi-file pull leaves the draft manifest empty and each
    /// pulled file is recorded by the inbox scan with its own
    /// manifest instead. Plus a notification. Returns `false`
    /// when the transfer does not exist, is not an `Approved`
    /// pull draft, or no file arrived.
    fn record_zapsend_pulled(&mut self, transfer_id: &str, files: Vec<PulledFile>) -> bool;
    /// Phase 11: records a failed CLI pull (server watcher
    /// only): flips an `Approved` pull draft to `Failed` with the
    /// CLI's own error text, plus a notification. Returns `false`
    /// when the transfer does not exist or is not an `Approved`
    /// pull draft.
    fn record_zapsend_pull_failed(&mut self, transfer_id: &str, error: String) -> bool;

    // Phase 09: Lark / OpenBot adoption (A1, A2, A3, A5, A6, A7, A8,
    // A9, A10, A11, A12, A13, A15, A16, A18). No real agent
    // execution: queues, handoffs, and progress cards are state
    // machines over this store.
    fn actors(&self) -> Vec<Actor>;
    fn external_actors(&self) -> Vec<Actor>;
    fn add_external_actor(&mut self, name: &str, handle: &str) -> String;
    fn inbox_for_actor(&self, actor_id: &str) -> Vec<InboxItem>;
    fn inbox_count(&self, actor_id: &str) -> usize;
    fn post_to_inbox(&mut self, actor_id: &str, thread_id: &str, text: &str, kind: &str) -> String;
    fn mark_inbox_read(&mut self, id: &str) -> bool;
    fn agent_running(&self, agent: &str) -> bool;
    fn handoff_for_room(&self, room_id: &str) -> Option<RoomHandoff>;
    fn request_handoff(
        &mut self,
        room_id: &str,
        from: &str,
        to: &str,
        text: &str,
    ) -> HandoffOutcome;
    fn reset_hops(&mut self, room_id: &str);
    fn release_held_handoff(&mut self, room_id: &str) -> bool;
    fn policy_rules(&self) -> Vec<PolicyRule>;
    fn policy_audit(&self) -> Vec<PolicyAudit>;
    fn add_policy_rule(
        &mut self,
        name: &str,
        tool: &str,
        effect: PolicyEffect,
        initiator: Option<InitiatorKind>,
        pattern: Option<String>,
        project: Option<String>,
    ) -> String;
    /// Phase 20 (D3): add a rule with every field the form
    /// carries (intent + agent included; `add_policy_rule`
    /// leaves both unset). `Err` when the name or the tool is
    /// empty: a rule with an empty tool is broken and would
    /// refuse everything (see `evaluate_policy`). A rule change
    /// writes one audit row (`tool` "policy_rule", initiator
    /// Person), so the change itself is on the record.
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
    ) -> Result<String, String>;
    /// Phase 20 (D3): replace every editable field of one rule.
    /// `always_allow` is preserved, never edited here: an
    /// always-allow rule keeps its origin. `Err` when the id
    /// does not exist, or the name / tool is empty. Writes one
    /// audit row, like the add.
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
    ) -> Result<(), String>;
    /// Phase 20 (D3): delete one rule. `false` when the id does
    /// not exist. Writes one audit row on success. Deleting is
    /// fail-closed by design: with the rule gone the gateway
    /// refuses what it used to permit, visibly, instead of
    /// silently allowing it.
    fn delete_policy_rule(&mut self, id: &str) -> bool;
    fn evaluate_policy(
        &self,
        tool: &str,
        intent: Option<&str>,
        agent: &str,
        initiator: InitiatorKind,
        command: &str,
        project: Option<&str>,
    ) -> (PolicyDecision, Option<String>);
    fn evaluate_and_audit(
        &mut self,
        tool: &str,
        intent: Option<&str>,
        agent: &str,
        initiator: InitiatorKind,
        command: &str,
        project: Option<&str>,
    ) -> PolicyDecision;
    fn set_always_allow(&mut self, tool: &str, pattern: &str, project: &str) -> String;
    fn remove_always_allow(&mut self, id: &str) -> bool;
    fn queue_for_agent(&self, agent: &str) -> Vec<QueueItem>;
    fn queue_items(&self) -> Vec<QueueItem>;
    fn enqueue(&mut self, agent: &str, title: &str) -> String;
    /// Phase 13: enqueue linked to a board task and optionally
    /// routed to one runner (`None` = first runner to claim).
    fn enqueue_linked(
        &mut self,
        agent: &str,
        title: &str,
        task_id: Option<String>,
        runner: Option<RunnerId>,
    ) -> String;
    /// Phase 13: (re)route a queue item to one runner, or clear
    /// the route (`None` = first runner to claim). `false` when
    /// the item does not exist. Routing a Running item is refused
    /// by the caller, not here: this only edits the field.
    fn set_queue_runner(&mut self, id: &str, runner: Option<RunnerId>) -> bool;
    fn pause_queue_item(&mut self, id: &str) -> bool;
    fn resume_queue_item(&mut self, id: &str) -> bool;
    fn cancel_queue_item(&mut self, id: &str) -> bool;
    fn start_next_queued(&mut self, agent: &str) -> Option<String>;
    fn task_owner(&self, task_id: &str) -> Option<TaskOwnership>;
    fn task_owners(&self) -> Vec<TaskOwnership>;
    fn set_task_owner(&mut self, task_id: &str, owner: &str) -> bool;
    fn reassign_task(&mut self, task_id: &str, new_owner: &str) -> bool;
    fn stop_task(&mut self, task_id: &str) -> bool;
    fn resume_task(&mut self, task_id: &str) -> bool;
    fn archive_task(&mut self, task_id: &str) -> bool;
    fn add_routine(
        &mut self,
        name: &str,
        agent: &str,
        schedule_minutes: u32,
    ) -> Result<String, String>;
    /// Phase 11: records one routine failure with its reason and
    /// stores the auto-diagnosis next to it (`last_failure` +
    /// `diagnosis`, A17). The 10-failure auto-off still applies.
    /// An empty reason stores "gagal tanpa keterangan".
    fn record_routine_failure(&mut self, id: &str, reason: &str) -> bool;
    fn record_routine_success(&mut self, id: &str) -> bool;
    fn routine_fire(&mut self, id: &str) -> RoutineFire;
    /// Phase 19: initialise due times for enabled routines that
    /// never had one (now + the jittered interval each).
    /// Returns the ids that were initialised.
    fn init_routine_dues(&mut self, now: u64) -> Vec<String>;
    /// Phase 19: execute one routine, if it is due: guardrails,
    /// policy gateway (`create_task`, initiator Routine), then
    /// the normal delegation path (task + queue item). One call
    /// is one lock hold in the server, so a due time fires at
    /// most once. See `phase19.rs` for the full contract.
    fn execute_routine(&mut self, id: &str, now: u64) -> RoutineRunOutcome;
    fn thread_todos(&self, room_id: &str) -> Vec<ThreadTodo>;
    fn add_thread_todo(&mut self, room_id: &str, text: &str, by: &str) -> String;
    fn toggle_thread_todo(&mut self, id: &str) -> bool;
    fn revise_skill(&mut self, id: &str, expected_version: u32, name: &str) -> Result<(), String>;
    fn skill_revisions(&self, id: &str) -> Vec<AgentSkill>;
    fn install_skill_revision(&mut self, id: &str, version: u32) -> bool;
    fn create_skill_draft(&mut self, name: &str, agent: &str) -> String;
    fn save_skill_draft(&mut self, id: &str) -> bool;
    fn skill_drafts(&self) -> Vec<SkillDraft>;
    fn mcp_tools(&self) -> Vec<McpTool>;
    /// Phase 11 (A4): marks one registered MCP tool as
    /// approval-required (or clears the flag). A flagged tool
    /// called by anyone but a person is refused by the policy
    /// gateway with the flag as the reason; a person still goes
    /// through the normal rules. Unknown tool name returns
    /// `false`.
    fn set_tool_approval(&mut self, tool: &str, requires_approval: bool) -> bool;
    /// Phase 11 (A4): `true` when the named tool is flagged
    /// approval-required. Unknown tools are not flagged.
    fn tool_requires_approval(&self, tool: &str) -> bool;
    fn load_mcp_tools(&mut self, query: &str) -> Vec<String>;
    fn load_mcp_tools_for_agent(&mut self, agent: &str, query: &str) -> Vec<String>;
    fn loaded_mcp_tools(&self, agent: &str) -> Vec<String>;
    fn progress_cards(&self) -> Vec<ProgressCard>;
    fn progress_for_room(&self, room_id: &str) -> Vec<ProgressCard>;
    fn start_progress(
        &mut self,
        agent: &str,
        room_id: &str,
        title: &str,
        steps: Vec<String>,
        context: &str,
    ) -> Option<String>;
    fn advance_progress(&mut self, id: &str) -> bool;
    fn interrupt_progress(&mut self, id: &str) -> bool;
    fn resume_progress(&mut self, id: &str) -> bool;
    fn commands(&self) -> Vec<CommandDef>;
    fn add_command(
        &mut self,
        name: &str,
        layer: CommandLayer,
        command: &str,
        dry_run: bool,
        domain: &str,
        skill_pack: &str,
    ) -> String;
    fn run_command(&mut self, id: &str, dry_run: bool, args_json: &str) -> CommandResult;
    fn activity_events(&self) -> Vec<ActivityEvent>;
    fn activity_for_thread(&self, thread_id: &str) -> Vec<ActivityEvent>;
    fn activity_for_agent(&self, actor: &str) -> Vec<ActivityEvent>;
    fn activity_for_run(&self, run_id: &str) -> Vec<ActivityEvent>;
    fn log_activity(
        &mut self,
        thread_id: &str,
        actor: &str,
        kind: ActivityKind,
        text: &str,
        run_id: Option<String>,
    ) -> String;
    // Phase 13: two external runners (mus + Hermes). The claim /
    // report / progress state machines live in `phase13.rs` as
    // inherent `MemoryStore` methods; the trait methods below
    // delegate to them so `SqliteStore` (write-through) and the
    // server can use the same API.
    fn runner_claims(&self) -> Vec<RunnerClaim>;
    fn runner_runs(&self) -> Vec<RunnerRun>;
    fn runner_states(&self) -> Vec<RunnerState>;
    fn claim_queue_item(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> Result<ClaimReceipt, ClaimError>;
    fn reap_expired_claims(&mut self, now: u64) -> Vec<String>;
    fn touch_runner_claim(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> bool;
    fn runner_heartbeat(&mut self, runner: RunnerId, status: RunnerStatus, now: u64);
    fn runner_status_views(&self, now: u64) -> Vec<RunnerStateView>;
    fn report_runner_result(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        outcome: ReportOutcome,
        summary: &str,
        detail: &str,
        needs_approval: Option<RunnerApprovalRequest>,
        now: u64,
    ) -> Result<(), ReportError>;
    /// Phase 31: same as `report_runner_result`, but the room
    /// message (and approval agent / activity actor) use the
    /// given display name. The server passes the external
    /// agent's name here; `report_runner_result` passes
    /// `runner.sender()`.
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
    ) -> Result<(), ReportError>;
    fn runner_progress(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        step_label: &str,
        now: u64,
    ) -> Result<ProgressCard, RunnerProgressError>;
    // Phase 14: chat-to-task in Room. The parse + process state
    // machines live in `phase14.rs` as inherent `MemoryStore`
    // methods; the trait methods below delegate to them so
    // `SqliteStore` (write-through) and the server can use the
    // same API.
    fn chat_intents(&self) -> Vec<ChatIntentRecord>;
    fn process_chat_message(
        &mut self,
        message_id: &str,
        today: (i32, u32, u32),
        hermes_available: bool,
    ) -> ChatProcessOutcome;
    fn resolve_chat_with_hermes(
        &mut self,
        message_id: &str,
        reply_text: &str,
        sender: &str,
    ) -> Option<String>;
    fn apply_hermes_task(
        &mut self,
        message_id: &str,
        title: &str,
        today: (i32, u32, u32),
    ) -> Option<(String, Option<String>, String)>;
    // Phase 16: A2A task rows + remote agents. The implementations
    // live in `phase16.rs` as inherent `MemoryStore` methods; the
    // trait methods below delegate to them so `SqliteStore`
    // (write-through) and the server can use the same API.
    fn a2a_tasks(&self) -> Vec<A2aTask>;
    fn a2a_task(&self, id: &str) -> Option<A2aTask>;
    fn upsert_a2a_task(&mut self, row: A2aTask);
    fn set_a2a_task_state(&mut self, id: &str, state: &str) -> bool;
    fn take_next_a2a_num(&mut self) -> u32;
    fn take_next_remote_agent_num(&mut self) -> u32;
    fn remote_agents(&self) -> Vec<RemoteAgent>;
    fn remote_agent(&self, id: &str) -> Option<RemoteAgent>;
    fn add_remote_agent(
        &mut self,
        name: &str,
        card_url: &str,
        card_json: &str,
        endpoint_url: &str,
        protocol_binding: &str,
        tenant: Option<String>,
        token: Option<String>,
    ) -> String;
    fn remove_remote_agent(&mut self, id: &str) -> bool;
    /// Phase 16: delegate a board task to a remote A2A agent
    /// (runner `a2a`, remote agent id recorded on the queue item).
    /// Returns the queue id, or `None` when the task is unknown.
    fn delegate_task_a2a(
        &mut self,
        task_id: &str,
        agent_name: &str,
        remote_agent_id: &str,
    ) -> Option<String>;
    /// Phase 31: external agents (runner-relay invitations).
    /// See `phase31.rs` for the rules; `token_hash` is the
    /// SHA-256 hex of the token, never the token itself.
    fn take_next_external_agent_num(&mut self) -> u32;
    fn external_agents(&self) -> Vec<ExternalAgent>;
    fn external_agent(&self, id: &str) -> Option<ExternalAgent>;
    fn add_external_agent(
        &mut self,
        name: &str,
        token_hash: &str,
        rooms: Vec<String>,
        tenants: Vec<String>,
        require_approval: bool,
        created_at: u64,
    ) -> String;
    fn revoke_external_agent(&mut self, id: &str) -> bool;
    fn activate_external_agent(&mut self, id: &str) -> bool;
    /// Phase 31: delegate a board task to an external agent
    /// (runner `external`, agent id recorded on the queue item).
    /// Returns the queue id, or `None` when the task is unknown,
    /// the agent is unknown/revoked, the tenant is outside the
    /// agent's allowlist, or the task's room is outside scope.
    fn delegate_task_external(
        &mut self,
        task_id: &str,
        agent_name: &str,
        external_agent_id: &str,
        tenant: &str,
    ) -> Option<String>;
    /// Phase 16: return a Done/Paused queue item to Queued.
    fn requeue_queue_item(&mut self, id: &str) -> bool;
    // Phase 21: external agent connections, agent threads, and
    // thread turns. See `phase21.rs` for the domain rules.
    fn agent_connections(&self) -> Vec<AgentConnection>;
    fn agent_connection(&self, id: &str) -> Option<AgentConnection>;
    /// Adds a custom agent from the form. Returns the new id
    /// (`ac-<slug>`) or the validation reason.
    fn add_agent_connection(
        &mut self,
        name: &str,
        slug: &str,
        cli_command: Option<String>,
        cli_args: Vec<String>,
        acp_endpoint: Option<String>,
        default_model: Option<String>,
    ) -> Result<String, String>;
    /// Deletes a custom connection. Returns `false` when the id
    /// is unknown, builtin, or has live threads.
    fn remove_agent_connection(&mut self, id: &str) -> bool;
    /// The server probe writes one connection's status (and when
    /// it checked). Returns `false` when the id is unknown.
    fn set_agent_connection_status(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
    ) -> bool;
    /// The server probe writes status + login hint in one step.
    /// Returns `false` when the id is unknown.
    fn set_agent_connection_probe(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
        login_hint: Option<String>,
    ) -> bool;
    fn agent_threads(&self) -> Vec<AgentThread>;
    fn agent_thread(&self, id: &str) -> Option<AgentThread>;
    fn threads_for_room(&self, room_id: &str) -> Vec<AgentThread>;
    /// Creates a thread in a channel room, on its own
    /// `agent/<slug>-<thread-id>` branch.
    /// Returns the new id (`th<N>`), or `None` when the room or
    /// agent is unknown or the title is blank.
    fn add_agent_thread(
        &mut self,
        channel_room_id: &str,
        project_id: &str,
        agent_id: &ExternalAgentId,
        title: &str,
    ) -> Option<String>;
    fn set_thread_approval_mode(&mut self, id: &str, mode: ApprovalMode) -> bool;
    fn set_thread_status(&mut self, id: &str, status: AgentThreadStatus) -> bool;
    /// Records the worktree path the server created for a thread.
    /// Returns `false` when the thread is unknown.
    fn set_thread_worktree_path(&mut self, id: &str, path: &str) -> bool;
    /// Phase 22: claims the next turn number and marks the
    /// thread running, atomically under the store lock.
    /// `Ok(n)` is the claimed turn number; `Err` is
    /// `"tidak ditemukan"`, `"berjalan"`, or `"maksimum"`.
    fn try_start_turn(&mut self, thread_id: &str) -> Result<u32, &'static str>;
    /// Phase 22: clears the running flag set by
    /// `try_start_turn`. `false` when the thread is unknown.
    fn clear_turn_running(&mut self, thread_id: &str) -> bool;
    /// Ensures the Approvals-queue item for one turn exists
    /// (`ap-thread-<thread>-<turn>`). Returns the item id, or
    /// `None` when the thread or the turn is unknown.
    fn ensure_thread_approval(&mut self, thread_id: &str, n: u32) -> Option<String>;
    /// Hands a thread to another agent, recording the handoff
    /// on the thread. Returns `false` when the thread or the new
    /// agent is unknown, or the agent is already on it.
    fn handoff_thread(&mut self, id: &str, new_agent_id: &ExternalAgentId) -> bool;
    fn thread_turns(&self, thread_id: &str) -> Vec<ThreadTurn>;
    fn thread_turn(&self, thread_id: &str, n: u32) -> Option<ThreadTurn>;
    /// Records one finished turn (next number, the thread's
    /// current agent, PendingReview). Returns the turn id, or
    /// `None` when the thread is unknown or at `max_turns`.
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
    ) -> Option<String>;
    /// Approves / rejects one turn (only from PendingReview).
    /// Returns `false` when the turn is unknown or decided.
    fn approve_thread_turn(&mut self, thread_id: &str, n: u32) -> bool;
    fn reject_thread_turn(&mut self, thread_id: &str, n: u32) -> bool;
    /// The ship gate for one thread. `false` when unknown.
    fn can_ship_thread(&self, thread_id: &str) -> bool;
    fn transfer_manifest(&self, id: &str) -> Option<TransferManifest>;
    fn set_transfer_manifest(&mut self, id: &str, manifest: TransferManifest) -> bool;
    fn verify_transfer_manifest(&mut self, id: &str, sha256: &str) -> bool;
    fn record_received_file_with_manifest(
        &mut self,
        file_name: &str,
        size_bytes: u64,
        sha256: &str,
        owner: &str,
        recipients: Vec<String>,
    ) -> String;
    fn agent_definition(&self, agent_id: &str) -> AgentDefinition;
    fn agent_definitions(&self) -> Vec<AgentDefinition>;
    fn update_agent_definition(
        &mut self,
        agent_id: &str,
        runtime: &str,
        workspace_path: &str,
        instructions: &str,
        repo_instructions: &str,
    ) -> bool;
    /// Phase 10: edits an agent profile's capabilities, tools, and
    /// instructions in the store (persisted via the definition).
    /// Unknown agent id returns `false`.
    fn update_agent_profile(
        &mut self,
        agent_id: &str,
        capabilities: Vec<String>,
        tools: Vec<String>,
        instructions: &str,
    ) -> bool;
    /// Phase 10: the workspace settings (one row).
    fn workspace_settings(&self) -> WorkspaceSettings;
    /// Phase 10: replaces the workspace settings.
    fn set_workspace_settings(&mut self, settings: WorkspaceSettings);
    /// Phase 10: deletes only rows whose id is exactly a removed
    /// FigCraft seed id (see `seed::is_seed_content_id`). Returns
    /// how many rows per collection were removed. User-created
    /// rows are never touched.
    fn clear_seed_data(&mut self) -> SeedCleanup;
    /// Phase 10: records a manual mail send by Arya as a decided
    /// (Approved) Persetujuan history row. The mail itself is sent
    /// by the caller through `/api/mail/send` after the confirm
    /// modal; this only records it. Returns the approval id
    /// (`ap-mail-<n>`).
    fn record_manual_mail_send(&mut self, to: &str, subject: &str) -> String;
}

/// In-memory implementation of `WorkspaceStore`, seeded from the
/// FigCraft sample data in `seed`.
///
/// Persistence is in-memory only until the DB decision (Postgres vs
/// SQLite, still open, Arya undecided) lands. All mutations are lost
/// on reload. Do NOT pick a database, write migrations, or add auth
/// here; when the DB lands it replaces this struct behind the same
/// `WorkspaceStore` trait.
#[derive(Clone, Debug)]
pub struct MemoryStore {
    projects: Vec<Project>,
    rooms: Vec<Room>,
    tasks: Vec<Task>,
    messages: Vec<Message>,
    documents: Vec<Document>,
    members: Vec<Member>,
    agents: Vec<Agent>,
    notifications: Vec<Notification>,
    approvals: Vec<Approval>,
    routines: Vec<Routine>,
    skills: Vec<AgentSkill>,
    memories: Vec<MemoryEntry>,
    permissions: Vec<AgentPermission>,
    delegations: Vec<Delegation>,
    /// IRIS message metadata (Phase 06). Starts empty: mail is
    /// fetched live from IRIS, never seeded as sample data.
    emails: Vec<EmailMessage>,
    /// Sebarin social drafts (Phase 07). Starts empty: no sample
    /// post is ever published, so none is seeded.
    social_posts: Vec<SocialPost>,
    /// Zapsend file transfers (Phase 08). Starts empty: no sample
    /// file is ever sent, so none is seeded.
    transfers: Vec<Transfer>,
    external_actors: Vec<Actor>,
    inbox_items: Vec<InboxItem>,
    handoffs: Vec<RoomHandoff>,
    policy_rules: Vec<PolicyRule>,
    policy_audit: Vec<PolicyAudit>,
    queue_items: Vec<QueueItem>,
    task_owners: Vec<TaskOwnership>,
    thread_todos: Vec<ThreadTodo>,
    skill_drafts: Vec<SkillDraft>,
    skill_revisions: Vec<AgentSkill>,
    mcp_tools: Vec<McpTool>,
    mcp_loads: Vec<McpLoad>,
    progress_cards: Vec<ProgressCard>,
    commands: Vec<CommandDef>,
    activity_events: Vec<ActivityEvent>,
    agent_definitions: Vec<AgentDefinition>,
    /// Phase 13: active claims, run records, runner liveness.
    runner_claims: Vec<RunnerClaim>,
    runner_runs: Vec<RunnerRun>,
    runner_states: Vec<RunnerState>,
    /// Phase 14: processed Room chat intents (dedupe records).
    chat_intents: Vec<ChatIntentRecord>,
    /// Phase 16: A2A task rows + remote agents.
    a2a_tasks: Vec<A2aTask>,
    remote_agents: Vec<RemoteAgent>,
    /// Phase 31: invited external agents (runner-relay).
    external_agents: Vec<ExternalAgent>,
    /// Phase 21: external agent connections, agent threads, and
    /// thread turns. Connections seed with the 11 builtin agents.
    agent_connections: Vec<AgentConnection>,
    agent_threads: Vec<AgentThread>,
    thread_turns: Vec<ThreadTurn>,
    /// Phase 10: workspace settings + mail-approval counter.
    settings: WorkspaceSettings,
    next_mail_num: u32,
    next_run_num: u32,
    next_a2a_num: u32,
    next_remote_agent_num: u32,
    next_external_agent_num: u32,
    next_thread_num: u32,
    next_task_num: u32,
    next_message_num: u32,
    next_comment_num: u32,
    next_checklist_num: u32,
    next_document_num: u32,
    next_project_num: u32,
    next_room_num: u32,
    next_notification_num: u32,
    next_delegation_num: u32,
    next_social_num: u32,
    next_transfer_num: u32,
    next_policy_num: u32,
    next_audit_num: u32,
    next_queue_num: u32,
    next_todo_num: u32,
    next_draft_num: u32,
    next_progress_num: u32,
    next_command_num: u32,
    next_activity_num: u32,
    next_actor_num: u32,
    next_inbox_num: u32,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryStore {
    pub fn new() -> Self {
        Self {
            projects: seed::PROJECTS.to_vec(),
            rooms: seed::ROOMS.to_vec(),
            tasks: seed::TASKS.clone(),
            messages: seed::MESSAGES.clone(),
            documents: seed::DOCUMENTS.clone(),
            members: seed::MEMBERS.to_vec(),
            agents: seed::AGENTS.to_vec(),
            approvals: seed::APPROVALS.clone(),
            routines: seed::ROUTINES.clone(),
            skills: seed::SKILLS.clone(),
            memories: seed::MEMORIES.clone(),
            permissions: seed::PERMISSIONS.clone(),
            delegations: Vec::new(),
            emails: Vec::new(),
            social_posts: Vec::new(),
            transfers: Vec::new(),
            external_actors: Vec::new(),
            inbox_items: Vec::new(),
            handoffs: Vec::new(),
            policy_rules: seed_policy_rules(),
            policy_audit: Vec::new(),
            queue_items: Vec::new(),
            task_owners: Vec::new(),
            thread_todos: Vec::new(),
            skill_drafts: Vec::new(),
            skill_revisions: Vec::new(),
            mcp_tools: seed_mcp_tools(),
            mcp_loads: Vec::new(),
            progress_cards: Vec::new(),
            commands: seed_commands(),
            activity_events: Vec::new(),
            agent_definitions: Vec::new(),
            runner_claims: Vec::new(),
            runner_runs: Vec::new(),
            runner_states: Vec::new(),
            chat_intents: Vec::new(),
            a2a_tasks: Vec::new(),
            remote_agents: Vec::new(),
            external_agents: Vec::new(),
            agent_connections: seed_agent_connections(),
            agent_threads: Vec::new(),
            thread_turns: Vec::new(),
            settings: WorkspaceSettings::default(),
            next_mail_num: 1,
            next_run_num: 1,
            next_a2a_num: 1,
            next_remote_agent_num: 1,
            next_external_agent_num: 1,
            next_thread_num: 1,
            next_social_num: 1,
            next_transfer_num: 1,
            // Phase 19: seed rules are pol1-pol9 + pol11, so
            // the next free id is pol12. (`from_snapshot` clamps
            // the counter up to max-suffix + 1, so leaving this
            // at 10 would drift the snapshot round-trip.)
            next_policy_num: 12,
            next_audit_num: 1,
            next_queue_num: 1,
            next_todo_num: 1,
            next_draft_num: 1,
            next_progress_num: 1,
            next_command_num: 4,
            next_activity_num: 1,
            next_actor_num: 1,
            next_inbox_num: 1,
            next_delegation_num: 1,
            // Phase 10: a fresh workspace starts empty, so there are
            // no seed notifications. The counters start ABOVE the
            // retired seed id ranges (tasks t1-t12, messages m1-m3,
            // documents d1-d6, notifications n1-n3), so user-created
            // rows never reuse a seed id: `clear_seed_data()` deletes
            // only rows with exact seed ids, and it must never delete
            // user data. First user-created ids: t13, m4, d7, p1,
            // room-1, n4. Projects (p1) and rooms (room-1) never
            // collided: seed projects/rooms used name ids.
            notifications: Vec::new(),
            next_task_num: 13,
            next_message_num: 4,
            next_comment_num: 1,
            next_checklist_num: 1,
            next_document_num: 7,
            next_project_num: 1,
            next_room_num: 1,
            next_notification_num: 4,
        }
    }

    /// Appends a notification with the next id (`n4`, `n5`, ...).
    fn push_notification(
        &mut self,
        kind: NotificationKind,
        title: String,
        body: String,
        target: NotificationTarget,
    ) {
        let id = format!("n{}", self.next_notification_num);
        self.next_notification_num += 1;
        self.notifications.push(Notification {
            id,
            kind,
            title,
            body,
            target,
            read: false,
            group: "Today",
        });
    }

    /// Phase 05: the whole store as a `Snapshot` (server sync and
    /// SQLite persistence). Clones everything; the store is small.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            snapshot_version: SNAPSHOT_VERSION,
            projects: self.projects.clone(),
            rooms: self.rooms.clone(),
            tasks: self.tasks.clone(),
            messages: self.messages.clone(),
            documents: self.documents.clone(),
            members: self
                .members
                .iter()
                .map(|m| MemberDto {
                    id: m.id.to_string(),
                    name: m.name.to_string(),
                    role: m.role.to_string(),
                    color: m.color.to_string(),
                    presence: m.presence,
                })
                .collect(),
            agents: self
                .agents
                .iter()
                .map(|a| AgentDto {
                    id: a.id.to_string(),
                    name: a.name.to_string(),
                    specialty: a.specialty.to_string(),
                    color: a.color.to_string(),
                    status: a.status,
                    responsibilities: a.responsibilities.map(str::to_string),
                    tools: a.tools.iter().map(|t| t.to_string()).collect(),
                    current_task: a.current_task.to_string(),
                    progress: a.progress,
                })
                .collect(),
            notifications: self
                .notifications
                .iter()
                .map(|n| NotificationDto {
                    id: n.id.clone(),
                    kind: n.kind,
                    title: n.title.clone(),
                    body: n.body.clone(),
                    target: n.target.clone(),
                    read: n.read,
                    group: n.group.to_string(),
                })
                .collect(),
            approvals: self.approvals.clone(),
            routines: self.routines.clone(),
            skills: self.skills.clone(),
            memories: self.memories.clone(),
            permissions: self.permissions.clone(),
            delegations: self.delegations.clone(),
            emails: self.emails.clone(),
            social_posts: self.social_posts.clone(),
            transfers: self.transfers.clone(),
            external_actors: self.external_actors.clone(),
            inbox_items: self.inbox_items.clone(),
            handoffs: self.handoffs.clone(),
            policy_rules: self.policy_rules.clone(),
            policy_audit: self.policy_audit.clone(),
            queue_items: self.queue_items.clone(),
            task_owners: self.task_owners.clone(),
            thread_todos: self.thread_todos.clone(),
            skill_drafts: self.skill_drafts.clone(),
            skill_revisions: self.skill_revisions.clone(),
            mcp_tools: self.mcp_tools.clone(),
            mcp_loads: self.mcp_loads.clone(),
            progress_cards: self.progress_cards.clone(),
            commands: self.commands.clone(),
            activity_events: self.activity_events.clone(),
            agent_definitions: self.agent_definitions.clone(),
            runner_claims: self.runner_claims.clone(),
            runner_runs: self.runner_runs.clone(),
            runner_states: self.runner_states.clone(),
            chat_intents: self.chat_intents.clone(),
            a2a_tasks: self.a2a_tasks.clone(),
            remote_agents: self.remote_agents.clone(),
            external_agents: self.external_agents.clone(),
            agent_connections: self.agent_connections.clone(),
            agent_threads: self.agent_threads.clone(),
            thread_turns: self.thread_turns.clone(),
            settings: self.settings.clone(),
            next_mail_num: self.next_mail_num,
            next_run_num: self.next_run_num,
            next_a2a_num: self.next_a2a_num,
            next_remote_agent_num: self.next_remote_agent_num,
            next_external_agent_num: self.next_external_agent_num,
            next_thread_num: self.next_thread_num,
            next_task_num: self.next_task_num,
            next_message_num: self.next_message_num,
            next_comment_num: self.next_comment_num,
            next_checklist_num: self.next_checklist_num,
            next_document_num: self.next_document_num,
            next_project_num: self.next_project_num,
            next_room_num: self.next_room_num,
            next_notification_num: self.next_notification_num,
            next_delegation_num: self.next_delegation_num,
            next_social_num: self.next_social_num,
            next_transfer_num: self.next_transfer_num,
            next_policy_num: self.next_policy_num,
            next_audit_num: self.next_audit_num,
            next_queue_num: self.next_queue_num,
            next_todo_num: self.next_todo_num,
            next_draft_num: self.next_draft_num,
            next_progress_num: self.next_progress_num,
            next_command_num: self.next_command_num,
            next_activity_num: self.next_activity_num,
            next_actor_num: self.next_actor_num,
            next_inbox_num: self.next_inbox_num,
        }
    }

    /// Phase 05: rebuild a store from a `Snapshot`. Replaces all
    /// state, including the id counters, so a restored store hands
    /// out the same next ids as the store the snapshot came from.
    pub fn from_snapshot(snap: Snapshot) -> Self {
        // Clamp the Phase 09 counters before any field is moved out
        // of `snap`: an old snapshot stores 0 for them, and a fresh
        // id must never collide with one already in the snapshot.
        let next_policy_num = clamp_counter(
            snap.next_policy_num,
            &snap
                .policy_rules
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>(),
            "pol",
        );
        let next_audit_num = clamp_counter(
            snap.next_audit_num,
            &snap
                .policy_audit
                .iter()
                .map(|a| a.id.clone())
                .collect::<Vec<_>>(),
            "aud",
        );
        let next_queue_num = clamp_counter(
            snap.next_queue_num,
            &snap
                .queue_items
                .iter()
                .map(|q| q.id.clone())
                .collect::<Vec<_>>(),
            "q",
        );
        let next_todo_num = clamp_counter(
            snap.next_todo_num,
            &snap
                .thread_todos
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>(),
            "td",
        );
        let next_draft_num = clamp_counter(
            snap.next_draft_num,
            &snap
                .skill_drafts
                .iter()
                .map(|d| d.id.clone())
                .collect::<Vec<_>>(),
            "skd",
        );
        let next_progress_num = clamp_counter(
            snap.next_progress_num,
            &snap
                .progress_cards
                .iter()
                .map(|p| p.id.clone())
                .collect::<Vec<_>>(),
            "pr",
        );
        let next_command_num = clamp_counter(
            snap.next_command_num,
            &snap
                .commands
                .iter()
                .map(|c| c.id.clone())
                .collect::<Vec<_>>(),
            "cmd",
        );
        let next_activity_num = clamp_counter(
            snap.next_activity_num,
            &snap
                .activity_events
                .iter()
                .map(|e| e.id.clone())
                .collect::<Vec<_>>(),
            "act",
        );
        let next_actor_num = clamp_counter(
            snap.next_actor_num,
            &snap
                .external_actors
                .iter()
                .map(|a| a.id.clone())
                .collect::<Vec<_>>(),
            "ext",
        );
        let next_inbox_num = clamp_counter(
            snap.next_inbox_num,
            &snap
                .inbox_items
                .iter()
                .map(|i| i.id.clone())
                .collect::<Vec<_>>(),
            "inb",
        );
        // Phase 16: A2A task ids are `a2a-<n>-<16 hex>`, so the
        // plain `clamp_counter` (which parses the whole remainder
        // after the prefix) never sees the number; parse the
        // middle segment instead. Remote agent ids are `ra<N>`,
        // which `clamp_counter` handles.
        let next_a2a_num = {
            let max = snap
                .a2a_tasks
                .iter()
                .filter_map(|r| {
                    let mut parts = r.id.split('-');
                    let _ = parts.next()?;
                    parts.next()?.parse::<u32>().ok()
                })
                .max()
                .unwrap_or(0);
            snap.next_a2a_num.max(max + 1).max(1)
        };
        let next_remote_agent_num = clamp_counter(
            snap.next_remote_agent_num,
            &snap
                .remote_agents
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>(),
            "ra",
        );
        // Phase 31: external agent ids are `ea<N>`.
        let next_external_agent_num = clamp_counter(
            snap.next_external_agent_num,
            &snap
                .external_agents
                .iter()
                .map(|a| a.id.clone())
                .collect::<Vec<_>>(),
            "ea",
        );
        // Phase 21: thread ids are `th<N>`.
        let next_thread_num = clamp_counter(
            snap.next_thread_num,
            &snap
                .agent_threads
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>(),
            "th",
        )
        .max(1);
        // Phase 13: run ids are `run<n>`; clamp against the runs
        // already in the snapshot.
        let next_run_num = clamp_counter(
            snap.next_run_num,
            &snap
                .runner_runs
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>(),
            "run",
        );
        // Phase 10: mail-approval ids are `ap-mail-<n>`; clamp
        // against the approvals already in the snapshot. Done here,
        // before `snap.approvals` is moved into the struct below.
        let next_mail_num = clamp_counter(
            snap.next_mail_num,
            &snap
                .approvals
                .iter()
                .map(|a| a.id.clone())
                .collect::<Vec<_>>(),
            "ap-mail-",
        );
        // Phase 10: the retired seed id ranges (tasks t1-t12,
        // messages m1-m3, documents d1-d6, notifications n1-n3)
        // must never be re-issued by a restored store, or
        // `clear_seed_data()` would delete user rows created after
        // a restore. The floor applies even when the snapshot holds
        // no rows of that kind.
        let next_task_num = clamp_counter(
            snap.next_task_num,
            &snap.tasks.iter().map(|t| t.id.clone()).collect::<Vec<_>>(),
            "t",
        )
        .max(13);
        let next_message_num = clamp_counter(
            snap.next_message_num,
            &snap
                .messages
                .iter()
                .map(|m| m.id.clone())
                .collect::<Vec<_>>(),
            "m",
        )
        .max(4);
        let next_document_num = clamp_counter(
            snap.next_document_num,
            &snap
                .documents
                .iter()
                .map(|d| d.id.clone())
                .collect::<Vec<_>>(),
            "d",
        )
        .max(7);
        let next_notification_num = clamp_counter(
            snap.next_notification_num,
            &snap
                .notifications
                .iter()
                .map(|n| n.id.clone())
                .collect::<Vec<_>>(),
            "n",
        )
        .max(4);
        // Phase 31 fix (external-agent badge): messages stored
        // before this fix carry `is_agent = false` for external
        // agents (Bud, mus, ...), because `add_message` never
        // consulted `external_agents`. Repair on load: the sender
        // name still identifies the author, and the agent list
        // survives stale pushes (`merge_server_created` unions
        // it), so a load is the safe moment to correct the flag.
        // Only that flag moves, and only for external-agent
        // senders; every other stored field stays as it was. The
        // repair is idempotent, so the snapshot is a fixed point
        // again after the first load, and the next
        // `persist_snapshot` writes the corrected rows back to
        // SQLite. No migration: the column already exists, only
        // its values were wrong.
        let mut messages = snap.messages;
        for m in &mut messages {
            if !m.is_agent && is_external_agent_name(&snap.external_agents, &m.sender) {
                m.is_agent = true;
            }
        }
        Self {
            projects: snap.projects,
            rooms: snap.rooms,
            tasks: snap.tasks,
            messages,
            documents: snap.documents,
            members: snap
                .members
                .iter()
                .map(|m| Member {
                    id: leak_str(&m.id),
                    name: leak_str(&m.name),
                    role: leak_str(&m.role),
                    color: leak_str(&m.color),
                    presence: m.presence,
                })
                .collect(),
            agents: snap
                .agents
                .iter()
                .map(|a| Agent {
                    id: leak_str(&a.id),
                    name: leak_str(&a.name),
                    specialty: leak_str(&a.specialty),
                    color: leak_str(&a.color),
                    status: a.status,
                    responsibilities: leak_strs(&a.responsibilities),
                    tools: Box::leak(
                        a.tools
                            .iter()
                            .map(|t| leak_str(t))
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                    ),
                    current_task: leak_str(&a.current_task),
                    progress: a.progress,
                })
                .collect(),
            notifications: snap
                .notifications
                .iter()
                .map(|n| Notification {
                    id: n.id.clone(),
                    kind: n.kind,
                    title: n.title.clone(),
                    body: n.body.clone(),
                    target: n.target.clone(),
                    read: n.read,
                    group: leak_str(&n.group),
                })
                .collect(),
            approvals: snap.approvals,
            routines: snap.routines,
            skills: snap.skills,
            memories: snap.memories,
            permissions: snap.permissions,
            delegations: snap.delegations,
            emails: snap.emails,
            social_posts: snap.social_posts,
            transfers: snap.transfers,
            external_actors: snap.external_actors,
            inbox_items: snap.inbox_items,
            handoffs: snap.handoffs,
            policy_rules: if snap.policy_rules.is_empty() {
                seed_policy_rules()
            } else {
                snap.policy_rules
            },
            policy_audit: snap.policy_audit,
            queue_items: snap.queue_items,
            task_owners: snap.task_owners,
            thread_todos: snap.thread_todos,
            skill_drafts: snap.skill_drafts,
            skill_revisions: snap.skill_revisions,
            mcp_tools: if snap.mcp_tools.is_empty() {
                seed_mcp_tools()
            } else {
                snap.mcp_tools
            },
            mcp_loads: snap.mcp_loads,
            progress_cards: snap.progress_cards,
            commands: if snap.commands.is_empty() {
                seed_commands()
            } else {
                snap.commands
            },
            activity_events: snap.activity_events,
            agent_definitions: snap.agent_definitions,
            runner_claims: snap.runner_claims,
            runner_runs: snap.runner_runs,
            runner_states: snap.runner_states,
            chat_intents: snap.chat_intents,
            a2a_tasks: snap.a2a_tasks,
            remote_agents: snap.remote_agents,
            external_agents: snap.external_agents,
            // Phase 21: the 11 builtin connections are system
            // definitions, like the policy rules: a snapshot
            // with none (written before Phase 21) is seeded,
            // never left with an empty Connections page.
            agent_connections: if snap.agent_connections.is_empty() {
                seed_agent_connections()
            } else {
                snap.agent_connections
            },
            agent_threads: snap.agent_threads,
            thread_turns: snap.thread_turns,
            settings: snap.settings,
            next_mail_num,
            next_run_num,
            next_a2a_num,
            next_remote_agent_num,
            next_external_agent_num,
            next_thread_num,
            next_task_num,
            next_message_num,
            next_comment_num: snap.next_comment_num,
            next_checklist_num: snap.next_checklist_num,
            next_document_num,
            next_project_num: snap.next_project_num,
            next_room_num: snap.next_room_num,
            next_notification_num,
            next_delegation_num: snap.next_delegation_num,
            next_social_num: snap.next_social_num,
            next_transfer_num: snap.next_transfer_num,
            next_policy_num,
            next_audit_num,
            next_queue_num,
            next_todo_num,
            next_draft_num,
            next_progress_num,
            next_command_num,
            next_activity_num,
            next_actor_num,
            next_inbox_num,
        }
    }
}

/// Case-insensitive substring check. Both sides are already
/// lowercased by the caller in `global_search`.
fn contains_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().contains(needle)
}

/// True when the lowercased haystack starts with the lowercased needle.
fn starts_ci(haystack: &str, needle: &str) -> bool {
    haystack.to_lowercase().starts_with(needle)
}

/// Extract the titles inside `[[...]]` wiki links in a Markdown body.
fn wiki_link_titles(body: &str) -> Vec<&str> {
    let mut titles = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        match after.find("]]") {
            Some(end) => {
                titles.push(&after[..end]);
                rest = &after[end + 2..];
            }
            None => break,
        }
    }
    titles
}

impl MemoryStore {
    /// Phase 20: one audit row for a rule change, so the change
    /// itself is on the record next to the gateway evaluations.
    /// The audit row is written in the same call as the change
    /// (no window where the rule exists but the change is
    /// unlogged). Inherent method, not a trait method: the
    /// SQLite store forwards the three public methods and
    /// shares this helper through its inner MemoryStore.
    fn audit_policy_change(&mut self, action: &str, rule: &PolicyRule) {
        let ids: Vec<String> = self.policy_audit.iter().map(|a| a.id.clone()).collect();
        let (id, next) = self.p9_id("aud", self.next_audit_num, &ids);
        self.next_audit_num = next;
        self.policy_audit.push(PolicyAudit {
            id,
            time: "just now".to_string(),
            tool: "policy_rule".to_string(),
            intent: String::new(),
            agent: "Arya".to_string(),
            initiator: InitiatorKind::Person,
            command: format!(
                "{action} aturan {} ({}): {:?} {}",
                rule.id, rule.name, rule.effect, rule.tool
            ),
            decision: PolicyDecision::Permitted,
            rule_id: Some(rule.id.clone()),
            reason: format!("Aturan {} {} oleh Arya.", rule.id, action),
        });
    }
}

/// Phase 31: whether `sender` is the display name of an invited
/// external agent. Any lifecycle status counts: the AGENT badge
/// records authorship (the message *was* written by an agent),
/// and revocation is enforced at relay auth, where a revoked
/// token is refused before any message is written, not by
/// rewriting displayed history. Names are unique (creation
/// rejects case-insensitive duplicates), so an exact match is
/// unambiguous, the same as the member/agent lookups below.
fn is_external_agent_name(external_agents: &[ExternalAgent], sender: &str) -> bool {
    external_agents.iter().any(|a| a.name == sender)
}

impl WorkspaceStore for MemoryStore {
    fn projects(&self) -> Vec<Project> {
        self.projects.clone()
    }

    fn project(&self, id: &str) -> Option<Project> {
        self.projects.iter().find(|p| p.id == id).cloned()
    }

    fn rooms(&self) -> Vec<Room> {
        self.rooms.clone()
    }

    fn rooms_for_project(&self, project_id: &str) -> Vec<Room> {
        self.rooms
            .iter()
            .filter(|r| r.project_id == project_id)
            .cloned()
            .collect()
    }

    fn room(&self, id: &str) -> Option<Room> {
        self.rooms.iter().find(|r| r.id == id).cloned()
    }

    fn tasks(&self) -> Vec<Task> {
        self.tasks.clone()
    }

    fn tasks_for_project(&self, project_id: &str) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| t.project_id == project_id)
            .cloned()
            .collect()
    }

    fn tasks_by_status(&self, status: TaskStatus) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| t.status == status)
            .cloned()
            .collect()
    }

    fn task(&self, id: &str) -> Option<Task> {
        self.tasks.iter().find(|t| t.id == id).cloned()
    }

    fn documents(&self) -> Vec<Document> {
        self.documents.clone()
    }

    fn document(&self, id: &str) -> Option<Document> {
        self.documents.iter().find(|d| d.id == id).cloned()
    }

    fn messages_for_room(&self, room_id: &str) -> Vec<Message> {
        self.messages
            .iter()
            .filter(|m| m.room_id == room_id)
            .cloned()
            .collect()
    }

    fn message(&self, id: &str) -> Option<Message> {
        self.messages.iter().find(|m| m.id == id).cloned()
    }

    fn members(&self) -> Vec<Member> {
        self.members.clone()
    }

    fn agents(&self) -> Vec<Agent> {
        self.agents.clone()
    }

    fn move_task(&mut self, id: &str, new_status: TaskStatus) -> bool {
        let task = match self.tasks.iter_mut().find(|t| t.id == id) {
            Some(task) => task,
            None => return false,
        };
        let was_done = task.status == TaskStatus::Done;
        let assignee = task.assignee.clone();
        let title = task.title.clone();
        let task_id = task.id.clone();
        task.status = new_status;
        // Moving an agent-owned task to Done completes it: notify.
        // A task already Done stays quiet, so re-drops do not spam.
        if new_status == TaskStatus::Done
            && !was_done
            && self.agents.iter().any(|a| a.name == assignee)
        {
            self.push_notification(
                NotificationKind::TaskCompleted,
                format!("{assignee} menyelesaikan \"{title}\""),
                title,
                NotificationTarget::Task(task_id),
            );
        }
        true
    }

    fn add_task(&mut self, project_id: &str, title: &str) -> String {
        let id = format!("t{}", self.next_task_num);
        self.next_task_num += 1;
        self.tasks.push(Task {
            id: id.clone(),
            project_id: project_id.to_string(),
            title: title.to_string(),
            tag: "Task".to_string(),
            assignee: String::new(),
            status: TaskStatus::Todo,
            due: String::new(),
            description: String::new(),
            priority: Priority::Medium,
            checklist: Vec::new(),
            comments: Vec::new(),
            related_doc: None,
            related_room: None,
            related_email: None,
        });
        id
    }

    fn update_task(&mut self, id: &str, patch: TaskUpdate) -> bool {
        match self.tasks.iter_mut().find(|t| t.id == id) {
            Some(task) => {
                if let Some(title) = patch.title {
                    task.title = title;
                }
                if let Some(description) = patch.description {
                    task.description = description;
                }
                if let Some(priority) = patch.priority {
                    task.priority = priority;
                }
                if let Some(due) = patch.due {
                    task.due = due;
                }
                if let Some(assignee) = patch.assignee {
                    task.assignee = assignee;
                }
                if let Some(related_doc) = patch.related_doc {
                    task.related_doc = related_doc;
                }
                if let Some(related_room) = patch.related_room {
                    task.related_room = related_room;
                }
                if let Some(related_email) = patch.related_email {
                    task.related_email = related_email;
                }
                true
            }
            None => false,
        }
    }

    fn delete_task(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| t.id != id);
        if self.tasks.len() == before {
            return false;
        }
        self.task_owners.retain(|o| o.task_id != id);
        true
    }

    fn add_checklist_item(&mut self, task_id: &str, text: &str) -> Option<String> {
        let item_id = format!("cl{}", self.next_checklist_num);
        self.next_checklist_num += 1;
        match self.tasks.iter_mut().find(|t| t.id == task_id) {
            Some(task) => {
                task.checklist.push(ChecklistItem {
                    id: item_id.clone(),
                    text: text.to_string(),
                    done: false,
                });
                Some(item_id)
            }
            None => None,
        }
    }

    fn toggle_checklist(&mut self, task_id: &str, item_id: &str) -> bool {
        match self.tasks.iter_mut().find(|t| t.id == task_id) {
            Some(task) => match task.checklist.iter_mut().find(|i| i.id == item_id) {
                Some(item) => {
                    item.done = !item.done;
                    true
                }
                None => false,
            },
            None => false,
        }
    }

    fn add_comment(&mut self, task_id: &str, author: &str, text: &str) -> Option<String> {
        let comment_id = format!("c{}", self.next_comment_num);
        self.next_comment_num += 1;
        match self.tasks.iter_mut().find(|t| t.id == task_id) {
            Some(task) => {
                let created_at = now_ms();
                task.comments.push(TaskComment {
                    id: comment_id.clone(),
                    author: author.to_string(),
                    text: text.to_string(),
                    time: wall_clock_hhmm_wib(created_at),
                    created_at,
                });
                Some(comment_id)
            }
            None => None,
        }
    }

    fn add_message(
        &mut self,
        room_id: &str,
        sender: &str,
        text: &str,
        reply_to: Option<&str>,
    ) -> String {
        let (sender_color, is_agent) = match self.members.iter().find(|m| m.name == sender) {
            Some(member) => (member.color.to_string(), member.role == "Agent"),
            None => match self.agents.iter().find(|a| a.name == sender) {
                Some(agent) => (agent.color.to_string(), true),
                // Phase 31: an invited external agent (Bud, mus,
                // ...) is an agent sender too. No FigCraft identity
                // color exists for guests, so the sender keeps the
                // default ink-2 color; the AGENT badge carries the
                // distinction.
                None if is_external_agent_name(&self.external_agents, sender) => {
                    ("#57534A".to_string(), true)
                }
                None => ("#57534A".to_string(), false),
            },
        };
        let id = format!("m{}", self.next_message_num);
        self.next_message_num += 1;
        let created_at = now_ms();
        self.messages.push(Message {
            id: id.clone(),
            room_id: room_id.to_string(),
            sender: sender.to_string(),
            sender_color,
            is_agent,
            text: text.to_string(),
            time: wall_clock_hhmm_wib(created_at),
            created_at,
            reply_to: reply_to.map(str::to_string),
            pinned: false,
            saved: false,
        });
        if text.contains("@Arya") {
            self.push_notification(
                NotificationKind::Mention,
                format!("{sender} menyebut Anda di #{room_id}"),
                text.to_string(),
                NotificationTarget::Room(room_id.to_string()),
            );
        }
        // Phase 09 (A2): a human message resets the handoff hop
        // count for the room. A sender that is not an agent name is
        // a human message. An invited external agent is an agent
        // participant in the handoff chain, so its messages do not
        // reset the count either, same as a built-in agent.
        if !self.agents.iter().any(|a| a.name == sender)
            && !is_external_agent_name(&self.external_agents, sender)
        {
            self.reset_hops(room_id);
        }
        id
    }

    fn pin_message(&mut self, id: &str, pinned: bool) -> bool {
        match self.messages.iter_mut().find(|m| m.id == id) {
            Some(message) => {
                message.pinned = pinned;
                true
            }
            None => false,
        }
    }

    fn save_message(&mut self, id: &str, saved: bool) -> bool {
        match self.messages.iter_mut().find(|m| m.id == id) {
            Some(message) => {
                message.saved = saved;
                true
            }
            None => false,
        }
    }

    fn update_message(&mut self, id: &str, text: &str) -> bool {
        match self.messages.iter_mut().find(|m| m.id == id) {
            Some(msg) => {
                // Editing the text must not rewrite the send time:
                // `created_at` (and the legacy `time`) stay as they
                // were when the message was sent.
                msg.text = text.to_string();
                true
            }
            None => false,
        }
    }

    fn delete_message(&mut self, id: &str) -> bool {
        let before = self.messages.len();
        self.messages.retain(|m| m.id != id);
        self.messages.len() != before
    }

    fn message_to_task(&mut self, message_id: &str, project_id: &str) -> Option<String> {
        let message = self.messages.iter().find(|m| m.id == message_id)?.clone();
        let first_line = message.text.lines().next().unwrap_or("");
        let title: String = first_line.chars().take(80).collect();
        let task_id = self.add_task(project_id, &title);
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.description = message.text.clone();
            task.related_room = Some(message.room_id.clone());
        }
        Some(task_id)
    }

    fn message_to_social_draft(&mut self, message_id: &str) -> Option<String> {
        let message = self.messages.iter().find(|m| m.id == message_id)?.clone();
        let draft_id = self.add_social_post(&message.text, vec![], vec![], None, "Room");
        Some(draft_id)
    }

    fn search_documents(&self, query: &str) -> Vec<Document> {
        let needle = query.to_lowercase();
        if needle.trim().is_empty() {
            return self.documents.clone();
        }
        self.documents
            .iter()
            .filter(|d| {
                d.title.to_lowercase().contains(&needle)
                    || d.body.to_lowercase().contains(&needle)
                    || d.tag.to_lowercase().contains(&needle)
                    || d.owner.to_lowercase().contains(&needle)
            })
            .cloned()
            .collect()
    }

    fn document_backlinks(&self, doc_id: &str) -> Vec<Document> {
        let target = match self.documents.iter().find(|d| d.id == doc_id) {
            Some(doc) => doc,
            None => return Vec::new(),
        };
        self.documents
            .iter()
            .filter(|d| {
                d.id != doc_id && wiki_link_titles(&d.body).contains(&target.title.as_str())
            })
            .cloned()
            .collect()
    }

    fn add_document(&mut self, project_id: &str, title: &str) -> String {
        let id = format!("d{}", self.next_document_num);
        self.next_document_num += 1;
        self.documents.push(Document {
            id: id.clone(),
            project_id: project_id.to_string(),
            title: title.to_string(),
            owner: "Arya".to_string(),
            updated: "just now".to_string(),
            status: "Draft".to_string(),
            tag: "Catatan".to_string(),
            body: String::new(),
        });
        id
    }

    fn update_document(&mut self, id: &str, body: &str) -> bool {
        match self.documents.iter_mut().find(|d| d.id == id) {
            Some(doc) => {
                doc.body = body.to_string();
                doc.updated = "just now".to_string();
                true
            }
            None => false,
        }
    }

    fn update_document_meta(
        &mut self,
        id: &str,
        title: Option<String>,
        status: Option<String>,
        tag: Option<String>,
    ) -> bool {
        match self.documents.iter_mut().find(|d| d.id == id) {
            Some(doc) => {
                if let Some(title) = title {
                    doc.title = title;
                }
                if let Some(status) = status {
                    doc.status = status;
                }
                if let Some(tag) = tag {
                    doc.tag = tag;
                }
                doc.updated = "just now".to_string();
                true
            }
            None => false,
        }
    }

    fn delete_document(&mut self, id: &str) -> bool {
        let before = self.documents.len();
        self.documents.retain(|d| d.id != id);
        if self.documents.len() == before {
            return false;
        }
        for task in self.tasks.iter_mut() {
            if task.related_doc.as_deref() == Some(id) {
                task.related_doc = None;
            }
        }
        true
    }

    fn add_project(&mut self, name: &str) -> String {
        let id = format!("p{}", self.next_project_num);
        self.next_project_num += 1;
        self.projects.push(Project {
            id: id.clone(),
            name: name.to_string(),
            owner: "Arya".to_string(),
            status: "Active".to_string(),
            progress: 0,
            todo: 0,
            done: 0,
            rooms: 0,
        });
        id
    }

    fn add_room(&mut self, project_id: &str, name: &str) -> String {
        if self.projects.iter().all(|p| p.id != project_id) {
            return String::new();
        }
        let id = format!("room-{}", self.next_room_num);
        self.next_room_num += 1;
        self.rooms.push(Room {
            id: id.clone(),
            project_id: project_id.to_string(),
            name: name.to_string(),
        });
        id
    }

    fn ensure_channel_room(
        &mut self,
        project_id: &str,
        agent_id: &str,
        agent_name: &str,
    ) -> String {
        if self.projects.iter().all(|p| p.id != project_id) {
            return String::new();
        }
        let want = format!("channel-{agent_id}");
        if let Some(room) = self
            .rooms
            .iter()
            .find(|r| r.project_id == project_id && (r.id == want || r.name == agent_name))
        {
            return room.id.clone();
        }
        self.rooms.push(Room {
            id: want.clone(),
            project_id: project_id.to_string(),
            name: agent_name.to_string(),
        });
        want
    }

    fn delete_project(&mut self, id: &str) -> bool {
        if self.projects.iter().all(|p| p.id != id) {
            return false;
        }
        let room_ids: Vec<String> = self
            .rooms
            .iter()
            .filter(|r| r.project_id == id)
            .map(|r| r.id.clone())
            .collect();
        for room_id in &room_ids {
            self.messages.retain(|m| m.room_id != *room_id);
            self.handoffs.retain(|h| h.room_id != *room_id);
            self.thread_todos.retain(|t| t.room_id != *room_id);
            self.progress_cards.retain(|c| c.room_id != *room_id);
        }
        self.rooms.retain(|r| r.project_id != id);
        let task_ids: Vec<String> = self
            .tasks
            .iter()
            .filter(|t| t.project_id == id)
            .map(|t| t.id.clone())
            .collect();
        self.tasks.retain(|t| t.project_id != id);
        self.task_owners.retain(|o| !task_ids.contains(&o.task_id));
        self.documents.retain(|d| d.project_id != id);
        self.projects.retain(|p| p.id != id);
        true
    }

    fn delete_room(&mut self, id: &str) -> bool {
        if self.rooms.iter().all(|r| r.id != id) {
            return false;
        }
        self.messages.retain(|m| m.room_id != id);
        self.handoffs.retain(|h| h.room_id != id);
        self.thread_todos.retain(|t| t.room_id != id);
        self.progress_cards.retain(|c| c.room_id != id);
        self.rooms.retain(|r| r.id != id);
        true
    }

    fn tasks_linked_to_document(&self, doc_id: &str) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| t.related_doc.as_deref() == Some(doc_id))
            .cloned()
            .collect()
    }

    fn notifications(&self) -> Vec<Notification> {
        self.notifications.clone()
    }

    fn unread_count(&self) -> usize {
        self.notifications.iter().filter(|n| !n.read).count()
    }

    fn mark_notification_read(&mut self, id: &str) -> bool {
        match self.notifications.iter_mut().find(|n| n.id == id) {
            Some(notification) => {
                notification.read = true;
                true
            }
            None => false,
        }
    }

    fn mark_all_notifications_read(&mut self) {
        for notification in self.notifications.iter_mut() {
            notification.read = true;
        }
    }

    fn global_search(&self, query: &str) -> Vec<SearchHit> {
        let needle = query.to_lowercase();
        let needle = needle.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        // Within each kind, starts-with matches rank before contains
        // matches. Each pair keeps seed order inside its rank.
        let rank = |hits: Vec<(bool, SearchHit)>| -> Vec<SearchHit> {
            let mut starts: Vec<SearchHit> = Vec::new();
            let mut contains: Vec<SearchHit> = Vec::new();
            for (is_start, hit) in hits {
                if is_start {
                    starts.push(hit);
                } else {
                    contains.push(hit);
                }
            }
            starts.extend(contains);
            starts
        };

        let mut out: Vec<SearchHit> = Vec::new();

        let task_hits: Vec<(bool, SearchHit)> = self
            .tasks
            .iter()
            .filter(|t| {
                contains_ci(&t.title, needle)
                    || contains_ci(&t.tag, needle)
                    || contains_ci(&t.assignee, needle)
            })
            .map(|t| {
                let subtitle = match self.projects.iter().find(|p| p.id == t.project_id) {
                    Some(project) => format!("Task, {}", project.name),
                    None => format!("Task, {}", t.status.label()),
                };
                (
                    starts_ci(&t.title, needle),
                    SearchHit {
                        kind: SearchKind::Task,
                        id: t.id.clone(),
                        title: t.title.clone(),
                        subtitle,
                    },
                )
            })
            .collect();
        out.extend(rank(task_hits));

        let doc_hits: Vec<(bool, SearchHit)> = self
            .documents
            .iter()
            .filter(|d| {
                contains_ci(&d.title, needle)
                    || contains_ci(&d.tag, needle)
                    || contains_ci(&d.owner, needle)
                    || contains_ci(&d.body, needle)
            })
            .map(|d| {
                (
                    starts_ci(&d.title, needle),
                    SearchHit {
                        kind: SearchKind::Document,
                        id: d.id.clone(),
                        title: d.title.clone(),
                        subtitle: format!("Dokumen, {}", d.tag),
                    },
                )
            })
            .collect();
        out.extend(rank(doc_hits));

        let room_hits: Vec<(bool, SearchHit)> = self
            .rooms
            .iter()
            .filter(|r| contains_ci(&r.name, needle))
            .map(|r| {
                let project_name = self
                    .projects
                    .iter()
                    .find(|p| p.id == r.project_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| r.project_id.clone());
                (
                    starts_ci(&r.name, needle),
                    SearchHit {
                        kind: SearchKind::Room,
                        id: r.id.clone(),
                        title: r.name.clone(),
                        subtitle: format!("Room, {project_name}"),
                    },
                )
            })
            .collect();
        out.extend(rank(room_hits));

        let message_hits: Vec<(bool, SearchHit)> = self
            .messages
            .iter()
            .filter(|m| contains_ci(&m.text, needle) || contains_ci(&m.sender, needle))
            .map(|m| {
                let room_name = self
                    .rooms
                    .iter()
                    .find(|r| r.id == m.room_id)
                    .map(|r| r.name.clone())
                    .unwrap_or_else(|| m.room_id.clone());
                (
                    starts_ci(&m.text, needle),
                    SearchHit {
                        kind: SearchKind::Message,
                        id: m.id.clone(),
                        title: m.text.clone(),
                        subtitle: format!("Pesan di #{room_name}, {}", m.sender),
                    },
                )
            })
            .collect();
        out.extend(rank(message_hits));

        let agent_hits: Vec<(bool, SearchHit)> = self
            .agents
            .iter()
            .filter(|a| contains_ci(a.name, needle) || contains_ci(a.specialty, needle))
            .map(|a| {
                (
                    starts_ci(a.name, needle),
                    SearchHit {
                        kind: SearchKind::Agent,
                        id: a.id.to_string(),
                        title: a.name.to_string(),
                        subtitle: format!("Agent, {}", a.specialty),
                    },
                )
            })
            .collect();
        out.extend(rank(agent_hits));

        let member_hits: Vec<(bool, SearchHit)> = self
            .members
            .iter()
            .filter(|m| contains_ci(m.name, needle) || contains_ci(m.role, needle))
            .map(|m| {
                (
                    starts_ci(m.name, needle),
                    SearchHit {
                        kind: SearchKind::Member,
                        id: m.id.to_string(),
                        title: m.name.to_string(),
                        subtitle: format!("Anggota, {}", m.role),
                    },
                )
            })
            .collect();
        out.extend(rank(member_hits));

        out
    }

    // Phase 04.
    fn agent(&self, id: &str) -> Option<Agent> {
        self.agents.iter().find(|a| a.id == id).cloned()
    }

    fn approvals(&self) -> Vec<Approval> {
        self.approvals.clone()
    }

    fn pending_approval_count(&self) -> usize {
        self.approvals
            .iter()
            .filter(|a| a.status == ApprovalStatus::Pending)
            .count()
    }

    fn decide_approval(&mut self, id: &str, approved: bool) -> bool {
        match self.approvals.iter_mut().find(|a| a.id == id) {
            Some(approval) if approval.status == ApprovalStatus::Pending => {
                approval.status = if approved {
                    ApprovalStatus::Approved
                } else {
                    ApprovalStatus::Rejected
                };
                approval.decided = "21 Nov 2026".to_string();
                // Phase 07: a Sebarin draft follows its approval.
                // The watcher only publishes drafts in `Approved`,
                // so this flip is the gate: rejecting here means
                // Sebarin never sees the draft.
                if let Some(post) = self.social_posts.iter_mut().find(|p| p.approval_id == id) {
                    post.status = if approved {
                        SocialPostStatus::Approved
                    } else {
                        SocialPostStatus::Rejected
                    };
                }
                // Phase 08: a Zapsend send draft follows its
                // approval the same way. The watcher only sends
                // transfers in `Approved`, so this flip is the
                // gate: rejecting here means the file never leaves
                // Paws.
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.approval_id == id) {
                    transfer.status = if approved {
                        TransferStatus::Approved
                    } else {
                        TransferStatus::Rejected
                    };
                }
                true
            }
            _ => false,
        }
    }

    fn undo_approval(&mut self, id: &str) -> bool {
        // Phase 07: a Sebarin draft that already left Paws
        // (Scheduled or beyond) cannot be un-approved: Sebarin
        // already holds the post. Only drafts still in Paws
        // (Draft/Approved/Rejected) return to Pending.
        if id.starts_with("ap-social-") {
            let blocked = self
                .social_posts
                .iter()
                .find(|p| p.approval_id == id)
                .map(|p| {
                    p.status != SocialPostStatus::Draft
                        && p.status != SocialPostStatus::Approved
                        && p.status != SocialPostStatus::Rejected
                })
                .unwrap_or(false);
            if blocked {
                return false;
            }
        }
        // Phase 08: same rule for a Zapsend send draft. A file
        // that already left Paws (Sent) or failed terminally
        // cannot be un-approved; only drafts still in Paws
        // (Draft/Approved/Rejected) return to Pending.
        if id.starts_with("ap-zapsend-") {
            let blocked = self
                .transfers
                .iter()
                .find(|t| t.approval_id == id)
                .map(|t| {
                    t.status != TransferStatus::Draft
                        && t.status != TransferStatus::Approved
                        && t.status != TransferStatus::Rejected
                })
                .unwrap_or(false);
            if blocked {
                return false;
            }
        }
        match self.approvals.iter_mut().find(|a| a.id == id) {
            Some(approval) if approval.status != ApprovalStatus::Pending => {
                approval.status = ApprovalStatus::Pending;
                approval.decided = String::new();
                if let Some(post) = self.social_posts.iter_mut().find(|p| p.approval_id == id) {
                    post.status = SocialPostStatus::Draft;
                }
                if let Some(transfer) = self.transfers.iter_mut().find(|t| t.approval_id == id) {
                    transfer.status = TransferStatus::Draft;
                }
                true
            }
            _ => false,
        }
    }

    fn routines(&self) -> Vec<Routine> {
        self.routines.clone()
    }

    fn set_routine_enabled(&mut self, id: &str, enabled: bool) -> bool {
        // Phase 09 (A8): cap of 20 enabled routines. Enabling one
        // more when 20 are already on is refused.
        if enabled {
            let already_on = self
                .routines
                .iter()
                .filter(|r| r.enabled && r.id != id)
                .count();
            if already_on >= MAX_ENABLED_ROUTINES {
                return false;
            }
        }
        match self.routines.iter_mut().find(|r| r.id == id) {
            Some(routine) => {
                routine.enabled = enabled;
                true
            }
            None => false,
        }
    }

    fn delete_routine(&mut self, id: &str) -> bool {
        let before = self.routines.len();
        self.routines.retain(|r| r.id != id);
        self.routines.len() != before
    }

    fn agent_skills(&self) -> Vec<AgentSkill> {
        self.skills.clone()
    }

    fn memories(&self) -> Vec<MemoryEntry> {
        self.memories.clone()
    }

    fn mark_memory_reviewed(&mut self, id: &str) -> bool {
        match self.memories.iter_mut().find(|m| m.id == id) {
            Some(memory) => {
                memory.reviewed = true;
                true
            }
            None => false,
        }
    }

    fn set_skill_status(&mut self, id: &str, status: SkillStatus) -> bool {
        match self.skills.iter_mut().find(|s| s.id == id) {
            Some(skill) => {
                skill.status = status;
                true
            }
            None => false,
        }
    }

    fn add_skill(&mut self, name: &str, agent: &str) -> String {
        // Floor 4: seed skills were s1-s4, retired in Phase 10.
        // A fresh id must never reuse one, or `clear_seed_data()`
        // would delete user-created skills.
        let n = self
            .skills
            .iter()
            .filter_map(|s| s.id.strip_prefix('s').and_then(|x| x.parse::<u32>().ok()))
            .max()
            .unwrap_or(4)
            + 1;
        let id = format!("s{n}");
        self.skills.push(AgentSkill {
            id: id.clone(),
            name: name.to_string(),
            agent: agent.to_string(),
            learned_from: "Dibuat manual oleh Arya".to_string(),
            used_count: 0,
            status: SkillStatus::New,
            version: 1,
        });
        id
    }

    fn delete_skill(&mut self, id: &str) -> bool {
        let before = self.skills.len();
        self.skills.retain(|s| s.id != id);
        if self.skills.len() == before {
            return false;
        }
        self.skill_revisions.retain(|s| s.id != id);
        true
    }

    fn add_memory(&mut self, text: &str) -> String {
        // Floor 4: seed memories were mem1-mem4, retired in Phase
        // 10. A fresh id must never reuse one, or `clear_seed_data()`
        // would delete user-created memories.
        let n = self
            .memories
            .iter()
            .filter_map(|m| m.id.strip_prefix("mem").and_then(|x| x.parse::<u32>().ok()))
            .max()
            .unwrap_or(4)
            + 1;
        let id = format!("mem{n}");
        self.memories.push(MemoryEntry {
            id: id.clone(),
            text: text.to_string(),
            source: "ditambahkan Arya".to_string(),
            reviewed: false,
        });
        id
    }

    fn delete_memory(&mut self, id: &str) -> bool {
        let before = self.memories.len();
        self.memories.retain(|m| m.id != id);
        self.memories.len() != before
    }

    fn agent_permission(&self, agent_id: &str) -> Option<AgentPermission> {
        self.permissions
            .iter()
            .find(|p| p.agent_id == agent_id)
            .cloned()
    }

    fn set_agent_permission(&mut self, agent_id: &str, key: PermissionKey, value: bool) -> bool {
        match self.permissions.iter_mut().find(|p| p.agent_id == agent_id) {
            Some(permission) => {
                match key {
                    PermissionKey::MoveTodo => permission.move_todo = value,
                    PermissionKey::Prioritize => permission.prioritize = value,
                    PermissionKey::SendWithoutApproval => permission.send_without_approval = value,
                    PermissionKey::DeleteTask => permission.delete_task = value,
                }
                true
            }
            None => false,
        }
    }

    fn delegate_task(&mut self, task_id: &str, agent_name: &str) -> bool {
        self.delegate_task_with_runner(task_id, agent_name, None)
    }

    fn delegate_task_with_runner(
        &mut self,
        task_id: &str,
        agent_name: &str,
        runner: Option<RunnerId>,
    ) -> bool {
        let Some(index) = self.tasks.iter().position(|t| t.id == task_id) else {
            return false;
        };
        let title = self.tasks[index].title.clone();
        self.tasks[index].assignee = agent_name.to_string();
        if let Some(agent) = self.agents.iter_mut().find(|a| a.name == agent_name) {
            agent.status = AgentStatus::Active;
        }
        let id = format!("del{}", self.next_delegation_num);
        self.next_delegation_num += 1;
        self.delegations.push(Delegation {
            id,
            agent: agent_name.to_string(),
            task_title: title.clone(),
            time: "just now".to_string(),
            result: "Ditugaskan, menunggu agent bekerja".to_string(),
        });
        self.push_notification(
            NotificationKind::TaskAssigned,
            format!("Tugas didelegasikan ke {agent_name}: {title}"),
            title.clone(),
            NotificationTarget::Task(task_id.to_string()),
        );
        // Phase 09 (A6/A7): delegation enqueues the job on the
        // agent FIFO queue (no instant execution is pretended) and
        // makes the agent the single accountable owner.
        // Phase 13: the queued job is linked to this task and
        // optionally routed to one runner.
        self.enqueue_linked(agent_name, &title, Some(task_id.to_string()), runner);
        self.set_task_owner(task_id, agent_name);
        true
    }

    fn delegations(&self) -> Vec<Delegation> {
        self.delegations.clone()
    }

    fn tasks_for_agent(&self, agent_name: &str) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| t.assignee == agent_name)
            .cloned()
            .collect()
    }

    fn emails(&self) -> Vec<EmailMessage> {
        self.emails.clone()
    }

    fn email(&self, id: &str) -> Option<EmailMessage> {
        self.emails.iter().find(|e| e.id == id).cloned()
    }

    fn upsert_email(&mut self, message: EmailMessage) {
        match self.emails.iter_mut().find(|e| e.id == message.id) {
            Some(existing) => *existing = message,
            None => self.emails.push(message),
        }
    }

    fn record_emails(&mut self, mailbox_id: &str, messages: Vec<EmailMessage>) -> Vec<String> {
        let mut fresh: Vec<String> = Vec::new();
        for mut message in messages {
            message.mailbox_id = mailbox_id.to_string();
            if self.emails.iter().all(|e| e.id != message.id) {
                fresh.push(message.id.clone());
                self.push_notification(
                    NotificationKind::NewMail,
                    format!("Email baru: {}", message.subject),
                    message.preview.clone(),
                    NotificationTarget::Email(message.id.clone()),
                );
            }
            self.upsert_email(message);
        }
        fresh
    }

    fn mark_email_read(&mut self, id: &str) -> bool {
        match self.emails.iter_mut().find(|e| e.id == id) {
            Some(email) => {
                email.is_read = true;
                true
            }
            None => false,
        }
    }

    fn email_to_task(&mut self, email_id: &str, project_id: &str) -> Option<String> {
        let email = self.emails.iter().find(|e| e.id == email_id)?.clone();
        let (title, description) = email_task_content(&email);
        let task_id = self.add_task(project_id, &title);
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.description = description;
            task.tag = "Email".to_string();
            task.related_email = Some(email.id);
        }
        Some(task_id)
    }

    fn tasks_linked_to_email(&self, email_id: &str) -> Vec<Task> {
        self.tasks
            .iter()
            .filter(|t| t.related_email.as_deref() == Some(email_id))
            .cloned()
            .collect()
    }

    // Phase 07: Sebarin social posts.

    fn social_posts(&self) -> Vec<SocialPost> {
        self.social_posts.clone()
    }

    fn social_post(&self, id: &str) -> Option<SocialPost> {
        self.social_posts.iter().find(|p| p.id == id).cloned()
    }

    fn add_social_post(
        &mut self,
        content: &str,
        account_ids: Vec<String>,
        platforms: Vec<String>,
        scheduled_at: Option<String>,
        source: &str,
    ) -> String {
        let id = format!("sp{}", self.next_social_num);
        self.next_social_num += 1;
        let approval_id = format!("ap-social-{id}");
        let preview: String = content.chars().take(120).collect();
        let when = scheduled_at.clone().unwrap_or_else(|| "segera".to_string());
        let targets = if platforms.is_empty() {
            "no account chosen".to_string()
        } else {
            platforms.join(", ")
        };
        self.approvals.push(Approval {
            id: approval_id.clone(),
            agent: "Sebarin".to_string(),
            time: "just now".to_string(),
            title: format!("Publikasikan ke {targets}"),
            reason: format!("{preview}\nJadwal: {when}\nSumber: {source}"),
            risk: RiskLevel::Medium,
            status: ApprovalStatus::Pending,
            decided: String::new(),
            command: format!("sebarin publish {id}"),
        });
        self.social_posts.push(SocialPost {
            id: id.clone(),
            content: content.to_string(),
            account_ids,
            platforms,
            scheduled_at,
            sebarin_post_id: None,
            status: SocialPostStatus::Draft,
            error: None,
            approval_id,
            created_at: "just now".to_string(),
        });
        id
    }

    fn set_social_accounts(
        &mut self,
        id: &str,
        account_ids: Vec<String>,
        platforms: Vec<String>,
    ) -> bool {
        match self.social_posts.iter_mut().find(|p| p.id == id) {
            Some(post) if post.status == SocialPostStatus::Draft => {
                post.account_ids = account_ids;
                post.platforms = platforms.clone();
                // Keep the linked approval title in sync: it names
                // the targets, and the approver reads it.
                let targets = if platforms.is_empty() {
                    "no account chosen".to_string()
                } else {
                    platforms.join(", ")
                };
                if let Some(approval) = self.approvals.iter_mut().find(|a| a.id == post.approval_id)
                {
                    approval.title = format!("Publikasikan ke {targets}");
                }
                true
            }
            _ => false,
        }
    }

    fn set_social_schedule(&mut self, id: &str, scheduled_at: Option<String>) -> bool {
        match self.social_posts.iter_mut().find(|p| p.id == id) {
            Some(post) if post.status == SocialPostStatus::Draft => {
                post.scheduled_at = scheduled_at.clone();
                // Keep the linked approval reason in sync: it names
                // the schedule, and the approver reads it.
                if let Some(approval) = self.approvals.iter_mut().find(|a| a.id == post.approval_id)
                {
                    let when = scheduled_at.as_deref().unwrap_or("segera");
                    let preview: String = post.content.chars().take(120).collect();
                    let old_source = approval
                        .reason
                        .split("\nSumber: ")
                        .nth(1)
                        .unwrap_or("Komposer")
                        .to_string();
                    approval.reason = format!("{preview}\nJadwal: {when}\nSumber: {old_source}");
                }
                true
            }
            _ => false,
        }
    }

    fn cancel_social_draft(&mut self, id: &str) -> bool {
        let approval_id = match self.social_posts.iter_mut().find(|p| p.id == id) {
            Some(post)
                if post.status == SocialPostStatus::Draft
                    || post.status == SocialPostStatus::Approved =>
            {
                post.status = SocialPostStatus::Canceled;
                Some(post.approval_id.clone())
            }
            _ => return false,
        };
        if let Some(aid) = approval_id {
            if let Some(approval) = self
                .approvals
                .iter_mut()
                .find(|a| a.id == aid && a.status == ApprovalStatus::Pending)
            {
                approval.status = ApprovalStatus::Rejected;
                approval.decided = "21 Nov 2026".to_string();
            }
        }
        true
    }

    fn record_sebarin_created(
        &mut self,
        draft_id: &str,
        sebarin_post_id: &str,
        scheduled_at: &str,
    ) -> bool {
        // Extract what the notification needs first: the borrow of
        // the draft must end before `push_notification` borrows the
        // store again.
        let (platforms, preview) = match self.social_posts.iter_mut().find(|p| p.id == draft_id) {
            Some(post) if post.status == SocialPostStatus::Approved => {
                post.sebarin_post_id = Some(sebarin_post_id.to_string());
                post.scheduled_at = Some(scheduled_at.to_string());
                post.status = SocialPostStatus::Scheduled;
                post.error = None;
                (
                    post.platforms.join(", "),
                    post.content.chars().take(120).collect::<String>(),
                )
            }
            _ => return false,
        };
        self.push_notification(
            NotificationKind::SocialPublished,
            format!("Postingan dijadwalkan di Sebarin ({platforms})"),
            preview,
            NotificationTarget::Page("/social".to_string()),
        );
        true
    }

    fn record_sebarin_status(
        &mut self,
        draft_id: &str,
        status: SocialPostStatus,
        error: Option<String>,
    ) -> bool {
        // Only terminal Sebarin outcomes move a Scheduled draft.
        // Anything else (Draft/Approved/Scheduled) is refused
        // without touching the draft.
        let title = match status {
            SocialPostStatus::Published => "Postingan terbit di Sebarin".to_string(),
            SocialPostStatus::Partial => "Postingan sebagian terbit di Sebarin".to_string(),
            SocialPostStatus::Failed => "Postingan gagal di Sebarin".to_string(),
            SocialPostStatus::Canceled => "Postingan dibatalkan di Sebarin".to_string(),
            _ => return false,
        };
        let (title, body) = match self.social_posts.iter_mut().find(|p| p.id == draft_id) {
            Some(post) if post.status == SocialPostStatus::Scheduled => {
                post.status = status;
                post.error = error.clone();
                // Extract the notification text before the borrow
                // ends: `push_notification` needs `&mut self`.
                (
                    format!("{} ({})", title, post.platforms.join(", ")),
                    error.unwrap_or_else(|| post.content.chars().take(120).collect()),
                )
            }
            _ => return false,
        };
        self.push_notification(
            NotificationKind::SocialPublished,
            title,
            body,
            NotificationTarget::Page("/social".to_string()),
        );
        true
    }

    // Phase 08: Zapsend file transfers.

    fn transfers(&self) -> Vec<Transfer> {
        self.transfers.clone()
    }

    fn transfer(&self, id: &str) -> Option<Transfer> {
        self.transfers.iter().find(|t| t.id == id).cloned()
    }

    fn add_transfer(
        &mut self,
        file_name: &str,
        size_bytes: Option<u64>,
        target_host: &str,
        source: &str,
    ) -> String {
        if !valid_transfer_file_name(file_name) || target_host.trim().is_empty() {
            return String::new();
        }
        let id = format!("zt{}", self.next_transfer_num);
        self.next_transfer_num += 1;
        let approval_id = format!("ap-zapsend-{id}");
        let size_text = size_bytes
            .map(|n| format!("{n} byte"))
            .unwrap_or_else(|| "unknown size".to_string());
        self.approvals.push(Approval {
            id: approval_id.clone(),
            agent: "Zapsend".to_string(),
            time: "just now".to_string(),
            title: format!("Kirim {file_name} ke {target_host}"),
            reason: format!(
                "File: {file_name} ({size_text})\nTujuan: {target_host}\nSumber: {source}\n\nFile akan dikirim lewat Zapsend ke perangkat itu dan tidak bisa ditarik kembali sesudah terkirim."
            ),
            risk: RiskLevel::Medium,
            status: ApprovalStatus::Pending,
            decided: String::new(),
            command: format!("zapsend send --to {target_host} {file_name}"),
        });
        self.transfers.push(Transfer {
            id: id.clone(),
            file_name: file_name.to_string(),
            size_bytes,
            direction: TransferDirection::Send,
            target_host: Some(target_host.to_string()),
            status: TransferStatus::Draft,
            error: None,
            approval_id,
            created_at: "just now".to_string(),
            received_at: None,
            manifest: None,
            pull_filter: None,
        });
        id
    }

    fn cancel_transfer_draft(&mut self, id: &str) -> bool {
        let approval_id = match self.transfers.iter_mut().find(|t| t.id == id) {
            Some(transfer)
                if transfer.status == TransferStatus::Draft
                    || transfer.status == TransferStatus::Approved =>
            {
                transfer.status = TransferStatus::Canceled;
                Some(transfer.approval_id.clone())
            }
            _ => return false,
        };
        if let Some(aid) = approval_id {
            if let Some(approval) = self
                .approvals
                .iter_mut()
                .find(|a| a.id == aid && a.status == ApprovalStatus::Pending)
            {
                approval.status = ApprovalStatus::Rejected;
                approval.decided = "21 Nov 2026".to_string();
            }
        }
        true
    }

    fn record_zapsend_sent(&mut self, transfer_id: &str, bytes: u64) -> bool {
        let (file_name, target_host) = match self.transfers.iter_mut().find(|t| t.id == transfer_id)
        {
            Some(transfer) if transfer.status == TransferStatus::Approved => {
                transfer.status = TransferStatus::Sent;
                transfer.size_bytes = Some(bytes);
                transfer.error = None;
                (
                    transfer.file_name.clone(),
                    transfer.target_host.clone().unwrap_or_default(),
                )
            }
            _ => return false,
        };
        self.push_notification(
            NotificationKind::TransferSent,
            format!("File terkirim ke {target_host}: {file_name}"),
            format!("{bytes} byte terkirim lewat Zapsend."),
            NotificationTarget::Page("/transfers".to_string()),
        );
        true
    }

    fn record_zapsend_failed(&mut self, transfer_id: &str, error: String) -> bool {
        let (file_name, target_host) = match self.transfers.iter_mut().find(|t| t.id == transfer_id)
        {
            Some(transfer) if transfer.status == TransferStatus::Approved => {
                transfer.status = TransferStatus::Failed;
                transfer.error = Some(error.clone());
                (
                    transfer.file_name.clone(),
                    transfer.target_host.clone().unwrap_or_default(),
                )
            }
            _ => return false,
        };
        self.push_notification(
            NotificationKind::TransferSent,
            format!("File gagal terkirim ke {target_host}: {file_name}"),
            error,
            NotificationTarget::Page("/transfers".to_string()),
        );
        true
    }

    fn record_received_files(&mut self, files: Vec<(String, u64)>) -> Vec<String> {
        let mut fresh: Vec<String> = Vec::new();
        for (file_name, size_bytes) in files {
            if !valid_transfer_file_name(&file_name) {
                continue;
            }
            // Same name AND same size already recorded: the
            // watcher scans the same directory every poll, so a
            // re-received file with a new size is a new transfer
            // (the receiver overwrote it) while an identical one
            // is the same file seen again.
            if self.transfers.iter().any(|t| {
                t.direction == TransferDirection::Receive
                    && t.file_name == file_name
                    && t.size_bytes == Some(size_bytes)
            }) {
                continue;
            }
            let id = format!("zt{}", self.next_transfer_num);
            self.next_transfer_num += 1;
            self.transfers.push(Transfer {
                id: id.clone(),
                file_name: file_name.clone(),
                size_bytes: Some(size_bytes),
                direction: TransferDirection::Receive,
                target_host: None,
                status: TransferStatus::Received,
                error: None,
                approval_id: String::new(),
                created_at: "just now".to_string(),
                received_at: Some("just now".to_string()),
                manifest: None,
                pull_filter: None,
            });
            self.push_notification(
                NotificationKind::TransferReceived,
                format!("File diterima lewat Zapsend: {file_name}"),
                format!("{size_bytes} byte masuk ke inbox Zapsend."),
                NotificationTarget::Page("/transfers".to_string()),
            );
            fresh.push(id);
        }
        fresh
    }

    // ------------------------------------------------------- Phase 11: pull
    fn add_pull_transfer(&mut self, host: &str, file_filter: &str) -> String {
        let host = host.trim();
        if host.is_empty() {
            return String::new();
        }
        let filter = file_filter.trim();
        let id = format!("zt{}", self.next_transfer_num);
        self.next_transfer_num += 1;
        let approval_id = format!("ap-zapsend-pull-{id}");
        let what = if filter.is_empty() {
            "semua file yang dibagikan host".to_string()
        } else {
            format!("file yang namanya mengandung \"{filter}\"")
        };
        self.approvals.push(Approval {
            id: approval_id.clone(),
            agent: "Zapsend".to_string(),
            time: "just now".to_string(),
            title: format!("Pull dari {host}"),
            reason: format!(
                "Sumber: {host}\nTarik: {what}\n\nFile ditarik dari folder share perangkat itu ke inbox Paws lewat Zapsend dan dicatat sebagai transfer Diterima dengan manifest SHA-256."
            ),
            risk: RiskLevel::Medium,
            status: ApprovalStatus::Pending,
            decided: String::new(),
            command: if filter.is_empty() {
                format!("zapsend pull --to {host}")
            } else {
                format!("zapsend pull --to {host} --file {filter}")
            },
        });
        self.transfers.push(Transfer {
            id: id.clone(),
            file_name: String::new(),
            size_bytes: None,
            direction: TransferDirection::Receive,
            target_host: Some(host.to_string()),
            status: TransferStatus::Draft,
            error: None,
            approval_id,
            created_at: "just now".to_string(),
            received_at: None,
            manifest: None,
            pull_filter: if filter.is_empty() {
                None
            } else {
                Some(filter.to_string())
            },
        });
        id
    }

    fn record_zapsend_pulled(&mut self, transfer_id: &str, files: Vec<PulledFile>) -> bool {
        if files.is_empty() {
            return false;
        }
        let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == transfer_id) else {
            return false;
        };
        if transfer.status != TransferStatus::Approved
            || transfer.direction != TransferDirection::Receive
            || transfer.target_host.is_none()
        {
            return false;
        }
        let total: u64 = files.iter().map(|f| f.size_bytes).sum();
        let host = transfer.target_host.clone().unwrap_or_default();
        transfer.status = TransferStatus::Received;
        transfer.size_bytes = Some(total);
        transfer.received_at = Some("just now".to_string());
        transfer.error = None;
        if files.len() == 1 {
            let only = &files[0];
            transfer.manifest = Some(TransferManifest {
                owner: host.clone(),
                recipients: vec!["Arya".to_string()],
                size_bytes: only.size_bytes,
                sha256: only.sha256.clone(),
            });
        }
        let names: Vec<String> = files.iter().map(|f| f.file_name.clone()).collect();
        let count = files.len();
        self.push_notification(
            NotificationKind::TransferReceived,
            format!("File ditarik dari {host}: {}", names.join(", ")),
            format!("{count} file, {total} byte masuk ke inbox Zapsend."),
            NotificationTarget::Page("/transfers".to_string()),
        );
        true
    }

    fn record_zapsend_pull_failed(&mut self, transfer_id: &str, error: String) -> bool {
        let (host, file_label) = match self.transfers.iter_mut().find(|t| t.id == transfer_id) {
            Some(transfer)
                if transfer.status == TransferStatus::Approved
                    && transfer.direction == TransferDirection::Receive
                    && transfer.target_host.is_some() =>
            {
                transfer.status = TransferStatus::Failed;
                transfer.error = Some(error.clone());
                (
                    transfer.target_host.clone().unwrap_or_default(),
                    transfer
                        .pull_filter
                        .clone()
                        .unwrap_or_else(|| "semua file".to_string()),
                )
            }
            _ => return false,
        };
        self.push_notification(
            NotificationKind::TransferReceived,
            format!("Pull dari {host} gagal: {file_label}"),
            error,
            NotificationTarget::Page("/transfers".to_string()),
        );
        true
    }

    // ------------------------------------------------------------ A1
    fn actors(&self) -> Vec<Actor> {
        self.all_actors()
    }

    fn external_actors(&self) -> Vec<Actor> {
        self.external_actors.clone()
    }

    fn add_external_actor(&mut self, name: &str, handle: &str) -> String {
        let ids: Vec<String> = self.external_actors.iter().map(|a| a.id.clone()).collect();
        let (id, next) = self.p9_id("ext", self.next_actor_num, &ids);
        self.next_actor_num = next;
        self.external_actors.push(Actor {
            id: id.clone(),
            kind: ActorKind::External,
            name: name.to_string(),
            handle: handle.to_string(),
        });
        id
    }

    fn inbox_for_actor(&self, actor_id: &str) -> Vec<InboxItem> {
        self.inbox_items
            .iter()
            .filter(|i| i.actor_id == actor_id)
            .cloned()
            .collect()
    }

    fn inbox_count(&self, actor_id: &str) -> usize {
        self.inbox_items
            .iter()
            .filter(|i| i.actor_id == actor_id && !i.read)
            .count()
    }

    fn post_to_inbox(&mut self, actor_id: &str, thread_id: &str, text: &str, kind: &str) -> String {
        let ids: Vec<String> = self.inbox_items.iter().map(|i| i.id.clone()).collect();
        let (id, next) = self.p9_id("inb", self.next_inbox_num, &ids);
        self.next_inbox_num = next;
        self.inbox_items.push(InboxItem {
            id: id.clone(),
            actor_id: actor_id.to_string(),
            thread_id: thread_id.to_string(),
            text: text.to_string(),
            kind: kind.to_string(),
            read: false,
        });
        id
    }

    fn mark_inbox_read(&mut self, id: &str) -> bool {
        match self.inbox_items.iter_mut().find(|i| i.id == id) {
            Some(item) => {
                item.read = true;
                true
            }
            None => false,
        }
    }

    fn agent_running(&self, agent: &str) -> bool {
        self.agent_busy(agent)
    }

    // ------------------------------------------------------------ A2
    fn handoff_for_room(&self, room_id: &str) -> Option<RoomHandoff> {
        self.handoffs.iter().find(|h| h.room_id == room_id).cloned()
    }

    fn request_handoff(
        &mut self,
        room_id: &str,
        from: &str,
        to: &str,
        text: &str,
    ) -> HandoffOutcome {
        let idx = match self.handoffs.iter().position(|h| h.room_id == room_id) {
            Some(i) => i,
            None => {
                self.handoffs.push(RoomHandoff {
                    room_id: room_id.to_string(),
                    hops: 0,
                    held_from: None,
                    held_to: None,
                    held_text: None,
                });
                self.handoffs.len() - 1
            }
        };
        if self.handoffs[idx].hops >= MAX_BOT_HOPS {
            self.log_activity(
                room_id,
                from,
                ActivityKind::Handoff,
                &format!("Serah terima ke {to} diblokir: hop maks {MAX_BOT_HOPS} tercapai."),
                None,
            );
            return HandoffOutcome::BlockedHopLimit;
        }
        if self.agent_busy(to) {
            self.handoffs[idx].held_from = Some(from.to_string());
            self.handoffs[idx].held_to = Some(to.to_string());
            self.handoffs[idx].held_text = Some(text.to_string());
            self.log_activity(
                room_id,
                from,
                ActivityKind::Handoff,
                &format!("Serah terima ke {to} ditahan: target sibuk."),
                None,
            );
            return HandoffOutcome::Held;
        }
        self.handoffs[idx].hops += 1;
        self.handoffs[idx].held_from = None;
        self.handoffs[idx].held_to = None;
        self.handoffs[idx].held_text = None;
        self.log_activity(
            room_id,
            from,
            ActivityKind::Handoff,
            &format!("Serah terima ke {to} (hop {}).", self.handoffs[idx].hops),
            None,
        );
        HandoffOutcome::Delivered
    }

    fn reset_hops(&mut self, room_id: &str) {
        if let Some(h) = self.handoffs.iter_mut().find(|h| h.room_id == room_id) {
            h.hops = 0;
        }
    }

    fn release_held_handoff(&mut self, room_id: &str) -> bool {
        let Some(idx) = self.handoffs.iter().position(|h| h.room_id == room_id) else {
            return false;
        };
        let (to, text) = match (&self.handoffs[idx].held_to, &self.handoffs[idx].held_text) {
            (Some(to), Some(text)) => (to.clone(), text.clone()),
            _ => return false,
        };
        if self.agent_busy(&to) {
            return false;
        }
        if self.handoffs[idx].hops >= MAX_BOT_HOPS {
            return false;
        }
        self.handoffs[idx].hops += 1;
        self.handoffs[idx].held_from = None;
        self.handoffs[idx].held_to = None;
        self.handoffs[idx].held_text = None;
        self.log_activity(
            room_id,
            "sistem",
            ActivityKind::Handoff,
            &format!("Serah terima tertahan ke {to} dilepas: {text}"),
            None,
        );
        true
    }

    // ------------------------------------------------------------ A3
    fn policy_rules(&self) -> Vec<PolicyRule> {
        self.policy_rules.clone()
    }

    fn policy_audit(&self) -> Vec<PolicyAudit> {
        self.policy_audit.clone()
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
        // Low-level primitive, unchanged since Phase 09: no
        // validation, no audit row. Tests (a deliberately broken
        // rule proves the gateway refuses) and internal callers
        // rely on it. The Phase 20 form path uses
        // `add_policy_rule_full` instead.
        let ids: Vec<String> = self.policy_rules.iter().map(|r| r.id.clone()).collect();
        let (id, next) = self.p9_id("pol", self.next_policy_num, &ids);
        self.next_policy_num = next;
        self.policy_rules.push(PolicyRule {
            id: id.clone(),
            name: name.to_string(),
            tool: tool.to_string(),
            intent: None,
            agent: None,
            initiator,
            project,
            pattern,
            effect,
            always_allow: false,
        });
        id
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
        let name = name.trim();
        let tool = tool.trim();
        if name.is_empty() {
            return Err("Nama aturan wajib diisi.".to_string());
        }
        if tool.is_empty() {
            return Err(
                "Tool wajib diisi: aturan tanpa tool itu rusak dan menolak semua aksi.".to_string(),
            );
        }
        let ids: Vec<String> = self.policy_rules.iter().map(|r| r.id.clone()).collect();
        let (id, next) = self.p9_id("pol", self.next_policy_num, &ids);
        self.next_policy_num = next;
        let rule = PolicyRule {
            id: id.clone(),
            name: name.to_string(),
            tool: tool.to_string(),
            intent: intent
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            agent: agent
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            initiator,
            project: project
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            pattern: pattern
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            effect,
            always_allow: false,
        };
        self.policy_rules.push(rule.clone());
        self.audit_policy_change("Add", &rule);
        Ok(id)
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
        let name = name.trim();
        let tool = tool.trim();
        if name.is_empty() {
            return Err("Nama aturan wajib diisi.".to_string());
        }
        if tool.is_empty() {
            return Err(
                "Tool wajib diisi: aturan tanpa tool itu rusak dan menolak semua aksi.".to_string(),
            );
        }
        let Some(rule) = self.policy_rules.iter_mut().find(|r| r.id == id) else {
            return Err("Aturan tidak ditemukan.".to_string());
        };
        rule.name = name.to_string();
        rule.tool = tool.to_string();
        rule.intent = intent
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        rule.agent = agent
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        rule.initiator = initiator;
        rule.pattern = pattern
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        rule.project = project
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        rule.effect = effect;
        let rule = rule.clone();
        self.audit_policy_change("Edit", &rule);
        Ok(())
    }

    fn delete_policy_rule(&mut self, id: &str) -> bool {
        let Some(rule) = self.policy_rules.iter().find(|r| r.id == id).cloned() else {
            return false;
        };
        self.policy_rules.retain(|r| r.id != id);
        self.audit_policy_change("Delete", &rule);
        true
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
        // A broken rule refuses rather than opens.
        if let Some(broken) = self.policy_rules.iter().find(|r| r.tool.is_empty()) {
            return (PolicyDecision::Failed, Some(broken.id.clone()));
        }
        // Deny is evaluated before allow.
        for rule in &self.policy_rules {
            if rule.effect == PolicyEffect::Deny
                && Self::rule_matches(rule, tool, intent, agent, initiator, command, project)
            {
                return (PolicyDecision::Refused, Some(rule.id.clone()));
            }
        }
        for rule in &self.policy_rules {
            if rule.effect == PolicyEffect::Allow
                && Self::rule_matches(rule, tool, intent, agent, initiator, command, project)
            {
                return (PolicyDecision::Permitted, Some(rule.id.clone()));
            }
        }
        // Fail-closed: no matching rule permits nothing.
        (PolicyDecision::Refused, None)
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
        // Phase 11 (A4): a per-tool approval flag refuses the
        // call before any rule is consulted, for every initiator
        // except a person. A person still goes through the normal
        // rules below. The audit row is written here, before the
        // caller acts, like every other decision.
        if self.tool_requires_approval(tool) && initiator != InitiatorKind::Person {
            let ids: Vec<String> = self.policy_audit.iter().map(|a| a.id.clone()).collect();
            let (id, next) = self.p9_id("aud", self.next_audit_num, &ids);
            self.next_audit_num = next;
            self.policy_audit.push(PolicyAudit {
                id,
                time: "just now".to_string(),
                tool: tool.to_string(),
                intent: intent.unwrap_or("").to_string(),
                agent: agent.to_string(),
                initiator,
                command: command.to_string(),
                decision: PolicyDecision::Refused,
                rule_id: None,
                reason: format!(
                    "Ditolak: tool {tool} ditandai perlu persetujuan (per-tool approval); hanya orang yang boleh memakainya langsung."
                ),
            });
            return PolicyDecision::Refused;
        }
        let (decision, rule_id) =
            self.evaluate_policy(tool, intent, agent, initiator, command, project);
        let reason = match (&decision, &rule_id) {
            (PolicyDecision::Permitted, Some(id)) => format!("Diizinkan oleh aturan {id}."),
            (PolicyDecision::Permitted, None) => "Diizinkan.".to_string(),
            (PolicyDecision::Refused, Some(id)) => format!("Ditolak oleh aturan {id}."),
            (PolicyDecision::Refused, None) => {
                "Ditolak: tidak ada aturan yang mengizinkan (fail-closed).".to_string()
            }
            (PolicyDecision::Failed, Some(id)) => format!("Gagal: aturan {id} rusak."),
            (PolicyDecision::Failed, None) => "Gagal: aturan rusak.".to_string(),
        };
        let ids: Vec<String> = self.policy_audit.iter().map(|a| a.id.clone()).collect();
        let (id, next) = self.p9_id("aud", self.next_audit_num, &ids);
        self.next_audit_num = next;
        // Audit-before-action: the row is written here, before the
        // caller acts on the decision.
        self.policy_audit.push(PolicyAudit {
            id,
            time: "just now".to_string(),
            tool: tool.to_string(),
            intent: intent.unwrap_or("").to_string(),
            agent: agent.to_string(),
            initiator,
            command: command.to_string(),
            decision,
            rule_id,
            reason,
        });
        decision
    }

    // ------------------------------------------------------------ A5
    fn set_always_allow(&mut self, tool: &str, pattern: &str, project: &str) -> String {
        let ids: Vec<String> = self.policy_rules.iter().map(|r| r.id.clone()).collect();
        let (id, next) = self.p9_id("pol", self.next_policy_num, &ids);
        self.next_policy_num = next;
        self.policy_rules.push(PolicyRule {
            id: id.clone(),
            name: format!("Selalu izinkan {tool} ({pattern})"),
            tool: tool.to_string(),
            intent: None,
            agent: None,
            initiator: Some(InitiatorKind::Person),
            project: Some(project.to_string()),
            pattern: Some(pattern.to_string()),
            effect: PolicyEffect::Allow,
            always_allow: true,
        });
        id
    }

    fn remove_always_allow(&mut self, id: &str) -> bool {
        let before = self.policy_rules.len();
        self.policy_rules
            .retain(|r| !(r.id == id && r.always_allow));
        self.policy_rules.len() < before
    }

    // ------------------------------------------------------------ A6
    fn queue_for_agent(&self, agent: &str) -> Vec<QueueItem> {
        self.queue_items
            .iter()
            .filter(|q| q.agent == agent)
            .cloned()
            .collect()
    }

    fn queue_items(&self) -> Vec<QueueItem> {
        self.queue_items.clone()
    }

    fn enqueue(&mut self, agent: &str, title: &str) -> String {
        self.enqueue_linked(agent, title, None, None)
    }

    fn enqueue_linked(
        &mut self,
        agent: &str,
        title: &str,
        task_id: Option<String>,
        runner: Option<RunnerId>,
    ) -> String {
        let ids: Vec<String> = self.queue_items.iter().map(|q| q.id.clone()).collect();
        let (id, next) = self.p9_id("q", self.next_queue_num, &ids);
        self.next_queue_num = next;
        self.queue_items.push(QueueItem {
            id: id.clone(),
            agent: agent.to_string(),
            title: title.to_string(),
            status: QueueStatus::Queued,
            created_at: "just now".to_string(),
            runner,
            task_id,
            remote_agent: None,
        });
        self.log_activity(
            "",
            agent,
            ActivityKind::Queueing,
            &format!("Diantrekan: {title}"),
            Some(id.clone()),
        );
        self.post_to_inbox(
            agent,
            "",
            &format!("Tugas baru di antrean: {title}"),
            "queue",
        );
        id
    }

    fn set_queue_runner(&mut self, id: &str, runner: Option<RunnerId>) -> bool {
        match self.queue_items.iter_mut().find(|q| q.id == id) {
            Some(item) => {
                item.runner = runner;
                true
            }
            None => false,
        }
    }

    fn pause_queue_item(&mut self, id: &str) -> bool {
        match self
            .queue_items
            .iter_mut()
            .find(|q| q.id == id && matches!(q.status, QueueStatus::Queued | QueueStatus::Running))
        {
            Some(item) => {
                item.status = QueueStatus::Paused;
                true
            }
            None => false,
        }
    }

    fn resume_queue_item(&mut self, id: &str) -> bool {
        match self
            .queue_items
            .iter_mut()
            .find(|q| q.id == id && q.status == QueueStatus::Paused)
        {
            Some(item) => {
                item.status = QueueStatus::Queued;
                true
            }
            None => false,
        }
    }

    fn cancel_queue_item(&mut self, id: &str) -> bool {
        match self.queue_items.iter_mut().find(|q| {
            q.id == id
                && matches!(
                    q.status,
                    QueueStatus::Queued | QueueStatus::Paused | QueueStatus::Running
                )
        }) {
            Some(item) => {
                item.status = QueueStatus::Canceled;
                true
            }
            None => false,
        }
    }

    fn start_next_queued(&mut self, agent: &str) -> Option<String> {
        if self.agent_busy(agent) || self.running_run_count() >= MAX_CONCURRENT_RUNS {
            return None;
        }
        let item = self
            .queue_items
            .iter_mut()
            .find(|q| q.agent == agent && q.status == QueueStatus::Queued)?;
        item.status = QueueStatus::Running;
        let id = item.id.clone();
        let title = item.title.clone();
        self.log_activity(
            "",
            agent,
            ActivityKind::Pickup,
            &format!("Mulai dikerjakan: {title}"),
            Some(id.clone()),
        );
        Some(id)
    }

    // ------------------------------------------------------------ A7
    fn task_owner(&self, task_id: &str) -> Option<TaskOwnership> {
        self.task_owners
            .iter()
            .find(|o| o.task_id == task_id)
            .cloned()
    }

    fn task_owners(&self) -> Vec<TaskOwnership> {
        self.task_owners.clone()
    }

    fn set_task_owner(&mut self, task_id: &str, owner: &str) -> bool {
        if self.task(task_id).is_none() {
            return false;
        }
        match self.task_owners.iter_mut().find(|o| o.task_id == task_id) {
            Some(own) => {
                own.owner = owner.to_string();
                own.state = OwnerState::Active;
            }
            None => self.task_owners.push(TaskOwnership {
                task_id: task_id.to_string(),
                owner: owner.to_string(),
                state: OwnerState::Active,
            }),
        }
        true
    }

    fn reassign_task(&mut self, task_id: &str, new_owner: &str) -> bool {
        let old = self.task_owner(task_id).map(|o| o.owner);
        if !self.set_task_owner(task_id, new_owner) {
            return false;
        }
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            task.assignee = new_owner.to_string();
        }
        let old_label = old.unwrap_or_else(|| "-".to_string());
        self.log_activity(
            "",
            new_owner,
            ActivityKind::Settlement,
            &format!("Tugas {task_id} dialihkan dari {old_label} ke {new_owner}."),
            None,
        );
        true
    }

    fn stop_task(&mut self, task_id: &str) -> bool {
        match self.task_owners.iter_mut().find(|o| o.task_id == task_id) {
            Some(own) if own.state == OwnerState::Active => {
                own.state = OwnerState::Paused;
                true
            }
            _ => false,
        }
    }

    fn resume_task(&mut self, task_id: &str) -> bool {
        match self.task_owners.iter_mut().find(|o| o.task_id == task_id) {
            Some(own) if own.state == OwnerState::Paused => {
                own.state = OwnerState::Active;
                true
            }
            _ => false,
        }
    }

    fn archive_task(&mut self, task_id: &str) -> bool {
        match self.task_owners.iter_mut().find(|o| o.task_id == task_id) {
            Some(own) if own.state != OwnerState::Archived => {
                own.state = OwnerState::Archived;
                true
            }
            _ => false,
        }
    }

    // ------------------------------------------------------------ A8
    fn add_routine(
        &mut self,
        name: &str,
        agent: &str,
        schedule_minutes: u32,
    ) -> Result<String, String> {
        if schedule_minutes < ROUTINE_MIN_MINUTES {
            return Err(format!(
                "Jadwal routine minimal {ROUTINE_MIN_MINUTES} menit, diminta {schedule_minutes} menit."
            ));
        }
        // Floor 5: seed routines were r1-r5, retired in Phase 10.
        // Max-suffix (not len+1) so an id is never reused after a
        // delete or after `clear_seed_data()` removed the seed rows.
        let n = self
            .routines
            .iter()
            .filter_map(|r| r.id.strip_prefix('r').and_then(|x| x.parse::<u32>().ok()))
            .max()
            .unwrap_or(5)
            + 1;
        let id = format!("r{n}");
        // The 20-enabled cap applies at creation too: a 21st routine
        // is created off, never silently over the cap.
        let enabled = self.routines.iter().filter(|r| r.enabled).count() < MAX_ENABLED_ROUTINES;
        self.routines.push(crate::Routine {
            id: id.clone(),
            name: name.to_string(),
            description: "Routine baru.".to_string(),
            agent: agent.to_string(),
            initials: agent.chars().take(2).collect(),
            schedule: format!("Setiap {schedule_minutes} menit"),
            last_run: "Belum pernah".to_string(),
            next_run: "Berikutnya".to_string(),
            enabled,
            schedule_minutes,
            failure_count: 0,
            last_failure: None,
            diagnosis: None,
            // Phase 19: no due time yet; the watcher initialises
            // it to now + the jittered interval on its first
            // tick, so a new routine never fires immediately.
            next_due_epoch: None,
        });
        Ok(id)
    }

    fn record_routine_failure(&mut self, id: &str, reason: &str) -> bool {
        let Some(routine) = self.routines.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        routine.failure_count += 1;
        // Phase 11 (A17): keep the reason and its diagnosis on
        // the routine, so the Routines page can show what went
        // wrong and what to do, instead of only a counter.
        let reason = if reason.trim().is_empty() {
            "gagal tanpa keterangan".to_string()
        } else {
            reason.trim().to_string()
        };
        routine.diagnosis = Some(diagnose_routine_failure(&reason));
        routine.last_failure = Some(reason);
        let name = routine.name.clone();
        let count = routine.failure_count;
        if count >= ROUTINE_MAX_FAILURES && routine.enabled {
            routine.enabled = false;
            let agent = routine.agent.clone();
            self.log_activity(
                "",
                &agent,
                ActivityKind::Settlement,
                &format!("Routine {name} dimatikan otomatis setelah {count} gagal beruntun."),
                None,
            );
            self.push_notification(
                crate::NotificationKind::TaskCompleted,
                format!("Routine {name} dimatikan otomatis setelah {count} gagal beruntun"),
                name,
                crate::NotificationTarget::Page("/routines".to_string()),
            );
        }
        true
    }

    fn record_routine_success(&mut self, id: &str) -> bool {
        match self.routines.iter_mut().find(|r| r.id == id) {
            Some(routine) => {
                routine.failure_count = 0;
                // Phase 11 (A17): a success clears the failure
                // record, so a stale diagnosis never outlives the
                // problem it described.
                routine.last_failure = None;
                routine.diagnosis = None;
                routine.last_run = "just now".to_string();
                true
            }
            None => false,
        }
    }

    fn routine_fire(&mut self, id: &str) -> RoutineFire {
        let Some(routine) = self.routines.iter().find(|r| r.id == id).cloned() else {
            return RoutineFire::Disabled;
        };
        if !routine.enabled {
            return RoutineFire::Disabled;
        }
        if self.agent_busy(&routine.agent) {
            self.log_activity(
                "",
                &routine.agent,
                ActivityKind::RunStatus,
                &format!(
                    "Routine {} dilewati: agent sibuk, giliran yang sedang jalan tidak dipotong.",
                    routine.name
                ),
                None,
            );
            return RoutineFire::SkippedBusy;
        }
        if self.agents.iter().all(|a| a.name != routine.agent) {
            self.log_activity(
                "",
                &routine.agent,
                ActivityKind::RunStatus,
                &format!("Routine {} dilewati: agent tidak tersedia.", routine.name),
                None,
            );
            return RoutineFire::SkippedUnavailable;
        }
        self.log_activity(
            "",
            &routine.agent,
            ActivityKind::RunStatus,
            &format!("Routine {} dijadwalkan jalan.", routine.name),
            None,
        );
        RoutineFire::Run
    }

    // ------------------------------------------------------------ Phase 19
    // The implementations live in `phase19.rs` as inherent
    // `MemoryStore` methods; the trait methods below delegate to
    // them so `SqliteStore` (write-through) and the server can
    // use the same API. Fully qualified, so the call cannot
    // resolve back to this trait method itself.
    fn init_routine_dues(&mut self, now: u64) -> Vec<String> {
        MemoryStore::init_routine_dues(self, now)
    }

    fn execute_routine(&mut self, id: &str, now: u64) -> RoutineRunOutcome {
        MemoryStore::execute_routine(self, id, now)
    }

    // ------------------------------------------------------------ A12
    fn thread_todos(&self, room_id: &str) -> Vec<ThreadTodo> {
        self.thread_todos
            .iter()
            .filter(|t| t.room_id == room_id)
            .cloned()
            .collect()
    }

    fn add_thread_todo(&mut self, room_id: &str, text: &str, by: &str) -> String {
        let ids: Vec<String> = self.thread_todos.iter().map(|t| t.id.clone()).collect();
        let (id, next) = self.p9_id("td", self.next_todo_num, &ids);
        self.next_todo_num = next;
        self.thread_todos.push(ThreadTodo {
            id: id.clone(),
            room_id: room_id.to_string(),
            text: text.to_string(),
            done: false,
            created_by: by.to_string(),
        });
        id
    }

    fn toggle_thread_todo(&mut self, id: &str) -> bool {
        match self.thread_todos.iter_mut().find(|t| t.id == id) {
            Some(todo) => {
                todo.done = !todo.done;
                true
            }
            None => false,
        }
    }

    // ------------------------------------------------------------ A10
    fn revise_skill(&mut self, id: &str, expected_version: u32, name: &str) -> Result<(), String> {
        let Some(skill) = self.skills.iter_mut().find(|s| s.id == id) else {
            return Err("Skill tidak ditemukan.".to_string());
        };
        if skill.version != expected_version {
            return Err(format!(
                "Versi tidak cocok: skill ini versi {}, revisi membawa versi {}. Revisi ditolak.",
                skill.version, expected_version
            ));
        }
        let old = skill.clone();
        self.skill_revisions.push(old);
        skill.name = name.to_string();
        skill.version += 1;
        Ok(())
    }

    fn skill_revisions(&self, id: &str) -> Vec<AgentSkill> {
        self.skill_revisions
            .iter()
            .filter(|s| s.id == id)
            .cloned()
            .collect()
    }

    fn install_skill_revision(&mut self, id: &str, version: u32) -> bool {
        let Some(revision) = self
            .skill_revisions
            .iter()
            .find(|s| s.id == id && s.version == version)
            .cloned()
        else {
            return false;
        };
        let Some(skill) = self.skills.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        let current = skill.clone();
        self.skill_revisions.push(current);
        *skill = revision;
        true
    }

    fn create_skill_draft(&mut self, name: &str, agent: &str) -> String {
        let ids: Vec<String> = self.skill_drafts.iter().map(|d| d.id.clone()).collect();
        let (id, next) = self.p9_id("skd", self.next_draft_num, &ids);
        self.next_draft_num = next;
        self.skill_drafts.push(SkillDraft {
            id: id.clone(),
            name: name.to_string(),
            agent: agent.to_string(),
            saved: false,
        });
        id
    }

    fn save_skill_draft(&mut self, id: &str) -> bool {
        let Some(draft) = self.skill_drafts.iter_mut().find(|d| d.id == id) else {
            return false;
        };
        if draft.saved {
            return false;
        }
        draft.saved = true;
        let (name, agent) = (draft.name.clone(), draft.agent.clone());
        if self.skills.iter().all(|s| s.id != id) {
            self.skills.push(AgentSkill {
                id: id.to_string(),
                name,
                agent,
                learned_from: "Draf skill-creator, disimpan Arya.".to_string(),
                used_count: 0,
                status: SkillStatus::New,
                version: 1,
            });
        }
        true
    }

    fn skill_drafts(&self) -> Vec<SkillDraft> {
        self.skill_drafts.clone()
    }

    // ------------------------------------------------------------ A11
    fn mcp_tools(&self) -> Vec<McpTool> {
        self.mcp_tools.clone()
    }

    // ------------------------------------------------------- Phase 11 (A4)
    fn set_tool_approval(&mut self, tool: &str, requires_approval: bool) -> bool {
        match self.mcp_tools.iter_mut().find(|t| t.name == tool) {
            Some(entry) => {
                entry.requires_approval = requires_approval;
                true
            }
            None => false,
        }
    }

    fn tool_requires_approval(&self, tool: &str) -> bool {
        self.mcp_tools
            .iter()
            .find(|t| t.name == tool)
            .map(|t| t.requires_approval)
            .unwrap_or(false)
    }

    fn load_mcp_tools(&mut self, query: &str) -> Vec<String> {
        let q = query.to_lowercase();
        let mut loaded = Vec::new();
        for tool in self.mcp_tools.iter_mut() {
            if tool.name.to_lowercase().contains(&q) || tool.server.to_lowercase().contains(&q) {
                if !tool.loaded {
                    tool.loaded = true;
                    tool.schema = Some(format!(
                        "{{\"name\": \"{0}\", \"server\": \"{1}\", \"params\": {{\"query\": \"string\"}}}}",
                        tool.name, tool.server
                    ));
                }
                loaded.push(tool.name.clone());
            }
        }
        loaded
    }

    fn load_mcp_tools_for_agent(&mut self, agent: &str, query: &str) -> Vec<String> {
        let names = self.load_mcp_tools(query);
        for name in &names {
            if self
                .mcp_loads
                .iter()
                .all(|l| !(l.agent == agent && l.tool == *name))
            {
                self.mcp_loads.push(McpLoad {
                    agent: agent.to_string(),
                    tool: name.clone(),
                });
            }
        }
        names
    }

    fn loaded_mcp_tools(&self, agent: &str) -> Vec<String> {
        self.mcp_loads
            .iter()
            .filter(|l| l.agent == agent)
            .map(|l| l.tool.clone())
            .collect()
    }

    // ------------------------------------------------------------ A15
    fn progress_cards(&self) -> Vec<ProgressCard> {
        self.progress_cards.clone()
    }

    fn progress_for_room(&self, room_id: &str) -> Vec<ProgressCard> {
        self.progress_cards
            .iter()
            .filter(|p| p.room_id == room_id)
            .cloned()
            .collect()
    }

    fn start_progress(
        &mut self,
        agent: &str,
        room_id: &str,
        title: &str,
        steps: Vec<String>,
        context: &str,
    ) -> Option<String> {
        if self.agent_busy(agent) || self.running_run_count() >= MAX_CONCURRENT_RUNS {
            return None;
        }
        let ids: Vec<String> = self.progress_cards.iter().map(|p| p.id.clone()).collect();
        let (id, next) = self.p9_id("pr", self.next_progress_num, &ids);
        self.next_progress_num = next;
        let mut steps: Vec<ProgressStep> = steps
            .into_iter()
            .map(|label| ProgressStep {
                label,
                state: ProgressStepState::Pending,
            })
            .collect();
        if let Some(first) = steps.first_mut() {
            first.state = ProgressStepState::InProgress;
        }
        self.progress_cards.push(ProgressCard {
            id: id.clone(),
            agent: agent.to_string(),
            room_id: room_id.to_string(),
            title: title.to_string(),
            steps,
            state: ProgressState::Running,
            context: context.to_string(),
        });
        self.log_activity(
            room_id,
            agent,
            ActivityKind::Pickup,
            &format!("Run dimulai: {title}"),
            Some(id.clone()),
        );
        Some(id)
    }

    fn advance_progress(&mut self, id: &str) -> bool {
        let Some(card) = self
            .progress_cards
            .iter_mut()
            .find(|p| p.id == id && p.state == ProgressState::Running)
        else {
            return false;
        };
        if let Some(step) = card
            .steps
            .iter_mut()
            .find(|s| s.state == ProgressStepState::InProgress)
        {
            step.state = ProgressStepState::Done;
        }
        if let Some(next) = card
            .steps
            .iter_mut()
            .find(|s| s.state == ProgressStepState::Pending)
        {
            next.state = ProgressStepState::InProgress;
        } else if card
            .steps
            .iter()
            .all(|s| s.state == ProgressStepState::Done)
        {
            card.state = ProgressState::Done;
        }
        true
    }

    fn interrupt_progress(&mut self, id: &str) -> bool {
        match self
            .progress_cards
            .iter_mut()
            .find(|p| p.id == id && p.state == ProgressState::Running)
        {
            Some(card) => {
                card.state = ProgressState::Interrupted;
                true
            }
            None => false,
        }
    }

    fn resume_progress(&mut self, id: &str) -> bool {
        match self.progress_cards.iter_mut().find(|p| {
            p.id == id && matches!(p.state, ProgressState::Interrupted | ProgressState::Paused)
        }) {
            Some(card) => {
                card.state = ProgressState::Running;
                true
            }
            None => false,
        }
    }

    // ------------------------------------------------------------ A16
    fn commands(&self) -> Vec<CommandDef> {
        self.commands.clone()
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
        let ids: Vec<String> = self.commands.iter().map(|c| c.id.clone()).collect();
        let (id, next) = self.p9_id("cmd", self.next_command_num, &ids);
        self.next_command_num = next;
        self.commands.push(CommandDef {
            id: id.clone(),
            name: name.to_string(),
            layer,
            command: command.to_string(),
            dry_run,
            domain: domain.to_string(),
            skill_pack: skill_pack.to_string(),
        });
        id
    }

    fn run_command(&mut self, id: &str, dry_run: bool, args_json: &str) -> CommandResult {
        let Some(def) = self.commands.iter().find(|c| c.id == id).cloned() else {
            return CommandResult {
                ok: false,
                data: "Perintah tidak ditemukan.".to_string(),
                meta: "{\"layer\": \"\"}".to_string(),
            };
        };
        let meta = serde_json::json!({
            "command": def.command,
            "layer": def.layer.label(),
            "dry_run": dry_run || def.dry_run,
        })
        .to_string();
        if dry_run || def.dry_run {
            return CommandResult {
                ok: true,
                data: format!(
                    "Pratinjau (dry-run, tidak dieksekusi): {} {}",
                    def.command, args_json
                ),
                meta,
            };
        }
        let args: serde_json::Value =
            serde_json::from_str(args_json).unwrap_or(serde_json::Value::Null);
        match def.command.as_str() {
            "tasks.list" => {
                let todo = self.tasks_by_status(crate::TaskStatus::Todo).len();
                let done = self.tasks_by_status(crate::TaskStatus::Done).len();
                CommandResult {
                    ok: true,
                    data: format!("{} task, {todo} Todo, {done} Done", self.tasks.len()),
                    meta,
                }
            }
            "task.create" => {
                let title = args
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let project = args
                    .get("project")
                    .and_then(|v| v.as_str())
                    .unwrap_or("paws-rewrite")
                    .to_string();
                if title.trim().is_empty() {
                    return CommandResult {
                        ok: false,
                        data: "task.create butuh {\"title\", \"project\"}.".to_string(),
                        meta,
                    };
                }
                let decision = self.evaluate_and_audit(
                    "create_task",
                    Some("task.create"),
                    "Arya",
                    InitiatorKind::Person,
                    &format!("task.create {title}"),
                    Some(&project),
                );
                if decision != PolicyDecision::Permitted {
                    return CommandResult {
                        ok: false,
                        data: format!("Ditolak policy gateway: {}.", decision.label()),
                        meta,
                    };
                }
                let new_id = self.add_task(&project, &title);
                CommandResult {
                    ok: true,
                    data: format!("Task dibuat: {new_id}"),
                    meta,
                }
            }
            "room.summary" => CommandResult {
                ok: true,
                data: format!(
                    "{} pesan di room.",
                    self.messages_for_room(
                        args.get("room")
                            .and_then(|v| v.as_str())
                            .unwrap_or("paws-rewrite")
                    )
                    .len()
                ),
                meta,
            },
            _ => CommandResult {
                ok: false,
                data: "Perintah belum didukung eksekusi.".to_string(),
                meta,
            },
        }
    }

    // ------------------------------------------------------------ A13
    fn activity_events(&self) -> Vec<ActivityEvent> {
        self.activity_events.clone()
    }

    fn activity_for_thread(&self, thread_id: &str) -> Vec<ActivityEvent> {
        self.activity_events
            .iter()
            .filter(|e| e.thread_id == thread_id)
            .cloned()
            .collect()
    }

    fn activity_for_agent(&self, actor: &str) -> Vec<ActivityEvent> {
        self.activity_events
            .iter()
            .filter(|e| e.actor == actor)
            .cloned()
            .collect()
    }

    fn activity_for_run(&self, run_id: &str) -> Vec<ActivityEvent> {
        self.activity_events
            .iter()
            .filter(|e| e.run_id.as_deref() == Some(run_id))
            .cloned()
            .collect()
    }

    fn log_activity(
        &mut self,
        thread_id: &str,
        actor: &str,
        kind: ActivityKind,
        text: &str,
        run_id: Option<String>,
    ) -> String {
        let ids: Vec<String> = self.activity_events.iter().map(|e| e.id.clone()).collect();
        let (id, next) = self.p9_id("act", self.next_activity_num, &ids);
        self.next_activity_num = next;
        self.activity_events.push(ActivityEvent {
            id: id.clone(),
            thread_id: thread_id.to_string(),
            actor: actor.to_string(),
            kind,
            text: text.to_string(),
            time: "just now".to_string(),
            run_id,
        });
        id
    }

    // ------------------------------------------------------------ A9
    // Phase 13: runner trait methods delegate to the inherent
    // implementations in `phase13.rs` (fully qualified, so the
    // call cannot resolve back to this trait method itself).
    fn runner_claims(&self) -> Vec<RunnerClaim> {
        self.runner_claims.clone()
    }

    fn runner_runs(&self) -> Vec<RunnerRun> {
        self.runner_runs.clone()
    }

    fn runner_states(&self) -> Vec<RunnerState> {
        self.runner_states.clone()
    }

    fn claim_queue_item(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> Result<ClaimReceipt, ClaimError> {
        MemoryStore::claim_queue_item(self, queue_id, runner, now, lease_secs)
    }

    fn reap_expired_claims(&mut self, now: u64) -> Vec<String> {
        MemoryStore::reap_expired_claims(self, now)
    }

    fn touch_runner_claim(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> bool {
        MemoryStore::touch_runner_claim(self, queue_id, runner, now, lease_secs)
    }

    fn runner_heartbeat(&mut self, runner: RunnerId, status: RunnerStatus, now: u64) {
        MemoryStore::runner_heartbeat(self, runner, status, now)
    }

    fn runner_status_views(&self, now: u64) -> Vec<RunnerStateView> {
        MemoryStore::runner_status_views(self, now)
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
        MemoryStore::report_runner_result(
            self,
            queue_id,
            runner,
            outcome,
            summary,
            detail,
            needs_approval,
            now,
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
        MemoryStore::report_runner_result_named(
            self,
            queue_id,
            runner,
            sender,
            outcome,
            summary,
            detail,
            needs_approval,
            now,
        )
    }

    fn runner_progress(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        step_label: &str,
        now: u64,
    ) -> Result<ProgressCard, RunnerProgressError> {
        MemoryStore::runner_progress(self, queue_id, runner, step_label, now)
    }

    // Phase 14: chat-to-task trait methods delegate to the
    // inherent implementations in `phase14.rs` (fully qualified,
    // so the call cannot resolve back to this trait method).
    fn chat_intents(&self) -> Vec<ChatIntentRecord> {
        MemoryStore::chat_intents(self)
    }

    fn process_chat_message(
        &mut self,
        message_id: &str,
        today: (i32, u32, u32),
        hermes_available: bool,
    ) -> ChatProcessOutcome {
        MemoryStore::process_chat_message(self, message_id, today, hermes_available)
    }

    fn resolve_chat_with_hermes(
        &mut self,
        message_id: &str,
        reply_text: &str,
        sender: &str,
    ) -> Option<String> {
        MemoryStore::resolve_chat_with_hermes(self, message_id, reply_text, sender)
    }

    fn apply_hermes_task(
        &mut self,
        message_id: &str,
        title: &str,
        today: (i32, u32, u32),
    ) -> Option<(String, Option<String>, String)> {
        MemoryStore::apply_hermes_task(self, message_id, title, today)
    }

    // Phase 16: A2A trait methods delegate to the inherent
    // implementations in `phase16.rs` (fully qualified, so the
    // call cannot resolve back to this trait method itself).
    fn a2a_tasks(&self) -> Vec<A2aTask> {
        MemoryStore::a2a_tasks(self)
    }

    fn a2a_task(&self, id: &str) -> Option<A2aTask> {
        MemoryStore::a2a_task(self, id)
    }

    fn upsert_a2a_task(&mut self, row: A2aTask) {
        MemoryStore::upsert_a2a_task(self, row)
    }

    fn set_a2a_task_state(&mut self, id: &str, state: &str) -> bool {
        MemoryStore::set_a2a_task_state(self, id, state)
    }

    fn take_next_a2a_num(&mut self) -> u32 {
        MemoryStore::take_next_a2a_num(self)
    }

    fn take_next_remote_agent_num(&mut self) -> u32 {
        MemoryStore::take_next_remote_agent_num(self)
    }

    fn remote_agents(&self) -> Vec<RemoteAgent> {
        MemoryStore::remote_agents(self)
    }

    fn remote_agent(&self, id: &str) -> Option<RemoteAgent> {
        MemoryStore::remote_agent(self, id)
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
        MemoryStore::add_remote_agent(
            self,
            name,
            card_url,
            card_json,
            endpoint_url,
            protocol_binding,
            tenant,
            token,
        )
    }

    fn remove_remote_agent(&mut self, id: &str) -> bool {
        MemoryStore::remove_remote_agent(self, id)
    }

    fn delegate_task_a2a(
        &mut self,
        task_id: &str,
        agent_name: &str,
        remote_agent_id: &str,
    ) -> Option<String> {
        MemoryStore::delegate_task_a2a(self, task_id, agent_name, remote_agent_id)
    }

    fn take_next_external_agent_num(&mut self) -> u32 {
        MemoryStore::take_next_external_agent_num(self)
    }

    fn external_agents(&self) -> Vec<ExternalAgent> {
        MemoryStore::external_agents(self)
    }

    fn external_agent(&self, id: &str) -> Option<ExternalAgent> {
        MemoryStore::external_agent(self, id)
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
        MemoryStore::add_external_agent(
            self,
            name,
            token_hash,
            rooms,
            tenants,
            require_approval,
            created_at,
        )
    }

    fn revoke_external_agent(&mut self, id: &str) -> bool {
        MemoryStore::revoke_external_agent(self, id)
    }

    fn activate_external_agent(&mut self, id: &str) -> bool {
        MemoryStore::activate_external_agent(self, id)
    }

    fn delegate_task_external(
        &mut self,
        task_id: &str,
        agent_name: &str,
        external_agent_id: &str,
        tenant: &str,
    ) -> Option<String> {
        MemoryStore::delegate_task_external(self, task_id, agent_name, external_agent_id, tenant)
    }

    fn requeue_queue_item(&mut self, id: &str) -> bool {
        MemoryStore::requeue_queue_item(self, id)
    }

    // Phase 21: trait methods delegate to the inherent
    // implementations in `phase21.rs` (fully qualified, so the
    // call cannot resolve back to this trait method itself).
    fn agent_connections(&self) -> Vec<AgentConnection> {
        MemoryStore::agent_connections(self)
    }

    fn agent_connection(&self, id: &str) -> Option<AgentConnection> {
        MemoryStore::agent_connection(self, id)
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
        MemoryStore::add_agent_connection(
            self,
            name,
            slug,
            cli_command,
            cli_args,
            acp_endpoint,
            default_model,
        )
    }

    fn remove_agent_connection(&mut self, id: &str) -> bool {
        MemoryStore::remove_agent_connection(self, id)
    }

    fn set_agent_connection_status(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
    ) -> bool {
        MemoryStore::set_agent_connection_status(self, id, status, last_checked)
    }

    fn set_agent_connection_probe(
        &mut self,
        id: &str,
        status: AgentConnectionStatus,
        last_checked: Option<i64>,
        login_hint: Option<String>,
    ) -> bool {
        MemoryStore::set_agent_connection_probe(self, id, status, last_checked, login_hint)
    }

    fn agent_threads(&self) -> Vec<AgentThread> {
        MemoryStore::agent_threads(self)
    }

    fn agent_thread(&self, id: &str) -> Option<AgentThread> {
        MemoryStore::agent_thread(self, id)
    }

    fn threads_for_room(&self, room_id: &str) -> Vec<AgentThread> {
        MemoryStore::threads_for_room(self, room_id)
    }

    fn add_agent_thread(
        &mut self,
        channel_room_id: &str,
        project_id: &str,
        agent_id: &ExternalAgentId,
        title: &str,
    ) -> Option<String> {
        MemoryStore::add_agent_thread(self, channel_room_id, project_id, agent_id, title)
    }

    fn set_thread_approval_mode(&mut self, id: &str, mode: ApprovalMode) -> bool {
        MemoryStore::set_thread_approval_mode(self, id, mode)
    }

    fn set_thread_status(&mut self, id: &str, status: AgentThreadStatus) -> bool {
        MemoryStore::set_thread_status(self, id, status)
    }

    fn handoff_thread(&mut self, id: &str, new_agent_id: &ExternalAgentId) -> bool {
        MemoryStore::handoff_thread(self, id, new_agent_id)
    }

    fn thread_turns(&self, thread_id: &str) -> Vec<ThreadTurn> {
        MemoryStore::thread_turns(self, thread_id)
    }

    fn thread_turn(&self, thread_id: &str, n: u32) -> Option<ThreadTurn> {
        MemoryStore::thread_turn(self, thread_id, n)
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
        MemoryStore::add_thread_turn(
            self,
            thread_id,
            prompt,
            summary,
            files_changed,
            added,
            removed,
            base_commit,
            head_commit,
        )
    }

    fn approve_thread_turn(&mut self, thread_id: &str, n: u32) -> bool {
        MemoryStore::approve_thread_turn(self, thread_id, n)
    }

    fn reject_thread_turn(&mut self, thread_id: &str, n: u32) -> bool {
        MemoryStore::reject_thread_turn(self, thread_id, n)
    }

    fn can_ship_thread(&self, thread_id: &str) -> bool {
        MemoryStore::can_ship_thread(self, thread_id)
    }

    fn set_thread_worktree_path(&mut self, id: &str, path: &str) -> bool {
        MemoryStore::set_thread_worktree_path(self, id, path)
    }

    fn try_start_turn(&mut self, thread_id: &str) -> Result<u32, &'static str> {
        MemoryStore::try_start_turn(self, thread_id)
    }

    fn clear_turn_running(&mut self, thread_id: &str) -> bool {
        MemoryStore::clear_turn_running(self, thread_id)
    }

    fn ensure_thread_approval(&mut self, thread_id: &str, n: u32) -> Option<String> {
        MemoryStore::ensure_thread_approval(self, thread_id, n)
    }

    fn transfer_manifest(&self, id: &str) -> Option<TransferManifest> {
        self.transfers
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| t.manifest.clone())
    }

    fn set_transfer_manifest(&mut self, id: &str, manifest: TransferManifest) -> bool {
        match self.transfers.iter_mut().find(|t| t.id == id) {
            Some(transfer) => {
                transfer.manifest = Some(manifest);
                true
            }
            None => false,
        }
    }

    fn verify_transfer_manifest(&mut self, id: &str, sha256: &str) -> bool {
        let Some(transfer) = self.transfers.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        let Some(manifest) = &transfer.manifest else {
            return false;
        };
        if manifest.sha256 == sha256 {
            return true;
        }
        transfer.status = crate::TransferStatus::Failed;
        transfer.error = Some(format!(
            "Checksum tidak cocok: manifest {} vs diterima {}.",
            manifest.sha256, sha256
        ));
        let name = transfer.file_name.clone();
        self.log_activity(
            "",
            "Zapsend",
            ActivityKind::Settlement,
            &format!("Transfer {name} gagal: checksum SHA-256 tidak cocok."),
            None,
        );
        false
    }

    fn record_received_file_with_manifest(
        &mut self,
        file_name: &str,
        size_bytes: u64,
        sha256: &str,
        owner: &str,
        recipients: Vec<String>,
    ) -> String {
        let ids = self.record_received_files(vec![(file_name.to_string(), size_bytes)]);
        let Some(id) = ids.into_iter().next() else {
            // Already recorded (dedup): find it and attach/verify.
            let existing = self
                .transfers
                .iter()
                .find(|t| {
                    t.file_name == file_name
                        && t.size_bytes == Some(size_bytes)
                        && t.direction == crate::TransferDirection::Receive
                })
                .map(|t| t.id.clone());
            let Some(id) = existing else {
                return String::new();
            };
            self.set_transfer_manifest(
                &id,
                TransferManifest {
                    owner: owner.to_string(),
                    recipients,
                    size_bytes,
                    sha256: sha256.to_string(),
                },
            );
            self.verify_transfer_manifest(&id, sha256);
            return id;
        };
        self.set_transfer_manifest(
            &id,
            TransferManifest {
                owner: owner.to_string(),
                recipients,
                size_bytes,
                sha256: sha256.to_string(),
            },
        );
        self.verify_transfer_manifest(&id, sha256);
        id
    }

    // ------------------------------------------------------------ A18
    fn agent_definition(&self, agent_id: &str) -> AgentDefinition {
        if let Some(def) = self
            .agent_definitions
            .iter()
            .find(|d| d.agent_id == agent_id)
        {
            return def.clone();
        }
        match self.agents.iter().find(|a| a.id == agent_id) {
            Some(agent) => default_agent_definition(agent),
            None => AgentDefinition {
                agent_id: agent_id.to_string(),
                runtime: "VPS bersama Meow Labs (runtime.yaml)".to_string(),
                workspace_path: format!("/home/meowlabs/paws/agents/{agent_id}"),
                capabilities: Vec::new(),
                tools: Vec::new(),
                pose: "blob-teal".to_string(),
                colour: "#57534A".to_string(),
                instructions: String::new(),
                repo_instructions: "Lihat AGENTS.md proyek.".to_string(),
            },
        }
    }

    fn agent_definitions(&self) -> Vec<AgentDefinition> {
        self.agent_definitions.clone()
    }

    fn update_agent_definition(
        &mut self,
        agent_id: &str,
        runtime: &str,
        workspace_path: &str,
        instructions: &str,
        repo_instructions: &str,
    ) -> bool {
        if self.agents.iter().all(|a| a.id != agent_id) {
            return false;
        }
        let base = self.agent_definition(agent_id);
        match self
            .agent_definitions
            .iter_mut()
            .find(|d| d.agent_id == agent_id)
        {
            Some(def) => {
                def.runtime = runtime.to_string();
                def.workspace_path = workspace_path.to_string();
                def.instructions = instructions.to_string();
                def.repo_instructions = repo_instructions.to_string();
            }
            None => self.agent_definitions.push(AgentDefinition {
                agent_id: agent_id.to_string(),
                runtime: runtime.to_string(),
                workspace_path: workspace_path.to_string(),
                capabilities: base.capabilities,
                tools: base.tools,
                pose: base.pose,
                colour: base.colour,
                instructions: instructions.to_string(),
                repo_instructions: repo_instructions.to_string(),
            }),
        }
        true
    }

    // ------------------------------------------------------------ Phase 10
    fn update_agent_profile(
        &mut self,
        agent_id: &str,
        capabilities: Vec<String>,
        tools: Vec<String>,
        instructions: &str,
    ) -> bool {
        if self.agents.iter().all(|a| a.id != agent_id) {
            return false;
        }
        let base = self.agent_definition(agent_id);
        match self
            .agent_definitions
            .iter_mut()
            .find(|d| d.agent_id == agent_id)
        {
            Some(def) => {
                def.capabilities = capabilities;
                def.tools = tools;
                def.instructions = instructions.to_string();
            }
            None => self.agent_definitions.push(AgentDefinition {
                agent_id: agent_id.to_string(),
                runtime: base.runtime,
                workspace_path: base.workspace_path,
                capabilities,
                tools,
                pose: base.pose,
                colour: base.colour,
                instructions: instructions.to_string(),
                repo_instructions: base.repo_instructions,
            }),
        }
        true
    }

    fn workspace_settings(&self) -> WorkspaceSettings {
        self.settings.clone()
    }

    fn set_workspace_settings(&mut self, settings: WorkspaceSettings) {
        self.settings = settings;
    }

    fn clear_seed_data(&mut self) -> SeedCleanup {
        let mut out = SeedCleanup::default();
        let count_before = |n: usize, after: usize| n - after;
        let n = self.projects.len();
        self.projects
            .retain(|p| !seed::SEED_PROJECT_IDS.contains(&p.id.as_str()));
        out.projects = count_before(n, self.projects.len());
        let n = self.rooms.len();
        self.rooms
            .retain(|r| !seed::SEED_ROOM_IDS.contains(&r.id.as_str()));
        out.rooms = count_before(n, self.rooms.len());
        let n = self.tasks.len();
        self.tasks
            .retain(|t| !seed::SEED_TASK_IDS.contains(&t.id.as_str()));
        out.tasks = count_before(n, self.tasks.len());
        self.task_owners
            .retain(|o| !seed::SEED_TASK_IDS.contains(&o.task_id.as_str()));
        let n = self.messages.len();
        self.messages
            .retain(|m| !seed::SEED_MESSAGE_IDS.contains(&m.id.as_str()));
        out.messages = count_before(n, self.messages.len());
        let n = self.documents.len();
        self.documents
            .retain(|d| !seed::SEED_DOCUMENT_IDS.contains(&d.id.as_str()));
        out.documents = count_before(n, self.documents.len());
        let n = self.notifications.len();
        self.notifications
            .retain(|x| !seed::SEED_NOTIFICATION_IDS.contains(&x.id.as_str()));
        out.notifications = count_before(n, self.notifications.len());
        let n = self.approvals.len();
        self.approvals
            .retain(|a| !seed::SEED_APPROVAL_IDS.contains(&a.id.as_str()));
        out.approvals = count_before(n, self.approvals.len());
        let n = self.routines.len();
        self.routines
            .retain(|r| !seed::SEED_ROUTINE_IDS.contains(&r.id.as_str()));
        out.routines = count_before(n, self.routines.len());
        let n = self.skills.len();
        self.skills
            .retain(|s| !seed::SEED_SKILL_IDS.contains(&s.id.as_str()));
        out.skills = count_before(n, self.skills.len());
        let n = self.memories.len();
        self.memories
            .retain(|m| !seed::SEED_MEMORY_IDS.contains(&m.id.as_str()));
        out.memories = count_before(n, self.memories.len());
        out
    }

    fn record_manual_mail_send(&mut self, to: &str, subject: &str) -> String {
        let id = format!("ap-mail-{}", self.next_mail_num);
        self.next_mail_num += 1;
        self.approvals.push(Approval {
            id: id.clone(),
            agent: "Arya (manual)".to_string(),
            time: "just now".to_string(),
            title: format!("Kirim email ke {to}"),
            reason: format!("Subjek: {subject}. Dikirim manual oleh Arya sesudah konfirmasi; tercatat di sini sebagai riwayat, bukan antrean."),
            risk: RiskLevel::Medium,
            status: ApprovalStatus::Approved,
            decided: "just now".to_string(),
            command: format!("kirim email ke {to}: {subject}"),
        });
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phase 10: a fresh store starts EMPTY (no FigCraft sample
    /// content). Only the system definitions survive: 3 members,
    /// 6 agents, permission defaults, policy rules, MCP registry,
    /// commands.
    #[test]
    fn seed_has_figcraft_data() {
        let store = MemoryStore::new();
        assert_eq!(store.projects().len(), 0);
        assert_eq!(store.tasks().len(), 0);
        assert_eq!(store.documents().len(), 0);
        assert_eq!(store.approvals().len(), 0);
        assert_eq!(store.routines().len(), 0);
        assert_eq!(store.agent_skills().len(), 0);
        assert_eq!(store.memories().len(), 0);
        assert_eq!(store.notifications().len(), 0);
        assert_eq!(store.pending_approval_count(), 0);
        assert_eq!(store.members().len(), 3);
        assert_eq!(store.agents().len(), 6);
        // Phase 19: 9 seed rules + pol11 (Routine may
        // `create_task`); pol10 is the live A2A rule, added
        // out-of-band, not part of the seed.
        assert_eq!(store.policy_rules().len(), 10);
        assert!(!store.mcp_tools().is_empty());
        assert!(!store.commands().is_empty());
    }

    /// Helper: a fresh store with one project and one room, the
    /// way the UI creates them. Returns (project_id, room_id).
    fn fresh_project_room(store: &mut MemoryStore) -> (String, String) {
        let pid = store.add_project("Paws Rewrite");
        let rid = store.add_room(&pid, "paws-rewrite");
        (pid, rid)
    }

    #[test]
    fn move_and_update_task() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let tid = store.add_task(&pid, "Tugas pertama");
        assert_eq!(tid, "t13");
        assert!(store.move_task("t13", TaskStatus::Done));
        assert_eq!(store.task("t13").unwrap().status, TaskStatus::Done);
        assert!(!store.move_task("t99", TaskStatus::Done));
        assert!(store.update_task(
            "t13",
            TaskUpdate {
                title: Some("New title".to_string()),
                priority: Some(Priority::High),
                ..Default::default()
            }
        ));
        let task = store.task("t13").unwrap();
        assert_eq!(task.title, "New title");
        assert_eq!(task.priority, Priority::High);
    }

    #[test]
    fn add_task_checklist_and_comment() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let id = store.add_task(&pid, "Fresh task");
        assert_eq!(id, "t13");
        let item = store.add_checklist_item(&id, "First step").unwrap();
        assert!(store.toggle_checklist(&id, &item));
        assert!(store.task(&id).unwrap().checklist[0].done);
        assert!(store.toggle_checklist(&id, &item));
        assert!(!store.task(&id).unwrap().checklist[0].done);
        assert!(store.add_comment(&id, "Arya", "Looks good").is_some());
        assert_eq!(store.task(&id).unwrap().comments.len(), 1);
    }

    #[test]
    fn message_flow_to_task() {
        let mut store = MemoryStore::new();
        let (pid, rid) = fresh_project_room(&mut store);
        let mid = store.add_message(&rid, "Arya", "Please fix the board", None);
        assert_eq!(mid, "m4");
        assert!(store.pin_message(&mid, true));
        assert!(store.message(&mid).unwrap().pinned);
        assert!(store.save_message(&mid, true));
        let tid = store.message_to_task(&mid, &pid).unwrap();
        let task = store.task(&tid).unwrap();
        assert_eq!(task.title, "Please fix the board");
        assert_eq!(task.related_room.as_deref(), Some(rid.as_str()));
        let reply = store.add_message(&rid, "mus", "On it", Some(&mid));
        assert_eq!(
            store.message(&reply).unwrap().reply_to.as_deref(),
            Some(mid.as_str())
        );
    }

    #[test]
    fn add_message_stamps_real_created_at() {
        let mut store = MemoryStore::new();
        let (_, rid) = fresh_project_room(&mut store);
        let before = now_ms();
        let mid = store.add_message(&rid, "Arya", "Hai", None);
        let after = now_ms();
        let msg = store.message(&mid).unwrap();
        // A real instant, taken at send time: inside the window
        // around the call, and sane (after 2023-11-14).
        assert!(msg.created_at >= before && msg.created_at <= after);
        assert!(msg.created_at > 1_700_000_000_000);
        // The legacy display keeps the "HH:MM" shape, never the
        // frozen "baru saja" label.
        assert_eq!(msg.time.len(), 5);
        assert_eq!(msg.time.as_bytes()[2], b':');
        assert!(msg.time.chars().all(|c| c.is_ascii_digit() || c == ':'));
        assert_eq!(msg.time, wall_clock_hhmm_wib(msg.created_at));
    }

    #[test]
    fn update_message_keeps_original_created_at() {
        let mut store = MemoryStore::new();
        let (_, rid) = fresh_project_room(&mut store);
        let mid = store.add_message(&rid, "Arya", "Asli", None);
        let before = store.message(&mid).unwrap().clone();
        assert!(store.update_message(&mid, "Diedit"));
        let after = store.message(&mid).unwrap();
        assert_eq!(after.text, "Diedit");
        assert_eq!(after.created_at, before.created_at);
        assert_eq!(after.time, before.time);
    }

    #[test]
    fn add_comment_stamps_real_created_at() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let id = store.add_task(&pid, "Fresh task");
        let before = now_ms();
        let cid = store.add_comment(&id, "Arya", "Looks good").unwrap();
        let after = now_ms();
        let comment = &store.task(&id).unwrap().comments[0];
        assert_eq!(comment.id, cid);
        assert!(comment.created_at >= before && comment.created_at <= after);
        assert!(comment.created_at > 1_700_000_000_000);
        assert_eq!(comment.time.len(), 5);
    }

    #[test]
    fn relative_time_labels() {
        // Fixed "now" so the table is deterministic.
        let now = 1_800_000_000_000i64;
        let minute = 60_000i64;
        let hour = 3_600_000i64;
        let day = 86_400_000i64;
        // Unknown instant: honest fallback, never a fake age.
        assert_eq!(format_relative_time(0, now), "time not recorded");
        assert_eq!(format_relative_time(-5, now), "time not recorded");
        // Just now, and future skew (client clock ahead).
        assert_eq!(format_relative_time(now, now), "just now");
        assert_eq!(format_relative_time(now + minute, now), "just now");
        assert_eq!(format_relative_time(now - 59_000, now), "just now");
        assert_eq!(format_relative_time(now - minute, now), "1 min ago");
        assert_eq!(format_relative_time(now - 5 * minute, now), "5 min ago");
        assert_eq!(format_relative_time(now - 59 * minute, now), "59 min ago");
        assert_eq!(format_relative_time(now - hour, now), "1h ago");
        assert_eq!(format_relative_time(now - 5 * hour, now), "5h ago");
        assert_eq!(format_relative_time(now - 25 * hour, now), "1d ago");
        assert_eq!(format_relative_time(now - 3 * day, now), "3d ago");
        assert_eq!(format_relative_time(now - 10 * day, now), "1w ago");
        assert_eq!(format_relative_time(now - 40 * day, now), "1mo ago");
        assert_eq!(format_relative_time(now - 400 * day, now), "1y ago");
    }

    #[test]
    fn wall_clock_hhmm_wib_known_instants() {
        // Epoch 0 is 00:00 UTC, 07:00 WIB.
        assert_eq!(wall_clock_hhmm_wib(0), "07:00");
        // Just before the epoch wraps to the previous WIB day.
        assert_eq!(wall_clock_hhmm_wib(-1), "06:59");
        // 12:00 UTC is 19:00 WIB.
        assert_eq!(wall_clock_hhmm_wib(12 * 3_600_000), "19:00");
    }

    #[test]
    fn message_to_social_draft_needs_approval() {
        let mut store = MemoryStore::new();
        let (_, rid) = fresh_project_room(&mut store);
        let mid = store.add_message(&rid, "Arya", "Pengumuman: IRIS v0.4.1 rilis.", None);
        let draft_id = store.message_to_social_draft(&mid).unwrap();
        assert_eq!(draft_id, "sp1");
        let draft = store.social_post(&draft_id).unwrap();
        assert_eq!(draft.content, "Pengumuman: IRIS v0.4.1 rilis.");
        assert_eq!(draft.status, SocialPostStatus::Draft);
        assert!(draft.account_ids.is_empty());
        assert!(draft.scheduled_at.is_none());
        // The draft created its approval gate, and nothing is
        // sent to Sebarin before that decision.
        assert_eq!(draft.approval_id, "ap-social-sp1");
        assert_eq!(store.pending_approval_count(), 1);
        assert!(store
            .social_post(&draft_id)
            .unwrap()
            .sebarin_post_id
            .is_none());
        assert!(store.message_to_social_draft("m-tidak-ada").is_none());
        // While still Draft, the accounts and the schedule can
        // change; the linked approval text follows them.
        assert!(store.set_social_accounts(
            &draft_id,
            vec!["acc-discord".to_string()],
            vec!["discord".to_string()]
        ));
        assert!(store.set_social_schedule(&draft_id, Some("2026-11-22T10:00:00+07:00".to_string())));
        let draft = store.social_post(&draft_id).unwrap();
        assert_eq!(draft.account_ids, vec!["acc-discord".to_string()]);
        assert_eq!(
            draft.scheduled_at.as_deref(),
            Some("2026-11-22T10:00:00+07:00")
        );
        let approval = store
            .approvals()
            .into_iter()
            .find(|a| a.id == "ap-social-sp1")
            .unwrap();
        assert!(approval.title.contains("discord"));
        assert!(approval.reason.contains("2026-11-22T10:00:00+07:00"));
        // After approval the accounts and the schedule are fixed.
        assert!(store.decide_approval("ap-social-sp1", true));
        assert!(!store.set_social_accounts(&draft_id, vec![], vec![]));
        assert!(!store.set_social_schedule(&draft_id, None));
    }

    #[test]
    fn document_search_and_backlinks() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let d1 = store.add_document(&pid, "Arsitektur Paws");
        store.add_document(&pid, "Riset stack frontend");
        store.update_document(
            &store
                .documents()
                .iter()
                .find(|d| d.title == "Riset stack frontend")
                .unwrap()
                .id
                .clone(),
            "Lihat [[Arsitektur Paws]].",
        );
        store.add_document(&pid, "Spesifikasi room dan presence");
        store.update_document(
            &store
                .documents()
                .iter()
                .find(|d| d.title == "Spesifikasi room dan presence")
                .unwrap()
                .id
                .clone(),
            "Lihat [[Arsitektur Paws]].",
        );
        store.add_document(&pid, "Panduan kontributor");
        store.update_document(
            &store
                .documents()
                .iter()
                .find(|d| d.title == "Panduan kontributor")
                .unwrap()
                .id
                .clone(),
            "Lihat [[Arsitektur Paws]].",
        );
        assert_eq!(store.search_documents("arsitektur").len(), 4);
        assert!(store.search_documents("zzz-no-match").is_empty());
        let backlinks = store.document_backlinks(&d1);
        let titles: Vec<&str> = backlinks.iter().map(|d| d.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Riset stack frontend",
                "Spesifikasi room dan presence",
                "Panduan kontributor"
            ]
        );
    }

    #[test]
    fn add_project_and_room_are_owned() {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Proyek Baru");
        assert_eq!(pid, "p1");
        let project = store.project(&pid).unwrap();
        assert_eq!(project.name, "Proyek Baru");
        assert_eq!(project.owner, "Arya");
        assert_eq!(project.status, "Active");
        assert_eq!(project.progress, 0);
        assert_eq!(project.todo, 0);
        assert_eq!(project.done, 0);
        assert_eq!(project.rooms, 0);
        let pid2 = store.add_project("Proyek Kedua");
        assert_eq!(pid2, "p2");
        let rid = store.add_room(&pid, "ruang-baru");
        assert_eq!(rid, "room-1");
        let room = store.room(&rid).unwrap();
        assert_eq!(room.name, "ruang-baru");
        assert_eq!(room.project_id, pid);
        assert_eq!(store.rooms_for_project(&pid).len(), 1);
        assert_eq!(store.add_room("no-such-project", "x"), "");
        // A fresh store has no seed project to find.
        assert!(store.project("paws-rewrite").is_none());
    }

    #[test]
    fn ensure_channel_room_is_idempotent() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let first = store.ensure_channel_room(&pid, "task-agent", "Task Agent");
        assert_eq!(first, "channel-task-agent");
        let second = store.ensure_channel_room(&pid, "task-agent", "Task Agent");
        assert_eq!(second, first);
        assert_eq!(store.rooms_for_project(&pid).len(), 2);
        let other = store.ensure_channel_room(&pid, "code-agent", "Code Agent");
        assert_eq!(other, "channel-code-agent");
        assert_eq!(
            store.ensure_channel_room("no-such-project", "task-agent", "Task Agent"),
            ""
        );
    }

    #[test]
    fn task_update_relations_set_and_clear() {
        let mut store = MemoryStore::new();
        let (pid, rid) = fresh_project_room(&mut store);
        let doc = store.add_document(&pid, "Arsitektur Paws");
        let tid = store.add_task(&pid, "Tugas relasi");
        assert!(store.update_task(
            &tid,
            TaskUpdate {
                related_doc: Some(Some(doc.clone())),
                related_room: Some(Some(rid.clone())),
                ..Default::default()
            }
        ));
        let task = store.task(&tid).unwrap();
        assert_eq!(task.related_doc.as_deref(), Some(doc.as_str()));
        assert_eq!(task.related_room.as_deref(), Some(rid.as_str()));
        // None leaves the relation unchanged.
        assert!(store.update_task(
            &tid,
            TaskUpdate {
                title: Some("Renamed".to_string()),
                ..Default::default()
            }
        ));
        let task = store.task(&tid).unwrap();
        assert_eq!(task.related_doc.as_deref(), Some(doc.as_str()));
        // Some(None) clears it.
        assert!(store.update_task(
            &tid,
            TaskUpdate {
                related_doc: Some(None),
                ..Default::default()
            }
        ));
        let task = store.task(&tid).unwrap();
        assert_eq!(task.related_doc, None);
        assert_eq!(task.related_room.as_deref(), Some(rid.as_str()));
        assert!(store.update_task(
            &tid,
            TaskUpdate {
                related_room: Some(None),
                ..Default::default()
            }
        ));
        assert_eq!(store.task(&tid).unwrap().related_room, None);
        assert!(!store.update_task(
            "t99",
            TaskUpdate {
                related_doc: Some(Some(doc)),
                ..Default::default()
            }
        ));
    }

    #[test]
    fn tasks_linked_to_document() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let d1 = store.add_document(&pid, "Arsitektur Paws");
        let d2 = store.add_document(&pid, "Riset stack frontend");
        let t1 = store.add_task(&pid, "Satu");
        let t2 = store.add_task(&pid, "Dua");
        let t3 = store.add_task(&pid, "Tiga");
        assert!(store.tasks_linked_to_document(&d1).is_empty());
        store.update_task(
            &t1,
            TaskUpdate {
                related_doc: Some(Some(d1.clone())),
                ..Default::default()
            },
        );
        store.update_task(
            &t2,
            TaskUpdate {
                related_doc: Some(Some(d1.clone())),
                ..Default::default()
            },
        );
        store.update_task(
            &t3,
            TaskUpdate {
                related_doc: Some(Some(d2.clone())),
                ..Default::default()
            },
        );
        let linked: Vec<String> = store
            .tasks_linked_to_document(&d1)
            .iter()
            .map(|t| t.id.clone())
            .collect();
        assert_eq!(linked, vec![t1, t2]);
        assert!(store.tasks_linked_to_document("d99").is_empty());
    }

    #[test]
    fn notification_seed_and_mark_read() {
        // Phase 10: no seed notifications. One is generated by a
        // real @Arya mention, then marked read like before.
        let mut store = MemoryStore::new();
        assert_eq!(store.notifications().len(), 0);
        assert_eq!(store.unread_count(), 0);
        let (_, rid) = fresh_project_room(&mut store);
        store.add_message(&rid, "mus", "Halo @Arya, lihat ini", None);
        assert_eq!(store.notifications().len(), 1);
        assert_eq!(store.unread_count(), 1);
        let notes = store.notifications();
        assert_eq!(notes[0].id, "n4");
        assert_eq!(notes[0].kind, NotificationKind::Mention);
        assert_eq!(notes[0].title, "mus menyebut Anda di #room-1");
        assert_eq!(notes[0].target, NotificationTarget::Room(rid));
        assert_eq!(notes[0].group, "Today");
        assert!(!notes[0].read);
        assert!(store.mark_notification_read("n4"));
        assert_eq!(store.unread_count(), 0);
        assert!(!store.mark_notification_read("n99"));
        assert_eq!(store.unread_count(), 0);
        store.mark_all_notifications_read();
        assert_eq!(store.unread_count(), 0);
        assert!(store.notifications().iter().all(|n| n.read));
    }

    #[test]
    fn mention_message_creates_notification() {
        let mut store = MemoryStore::new();
        let (_, rid) = fresh_project_room(&mut store);
        store.add_message(&rid, "mus", "Halo @Arya, lihat ini", None);
        assert_eq!(store.unread_count(), 1);
        let last = store.notifications().into_iter().last().unwrap();
        assert_eq!(last.id, "n4");
        assert_eq!(last.kind, NotificationKind::Mention);
        assert_eq!(last.title, "mus menyebut Anda di #room-1");
        assert_eq!(last.target, NotificationTarget::Room(rid.clone()));
        assert_eq!(last.group, "Today");
        assert!(!last.read);
        // A message without @Arya creates no notification.
        store.add_message(&rid, "mus", "Halo semua", None);
        assert_eq!(store.unread_count(), 1);
    }

    #[test]
    fn move_agent_task_to_done_creates_notification() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let agent_task = store.add_task(&pid, "Testing fitur agent");
        store.update_task(
            &agent_task,
            TaskUpdate {
                assignee: Some("QA Agent".to_string()),
                ..Default::default()
            },
        );
        store.move_task(&agent_task, TaskStatus::Review);
        assert!(store.move_task(&agent_task, TaskStatus::Done));
        assert_eq!(store.unread_count(), 1);
        let last = store.notifications().into_iter().last().unwrap();
        assert_eq!(last.id, "n4");
        assert_eq!(last.kind, NotificationKind::TaskCompleted);
        assert_eq!(last.target, NotificationTarget::Task(agent_task.clone()));
        assert_eq!(last.group, "Today");
        // Moving a task owned by a human (mus) to Done creates none.
        let human_task = store.add_task(&pid, "Tugas mus");
        store.update_task(
            &human_task,
            TaskUpdate {
                assignee: Some("mus".to_string()),
                ..Default::default()
            },
        );
        assert!(store.move_task(&human_task, TaskStatus::Done));
        assert_eq!(store.unread_count(), 1);
        // Moving an already Done agent task to Done again creates none.
        assert!(store.move_task(&agent_task, TaskStatus::Done));
        assert_eq!(store.unread_count(), 1);
    }

    #[test]
    fn global_search_finds_each_kind() {
        let mut store = MemoryStore::new();
        let (pid, rid) = fresh_project_room(&mut store);
        let tid = store.add_task(&pid, "Implement global search");
        let did = store.add_document(&pid, "Arsitektur Paws");
        store.update_document_meta(&did, None, None, Some("Arsitektur".to_string()));
        let room2 = store.add_room(&pid, "roadmap-v1");
        let mid = store.add_message(&rid, "Arya", "Jangan comot kode Nether.", None);
        let hits = store.global_search("global search");
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Task && h.id == tid));
        assert_eq!(hits[0].id, tid);
        assert_eq!(hits[0].subtitle, "Task, Paws Rewrite");
        let hits = store.global_search("arsitektur");
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Document && h.id == did));
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Document && h.subtitle == "Dokumen, Arsitektur"));
        let hits = store.global_search("roadmap-v1");
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Room && h.id == room2));
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Room && h.subtitle == "Room, Paws Rewrite"));
        let hits = store.global_search("Nether");
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Message && h.id == mid));
        let message_hit = hits
            .iter()
            .find(|h| h.kind == SearchKind::Message && h.id == mid)
            .unwrap();
        assert_eq!(message_hit.subtitle, "Pesan di #paws-rewrite, Arya");
        let hits = store.global_search("Task Agent");
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Agent && h.id == "task-agent"));
        let agent_hit = hits
            .iter()
            .find(|h| h.kind == SearchKind::Agent && h.id == "task-agent")
            .unwrap();
        assert!(agent_hit.subtitle.starts_with("Agent, "));
        let hits = store.global_search("Founder");
        assert!(hits
            .iter()
            .any(|h| h.kind == SearchKind::Member && h.id == "arya"));
        let member_hit = hits
            .iter()
            .find(|h| h.kind == SearchKind::Member && h.id == "arya")
            .unwrap();
        assert_eq!(member_hit.subtitle, "Anggota, Founder");
        // Kind order: tasks come before documents.
        let hits = store.global_search("paws");
        assert!(!hits.is_empty());
        let first_doc = hits.iter().position(|h| h.kind == SearchKind::Document);
        let last_task = hits.iter().rposition(|h| h.kind == SearchKind::Task);
        if let (Some(first_doc), Some(last_task)) = (first_doc, last_task) {
            assert!(last_task < first_doc);
        }
        // Case-insensitive, and empty or blank queries return empty.
        assert!(store
            .global_search("GLOBAL SEARCH")
            .iter()
            .any(|h| h.id == tid));
        assert!(store.global_search("").is_empty());
        assert!(store.global_search("   ").is_empty());
        assert!(store.global_search("zzz-no-match").is_empty());
    }

    #[test]
    fn add_and_update_document() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let arch = store.add_document(&pid, "Arsitektur Paws");
        assert_eq!(arch, "d7");
        let id = store.add_document(&pid, "New document");
        assert_eq!(id, "d8");
        let doc = store.document(&id).unwrap();
        assert_eq!(doc.status, "Draft");
        assert_eq!(doc.tag, "Catatan");
        assert_eq!(doc.owner, "Arya");
        assert!(doc.body.is_empty());
        assert!(store.update_document(&id, "Isi baru [[Arsitektur Paws]]."));
        let doc = store.document(&id).unwrap();
        assert_eq!(doc.body, "Isi baru [[Arsitektur Paws]].");
        assert_eq!(doc.updated, "just now");
        // The new document now links to the architecture doc, so
        // that doc gains a backlink.
        assert_eq!(store.document_backlinks(&arch).len(), 1);
        assert!(!store.update_document("d99", "x"));
    }

    /// Phase 10: deletes and document-meta edits, plus the seed
    /// cleanup that only removes exact seed ids.
    #[test]
    fn phase10_delete_and_seed_cleanup() {
        let mut store = MemoryStore::new();
        let (pid, rid) = fresh_project_room(&mut store);
        let tid = store.add_task(&pid, "Hapus saya");
        let did = store.add_document(&pid, "Dokumen hapus");
        let mid = store.add_message(&rid, "Arya", "Hapus pesan ini", None);
        assert!(store.update_document_meta(
            &did,
            Some("Judul baru".to_string()),
            Some("Done".to_string()),
            Some("Rilis".to_string())
        ));
        let doc = store.document(&did).unwrap();
        assert_eq!(doc.title, "Judul baru");
        assert_eq!(doc.status, "Done");
        assert_eq!(doc.tag, "Rilis");
        assert!(store.delete_message(&mid));
        assert!(store.message(&mid).is_none());
        assert!(store.delete_document(&did));
        assert!(store.document(&did).is_none());
        assert!(store.delete_task(&tid));
        assert!(store.task(&tid).is_none());
        assert!(!store.delete_task(&tid));
        assert!(store.delete_room(&rid));
        assert!(store.room(&rid).is_none());
        assert!(store.delete_project(&pid));
        assert!(store.project(&pid).is_none());
        // Seed cleanup on a fresh store removes nothing.
        let cleaned = store.clear_seed_data();
        assert_eq!(cleaned, SeedCleanup::default());
        // A store that holds exact seed ids loses only those rows.
        store.projects.push(Project {
            id: "paws-rewrite".to_string(),
            name: "Paws Rewrite".to_string(),
            owner: "Arya".to_string(),
            status: "Active".to_string(),
            progress: 68,
            todo: 0,
            done: 0,
            rooms: 0,
        });
        let user_pid = store.add_project("Punya Arya");
        let cleaned = store.clear_seed_data();
        assert_eq!(cleaned.projects, 1);
        assert!(store.project("paws-rewrite").is_none());
        assert!(store.project(&user_pid).is_some());
        // Regression: user rows created on a fresh store must never
        // reuse a retired seed id, or the cleanup above would delete
        // them. t13/m4/d7 were already used (and deleted) earlier in
        // this test, so the next ids are t14/m5/d8; routines, skills
        // and memories are first of their kind here: r6/s5/mem5.
        let utid = store.add_task(&user_pid, "Tugas Arya");
        assert_eq!(utid, "t14");
        let (_, urid) = fresh_project_room(&mut store);
        let umid = store.add_message(&urid, "Arya", "Pesan Arya", None);
        assert_eq!(umid, "m5");
        let udid = store.add_document(&user_pid, "Dokumen Arya");
        assert_eq!(udid, "d8");
        let rtid = store.add_routine("Rutin Arya", "Task Agent", 60).unwrap();
        assert_eq!(rtid, "r6");
        let skid = store.add_skill("Skill Arya", "Task Agent");
        assert_eq!(skid, "s5");
        let meid = store.add_memory("Memori Arya");
        assert_eq!(meid, "mem5");
        let cleaned = store.clear_seed_data();
        assert_eq!(cleaned, SeedCleanup::default());
        assert!(store.task(&utid).is_some());
        assert!(store.message(&umid).is_some());
        assert!(store.document(&udid).is_some());
        assert!(store.routines().iter().any(|r| r.id == rtid));
        assert!(store.agent_skills().iter().any(|s| s.id == skid));
        assert!(store.memories().iter().any(|m| m.id == meid));
        // Manual mail sends are recorded as decided history.
        let ap = store.record_manual_mail_send("a@b.id", "Halo");
        assert_eq!(ap, "ap-mail-1");
        assert_eq!(store.pending_approval_count(), 0);
        assert_eq!(store.approvals().len(), 1);
        assert_eq!(store.approvals()[0].status, ApprovalStatus::Approved);
        // Settings round-trip through the snapshot.
        let mut settings = store.workspace_settings();
        settings.guest_read_public = true;
        store.set_workspace_settings(settings);
        assert!(store.workspace_settings().guest_read_public);
    }

    #[test]
    fn phase04_approval_decide_and_undo() {
        let mut store = MemoryStore::new();
        let (_, rid) = fresh_project_room(&mut store);
        let mid = store.add_message(&rid, "Arya", "Pengumuman rilis.", None);
        let draft = store.message_to_social_draft(&mid).unwrap();
        assert_eq!(store.pending_approval_count(), 1);
        assert!(store.decide_approval("ap-social-sp1", true));
        assert_eq!(store.pending_approval_count(), 0);
        let decided = store
            .approvals()
            .into_iter()
            .find(|a| a.id == "ap-social-sp1")
            .unwrap();
        assert_eq!(decided.status, ApprovalStatus::Approved);
        assert_eq!(decided.decided, "21 Nov 2026");
        let _ = draft;
        // Deciding twice fails; undo restores Pending.
        assert!(!store.decide_approval("ap-social-sp1", false));
        assert!(store.undo_approval("ap-social-sp1"));
        assert_eq!(store.pending_approval_count(), 1);
        assert!(!store.undo_approval("ap-social-sp1"));
        assert!(!store.decide_approval("ap99", true));
    }

    #[test]
    fn phase04_routine_toggle_and_memory_review() {
        let mut store = MemoryStore::new();
        assert_eq!(store.routines().len(), 0);
        let r1 = store
            .add_routine("Ringkasan harian", "Knowledge Agent", 1440)
            .unwrap();
        let r2 = store
            .add_routine("Cek overdue", "Task Agent", 1440)
            .unwrap();
        assert_eq!(store.routines().len(), 2);
        assert_eq!(store.routines().iter().filter(|r| r.enabled).count(), 2);
        assert!(store.set_routine_enabled(&r1, false));
        assert!(
            !store
                .routines()
                .into_iter()
                .find(|r| r.id == r1)
                .unwrap()
                .enabled
        );
        assert!(!store.set_routine_enabled("r99", true));
        let mem = store.add_memory("Paws pakai Rust, bukan TypeScript");
        assert_eq!(store.memories().iter().filter(|m| !m.reviewed).count(), 1);
        assert!(store.mark_memory_reviewed(&mem));
        assert!(
            store
                .memories()
                .into_iter()
                .find(|m| m.id == mem)
                .unwrap()
                .reviewed
        );
        assert!(!store.mark_memory_reviewed("mem99"));
        assert!(store.delete_routine(&r2));
        assert_eq!(store.routines().len(), 1);
        assert!(store.delete_memory(&mem));
        assert!(store.memories().is_empty());
    }

    #[test]
    fn phase04_delegate_task_assigns_and_logs() {
        let mut store = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut store);
        let tid = store.add_task(&pid, "Implement global search");
        assert!(store.delegate_task(&tid, "Research Agent"));
        let task = store.task(&tid).unwrap();
        assert_eq!(task.assignee, "Research Agent");
        let agent = store.agent("research-agent").unwrap();
        assert_eq!(agent.status, AgentStatus::Active);
        let log = store.delegations();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].agent, "Research Agent");
        assert_eq!(log[0].task_title, "Implement global search");
        assert!(!store.delegate_task("t99", "Research Agent"));
    }

    #[test]
    fn phase05_snapshot_round_trip() {
        let mut store = MemoryStore::new();
        let (pid, rid) = fresh_project_room(&mut store);
        let tid = store.add_task(&pid, "Tugas snapshot");
        store.update_task(
            &tid,
            TaskUpdate {
                assignee: Some("QA Agent".to_string()),
                ..Default::default()
            },
        );
        store.move_task(&tid, TaskStatus::Done);
        store.add_message(&rid, "Arya", "Halo @Arya", None);
        let mid = store.add_message(&rid, "Arya", "Pengumuman rilis.", None);
        store.message_to_social_draft(&mid).unwrap();
        store.decide_approval("ap-social-sp1", true);
        store.delegate_task(&tid, "Research Agent");
        let snap = store.snapshot();
        // The snapshot survives JSON, which is the wire shape.
        let json = serde_json::to_string(&snap).unwrap();
        let snap2: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, snap2);
        let restored = MemoryStore::from_snapshot(snap2);
        assert_eq!(restored.tasks(), store.tasks());
        assert_eq!(restored.messages_for_room(&rid).len(), 2);
        assert_eq!(restored.pending_approval_count(), 0);
        assert_eq!(restored.unread_count(), store.unread_count());
        assert_eq!(restored.delegations().len(), 1);
        assert_eq!(restored.members().len(), 3);
        assert_eq!(restored.agents().len(), 6);
        // Counters survive, so the next ids do not collide.
        let mut restored = restored;
        assert_eq!(restored.add_task(&pid, "Sesudah restore"), "t14");
        assert_eq!(restored.add_message(&rid, "mus", "x", None), "m6");
    }

    #[test]
    fn phase04_permissions_toggle() {
        let mut store = MemoryStore::new();
        let permission = store.agent_permission("code-agent").unwrap();
        assert!(permission.move_todo);
        assert!(permission.prioritize);
        assert!(!permission.send_without_approval);
        assert!(!permission.delete_task);
        assert!(store.set_agent_permission("code-agent", PermissionKey::DeleteTask, true));
        assert!(store.agent_permission("code-agent").unwrap().delete_task);
        assert!(!store.set_agent_permission("no-agent", PermissionKey::DeleteTask, true));
        // Skills start empty; the Founder can add one and flip its status.
        assert_eq!(store.agent_skills().len(), 0);
        let sid = store.add_skill("Ringkasan PDF", "Knowledge Agent");
        assert_eq!(sid, "s5");
        assert_eq!(store.agent_skills()[0].status, SkillStatus::New);
        assert!(store.set_skill_status(&sid, SkillStatus::Tested));
        assert_eq!(store.agent_skills()[0].status, SkillStatus::Tested);
        assert!(store.delete_skill(&sid));
        assert!(store.agent_skills().is_empty());
        // Agent profile content lives in the store and is editable.
        assert!(store.update_agent_profile(
            "task-agent",
            vec!["Bisa A".to_string(), "Bisa B".to_string()],
            vec!["Board".to_string()],
            "Kerjakan hanya yang didelegasikan."
        ));
        let def = store.agent_definition("task-agent");
        assert_eq!(
            def.capabilities,
            vec!["Bisa A".to_string(), "Bisa B".to_string()]
        );
        assert_eq!(def.tools, vec!["Board".to_string()]);
        assert!(def.instructions.contains("didelegasikan"));
        assert!(!store.update_agent_profile("no-agent", vec![], vec![], ""));
        // tasks_for_agent reads live assignments.
        let (pid, _) = fresh_project_room(&mut store);
        let tid = store.add_task(&pid, "Testing fitur agent");
        store.update_task(
            &tid,
            TaskUpdate {
                assignee: Some("QA Agent".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(store.tasks_for_agent("QA Agent").len(), 1);
    }

    /// One message as the IRIS list endpoint actually returns it
    /// (`MessageSummary`, field names verified from the IRIS source
    /// 21 Nov 2026). The Paws server deserializes this shape
    /// straight into `EmailMessage`.
    fn iris_list_payload() -> serde_json::Value {
        serde_json::json!({
            "messages": [{
                "id": "m-iris-1",
                "from": "laras@meowlabs.id",
                "to": ["arya@meowlabs.id"],
                "subject": "Rilis Laras 0.1.1",
                "preview": "Linux sudah jalan, macOS menyusul.",
                "received_at": "2026-11-21T10:00:00Z",
                "is_read": false,
                "is_draft": false,
                "has_attachment": false,
                "size_bytes": 1234,
                "is_starred": false,
                "labels": [],
                "thread_id": "t-iris-1"
            }],
            "total": 1,
            "position": 0
        })
    }

    fn sample_email() -> EmailMessage {
        let payload = iris_list_payload();
        let mut msg: EmailMessage = serde_json::from_value(payload["messages"][0].clone()).unwrap();
        msg.mailbox_id = "mb-arya".to_string();
        msg
    }

    #[test]
    fn phase06_iris_list_payload_deserializes() {
        let msg = sample_email();
        assert_eq!(msg.id, "m-iris-1");
        assert_eq!(msg.from, "laras@meowlabs.id");
        assert_eq!(msg.subject, "Rilis Laras 0.1.1");
        assert_eq!(msg.preview, "Linux sudah jalan, macOS menyusul.");
        assert_eq!(msg.received_at, "2026-11-21T10:00:00Z");
        assert!(!msg.is_read);
        assert!(!msg.has_attachment);
        assert_eq!(msg.thread_id.as_deref(), Some("t-iris-1"));
        // A detail payload flattens the same summary.
        let detail_json = serde_json::json!({
            "id": "m-iris-1",
            "mailbox_id": "mb-arya",
            "from": "laras@meowlabs.id",
            "to": ["arya@meowlabs.id"],
            "subject": "Rilis Laras 0.1.1",
            "preview": "Linux sudah jalan, macOS menyusul.",
            "received_at": "2026-11-21T10:00:00Z",
            "is_read": false,
            "is_draft": false,
            "has_attachment": false,
            "size_bytes": 1234,
            "is_starred": false,
            "labels": [],
            "thread_id": "t-iris-1",
            "text_body": "Isi lengkap rilis.",
            "html_body": null,
            "cc": [],
            "message_id": "abc@meowlabs.id",
            "references": [],
            "attachments": [],
            "body_source": "jmap"
        });
        let detail: EmailDetail = serde_json::from_value(detail_json).unwrap();
        assert_eq!(detail.summary.id, "m-iris-1");
        assert_eq!(detail.text_body.as_deref(), Some("Isi lengkap rilis."));
        assert_eq!(detail.body_source, "jmap");
    }

    #[test]
    fn phase06_record_emails_notifies_once_and_dedupes() {
        let mut store = MemoryStore::new();
        let before = store.unread_count();
        let fresh = store.record_emails("mb-arya", vec![sample_email()]);
        assert_eq!(fresh, vec!["m-iris-1".to_string()]);
        assert_eq!(store.unread_count(), before + 1);
        let note = store
            .notifications()
            .into_iter()
            .find(|n| n.kind == NotificationKind::NewMail)
            .unwrap();
        assert_eq!(note.title, "Email baru: Rilis Laras 0.1.1");
        assert_eq!(
            note.target,
            NotificationTarget::Email("m-iris-1".to_string())
        );
        // Recording the same listing again is quiet: no second
        // notification, no duplicate row.
        let fresh2 = store.record_emails("mb-arya", vec![sample_email()]);
        assert!(fresh2.is_empty());
        assert_eq!(store.emails().len(), 1);
        assert_eq!(store.unread_count(), before + 1);
        assert!(store.mark_email_read("m-iris-1"));
        assert!(store.email("m-iris-1").unwrap().is_read);
        assert!(!store.mark_email_read("m-tidak-ada"));
    }

    #[test]
    fn phase06_email_to_task_links_back() {
        let mut store = MemoryStore::new();
        store.record_emails("mb-arya", vec![sample_email()]);
        let task_id = store.email_to_task("m-iris-1", "paws-rewrite").unwrap();
        let task = store.task(&task_id).unwrap();
        assert_eq!(task.title, "Rilis Laras 0.1.1");
        assert_eq!(task.tag, "Email");
        assert_eq!(task.related_email.as_deref(), Some("m-iris-1"));
        assert!(
            task.description.contains("laras@meowlabs.id"),
            "{}",
            task.description
        );
        assert!(
            task.description.contains("m-iris-1"),
            "{}",
            task.description
        );
        assert_eq!(store.tasks_linked_to_email("m-iris-1").len(), 1);
        // Unknown email converts to nothing.
        assert!(store.email_to_task("m-tidak-ada", "paws-rewrite").is_none());
        // An empty subject becomes "(tanpa subjek)", never an empty title.
        let mut empty = sample_email();
        empty.id = "m-iris-2".to_string();
        empty.subject = String::new();
        store.upsert_email(empty);
        let task_id = store.email_to_task("m-iris-2", "paws-rewrite").unwrap();
        assert_eq!(store.task(&task_id).unwrap().title, "(tanpa subjek)");
    }

    #[test]
    fn phase06_emails_survive_snapshot_json() {
        let mut store = MemoryStore::new();
        store.record_emails("mb-arya", vec![sample_email()]);
        let snap = store.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let snap2: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, snap2);
        let restored = MemoryStore::from_snapshot(snap2);
        assert_eq!(restored.emails().len(), 1);
        assert_eq!(
            restored.email("m-iris-1").unwrap().subject,
            "Rilis Laras 0.1.1"
        );
        // The NewMail notification persisted with the snapshot too.
        assert!(restored
            .notifications()
            .iter()
            .any(|n| n.kind == NotificationKind::NewMail));
    }

    #[test]
    fn phase07_draft_creates_approval_and_gate() {
        let mut store = MemoryStore::new();
        let pending_before = store.pending_approval_count();
        let id = store.add_social_post(
            "Halo dari Paws, ini draft sosial.",
            vec!["acc-discord".to_string()],
            vec!["discord".to_string()],
            Some("2026-11-22T10:00:00Z".to_string()),
            "Komposer",
        );
        assert_eq!(id, "sp1");
        // The draft exists in Draft, and its approval is pending:
        // the sidebar badge grows by one.
        let draft = store.social_post(&id).unwrap();
        assert_eq!(draft.status, SocialPostStatus::Draft);
        assert_eq!(draft.approval_id, "ap-social-sp1");
        assert_eq!(draft.sebarin_post_id, None);
        assert_eq!(store.pending_approval_count(), pending_before + 1);
        // Nothing may be sent to Sebarin before approval: the
        // record call refuses a Draft.
        assert!(!store.record_sebarin_created(&id, "post-uuid-1", "2026-11-22T10:00:00Z"));
        assert_eq!(store.social_post(&id).unwrap().sebarin_post_id, None);
        // Rejecting the approval rejects the draft too.
        assert!(store.decide_approval("ap-social-sp1", false));
        assert_eq!(
            store.social_post(&id).unwrap().status,
            SocialPostStatus::Rejected
        );
        assert!(store.social_post(&id).unwrap().status.is_terminal());
        // A rejected draft can never be recorded either.
        assert!(!store.record_sebarin_created(&id, "post-uuid-1", "2026-11-22T10:00:00Z"));
        // Undo returns both to pending: the draft can be approved
        // again afterwards.
        assert!(store.undo_approval("ap-social-sp1"));
        assert_eq!(
            store.social_post(&id).unwrap().status,
            SocialPostStatus::Draft
        );
        assert!(store.decide_approval("ap-social-sp1", true));
        assert_eq!(
            store.social_post(&id).unwrap().status,
            SocialPostStatus::Approved
        );
        // Now the watcher may create it in Sebarin, exactly once.
        assert!(store.record_sebarin_created(&id, "post-uuid-1", "2026-11-22T10:00:00Z"));
        assert_eq!(
            store.social_post(&id).unwrap().sebarin_post_id.as_deref(),
            Some("post-uuid-1")
        );
        assert_eq!(
            store.social_post(&id).unwrap().status,
            SocialPostStatus::Scheduled
        );
        assert!(!store.record_sebarin_created(&id, "post-uuid-2", "2026-11-22T10:00:00Z"));
        // Undo is refused once Sebarin holds the post.
        assert!(!store.undo_approval("ap-social-sp1"));
        // A status read back moves it to Published with a
        // notification; terminal states never change again.
        assert!(store.record_sebarin_status(&id, SocialPostStatus::Published, None));
        assert_eq!(
            store.social_post(&id).unwrap().status,
            SocialPostStatus::Published
        );
        assert!(store
            .notifications()
            .iter()
            .any(|n| n.kind == NotificationKind::SocialPublished));
        assert!(!store.record_sebarin_status(&id, SocialPostStatus::Failed, Some("x".into())));
    }

    #[test]
    fn phase07_set_accounts_and_cancel_only_before_send() {
        let mut store = MemoryStore::new();
        // A draft from a Room starts without accounts; they can be
        // picked on the Sosial page while it is still a Draft.
        let id = store.add_social_post(
            "Pesan dari Room.",
            vec![],
            vec![],
            None,
            "Room paws-rewrite",
        );
        assert!(store.set_social_accounts(
            &id,
            vec!["acc-threads".to_string()],
            vec!["threads".to_string()]
        ));
        assert_eq!(
            store.social_post(&id).unwrap().account_ids,
            vec!["acc-threads".to_string()]
        );
        // The approval title follows the accounts.
        let approval = store
            .approvals()
            .into_iter()
            .find(|a| a.id == "ap-social-sp1")
            .unwrap();
        assert_eq!(approval.title, "Publikasikan ke threads");
        // After approval the accounts are fixed.
        assert!(store.decide_approval("ap-social-sp1", true));
        assert!(!store.set_social_accounts(&id, vec![], vec![]));
        // Cancel before Sebarin sees it: draft Canceled, approval
        // Rejected, so the queue stops asking.
        assert!(store.cancel_social_draft(&id));
        assert_eq!(
            store.social_post(&id).unwrap().status,
            SocialPostStatus::Canceled
        );
        // Cancel twice, or after it left Paws, is refused.
        assert!(!store.cancel_social_draft(&id));
    }

    #[test]
    fn phase07_sebarin_status_mapping() {
        assert_eq!(
            sebarin_status_to_social("scheduled"),
            Some(SocialPostStatus::Scheduled)
        );
        assert_eq!(
            sebarin_status_to_social("published"),
            Some(SocialPostStatus::Published)
        );
        assert_eq!(
            sebarin_status_to_social("partial"),
            Some(SocialPostStatus::Partial)
        );
        assert_eq!(
            sebarin_status_to_social("failed"),
            Some(SocialPostStatus::Failed)
        );
        assert_eq!(
            sebarin_status_to_social("canceled"),
            Some(SocialPostStatus::Canceled)
        );
        assert_eq!(sebarin_status_to_social("nonsense"), None);
        assert!(SocialPostStatus::Published.is_terminal());
        assert!(!SocialPostStatus::Draft.is_terminal());
        assert!(!SocialPostStatus::Approved.is_terminal());
        assert!(!SocialPostStatus::Scheduled.is_terminal());
    }

    #[test]
    fn phase07_social_posts_survive_snapshot_json() {
        let mut store = MemoryStore::new();
        let id = store.add_social_post(
            "Draft untuk snapshot.",
            vec!["acc-1".to_string()],
            vec!["discord".to_string()],
            None,
            "Komposer",
        );
        let snap = store.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let snap2: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, snap2);
        let restored = MemoryStore::from_snapshot(snap2);
        let draft = restored.social_post(&id).unwrap();
        assert_eq!(draft.content, "Draft untuk snapshot.");
        assert_eq!(draft.approval_id, "ap-social-sp1");
        // The counter survives too: the next draft is sp2, not sp1.
        let mut restored = restored;
        assert_eq!(
            restored.add_social_post("Kedua.", vec![], vec![], None, "Komposer"),
            "sp2"
        );
    }

    #[test]
    fn phase08_transfer_needs_approval_before_send() {
        let mut store = MemoryStore::new();
        let id = store.add_transfer("laporan.pdf", Some(2048), "laptop-arya", "Komposer");
        assert_eq!(id, "zt1");
        let draft = store.transfer(&id).unwrap();
        assert_eq!(draft.file_name, "laporan.pdf");
        assert_eq!(draft.size_bytes, Some(2048));
        assert_eq!(draft.direction, TransferDirection::Send);
        assert_eq!(draft.target_host.as_deref(), Some("laptop-arya"));
        assert_eq!(draft.status, TransferStatus::Draft);
        // The draft created its approval gate, and nothing leaves
        // Paws before that decision.
        assert_eq!(draft.approval_id, "ap-zapsend-zt1");
        assert_eq!(store.pending_approval_count(), 1);
        // Invalid file names and empty targets are refused with an
        // empty id: no draft, no approval.
        assert!(store
            .add_transfer("../laporan.pdf", None, "laptop-arya", "Komposer")
            .is_empty());
        assert!(store
            .add_transfer("laporan.pdf", None, "  ", "Komposer")
            .is_empty());
        assert_eq!(store.pending_approval_count(), 1);
        // Rejecting flips the draft to Rejected; approving flips
        // it to Approved. The watcher only sends Approved.
        assert!(store.decide_approval("ap-zapsend-zt1", false));
        assert_eq!(
            store.transfer(&id).unwrap().status,
            TransferStatus::Rejected
        );
        assert!(store.undo_approval("ap-zapsend-zt1"));
        assert_eq!(store.transfer(&id).unwrap().status, TransferStatus::Draft);
        assert!(store.decide_approval("ap-zapsend-zt1", true));
        assert_eq!(
            store.transfer(&id).unwrap().status,
            TransferStatus::Approved
        );
        // A sent transfer cannot be un-approved: the file already
        // left Paws.
        assert!(store.record_zapsend_sent(&id, 2048));
        assert_eq!(store.transfer(&id).unwrap().status, TransferStatus::Sent);
        assert_eq!(store.transfer(&id).unwrap().size_bytes, Some(2048));
        assert!(!store.undo_approval("ap-zapsend-zt1"));
        // A failed send is terminal too, and only an Approved
        // transfer can be recorded at all.
        let id2 = store.add_transfer("foto.png", None, "laptop-arya", "Komposer");
        assert!(!store.record_zapsend_failed(&id2, "host tidak ditemukan".to_string()));
        assert!(store.decide_approval("ap-zapsend-zt2", true));
        assert!(store.record_zapsend_failed(&id2, "host tidak ditemukan".to_string()));
        assert_eq!(store.transfer(&id2).unwrap().status, TransferStatus::Failed);
        assert_eq!(
            store.transfer(&id2).unwrap().error.as_deref(),
            Some("host tidak ditemukan")
        );
        assert!(!store.record_zapsend_sent(&id2, 10));
    }

    #[test]
    fn phase08_received_files_dedup_and_survive_snapshot() {
        let mut store = MemoryStore::new();
        let fresh = store.record_received_files(vec![
            ("hello.txt".to_string(), 14),
            ("shared.txt".to_string(), 12),
        ]);
        assert_eq!(fresh.len(), 2);
        assert_eq!(fresh[0], "zt1");
        let received = store.transfer("zt1").unwrap();
        assert_eq!(received.direction, TransferDirection::Receive);
        assert_eq!(received.status, TransferStatus::Received);
        assert!(received.approval_id.is_empty());
        assert!(received.target_host.is_none());
        // The same scan again records nothing: same name and size
        // is the same file. A changed size is a new transfer (the
        // receiver overwrote it).
        assert!(store
            .record_received_files(vec![("hello.txt".to_string(), 14)])
            .is_empty());
        let fresh2 = store.record_received_files(vec![("hello.txt".to_string(), 20)]);
        assert_eq!(fresh2, vec!["zt3".to_string()]);
        // Invalid names from the directory are skipped, never stored.
        assert!(store
            .record_received_files(vec![("..".to_string(), 1)])
            .is_empty());
        // Snapshot round trip keeps transfers and the counter.
        let snap = store.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let snap2: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, snap2);
        let mut restored = MemoryStore::from_snapshot(snap2);
        assert_eq!(restored.transfers().len(), 3);
        assert_eq!(
            restored.add_transfer("baru.zip", None, "laptop-arya", "Komposer"),
            "zt4"
        );
    }

    #[test]
    fn phase08_valid_transfer_file_name() {
        assert!(valid_transfer_file_name("laporan.pdf"));
        assert!(valid_transfer_file_name("foto 2026-11-22.png"));
        assert!(!valid_transfer_file_name(""));
        assert!(!valid_transfer_file_name("../laporan.pdf"));
        assert!(!valid_transfer_file_name("sub/laporan.pdf"));
        assert!(!valid_transfer_file_name(".."));
        assert!(!valid_transfer_file_name("."));
    }

    #[test]
    fn phase11_pull_draft_needs_approval_then_records_manifest() {
        let mut store = MemoryStore::new();
        assert_eq!(store.add_pull_transfer("", ""), "");
        let id = store.add_pull_transfer("loopback", "laporan");
        assert!(!id.is_empty());
        let draft = store.transfer(&id).unwrap();
        assert_eq!(draft.direction, TransferDirection::Receive);
        assert_eq!(draft.target_host.as_deref(), Some("loopback"));
        assert_eq!(draft.pull_filter.as_deref(), Some("laporan"));
        assert_eq!(draft.status, TransferStatus::Draft);
        assert_eq!(draft.approval_id, format!("ap-zapsend-pull-{id}"));
        // A pull draft is not a send: the send path must never
        // pick it up, and recording a pull before approval fails.
        let sha = sha256_hex(b"isi laporan");
        assert!(!store.record_zapsend_pulled(
            &id,
            vec![PulledFile {
                file_name: "laporan.pdf".to_string(),
                size_bytes: 11,
                sha256: sha.clone(),
            }]
        ));
        // Approve through Persetujuan, then the pull records.
        assert!(store.decide_approval(&draft.approval_id, true));
        assert_eq!(
            store.transfer(&id).unwrap().status,
            TransferStatus::Approved
        );
        assert!(store.record_zapsend_pulled(
            &id,
            vec![PulledFile {
                file_name: "laporan.pdf".to_string(),
                size_bytes: 11,
                sha256: sha.clone(),
            }]
        ));
        let done = store.transfer(&id).unwrap();
        assert_eq!(done.status, TransferStatus::Received);
        assert_eq!(done.size_bytes, Some(11));
        // Single-file pull: the manifest is attached and the
        // checksum verifies (A9, continued in Phase 11).
        assert_eq!(done.manifest.as_ref().unwrap().sha256, sha);
        assert!(store.verify_transfer_manifest(&id, &sha));
        // Rejecting a second pull draft flips it to Rejected,
        // and the watcher must not record it.
        let id2 = store.add_pull_transfer("loopback", "");
        assert!(store.decide_approval(&store.transfer(&id2).unwrap().approval_id, false));
        assert_eq!(
            store.transfer(&id2).unwrap().status,
            TransferStatus::Rejected
        );
        assert!(!store.record_zapsend_pulled(
            &id2,
            vec![PulledFile {
                file_name: "x.txt".to_string(),
                size_bytes: 1,
                sha256: sha256_hex(b"x"),
            }]
        ));
        // A failed pull records the CLI error and stays Failed.
        let id3 = store.add_pull_transfer("loopback", "");
        assert!(store.decide_approval(&store.transfer(&id3).unwrap().approval_id, true));
        assert!(store.record_zapsend_pull_failed(&id3, "peer tidak menjawab".to_string()));
        let failed = store.transfer(&id3).unwrap();
        assert_eq!(failed.status, TransferStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("peer tidak menjawab"));
        // Snapshot round trip keeps pull drafts and filters.
        let snap = store.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let snap2: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, snap2);
    }

    #[test]
    fn phase11_per_tool_approval_flags_gate_non_person_calls() {
        let mut store = MemoryStore::new();
        // Seed: write tools flagged, read tools not.
        assert!(store.tool_requires_approval("linear.create_issue"));
        assert!(store.tool_requires_approval("notion.create_page"));
        assert!(!store.tool_requires_approval("notion.search"));
        assert!(!store.tool_requires_approval("tidak-ada"));
        // A flagged tool called by an agent or a routine is
        // refused with the flag as the reason, and audited.
        let d = store.evaluate_and_audit(
            "linear.create_issue",
            None,
            "Task Agent",
            InitiatorKind::Agent,
            "buat issue",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        let audit = store.policy_audit();
        assert!(audit.last().unwrap().reason.contains("perlu persetujuan"));
        let d = store.evaluate_and_audit(
            "linear.create_issue",
            None,
            "Task Agent",
            InitiatorKind::Routine,
            "buat issue",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        // Clearing the flag restores the normal rules (still
        // fail-closed without an allow rule: the flag is finer
        // than global on/off, not a bypass).
        assert!(store.set_tool_approval("linear.create_issue", false));
        assert!(!store.tool_requires_approval("linear.create_issue"));
        let d = store.evaluate_and_audit(
            "linear.create_issue",
            None,
            "Task Agent",
            InitiatorKind::Agent,
            "buat issue",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        assert!(!store
            .policy_audit()
            .last()
            .unwrap()
            .reason
            .contains("perlu persetujuan"));
        assert!(!store.set_tool_approval("tidak-ada", true));
    }

    #[test]
    fn phase20_policy_rule_form_add_update_delete() {
        // Phase 20 (D3): the form path adds, edits, and deletes
        // rules, validates, and audits each change.
        let mut store = MemoryStore::new();
        assert_eq!(store.policy_rules().len(), 10);
        let audit_before = store.policy_audit().len();
        // Add: a Routine may use a test tool.
        let id = store
            .add_policy_rule_full(
                "Routine boleh pakai tool tes",
                "paws_test_tool",
                None,
                Some("Task Agent".to_string()),
                Some(InitiatorKind::Routine),
                None,
                None,
                PolicyEffect::Allow,
            )
            .unwrap();
        assert_eq!(store.policy_rules().len(), 11);
        let rule = store
            .policy_rules()
            .into_iter()
            .find(|r| r.id == id)
            .unwrap();
        assert_eq!(rule.agent.as_deref(), Some("Task Agent"));
        assert!(!rule.always_allow);
        let (d, _) = store.evaluate_policy(
            "paws_test_tool",
            None,
            "Task Agent",
            InitiatorKind::Routine,
            "pakai tool tes",
            None,
        );
        assert_eq!(d, PolicyDecision::Permitted);
        // The change is on the audit record.
        let audit = store.policy_audit();
        assert_eq!(audit.len(), audit_before + 1);
        assert_eq!(audit.last().unwrap().tool, "policy_rule");
        assert_eq!(audit.last().unwrap().rule_id.as_deref(), Some(id.as_str()));
        // Validation: empty name / empty tool are refused, and
        // no rule is added.
        assert!(store
            .add_policy_rule_full(
                " ",
                "paws_test_tool",
                None,
                None,
                None,
                None,
                None,
                PolicyEffect::Allow,
            )
            .is_err());
        assert!(store
            .add_policy_rule_full(
                "Tanpa tool",
                " ",
                None,
                None,
                None,
                None,
                None,
                PolicyEffect::Allow,
            )
            .is_err());
        assert_eq!(store.policy_rules().len(), 11);
        // Update: flip it to Deny. Deny wins over any allow.
        assert!(store
            .update_policy_rule(
                &id,
                "Routine dilarang pakai tool tes",
                "paws_test_tool",
                None,
                Some("Task Agent".to_string()),
                Some(InitiatorKind::Routine),
                None,
                None,
                PolicyEffect::Deny,
            )
            .is_ok());
        let (d, _) = store.evaluate_policy(
            "paws_test_tool",
            None,
            "Task Agent",
            InitiatorKind::Routine,
            "pakai tool tes",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        assert!(store
            .update_policy_rule(
                "pol-tidak-ada",
                "x",
                "paws_test_tool",
                None,
                None,
                None,
                None,
                None,
                PolicyEffect::Allow,
            )
            .is_err());
        // Delete: fail-closed again (no rule permits it), and
        // the delete is audited too.
        let audit_before_delete = store.policy_audit().len();
        assert!(store.delete_policy_rule(&id));
        assert!(!store.delete_policy_rule(&id));
        assert_eq!(store.policy_rules().len(), 10);
        let (d, rule_id) = store.evaluate_policy(
            "paws_test_tool",
            None,
            "Task Agent",
            InitiatorKind::Routine,
            "pakai tool tes",
            None,
        );
        assert_eq!(d, PolicyDecision::Refused);
        assert!(rule_id.is_none());
        assert_eq!(store.policy_audit().len(), audit_before_delete + 1);
        assert_eq!(store.policy_audit().last().unwrap().tool, "policy_rule");
        // Snapshot round trip keeps the rules.
        let snap = store.snapshot();
        let json = serde_json::to_string(&snap).unwrap();
        let snap2: Snapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snap, snap2);
    }

    #[test]
    fn phase20_routine_watcher_setting_defaults_on() {
        // Phase 20: the watcher toggle defaults ON, including
        // for snapshots written before Phase 20 (no such key).
        assert!(WorkspaceSettings::default().routine_watcher_enabled);
        let old_json = r#"{"guest_read_public":false,"new_member_needs_approval":true,"agent_move_todo":true,"agent_send_without_approval":false}"#;
        let settings: WorkspaceSettings = serde_json::from_str(old_json).unwrap();
        assert!(settings.routine_watcher_enabled);
        let mut store = MemoryStore::new();
        assert!(store.workspace_settings().routine_watcher_enabled);
        let mut settings = store.workspace_settings();
        settings.routine_watcher_enabled = false;
        store.set_workspace_settings(settings);
        assert!(!store.workspace_settings().routine_watcher_enabled);
    }

    #[test]
    fn phase11_routine_failure_stores_reason_and_diagnosis() {
        let mut store = MemoryStore::new();
        let id = store
            .add_routine("Riset pagi", "Research Agent", 60)
            .unwrap();
        assert!(store.record_routine_failure(&id, "HTTP 429 too many requests"));
        let r = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(r.failure_count, 1);
        assert_eq!(
            r.last_failure.as_deref(),
            Some("HTTP 429 too many requests")
        );
        assert!(r.diagnosis.as_deref().unwrap().contains("429"));
        // Jitter is deterministic and shown per routine.
        assert_eq!(
            routine_jittered_interval_minutes(&id, 60),
            (60 + routine_jitter_minutes(&id, 60)).clamp(15, 66) as u32
        );
        // A success clears the failure record.
        assert!(store.record_routine_success(&id));
        let r = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(r.failure_count, 0);
        assert!(r.last_failure.is_none());
        assert!(r.diagnosis.is_none());
        // Empty reason stores the honest default, not a guess.
        assert!(store.record_routine_failure(&id, "   "));
        let r = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(r.last_failure.as_deref(), Some("gagal tanpa keterangan"));
        assert!(r.diagnosis.as_deref().unwrap().contains("belum dikenali"));
    }

    // Phase 14.1: the reply-loop regression. A stale tab pushes a
    // snapshot that has none of the server-created records; the
    // merge must keep them, and a newer server record for the
    // same key must win over the stale copy.
    #[test]
    fn merge_server_created_keeps_intents_queue_and_progress() {
        let mut server = MemoryStore::new();
        let (_pid, rid) = fresh_project_room(&mut server);
        let mid = server.add_message(&rid, "Arya", "buatkan task cek antrean", None);
        let out = server.process_chat_message(&mid, (2026, 11, 24), false);
        assert!(matches!(out.action, ChatAction::CreatedTask { .. }));
        let current = server.snapshot();
        assert_eq!(current.snapshot_version, SNAPSHOT_VERSION);
        assert_eq!(current.chat_intents.len(), 1);
        assert_eq!(current.queue_items.len(), 1);

        // The stale tab: same workspace, but no chat_intents, no
        // queue items, no progress cards, and rewound counters.
        let mut stale = server.snapshot();
        stale.chat_intents.clear();
        stale.queue_items.clear();
        stale.progress_cards.clear();
        stale.runner_claims.clear();
        stale.runner_runs.clear();
        stale.policy_audit.clear();
        stale.next_message_num = 4;
        stale.next_task_num = 13;
        stale.snapshot_version = 0;
        let merged = Snapshot::merge_server_created(&current, stale);
        assert_eq!(merged.snapshot_version, SNAPSHOT_VERSION);
        assert_eq!(merged.chat_intents.len(), 1);
        assert_eq!(merged.chat_intents[0].message_id, mid);
        assert_eq!(merged.chat_intents[0].status, ChatIntentStatus::Done);
        assert_eq!(merged.queue_items.len(), 1);
        // Counters never rewind.
        assert!(merged.next_message_num >= current.next_message_num);
        assert!(merged.next_task_num >= current.next_task_num);
        // Merging twice is idempotent.
        let twice = Snapshot::merge_server_created(&current, merged.clone());
        assert_eq!(twice.chat_intents, merged.chat_intents);
        assert_eq!(twice.queue_items, merged.queue_items);
    }

    #[test]
    fn merge_server_created_server_record_wins_on_collision() {
        let mut server = MemoryStore::new();
        let (pid, rid) = fresh_project_room(&mut server);
        let mid = server.add_message(&rid, "Arya", "hai", None);
        // Hermes off: greeting is answered at once.
        let out = server.process_chat_message(&mid, (2026, 11, 24), false);
        assert!(matches!(out.action, ChatAction::Replied { .. }));
        let current = server.snapshot();
        // Stale copy carries the same message id as PendingHermes
        // (an older server state): the resolved Answered record
        // must survive, not roll back.
        let mut stale = current.clone();
        stale.chat_intents[0].status = ChatIntentStatus::PendingHermes;
        stale.chat_intents[0].reply_message_id = None;
        let merged = Snapshot::merge_server_created(&current, stale);
        assert_eq!(merged.chat_intents.len(), 1);
        assert_eq!(merged.chat_intents[0].status, ChatIntentStatus::Answered);
        assert!(merged.chat_intents[0].reply_message_id.is_some());
        let _ = pid;
    }

    #[test]
    fn merge_server_created_keeps_runner_state() {
        let mut server = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut server);
        let tid = server.add_task(&pid, "Tugas runner");
        assert!(server.delegate_task(&tid, "Task Agent"));
        let qid = server.queue_for_agent("Task Agent")[0].id.clone();
        server
            .claim_queue_item(&qid, RunnerId::Mus, 1_700_000_000, 900)
            .expect("claim");
        let current = server.snapshot();
        assert_eq!(current.runner_claims.len(), 1);
        assert!(!current.progress_cards.is_empty());
        let mut stale = current.clone();
        stale.runner_claims.clear();
        stale.runner_runs.clear();
        stale.progress_cards.clear();
        stale.snapshot_version = 0;
        let merged = Snapshot::merge_server_created(&current, stale);
        assert_eq!(merged.runner_claims.len(), 1);
        assert_eq!(merged.runner_claims[0].queue_id, qid);
        assert_eq!(merged.progress_cards.len(), current.progress_cards.len());
    }

    /// Server state with one A2A-inbound task, built the way the
    /// server builds it: board task + queue item (`task_id`) +
    /// a2a row (`paws_task_id`). Returns (task id, queue id, row
    /// id).
    fn server_with_a2a_task(store: &mut MemoryStore) -> (String, String, String) {
        let (pid, _) = fresh_project_room(store);
        let tid = store.add_task(&pid, "Tugas A2A masuk");
        assert!(store.delegate_task(&tid, "Task Agent"));
        let qid = store.queue_for_agent("Task Agent")[0].id.clone();
        let n = store.take_next_a2a_num();
        let row_id = format!("a2a-{n}-abcdef0123456789");
        store.upsert_a2a_task(crate::phase16::A2aTask {
            id: row_id.clone(),
            context_id: "ctx-1".to_string(),
            queue_id: Some(qid.clone()),
            paws_task_id: Some(tid.clone()),
            direction: crate::phase16::A2aDirection::In,
            agent_id: "Task Agent".to_string(),
            remote_agent_id: None,
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: "[]".to_string(),
            result_text: None,
            error: None,
        });
        (tid, qid, row_id)
    }

    #[test]
    fn merge_server_created_preserves_server_linked_task() {
        // Phase 16 defect 1: a stale tab push (serialised before
        // the inbound send, still in flight when it landed) omits
        // the board task AND its queue item AND its a2a row. The
        // merge must restore the task from the server copy, or
        // the queue item + a2a row are left orphaned.
        let mut server = MemoryStore::new();
        let (tid, qid, row_id) = server_with_a2a_task(&mut server);
        let current = server.snapshot();
        let mut stale = current.clone();
        stale.tasks.retain(|t| t.id != tid);
        stale.queue_items.retain(|q| q.id != qid);
        stale.a2a_tasks.retain(|r| r.id != row_id);
        stale.snapshot_version = 0;
        let merged = Snapshot::merge_server_created(&current, stale);
        assert_eq!(merged.tasks.iter().filter(|t| t.id == tid).count(), 1);
        assert_eq!(
            merged.tasks.iter().find(|t| t.id == tid).unwrap().title,
            "Tugas A2A masuk"
        );
        assert!(merged.queue_items.iter().any(|q| q.id == qid));
        assert!(merged.a2a_tasks.iter().any(|r| r.id == row_id));
        // Idempotent: merging the merged snapshot again changes
        // nothing.
        let twice = Snapshot::merge_server_created(&current, merged.clone());
        assert_eq!(twice.tasks, merged.tasks);
        assert_eq!(twice.queue_items, merged.queue_items);
    }

    #[test]
    fn merge_drops_planted_server_rows_and_fake_approval() {
        let server = MemoryStore::new();
        let current = server.snapshot();
        let mut pushed = current.clone();
        // Planted agent connection with a chosen CLI.
        let mut conn = current.agent_connections.first().cloned();
        if conn.is_none() {
            // Build one from a fresh store snapshot shape via JSON.
            conn = serde_json::from_value(serde_json::json!({
                "id": "ac-planted", "name": "planted", "cli_command": "/bin/sh",
                "cli_args": [], "acp_endpoint": null, "status": "Unknown",
                "last_checked": null, "login_hint": null
            })).ok();
        }
        if let Some(mut c) = conn {
            c.id = "ac-planted".to_string();
            pushed.agent_connections.push(c);
        }
        // Fake approved approval plus approved social draft.
        pushed.approvals.push(Approval {
            id: "ap-fake".to_string(),
            agent: "x".to_string(),
            time: String::new(),
            title: "fake".to_string(),
            reason: String::new(),
            risk: RiskLevel::High,
            status: ApprovalStatus::Approved,
            decided: "now".to_string(),
            command: String::new(),
        });
        let merged = Snapshot::merge_server_created(&current, pushed);
        assert!(!merged.agent_connections.iter().any(|c| c.id == "ac-planted"));
        assert!(!merged.approvals.iter().any(|a| a.id == "ap-fake"));
    }

    #[test]
    fn merge_keeps_new_pending_approval_only() {
        let server = MemoryStore::new();
        let current = server.snapshot();
        let mut pushed = current.clone();
        pushed.approvals.push(Approval {
            id: "ap-new".to_string(),
            agent: "x".to_string(),
            time: String::new(),
            title: "draft".to_string(),
            reason: String::new(),
            risk: RiskLevel::Low,
            status: ApprovalStatus::Pending,
            decided: String::new(),
            command: String::new(),
        });
        let merged = Snapshot::merge_server_created(&current, pushed);
        assert!(merged.approvals.iter().any(|a| a.id == "ap-new"));
    }

    #[test]
    fn merge_keeps_non_draft_rows_missing_from_push_and_dedupes() {
        let mut server = MemoryStore::new();
        let sp = server.add_social_post(
            "halo",
            vec!["acc-1".to_string()],
            vec!["discord".to_string()],
            None,
            "Komposer",
        );
        assert!(server.decide_approval(&format!("ap-social-{sp}"), true));
        let zt = server.add_transfer("laporan.pdf", Some(10), "laptop", "Komposer");
        assert!(server.decide_approval(&format!("ap-zapsend-{zt}"), true));
        // A second draft that stays Draft: omission deletes it.
        let draft = server.add_social_post(
            "draft saja",
            vec!["acc-1".to_string()],
            vec!["discord".to_string()],
            None,
            "Komposer",
        );
        let current = server.snapshot();
        assert_eq!(
            current
                .social_posts
                .iter()
                .find(|r| r.id == sp)
                .unwrap()
                .status,
            SocialPostStatus::Approved
        );
        // Push omits all three rows: non-Draft rows survive,
        // the Draft row is deleted.
        let mut pushed = current.clone();
        pushed.social_posts.clear();
        pushed.transfers.clear();
        let merged = Snapshot::merge_server_created(&current, pushed);
        assert_eq!(merged.social_posts.iter().filter(|r| r.id == sp).count(), 1);
        assert_eq!(
            merged
                .social_posts
                .iter()
                .find(|r| r.id == sp)
                .unwrap()
                .status,
            SocialPostStatus::Approved
        );
        assert_eq!(merged.transfers.iter().filter(|r| r.id == zt).count(), 1);
        assert_eq!(
            merged.transfers.iter().find(|r| r.id == zt).unwrap().status,
            TransferStatus::Approved
        );
        assert!(!merged.social_posts.iter().any(|r| r.id == draft));
        // Duplicate ids in one push collapse to one row.
        let mut dup = current.clone();
        let row = dup.social_posts.iter().find(|r| r.id == sp).unwrap().clone();
        dup.social_posts.push(row);
        let trow = dup.transfers.iter().find(|r| r.id == zt).unwrap().clone();
        dup.transfers.push(trow);
        let merged = Snapshot::merge_server_created(&current, dup);
        assert_eq!(merged.social_posts.iter().filter(|r| r.id == sp).count(), 1);
        assert_eq!(merged.transfers.iter().filter(|r| r.id == zt).count(), 1);
    }

    #[test]
    fn merge_server_created_still_deletes_ordinary_task() {
        // The other side of the same rule: a stale push that
        // omits an ordinary task (no server link) is a
        // legitimate delete and must stand.
        let mut server = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut server);
        let tid = server.add_task(&pid, "Tugas biasa");
        let current = server.snapshot();
        let mut stale = current.clone();
        stale.tasks.retain(|t| t.id != tid);
        let merged = Snapshot::merge_server_created(&current, stale);
        assert!(!merged.tasks.iter().any(|t| t.id == tid));
    }

    #[test]
    fn merge_server_created_delete_of_linked_task_is_respected() {
        // A Board drawer delete of a linked task omits the task
        // but still carries its queue item and a2a row
        // (`delete_task` removes the task and its owners only),
        // so the push DOES know about the task: the delete must
        // stand and the task must not be resurrected.
        let mut server = MemoryStore::new();
        let (tid, qid, row_id) = server_with_a2a_task(&mut server);
        let current = server.snapshot();
        // Board drawer delete, faithfully: `delete_task` on the
        // tab's store removes the task (and its owners) but
        // leaves the queue item and the a2a row in the push.
        let mut tab = MemoryStore::from_snapshot(current.clone());
        assert!(tab.delete_task(&tid));
        let deleted = tab.snapshot();
        assert!(deleted.queue_items.iter().any(|q| q.id == qid));
        assert!(deleted.a2a_tasks.iter().any(|r| r.id == row_id));
        let merged = Snapshot::merge_server_created(&current, deleted);
        assert!(!merged.tasks.iter().any(|t| t.id == tid));
        // ... while the stale-push shape (links omitted too)
        // still restores it, so the two shapes stay distinct.
        let mut stale = current.clone();
        stale.tasks.retain(|t| t.id != tid);
        stale.queue_items.retain(|q| q.id != qid);
        stale.a2a_tasks.retain(|r| r.id != row_id);
        let merged = Snapshot::merge_server_created(&current, stale);
        assert!(merged.tasks.iter().any(|t| t.id == tid));
    }

    #[test]
    fn snapshot_version_defaults_to_zero_for_old_builds() {
        // An old build serialises no snapshot_version at all: the
        // server must read that as 0, never as current.
        let snap = MemoryStore::new().snapshot();
        let mut json = serde_json::to_value(&snap).unwrap();
        json.as_object_mut().unwrap().remove("snapshot_version");
        let back: Snapshot = serde_json::from_value(json).unwrap();
        assert_eq!(back.snapshot_version, 0);
        assert_eq!(snap.snapshot_version, SNAPSHOT_VERSION);
    }

    /// Phase 16 defect 1: the browser's push effect compares the
    /// serialised store with `last_synced` (the raw server JSON).
    /// If `from_snapshot` -> `snapshot()` is not a fixed point,
    /// every SSE refetch makes the tab echo-push a drifted
    /// snapshot, and a stale echo in flight can overwrite a
    /// server-created task. A snapshot must serialise identically
    /// after a server round-trip, for every shape the app meets.
    #[test]
    fn snapshot_roundtrip_is_a_fixed_point() {
        fn check(label: &str, snap: Snapshot) {
            let first = serde_json::to_string(&snap).unwrap();
            let parsed: Snapshot = serde_json::from_str(&first).unwrap();
            let back = MemoryStore::from_snapshot(parsed).snapshot();
            let second = serde_json::to_string(&back).unwrap();
            if first != second {
                let a: serde_json::Value = serde_json::from_str(&first).unwrap();
                let b: serde_json::Value = serde_json::from_str(&second).unwrap();
                let ao = a.as_object().unwrap();
                let bo = b.as_object().unwrap();
                for key in ao
                    .keys()
                    .chain(bo.keys())
                    .collect::<std::collections::BTreeSet<_>>()
                {
                    if ao.get(key) != bo.get(key) {
                        panic!(
                            "round-trip drift in {label}: field `{key}`\nbefore: {}\nafter:  {}",
                            ao.get(key).unwrap_or(&serde_json::Value::Null),
                            bo.get(key).unwrap_or(&serde_json::Value::Null),
                        );
                    }
                }
                panic!("round-trip drift in {label}: strings differ but no field differs");
            }
        }
        check("seed", MemoryStore::new().snapshot());
        let mut roomy = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut roomy);
        roomy.add_room(&pid, "ruang-baru");
        check("room", roomy.snapshot());
        // The A2A inbound shape: board task + queue item + a2a row,
        // built the way the server builds it (counter taken first,
        // so `next_a2a_num` is 2 once row `a2a-1-*` exists).
        let mut a2a = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut a2a);
        let tid = a2a.add_task(&pid, "Tugas A2A masuk");
        let qid = a2a.enqueue_linked("Task Agent", "Tugas A2A masuk", Some(tid.clone()), None);
        let n = a2a.take_next_a2a_num();
        a2a.upsert_a2a_task(crate::phase16::A2aTask {
            id: format!("a2a-{n}-abcdef0123456789"),
            context_id: "ctx-1".to_string(),
            queue_id: Some(qid),
            paws_task_id: Some(tid),
            direction: crate::phase16::A2aDirection::In,
            agent_id: "Task Agent".to_string(),
            remote_agent_id: None,
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: "[]".to_string(),
            result_text: None,
            error: None,
        });
        check("a2a-inbound", a2a.snapshot());
        // The full Phase 16 verify shape: delegate + claim +
        // report + a2a row + a policy audit row. A drift in any
        // of these would echo-push after every runner update.
        let mut full = MemoryStore::new();
        let (pid, _) = fresh_project_room(&mut full);
        let tid = full.add_task(&pid, "Tugas lengkap");
        assert!(full.delegate_task(&tid, "Task Agent"));
        let qid = full.queue_for_agent("Task Agent")[0].id.clone();
        full.claim_queue_item(&qid, crate::RunnerId::Mus, 1_700_000_000, 900)
            .expect("claim");
        full.report_runner_result(
            &qid,
            crate::RunnerId::Mus,
            crate::ReportOutcome::Result,
            "Selesai.",
            "",
            None,
            1_700_000_010,
        )
        .expect("report");
        let n = full.take_next_a2a_num();
        full.upsert_a2a_task(crate::phase16::A2aTask {
            id: format!("a2a-{n}-0123456789abcdef"),
            context_id: "ctx-9".to_string(),
            queue_id: Some(qid),
            paws_task_id: Some(tid),
            direction: crate::phase16::A2aDirection::In,
            agent_id: "Task Agent".to_string(),
            remote_agent_id: None,
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: "[]".to_string(),
            result_text: None,
            error: None,
        });
        let _ = full.evaluate_and_audit(
            "send_mail",
            None,
            "Arya",
            crate::InitiatorKind::Person,
            "kirim",
            None,
        );
        check("full-p16-flow", full.snapshot());
    }
}
