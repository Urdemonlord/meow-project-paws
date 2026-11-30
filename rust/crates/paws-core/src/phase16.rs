//! Phase 16: A2A (Agent-to-Agent) protocol types, store rows, and
//! state derivation.
//!
//! The protocol types follow A2A 1.0.0 (`spec/a2a.proto`, ProtoJSON,
//! camelCase in JSON) as harvested in
//! `~/workspace/paws/docs/PHASE16-SPEC-NOTES.md`. The store rows
//! (`A2aTask`, `RemoteAgent`) are Paws-side records: one row per
//! A2A task (inbound from an external client, or outbound to a
//! remote agent) and one row per remote agent added from Settings.
//!
//! State is DERIVED on read (`derive_status` / `build_task`), never
//! stored as the live state: the stored `A2aTask.state` string is
//! only an override for rows with no live queue item to derive
//! from (`"rejected"` for policy-refused inbound tasks, `"failed"`
//! for a follow-up whose Persetujuan was rejected, `"canceled"`
//! mirrors a cancelled queue item). A re-queue clears the override
//! (see `set_a2a_task_state` callers in the server).
//!
//! Name collisions: this module is deliberately NOT glob
//! re-exported from the crate root. `Task`, `Message`, `Part`,
//! `Artifact`, `TaskStatus`, and `AgentSkill` already exist there
//! with different shapes, so server code uses the qualified path
//! `paws_core::phase16::{...}` for the protocol types.

use serde::{Deserialize, Serialize};

use crate::{
    ApprovalStatus, MemoryStore, QueueStatus, RunnerId, Snapshot, TaskStatus as CoreTaskStatus,
    WorkspaceStore,
};

/// Stored-state overrides on `A2aTask.state`. Empty string means
/// "live": derive from the queue item / run / approval.
pub const A2A_STATE_REJECTED: &str = "rejected";
pub const A2A_STATE_FAILED: &str = "failed";
pub const A2A_STATE_CANCELED: &str = "canceled";
pub const A2A_STATE_INPUT_REQUIRED: &str = "input-required";

/// A2A `TaskState` enum (§4.1.3). Serializes to the exact
/// `TASK_STATE_*` strings; anything else is rejected on parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    #[serde(rename = "TASK_STATE_UNSPECIFIED")]
    Unspecified,
    #[serde(rename = "TASK_STATE_SUBMITTED")]
    Submitted,
    #[serde(rename = "TASK_STATE_WORKING")]
    Working,
    #[serde(rename = "TASK_STATE_COMPLETED")]
    Completed,
    #[serde(rename = "TASK_STATE_FAILED")]
    Failed,
    #[serde(rename = "TASK_STATE_CANCELED")]
    Canceled,
    #[serde(rename = "TASK_STATE_INPUT_REQUIRED")]
    InputRequired,
    #[serde(rename = "TASK_STATE_REJECTED")]
    Rejected,
    #[serde(rename = "TASK_STATE_AUTH_REQUIRED")]
    AuthRequired,
}

impl TaskState {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "TASK_STATE_UNSPECIFIED" => Some(TaskState::Unspecified),
            "TASK_STATE_SUBMITTED" => Some(TaskState::Submitted),
            "TASK_STATE_WORKING" => Some(TaskState::Working),
            "TASK_STATE_COMPLETED" => Some(TaskState::Completed),
            "TASK_STATE_FAILED" => Some(TaskState::Failed),
            "TASK_STATE_CANCELED" => Some(TaskState::Canceled),
            "TASK_STATE_INPUT_REQUIRED" => Some(TaskState::InputRequired),
            "TASK_STATE_REJECTED" => Some(TaskState::Rejected),
            "TASK_STATE_AUTH_REQUIRED" => Some(TaskState::AuthRequired),
            _ => None,
        }
    }

    /// Terminal states end a stream; interrupted states pause it
    /// waiting for the other side (spec §4, StreamResponse).
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            TaskState::Completed | TaskState::Failed | TaskState::Canceled | TaskState::Rejected
        )
    }

    pub fn is_interrupted(self) -> bool {
        matches!(self, TaskState::InputRequired | TaskState::AuthRequired)
    }
}

/// A2A `TaskStatus` (§4): the state plus an optional agent message
/// (error text, or the approval question) and an optional
/// ISO 8601 UTC timestamp. Not the board `TaskStatus`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskStatus {
    pub state: TaskState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

/// A2A `Message` (§4): `messageId` + `role` required, `parts` ≥ 1.
/// Not the Room `Message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    #[serde(rename = "messageId")]
    pub message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "contextId")]
    pub context_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "taskId")]
    pub task_id: Option<String>,
    pub role: String,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

impl Message {
    pub fn text_message(message_id: &str, role: &str, text: &str) -> Self {
        Self {
            message_id: message_id.to_string(),
            context_id: None,
            task_id: None,
            role: role.to_string(),
            parts: vec![Part {
                text: Some(text.to_string()),
                raw: None,
                url: None,
                data: None,
                metadata: None,
                filename: None,
                media_type: None,
            }],
            metadata: None,
        }
    }

    /// The concatenated text of all text parts, or `None` when
    /// the message has no text part.
    pub fn text(&self) -> Option<String> {
        let mut out = String::new();
        for part in &self.parts {
            if let Some(text) = &part.text {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(text);
            }
        }
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }
}

/// A2A `Part` (§4): exactly ONE of `text` / `raw` (base64) / `url`
/// / `data` must be set. The server validates this on input;
/// serde alone cannot enforce "exactly one".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "mediaType")]
    pub media_type: Option<String>,
}

impl Part {
    pub fn text(text: &str) -> Self {
        Self {
            text: Some(text.to_string()),
            raw: None,
            url: None,
            data: None,
            metadata: None,
            filename: None,
            media_type: None,
        }
    }
}

/// A2A `Artifact` (§4): `artifactId` + `parts` (≥ 1) required.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    #[serde(rename = "artifactId")]
    pub artifact_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// A2A `Task` (§4): server-generated id, status, optional
/// artifacts / history / metadata. Not the board `Task`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "contextId")]
    pub context_id: Option<String>,
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<Artifact>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<Message>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// A2A `TaskStatusUpdateEvent` (§4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskStatusUpdateEvent {
    #[serde(rename = "taskId")]
    pub task_id: String,
    #[serde(rename = "contextId")]
    pub context_id: String,
    pub status: TaskStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// A2A `TaskArtifactUpdateEvent` (§4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskArtifactUpdateEvent {
    #[serde(rename = "taskId")]
    pub task_id: String,
    #[serde(rename = "contextId")]
    pub context_id: String,
    pub artifact: Artifact,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub append: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "lastChunk")]
    pub last_chunk: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// A2A `StreamResponse` (§4): exactly ONE of `task` / `message` /
/// `statusUpdate` / `artifactUpdate`. Paws always opens a stream
/// with a task (we always create tasks, never bare messages).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "statusUpdate"
    )]
    pub status_update: Option<TaskStatusUpdateEvent>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "artifactUpdate"
    )]
    pub artifact_update: Option<TaskArtifactUpdateEvent>,
}

/// A2A `SendMessageConfiguration` (§4).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessageConfiguration {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "acceptedOutputModes"
    )]
    pub accepted_output_modes: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "historyLength"
    )]
    pub history_length: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "returnImmediately"
    )]
    pub return_immediately: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "taskPushNotificationConfig"
    )]
    pub task_push_notification_config: Option<serde_json::Value>,
}

impl SendMessageConfiguration {
    pub fn return_immediately(&self) -> bool {
        self.return_immediately.unwrap_or(false)
    }
}

/// A2A `SendMessageRequest` (§4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessageRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
    pub message: Message,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration: Option<SendMessageConfiguration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// A2A `SendMessageResponse` (§4): exactly ONE of `task` / `message`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessageResponse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Message>,
}

/// A2A `AgentInterface` (§4.4.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInterface {
    pub url: String,
    #[serde(rename = "protocolBinding")]
    pub protocol_binding: String,
    #[serde(rename = "protocolVersion")]
    pub protocol_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tenant: Option<String>,
}

/// A2A `AgentCapabilities` (§4.4.1).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streaming: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "pushNotifications"
    )]
    pub push_notifications: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "extendedAgentCard"
    )]
    pub extended_agent_card: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<serde_json::Value>>,
}

/// A2A `AgentSkill` (§4.4.1): `id`, `name`, `description`, `tags`
/// required. Not the learned-skill `AgentSkill` in the crate root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub examples: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "inputModes"
    )]
    pub input_modes: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "outputModes"
    )]
    pub output_modes: Option<Vec<String>>,
}

/// A2A `AgentProvider` (§4.4.1): both fields required when present.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentProvider {
    pub organization: String,
    pub url: String,
}

/// The one security scheme Paws offers: HTTP Bearer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpAuthSecurityScheme {
    pub scheme: String,
}

/// A2A `SecurityScheme` (one-of; Paws only uses the HTTP auth arm).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityScheme {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "httpAuthSecurityScheme"
    )]
    pub http_auth_security_scheme: Option<HttpAuthSecurityScheme>,
}

/// A2A `AgentCard` (§4.4.1).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCard {
    pub name: String,
    pub description: String,
    #[serde(rename = "supportedInterfaces")]
    pub supported_interfaces: Vec<AgentInterface>,
    pub version: String,
    pub capabilities: AgentCapabilities,
    #[serde(rename = "defaultInputModes")]
    pub default_input_modes: Vec<String>,
    #[serde(rename = "defaultOutputModes")]
    pub default_output_modes: Vec<String>,
    pub skills: Vec<AgentSkill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<AgentProvider>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "documentationUrl"
    )]
    pub documentation_url: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "securitySchemes"
    )]
    pub security_schemes: Option<std::collections::HashMap<String, SecurityScheme>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "securityRequirements"
    )]
    pub security_requirements: Option<Vec<std::collections::HashMap<String, Vec<String>>>>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "iconUrl")]
    pub icon_url: Option<String>,
}

/// Build the one Paws agent card: 6 skills (one per specialist
/// agent, `id` = agent id, `name` / `description` / `tags` from the
/// seed; tags are the agent's three responsibilities) and 12
/// supported interfaces (6 agents x JSONRPC at `{origin}/a2a/rpc`
/// + HTTP+JSON at `{origin}/`, each with `tenant` = agent id).
/// First entry (preferred): JSONRPC task-agent.
pub fn paws_agent_card(origin: &str) -> AgentCard {
    let origin = origin.trim_end_matches('/');
    let mut skills = Vec::new();
    let mut interfaces = Vec::new();
    for agent in crate::seed::AGENTS {
        skills.push(AgentSkill {
            id: agent.id.to_string(),
            name: agent.name.to_string(),
            description: agent.specialty.to_string(),
            tags: agent
                .responsibilities
                .iter()
                .map(|r| r.to_string())
                .collect(),
            examples: None,
            input_modes: None,
            output_modes: None,
        });
        interfaces.push(AgentInterface {
            url: format!("{origin}/a2a/rpc"),
            protocol_binding: "JSONRPC".to_string(),
            protocol_version: "1.0".to_string(),
            tenant: Some(agent.id.to_string()),
        });
        interfaces.push(AgentInterface {
            url: format!("{origin}/"),
            protocol_binding: "HTTP+JSON".to_string(),
            protocol_version: "1.0".to_string(),
            tenant: Some(agent.id.to_string()),
        });
    }
    let mut schemes = std::collections::HashMap::new();
    schemes.insert(
        "a2aBearer".to_string(),
        SecurityScheme {
            http_auth_security_scheme: Some(HttpAuthSecurityScheme {
                scheme: "Bearer".to_string(),
            }),
        },
    );
    let mut requirement = std::collections::HashMap::new();
    requirement.insert("a2aBearer".to_string(), Vec::new());
    AgentCard {
        name: "Paws".to_string(),
        description: "Paws: tempat kerja bersama untuk manusia dan berbagai agent AI.".to_string(),
        supported_interfaces: interfaces,
        version: "0.1.0".to_string(),
        capabilities: AgentCapabilities {
            streaming: Some(true),
            push_notifications: Some(false),
            extended_agent_card: Some(false),
            extensions: None,
        },
        default_input_modes: vec!["text/plain".to_string()],
        default_output_modes: vec!["text/plain".to_string()],
        skills,
        provider: Some(AgentProvider {
            organization: "Meow Labs".to_string(),
            url: "https://meowlabs.id".to_string(),
        }),
        documentation_url: None,
        security_schemes: Some(schemes),
        security_requirements: Some(vec![requirement]),
        icon_url: None,
    }
}

// ---------------------------------------------------------------- store rows

/// Which way an A2A task flows: `In` = an external client sent it
/// to Paws; `Out` = Paws delegated it to a remote agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum A2aDirection {
    In,
    Out,
}

/// One A2A task row in the store. `id` is the A2A task id
/// (`a2a-<n>-<16 hex>`). `state` is a stored override only (see the
/// module docs): `""` means derive the live state; `"rejected"`,
/// `"failed"`, `"canceled"`, `"input-required"` pin it. `history_json`
/// is the JSON array of protocol `Message`s for this task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct A2aTask {
    pub id: String,
    pub context_id: String,
    #[serde(default)]
    pub queue_id: Option<String>,
    #[serde(default)]
    pub paws_task_id: Option<String>,
    pub direction: A2aDirection,
    pub agent_id: String,
    #[serde(default)]
    pub remote_agent_id: Option<String>,
    #[serde(default)]
    pub remote_task_id: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub approval_id: Option<String>,
    #[serde(default)]
    pub history_json: String,
    /// Remote result / error text, when the client watcher stored
    /// one (v1: the watcher reports through the runner report
    /// instead, so this usually stays `None`).
    #[serde(default)]
    pub result_text: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// Same row, under the name the server migration uses.
pub type A2aTaskRow = A2aTask;

/// One remote A2A agent added from Settings. `id` is `ra<N>`.
/// `auth_token` is `#[serde(skip)]`: it lives in the server store
/// and SQLite only, never in a snapshot pushed to the browser and
/// never in any API response; `has_token` is the display flag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAgent {
    pub id: String,
    pub name: String,
    pub card_url: String,
    pub card_json: String,
    pub endpoint_url: String,
    pub protocol_binding: String,
    #[serde(default)]
    pub tenant: Option<String>,
    pub has_token: bool,
    #[serde(skip)]
    pub auth_token: Option<String>,
}

/// Same row, under the name the server migration uses.
pub type RemoteAgentRow = RemoteAgent;

// ---------------------------------------------------------------- derivation

/// Derived status: the A2A state, the optional agent status
/// message, and the optional completion artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedStatus {
    pub state: TaskState,
    pub message: Option<Message>,
    pub artifact: Option<Artifact>,
}

fn status_message(row_id: &str, text: &str) -> Message {
    Message::text_message(&format!("m-status-{row_id}"), "ROLE_AGENT", text)
}

fn run_room_for_task(snap: &Snapshot, task_id: Option<&str>) -> Option<String> {
    let task_id = task_id?;
    let task = snap.tasks.iter().find(|t| t.id == task_id)?;
    if let Some(room) = &task.related_room {
        if snap.rooms.iter().any(|r| r.id == *room) {
            return Some(room.clone());
        }
    }
    snap.rooms
        .iter()
        .find(|r| r.project_id == task.project_id)
        .map(|r| r.id.clone())
}

/// Derive the live A2A state for one row from the queue item, the
/// latest runner run for that item, and the linked approval.
///
/// Mapping (Paws → A2A): queue Queued → SUBMITTED, Running →
/// WORKING, Canceled → CANCELED; Done + latest run Completed →
/// COMPLETED (artifact = run summary, or the run room's latest
/// agent message when its text is longer than the summary).
/// A Failed report returns the item to Queued (retryable), so a
/// Queued item whose latest run Failed still reads FAILED (error
/// text in the status message): the latest outcome is what the
/// A2A client asked about, and a retry flips it back to WORKING
/// when a runner claims it again. Done + run Failed → FAILED too.
/// Done + run Completed with a Pending (or Approved-but-unresumed)
/// approval + task Review → INPUT_REQUIRED (status message =
/// approval title + reason); a Rejected approval → FAILED.
/// A Done item with no run yet is COMPLETED with a "Selesai" text
/// part (should not happen; the run is created at claim time).
/// A Paused item reads WORKING, or INPUT_REQUIRED when an approval
/// is pending on it.
pub fn derive_status(row: &A2aTask, snap: &Snapshot) -> DerivedStatus {
    if row.state == A2A_STATE_REJECTED {
        return DerivedStatus {
            state: TaskState::Rejected,
            message: None,
            artifact: None,
        };
    }
    if row.state == A2A_STATE_FAILED {
        let text = row
            .error
            .clone()
            .or_else(|| row.result_text.clone())
            .unwrap_or_else(|| "Gagal.".to_string());
        return DerivedStatus {
            state: TaskState::Failed,
            message: Some(status_message(&row.id, &text)),
            artifact: None,
        };
    }
    if row.state == A2A_STATE_CANCELED {
        return DerivedStatus {
            state: TaskState::Canceled,
            message: None,
            artifact: None,
        };
    }
    let Some(queue_id) = row.queue_id.as_deref() else {
        return DerivedStatus {
            state: TaskState::Unspecified,
            message: None,
            artifact: None,
        };
    };
    let Some(item) = snap.queue_items.iter().find(|q| q.id == queue_id) else {
        return DerivedStatus {
            state: TaskState::Unspecified,
            message: None,
            artifact: None,
        };
    };
    // The approval on the latest run, when the run created one.
    let latest_run = snap
        .runner_runs
        .iter()
        .filter(|r| r.queue_id == queue_id)
        .last();
    let approval = latest_run
        .and_then(|run| run.approval_id.as_deref())
        .and_then(|ap_id| snap.approvals.iter().find(|a| a.id == ap_id));
    let approval_pending = approval
        .map(|a| a.status == ApprovalStatus::Pending)
        .unwrap_or(false);
    let approval_rejected = approval
        .map(|a| a.status == ApprovalStatus::Rejected)
        .unwrap_or(false);
    let approval_text = approval.map(|a| {
        if a.reason.trim().is_empty() {
            a.title.clone()
        } else {
            format!("{}\n\n{}", a.title, a.reason)
        }
    });
    match item.status {
        QueueStatus::Queued => {
            // A Failed report re-queues the item, so a Queued
            // item whose latest run failed reads FAILED, not
            // SUBMITTED (a retry flips it back to WORKING).
            if let Some(run) = latest_run {
                if run.status == crate::RunnerRunStatus::Failed {
                    let text = run
                        .error
                        .clone()
                        .filter(|e| !e.trim().is_empty())
                        .unwrap_or_else(|| run.summary.clone());
                    return DerivedStatus {
                        state: TaskState::Failed,
                        message: Some(status_message(&row.id, &text)),
                        artifact: None,
                    };
                }
            }
            DerivedStatus {
                state: TaskState::Submitted,
                message: None,
                artifact: None,
            }
        }
        QueueStatus::Running => DerivedStatus {
            state: TaskState::Working,
            message: None,
            artifact: None,
        },
        QueueStatus::Canceled => DerivedStatus {
            state: TaskState::Canceled,
            message: None,
            artifact: None,
        },
        QueueStatus::Paused => {
            if approval_pending {
                DerivedStatus {
                    state: TaskState::InputRequired,
                    message: approval_text.map(|t| status_message(&row.id, &t)),
                    artifact: None,
                }
            } else {
                DerivedStatus {
                    state: TaskState::Working,
                    message: None,
                    artifact: None,
                }
            }
        }
        QueueStatus::Done => {
            let Some(run) = latest_run else {
                return DerivedStatus {
                    state: TaskState::Completed,
                    message: None,
                    artifact: Some(Artifact {
                        artifact_id: "art-1".to_string(),
                        name: Some("Hasil".to_string()),
                        description: None,
                        parts: vec![Part::text("Selesai")],
                        metadata: None,
                    }),
                };
            };
            match run.status {
                crate::RunnerRunStatus::Running => DerivedStatus {
                    state: TaskState::Working,
                    message: None,
                    artifact: None,
                },
                crate::RunnerRunStatus::Failed => {
                    let text = run
                        .error
                        .clone()
                        .filter(|e| !e.trim().is_empty())
                        .unwrap_or_else(|| run.summary.clone());
                    DerivedStatus {
                        state: TaskState::Failed,
                        message: Some(status_message(&row.id, &text)),
                        artifact: None,
                    }
                }
                crate::RunnerRunStatus::Completed => {
                    if approval_rejected {
                        let text = approval_text
                            .map(|t| format!("Ditolak di Persetujuan: {t}"))
                            .unwrap_or_else(|| "Ditolak di Persetujuan.".to_string());
                        return DerivedStatus {
                            state: TaskState::Failed,
                            message: Some(status_message(&row.id, &text)),
                            artifact: None,
                        };
                    }
                    // An approval that is Pending, or Approved but
                    // not yet resumed by a follow-up, waits for
                    // input: the task sits in Review until the
                    // client sends the follow-up message.
                    let task_review = row
                        .paws_task_id
                        .as_deref()
                        .and_then(|t| snap.tasks.iter().find(|t2| t2.id == t))
                        .map(|t| t.status == CoreTaskStatus::Review)
                        .unwrap_or(false);
                    if approval.is_some() && (approval_pending || task_review) {
                        return DerivedStatus {
                            state: TaskState::InputRequired,
                            message: approval_text.map(|t| status_message(&row.id, &t)),
                            artifact: None,
                        };
                    }
                    // Completed: artifact text is the run summary,
                    // unless the run room's latest agent message
                    // from this runner is longer, in which case
                    // the full message text is the artifact.
                    let mut text = run.summary.clone();
                    if let Some(room_id) = run_room_for_task(snap, row.paws_task_id.as_deref()) {
                        let sender = run.runner.sender();
                        if let Some(msg) = snap
                            .messages
                            .iter()
                            .filter(|m| m.room_id == room_id && m.sender == sender)
                            .last()
                        {
                            if msg.text.chars().count() > text.chars().count() {
                                text = msg.text.clone();
                            }
                        }
                    }
                    if text.trim().is_empty() {
                        text = "Selesai".to_string();
                    }
                    DerivedStatus {
                        state: TaskState::Completed,
                        message: None,
                        artifact: Some(Artifact {
                            artifact_id: "art-1".to_string(),
                            name: Some("Hasil".to_string()),
                            description: None,
                            parts: vec![Part::text(&text)],
                            metadata: None,
                        }),
                    }
                }
            }
        }
    }
}

/// Build the full protocol `Task` for one row. `history_length`:
/// `None` = default (all stored history), `Some(0)` = no history,
/// `Some(n)` = the last `n` messages. A stored `history_json`
/// that does not parse yields no history, never an error.
pub fn build_task(row: &A2aTask, snap: &Snapshot, history_length: Option<u32>) -> Task {
    let derived = derive_status(row, snap);
    let history = match history_length {
        Some(0) => None,
        _ => {
            let mut history: Vec<Message> =
                serde_json::from_str(&row.history_json).unwrap_or_default();
            if let Some(n) = history_length {
                let n = n as usize;
                if history.len() > n {
                    history = history.split_off(history.len() - n);
                }
            }
            if history.is_empty() {
                None
            } else {
                Some(history)
            }
        }
    };
    Task {
        id: row.id.clone(),
        context_id: Some(row.context_id.clone()),
        status: TaskStatus {
            state: derived.state,
            message: derived.message,
            timestamp: None,
        },
        artifacts: derived.artifact.map(|a| vec![a]),
        history,
        metadata: None,
    }
}

// ---------------------------------------------------------------- store methods

impl MemoryStore {
    /// All A2A task rows, in insertion order.
    pub fn a2a_tasks(&self) -> Vec<A2aTask> {
        self.a2a_tasks.clone()
    }

    pub fn a2a_task(&self, id: &str) -> Option<A2aTask> {
        self.a2a_tasks.iter().find(|r| r.id == id).cloned()
    }

    /// Insert or replace one A2A task row by id.
    pub fn upsert_a2a_task(&mut self, row: A2aTask) {
        match self.a2a_tasks.iter_mut().find(|r| r.id == row.id) {
            Some(existing) => *existing = row,
            None => self.a2a_tasks.push(row),
        }
    }

    /// Pin the stored state override for one row (`""` clears it
    /// back to live derivation). `false` when the row is unknown.
    pub fn set_a2a_task_state(&mut self, id: &str, state: &str) -> bool {
        match self.a2a_tasks.iter_mut().find(|r| r.id == id) {
            Some(row) => {
                row.state = state.to_string();
                true
            }
            None => false,
        }
    }

    /// Take the next A2A task counter value (`a2a-<n>-...` ids).
    pub fn take_next_a2a_num(&mut self) -> u32 {
        let n = self.next_a2a_num.max(1);
        self.next_a2a_num = n + 1;
        n
    }

    /// Take the next remote-agent counter value (`ra<N>` ids).
    pub fn take_next_remote_agent_num(&mut self) -> u32 {
        let n = self.next_remote_agent_num.max(1);
        self.next_remote_agent_num = n + 1;
        n
    }

    /// All remote agents, in insertion order.
    pub fn remote_agents(&self) -> Vec<RemoteAgent> {
        self.remote_agents.clone()
    }

    pub fn remote_agent(&self, id: &str) -> Option<RemoteAgent> {
        self.remote_agents.iter().find(|r| r.id == id).cloned()
    }

    /// Add one remote agent from a fetched card. Returns the new
    /// `ra<N>` id. The token is stored on the row (never
    /// serialized to a snapshot); `has_token` is the display flag.
    pub fn add_remote_agent(
        &mut self,
        name: &str,
        card_url: &str,
        card_json: &str,
        endpoint_url: &str,
        protocol_binding: &str,
        tenant: Option<String>,
        token: Option<String>,
    ) -> String {
        let ids: Vec<String> = self.remote_agents.iter().map(|r| r.id.clone()).collect();
        let (id, next) = self.p9_id("ra", self.next_remote_agent_num, &ids);
        self.next_remote_agent_num = next;
        self.remote_agents.push(RemoteAgent {
            id: id.clone(),
            name: name.to_string(),
            card_url: card_url.to_string(),
            card_json: card_json.to_string(),
            endpoint_url: endpoint_url.to_string(),
            protocol_binding: protocol_binding.to_string(),
            tenant,
            has_token: token.is_some(),
            auth_token: token,
        });
        id
    }

    /// Remove one remote agent. `false` when the id is unknown.
    pub fn remove_remote_agent(&mut self, id: &str) -> bool {
        let before = self.remote_agents.len();
        self.remote_agents.retain(|r| r.id != id);
        self.remote_agents.len() != before
    }

    /// Delegate a board task to a remote agent: the same
    /// delegation as `delegate_task_with_runner`, routed to the
    /// `a2a` runner, with the remote agent id recorded on the
    /// created queue item. Returns the queue id, or `None` when
    /// the task does not exist.
    pub fn delegate_task_a2a(
        &mut self,
        task_id: &str,
        agent_name: &str,
        remote_agent_id: &str,
    ) -> Option<String> {
        if !self.delegate_task_with_runner(task_id, agent_name, Some(RunnerId::A2a)) {
            return None;
        }
        let qid = self
            .queue_items
            .iter()
            .rev()
            .find(|q| q.task_id.as_deref() == Some(task_id))
            .map(|q| q.id.clone())?;
        if let Some(item) = self.queue_items.iter_mut().find(|q| q.id == qid) {
            item.remote_agent = Some(remote_agent_id.to_string());
        }
        Some(qid)
    }

    /// Return a Done/Paused queue item to Queued (the approved
    /// follow-up path: the item runs again under its runner).
    /// `false` when the item is unknown or not Done/Paused.
    pub fn requeue_queue_item(&mut self, id: &str) -> bool {
        match self
            .queue_items
            .iter_mut()
            .find(|q| q.id == id && matches!(q.status, QueueStatus::Done | QueueStatus::Paused))
        {
            Some(item) => {
                item.status = QueueStatus::Queued;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReportOutcome, TaskStatus as CoreTaskStatus, WorkspaceStore};

    fn card() -> AgentCard {
        paws_agent_card("https://paws.example.com")
    }

    #[test]
    fn phase16_card_has_six_skills_twelve_interfaces() {
        let card = card();
        assert_eq!(card.name, "Paws");
        assert_eq!(card.version, "0.1.0");
        assert_eq!(card.skills.len(), 6);
        assert_eq!(card.supported_interfaces.len(), 12);
        let first = &card.supported_interfaces[0];
        assert_eq!(first.protocol_binding, "JSONRPC");
        assert_eq!(first.url, "https://paws.example.com/a2a/rpc");
        assert_eq!(first.tenant.as_deref(), Some("task-agent"));
        assert_eq!(first.protocol_version, "1.0");
        let second = &card.supported_interfaces[1];
        assert_eq!(second.protocol_binding, "HTTP+JSON");
        assert_eq!(second.url, "https://paws.example.com/");
        assert_eq!(second.tenant.as_deref(), Some("task-agent"));
        let tenants: Vec<&str> = card
            .supported_interfaces
            .iter()
            .filter_map(|i| i.tenant.as_deref())
            .collect();
        assert_eq!(
            tenants,
            vec![
                "task-agent",
                "task-agent",
                "research-agent",
                "research-agent",
                "code-agent",
                "code-agent",
                "knowledge-agent",
                "knowledge-agent",
                "pm-agent",
                "pm-agent",
                "qa-agent",
                "qa-agent",
            ]
        );
        assert_eq!(card.capabilities.streaming, Some(true));
        assert_eq!(card.capabilities.push_notifications, Some(false));
        assert_eq!(card.capabilities.extended_agent_card, Some(false));
        let scheme = card
            .security_schemes
            .as_ref()
            .and_then(|m| m.get("a2aBearer"))
            .expect("a2aBearer scheme");
        assert_eq!(
            scheme
                .http_auth_security_scheme
                .as_ref()
                .map(|s| s.scheme.as_str()),
            Some("Bearer")
        );
        assert_eq!(card.default_input_modes, vec!["text/plain"]);
        assert_eq!(card.default_output_modes, vec!["text/plain"]);
        assert_eq!(
            card.provider.as_ref().map(|p| p.organization.as_str()),
            Some("Meow Labs")
        );
        // Skill ids are the agent ids; tags come from the seed.
        assert_eq!(card.skills[0].id, "task-agent");
        assert_eq!(card.skills[0].name, "Task Agent");
        assert!(!card.skills[0].tags.is_empty());
        // JSON shape: camelCase, no snake_case keys.
        let json = serde_json::to_string(&card).unwrap();
        assert!(json.contains("\"supportedInterfaces\""));
        assert!(json.contains("\"defaultInputModes\""));
        assert!(!json.contains("supported_interfaces"));
    }

    #[test]
    fn phase16_task_state_serde_strings_are_exact() {
        for (state, s) in [
            (TaskState::Unspecified, "TASK_STATE_UNSPECIFIED"),
            (TaskState::Submitted, "TASK_STATE_SUBMITTED"),
            (TaskState::Working, "TASK_STATE_WORKING"),
            (TaskState::Completed, "TASK_STATE_COMPLETED"),
            (TaskState::Failed, "TASK_STATE_FAILED"),
            (TaskState::Canceled, "TASK_STATE_CANCELED"),
            (TaskState::InputRequired, "TASK_STATE_INPUT_REQUIRED"),
            (TaskState::Rejected, "TASK_STATE_REJECTED"),
            (TaskState::AuthRequired, "TASK_STATE_AUTH_REQUIRED"),
        ] {
            let json = serde_json::to_string(&state).unwrap();
            assert_eq!(json, format!("\"{s}\""));
            assert_eq!(TaskState::parse(s), Some(state));
        }
        assert_eq!(TaskState::parse("submitted"), None);
        assert!(TaskState::Completed.is_terminal());
        assert!(TaskState::Rejected.is_terminal());
        assert!(!TaskState::Working.is_terminal());
        assert!(TaskState::InputRequired.is_interrupted());
        assert!(!TaskState::Submitted.is_interrupted());
    }

    #[test]
    fn phase16_part_serializes_only_its_one_field() {
        let part = Part::text("halo");
        let json = serde_json::to_string(&part).unwrap();
        assert_eq!(json, "{\"text\":\"halo\"}");
        let raw = Part {
            text: None,
            raw: Some("aGVsbG8=".to_string()),
            url: None,
            data: None,
            metadata: None,
            filename: Some("a.bin".to_string()),
            media_type: Some("application/octet-stream".to_string()),
        };
        let json = serde_json::to_string(&raw).unwrap();
        assert!(json.contains("\"raw\":\"aGVsbG8=\""));
        assert!(json.contains("\"mediaType\":\"application/octet-stream\""));
        assert!(!json.contains("\"text\""));
    }

    fn row_in(queue_id: Option<&str>) -> A2aTask {
        A2aTask {
            id: "a2a-1-0123456789abcdef".to_string(),
            context_id: "ctx-1".to_string(),
            queue_id: queue_id.map(str::to_string),
            paws_task_id: None,
            direction: A2aDirection::In,
            agent_id: "task-agent".to_string(),
            remote_agent_id: None,
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: "[]".to_string(),
            result_text: None,
            error: None,
        }
    }

    fn delegated_setup() -> (MemoryStore, String, String) {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Paws Rewrite");
        let rid = store.add_room(&pid, "room-a2a");
        let tid = store.add_task(&pid, "Tugas A2A");
        assert!(store.delegate_task(&tid, "Task Agent"));
        let qid = store.queue_for_agent("Task Agent")[0].id.clone();
        (store, qid, rid)
    }

    #[test]
    fn phase16_derive_submitted_working_completed() {
        let (mut store, qid, _rid) = delegated_setup();
        let mut row = row_in(Some(&qid));
        row.paws_task_id = store.queue_items()[0].task_id.clone();
        let snap = store.snapshot();
        assert_eq!(derive_status(&row, &snap).state, TaskState::Submitted);
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        assert_eq!(
            derive_status(&row, &store.snapshot()).state,
            TaskState::Working
        );
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Result,
                "Ringkasan hasil.",
                "Detail langkah.",
                None,
                now + 10,
            )
            .expect("report");
        let snap = store.snapshot();
        let derived = derive_status(&row, &snap);
        assert_eq!(derived.state, TaskState::Completed);
        let artifact = derived.artifact.expect("artifact");
        // The room message (summary + detail) is longer than the
        // summary, so the artifact carries the full message text.
        let text = artifact.parts[0].text.clone().unwrap();
        assert!(text.contains("Ringkasan hasil."));
        assert!(text.contains("Detail langkah."));
        let task = build_task(&row, &snap, None);
        assert_eq!(task.id, row.id);
        assert_eq!(task.status.state, TaskState::Completed);
        assert_eq!(task.artifacts.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn phase16_derive_failed_and_canceled() {
        let (mut store, qid, _rid) = delegated_setup();
        let mut row = row_in(Some(&qid));
        row.paws_task_id = store.queue_items()[0].task_id.clone();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Failed,
                "Tidak bisa.",
                "File hilang.",
                None,
                now + 5,
            )
            .expect("report failed");
        let derived = derive_status(&row, &store.snapshot());
        assert_eq!(derived.state, TaskState::Failed);
        let msg = derived.message.expect("status message").text().unwrap();
        assert!(msg.contains("File hilang."));

        // Cancel path: a fresh item, cancelled before it runs.
        let (mut store, qid, _rid) = delegated_setup();
        let row = row_in(Some(&qid));
        assert!(store.cancel_queue_item(&qid));
        assert_eq!(
            derive_status(&row, &store.snapshot()).state,
            TaskState::Canceled
        );
        // Stored override wins over the queue too.
        let mut row = row_in(Some(&qid));
        row.state = A2A_STATE_CANCELED.to_string();
        assert_eq!(
            derive_status(&row, &store.snapshot()).state,
            TaskState::Canceled
        );
    }

    #[test]
    fn phase16_derive_input_required_from_approval() {
        let (mut store, qid, _rid) = delegated_setup();
        let mut row = row_in(Some(&qid));
        row.paws_task_id = store.queue_items()[0].task_id.clone();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Result,
                "Draf siap.",
                "",
                Some(crate::RunnerApprovalRequest {
                    title: "Kirim email".to_string(),
                    command: "kirim email".to_string(),
                    reason: "Aksi sensitif.".to_string(),
                }),
                now + 10,
            )
            .expect("report");
        let snap = store.snapshot();
        assert_eq!(
            snap.tasks
                .iter()
                .find(|t| Some(t.id.as_str()) == row.paws_task_id.as_deref())
                .map(|t| t.status),
            Some(CoreTaskStatus::Review)
        );
        let derived = derive_status(&row, &snap);
        assert_eq!(derived.state, TaskState::InputRequired);
        let msg = derived.message.expect("status message").text().unwrap();
        assert!(msg.contains("Kirim email"));
        assert!(msg.contains("Aksi sensitif."));
    }

    #[test]
    fn phase16_derive_rejected_without_queue() {
        let store = MemoryStore::new();
        let mut row = row_in(None);
        row.state = A2A_STATE_REJECTED.to_string();
        assert_eq!(
            derive_status(&row, &store.snapshot()).state,
            TaskState::Rejected
        );
        let task = build_task(&row, &store.snapshot(), None);
        assert_eq!(task.status.state, TaskState::Rejected);
        assert!(task.artifacts.is_none());
    }

    #[test]
    fn phase16_remote_agent_token_never_serializes() {
        let mut store = MemoryStore::new();
        let id = store.add_remote_agent(
            "Remote",
            "https://remote.example.com/.well-known/agent-card.json",
            "{\"name\":\"Remote\"}",
            "https://remote.example.com/",
            "HTTP+JSON",
            Some("task-agent".to_string()),
            Some("rahasia".to_string()),
        );
        assert_eq!(id, "ra1");
        let remote = store.remote_agent(&id).unwrap();
        assert!(remote.has_token);
        assert_eq!(remote.auth_token.as_deref(), Some("rahasia"));
        let json = serde_json::to_string(&store.snapshot()).unwrap();
        assert!(!json.contains("rahasia"), "token must never reach JSON");
        assert!(store.remove_remote_agent(&id));
        assert!(!store.remove_remote_agent(&id));
        assert!(store.remote_agents().is_empty());
    }

    #[test]
    fn phase16_delegate_task_a2a_routes_and_records_remote() {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Paws Rewrite");
        let tid = store.add_task(&pid, "Tugas remote");
        let qid = store
            .delegate_task_a2a(&tid, "Task Agent", "ra1")
            .expect("delegate a2a");
        let item = store
            .queue_items()
            .into_iter()
            .find(|q| q.id == qid)
            .unwrap();
        assert_eq!(item.runner, Some(RunnerId::A2a));
        assert_eq!(item.remote_agent.as_deref(), Some("ra1"));
        assert!(store
            .delegate_task_a2a("tidak-ada", "Task Agent", "ra1")
            .is_none());
        // The A2A runner can claim its own item; mus cannot.
        assert!(store
            .claim_queue_item(&qid, RunnerId::Mus, 1_700_000_000, 900)
            .is_err());
        assert!(store
            .claim_queue_item(&qid, RunnerId::A2a, 1_700_000_000, 900)
            .is_ok());
        // Runner API parse still accepts a2a, but the HTTP API
        // parser refuses it (kept 400 bad_runner there).
        assert_eq!(RunnerId::parse("a2a"), Some(RunnerId::A2a));
        assert_eq!(RunnerId::parse_runner_api("a2a"), None);
        assert_eq!(RunnerId::parse_runner_api("mus"), Some(RunnerId::Mus));
        assert_eq!(RunnerId::parse_runner_api("meow"), Some(RunnerId::Hermes));
        assert_eq!(RunnerId::A2a.label(), "a2a");
        assert_eq!(RunnerId::A2a.sender(), "a2a");
    }

    #[test]
    fn phase16_requeue_returns_done_item_to_queued() {
        let (mut store, qid, _rid) = delegated_setup();
        assert!(!store.requeue_queue_item(&qid));
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Result,
                "Selesai.",
                "",
                None,
                now + 5,
            )
            .expect("report");
        assert!(store.requeue_queue_item(&qid));
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Queued
        );
    }

    #[test]
    fn phase16_snapshot_round_trip_keeps_a2a_collections() {
        let mut store = MemoryStore::new();
        store.upsert_a2a_task(row_in(None));
        store.add_remote_agent(
            "Remote",
            "https://remote.example.com/card",
            "{}",
            "https://remote.example.com/",
            "JSONRPC",
            None,
            None,
        );
        let json = serde_json::to_string(&store.snapshot()).unwrap();
        let restored = MemoryStore::from_snapshot(serde_json::from_str(&json).unwrap());
        assert_eq!(restored.a2a_tasks().len(), 1);
        assert_eq!(restored.remote_agents().len(), 1);
        assert_eq!(restored.remote_agents()[0].id, "ra1");
        // Counters never re-issue ids after a restore: the stored
        // row already used a2a-1 / ra1, so the next numbers are 2.
        let mut restored = restored;
        assert_eq!(restored.take_next_a2a_num(), 2);
        assert_eq!(restored.take_next_remote_agent_num(), 2);
    }
}
