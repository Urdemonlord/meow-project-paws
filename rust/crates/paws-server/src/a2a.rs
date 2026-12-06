//! Phase 16: the A2A server (inbound) + management API.
//!
//! Bindings built here (A2A 1.0.0, see
//! `~/workspace/paws/docs/PHASE16-SPEC-NOTES.md`):
//!
//! - `GET /.well-known/agent-card.json`: the one Paws card, no auth.
//! - `POST /a2a/rpc`: JSON-RPC (`SendMessage`,
//!   `SendStreamingMessage`, `GetTask`, `ListTasks`, `CancelTask`,
//!   `SubscribeToTask`, `GetExtendedAgentCard`).
//! - REST: `POST /message:send`, `POST /message:stream` (SSE),
//!   `GET /tasks/{id}`, `GET /tasks`, `POST /tasks/{id}:cancel`,
//!   `POST /tasks/{id}:subscribe` (SSE), `GET /extendedAgentCard`.
//! - Management (Paws session): `GET /api/a2a/status`,
//!   `POST /api/a2a/toggle`, `GET /api/a2a/remotes`,
//!   `POST /api/a2a/remotes`, `DELETE /api/a2a/remotes/{id}`.
//!
//! Auth: every A2A endpoint except the card needs the Bearer
//! `PAWS_A2A_TOKEN`. No token configured → 503 "A2A server not
//! configured"; token set but the toggle off → 503 "A2A server
//! disabled"; wrong/missing Bearer → 401. The compare is the same
//! constant-time XOR-fold as the runner token (see
//! `valid_bearer_token`; `valid_runner_token` in `main.rs` is a
//! wrapper over it).
//!
//! `A2A-Version` header: `1.0` or empty (empty is treated as 1.0,
//! a documented deviation from the spec, where empty means 0.3);
//! anything else → `VersionNotSupportedError` (-32009).
//!
//! Route note: matchit 0.8.4 (axum's router) does not support
//! dynamic suffixes, so `/tasks/{id}:cancel` cannot be registered
//! literally. The routes are registered as `/tasks/{*rest}` and
//! the `:cancel` / `:subscribe` suffix is parsed in the handler;
//! the public paths are exactly the spec paths.
//!
//! `GET /tasks` is shared with the UI Tasks page: a request whose
//! `Accept` header contains `text/html` (every browser navigation,
//! reload, or bookmark) is served the SPA by `rest_list_tasks`
//! via the same `spa_fallback` as every other app route, before
//! any A2A gate; anything else is the A2A ListTasks endpoint.

//! A `SendMessage` goes through the same Delegasikan path as the
//! UI: policy gateway tool `a2a_delegate`, initiator Agent, and
//! the board task + queue item are created only when the policy
//! permits. There is no allow rule for `a2a_delegate` in the
//! seeds, so outside sends are REFUSED (a `REJECTED` row, no
//! board task) until Arya adds an Always-allow rule.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    response::{
        sse::{Event, KeepAlive, Sse},
        IntoResponse, Response,
    },
    Json,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use paws_core::{
    phase16::{
        build_task, paws_agent_card, A2aDirection, A2aTask, AgentCard, Message, SendMessageRequest,
        StreamResponse, Task, TaskArtifactUpdateEvent, TaskState, TaskStatusUpdateEvent,
    },
    ApprovalStatus, InitiatorKind, PolicyDecision, Snapshot, TaskStatus as CoreTaskStatus,
    WorkspaceStore,
};

use crate::{authed_user, broadcast, unauthorized, AppState};

// ---------------------------------------------------------------- error codes

pub const ERR_PARSE: i64 = -32700;
pub const ERR_INVALID_REQUEST: i64 = -32600;
pub const ERR_METHOD_NOT_FOUND: i64 = -32601;
pub const ERR_INVALID_PARAMS: i64 = -32602;
pub const ERR_INTERNAL: i64 = -32603;
pub const ERR_TASK_NOT_FOUND: i64 = -32001;
pub const ERR_TASK_NOT_CANCELABLE: i64 = -32002;
pub const ERR_UNSUPPORTED_OPERATION: i64 = -32004;
pub const ERR_CONTENT_TYPE_NOT_SUPPORTED: i64 = -32005;
pub const ERR_VERSION_NOT_SUPPORTED: i64 = -32009;

/// One A2A failure, usable for both bindings: JSON-RPC reads
/// `code`, REST reads `http` + `reason` (+ the google.rpc.Status
/// `status` string derived from `http`).
#[derive(Clone, Debug)]
pub struct A2aError {
    pub code: i64,
    pub http: StatusCode,
    pub reason: &'static str,
    pub message: String,
}

impl A2aError {
    fn new(code: i64, http: StatusCode, reason: &'static str, message: String) -> Self {
        Self {
            code,
            http,
            reason,
            message,
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(
            ERR_INVALID_PARAMS,
            StatusCode::BAD_REQUEST,
            "INVALID_PARAMS",
            message.into(),
        )
    }

    pub fn task_not_found(id: &str) -> Self {
        Self::new(
            ERR_TASK_NOT_FOUND,
            StatusCode::NOT_FOUND,
            "TASK_NOT_FOUND",
            format!("task A2A tidak ditemukan: {id}"),
        )
    }

    pub fn task_not_cancelable(id: &str) -> Self {
        Self::new(
            ERR_TASK_NOT_CANCELABLE,
            StatusCode::BAD_REQUEST,
            "TASK_NOT_CANCELABLE",
            format!("task A2A tidak bisa dibatalkan: {id}"),
        )
    }

    pub fn unsupported_operation(message: impl Into<String>) -> Self {
        Self::new(
            ERR_UNSUPPORTED_OPERATION,
            StatusCode::BAD_REQUEST,
            "UNSUPPORTED_OPERATION",
            message.into(),
        )
    }

    pub fn content_type_not_supported(message: impl Into<String>) -> Self {
        Self::new(
            ERR_CONTENT_TYPE_NOT_SUPPORTED,
            StatusCode::BAD_REQUEST,
            "CONTENT_TYPE_NOT_SUPPORTED",
            message.into(),
        )
    }

    pub fn version_not_supported() -> Self {
        Self::new(
            ERR_VERSION_NOT_SUPPORTED,
            StatusCode::BAD_REQUEST,
            "VERSION_NOT_SUPPORTED",
            "Versi A2A tidak didukung: kirim header A2A-Version: 1.0".to_string(),
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(
            ERR_INTERNAL,
            StatusCode::INTERNAL_SERVER_ERROR,
            "INTERNAL",
            message.into(),
        )
    }
}

fn http_status_str(http: StatusCode) -> &'static str {
    match http {
        StatusCode::BAD_REQUEST => "INVALID_ARGUMENT",
        StatusCode::UNAUTHORIZED => "UNAUTHENTICATED",
        StatusCode::NOT_FOUND => "NOT_FOUND",
        StatusCode::INTERNAL_SERVER_ERROR => "INTERNAL",
        StatusCode::SERVICE_UNAVAILABLE => "UNAVAILABLE",
        _ => "UNKNOWN",
    }
}

fn rest_error_body(err: &A2aError, task_id: Option<&str>) -> Value {
    let mut metadata = serde_json::Map::new();
    if let Some(id) = task_id {
        metadata.insert("taskId".to_string(), Value::String(id.to_string()));
    }
    metadata.insert("timestamp".to_string(), Value::String(iso_now()));
    json!({
        "error": {
            "code": err.http.as_u16(),
            "status": http_status_str(err.http),
            "message": err.message,
            "details": [{
                "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                "reason": err.reason,
                "domain": "a2a-protocol.org",
                "metadata": metadata,
            }],
        }
    })
}

fn rest_response(status: StatusCode, body: Value) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/a2a+json"),
    );
    (status, headers, Json(body)).into_response()
}

fn rest_error(err: &A2aError, task_id: Option<&str>) -> Response {
    rest_response(err.http, rest_error_body(err, task_id))
}

fn rpc_response(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn rpc_ok(id: Value, result: Value) -> Response {
    rpc_response(
        StatusCode::OK,
        json!({"jsonrpc": "2.0", "id": id, "result": result}),
    )
}

fn rpc_err(http: StatusCode, id: Value, code: i64, message: &str) -> Response {
    rpc_response(
        http,
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    )
}

fn rpc_err_from(id: Value, err: &A2aError) -> Response {
    rpc_err(err.http, id, err.code, &err.message)
}

// ---------------------------------------------------------------- auth + version

/// Constant-time Bearer compare (XOR-fold, no early exit on
/// mismatch), generalized from the runner token check. `None`
/// expected (or no Bearer header) never matches.
pub fn valid_bearer_token(expected: &Option<String>, headers: &HeaderMap) -> bool {
    match (expected, super::bearer_token(headers)) {
        (Some(expected), Some(got)) => {
            if expected.len() != got.len() {
                return false;
            }
            expected
                .bytes()
                .zip(got.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
        }
        _ => false,
    }
}

enum Gate {
    Pass,
    NotConfigured,
    Disabled,
}

async fn a2a_gate(state: &AppState) -> Gate {
    if state.a2a_token.is_none() {
        return Gate::NotConfigured;
    }
    if !*state.a2a_enabled.lock().await {
        return Gate::Disabled;
    }
    Gate::Pass
}

/// `A2A-Version`: `1.0` or empty (empty is treated as 1.0, a
/// documented deviation); anything else is unsupported.
fn version_check(headers: &HeaderMap) -> Result<(), A2aError> {
    let version = headers
        .get("a2a-version")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    if version.is_empty() || version == "1.0" {
        Ok(())
    } else {
        Err(A2aError::version_not_supported())
    }
}

fn origin_from_headers(headers: &HeaderMap) -> String {
    let host = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .unwrap_or("127.0.0.1:3000");
    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
        .unwrap_or("http");
    format!("{proto}://{host}")
}

/// Current UTC time as ISO 8601 with `Z` (spec §4 timestamps).
pub fn iso_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86400) as i64;
    let secs_of_day = secs % 86400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs_of_day / 3600,
        (secs_of_day % 3600) / 60,
        secs_of_day % 60
    )
}

/// Howard Hinnant's civil-from-days algorithm (days since
/// 1970-01-01 → y/m/d). No chrono in the workspace; this is the
/// only date math the A2A server needs.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { y + 1 } else { y }, month, day)
}

// ---------------------------------------------------------------- store access

pub(crate) async fn snapshot_of(state: &AppState) -> Result<Snapshot, A2aError> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.blocking_lock().snapshot())
        .await
        .map_err(|_| A2aError::internal("gagal membaca state"))
}

pub(crate) async fn with_store<R: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&mut dyn WorkspaceStore) -> R + Send + 'static,
) -> Result<R, A2aError> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.blocking_lock().with_store(f))
        .await
        .map_err(|_| A2aError::internal("gagal menulis state"))
}

fn stamp_task(mut task: Task) -> Task {
    task.status.timestamp = Some(iso_now());
    task
}

fn task_for(row: &A2aTask, snap: &Snapshot, history_length: Option<u32>) -> Task {
    stamp_task(build_task(row, snap, history_length))
}

pub(crate) fn random_hex() -> String {
    format!("{:016x}", rand::random::<u64>())
}

// ---------------------------------------------------------------- agent card

/// `GET /.well-known/agent-card.json`: public discovery, no auth.
pub async fn agent_card(State(state): State<AppState>, headers: HeaderMap) -> Json<AgentCard> {
    let _ = &state;
    Json(paws_agent_card(&origin_from_headers(&headers)))
}

// ---------------------------------------------------------------- SendMessage core

fn validate_send_request(req: &SendMessageRequest) -> Result<(String, String), A2aError> {
    let message = &req.message;
    if message.role != "ROLE_USER" {
        return Err(A2aError::invalid_params("role pesan harus ROLE_USER"));
    }
    if message.message_id.trim().is_empty() {
        return Err(A2aError::invalid_params("messageId wajib diisi"));
    }
    if message.parts.is_empty() {
        return Err(A2aError::invalid_params("parts wajib diisi (minimal 1)"));
    }
    // Paws only takes text parts: any part that is not exactly
    // one text part is a content type we do not support.
    for part in &message.parts {
        let is_text_only =
            part.text.is_some() && part.raw.is_none() && part.url.is_none() && part.data.is_none();
        if !is_text_only {
            return Err(A2aError::content_type_not_supported(
                "hanya part teks (text/plain) yang didukung",
            ));
        }
    }
    let text = message.text().unwrap_or_default();
    if text.trim().is_empty() {
        return Err(A2aError::invalid_params("pesan teks kosong"));
    }
    Ok((text, message.message_id.clone()))
}

fn resolve_tenant(req: &SendMessageRequest, snap: &Snapshot) -> Result<String, A2aError> {
    match req.tenant.as_deref() {
        Some(tenant) => {
            if snap.agents.iter().any(|a| a.id == tenant) {
                Ok(tenant.to_string())
            } else {
                Err(A2aError::invalid_params(format!(
                    "tenant tidak dikenal: {tenant}"
                )))
            }
        }
        None => Ok("task-agent".to_string()),
    }
}

fn append_history(row: &mut A2aTask, message: &Message) {
    let mut history: Vec<Message> = serde_json::from_str(&row.history_json).unwrap_or_default();
    history.push(message.clone());
    row.history_json = serde_json::to_string(&history).unwrap_or_else(|_| "[]".to_string());
}

/// One blocking store pass for a follow-up on an existing task.
/// Returns the task to answer with.
/// Pin the stored "failed" override on a row, record the
/// follow-up message, and return the fresh (FAILED) task.
async fn fail_row(
    state: &AppState,
    row: &A2aTask,
    message: &Message,
    history_length: Option<u32>,
) -> Result<Task, A2aError> {
    let row_id = row.id.clone();
    let message = message.clone();
    with_store(state, move |store| {
        store.set_a2a_task_state(&row_id, "failed");
        if let Some(mut row) = store.a2a_task(&row_id) {
            append_history(&mut row, &message);
            store.upsert_a2a_task(row);
        }
    })
    .await?;
    let snap = snapshot_of(state).await?;
    let row = snap
        .a2a_tasks
        .iter()
        .find(|r| r.id == row.id)
        .ok_or_else(|| A2aError::task_not_found(&row.id))?;
    Ok(task_for(row, &snap, history_length))
}

async fn follow_up(
    state: &AppState,
    req: &SendMessageRequest,
    _text: &str,
    history_length: Option<u32>,
) -> Result<Task, A2aError> {
    let task_id = req.message.task_id.clone().unwrap_or_default();
    let snap = snapshot_of(state).await?;
    let row = snap
        .a2a_tasks
        .iter()
        .find(|r| r.id == task_id)
        .cloned()
        .ok_or_else(|| A2aError::task_not_found(&task_id))?;
    let task = task_for(&row, &snap, history_length);
    let message = req.message.clone();
    // The approval id lives on the run the report finished, not
    // on the row (the runner API writes the run, never the row),
    // so resolve it from the latest run for this queue item when
    // the row does not carry it.
    let approval_id = row.approval_id.clone().or_else(|| {
        row.queue_id.as_deref().and_then(|qid| {
            snap.runner_runs
                .iter()
                .filter(|r| r.queue_id == qid)
                .last()
                .and_then(|r| r.approval_id.clone())
        })
    });
    let approval = approval_id
        .as_deref()
        .and_then(|ap| snap.approvals.iter().find(|a| a.id == ap));
    // A rejected approval fails the task the moment Arya decides
    // it, so the derived state is already FAILED when the
    // follow-up arrives: answer the FAILED task (and pin the
    // stored override) instead of erroring on "terminal".
    if let Some(ap) = approval {
        if ap.status == ApprovalStatus::Rejected && row.state != "failed" {
            return fail_row(state, &row, &message, history_length).await;
        }
    }
    if task.status.state.is_terminal() {
        return Err(A2aError::unsupported_operation(
            "task sudah terminal, tidak bisa ditindaklanjuti",
        ));
    }
    if task.status.state == TaskState::InputRequired {
        let Some(approval) = approval else {
            // INPUT_REQUIRED with no approval row: nothing to
            // resume from; answer the current task.
            return Ok(task);
        };
        match approval.status {
            ApprovalStatus::Pending => {
                // Still waiting: record the message, answer the
                // current INPUT_REQUIRED task.
                let row_id = row.id.clone();
                with_store(state, move |store| {
                    if let Some(mut row) = store.a2a_task(&row_id) {
                        append_history(&mut row, &message);
                        store.upsert_a2a_task(row);
                    }
                })
                .await?;
                Ok(task)
            }
            ApprovalStatus::Approved => {
                // Resume: re-queue the item, clear the stored
                // override, record the message.
                let row_id = row.id.clone();
                let queue_id = row.queue_id.clone();
                with_store(state, move |store| {
                    if let Some(queue_id) = queue_id.as_deref() {
                        store.requeue_queue_item(queue_id);
                    }
                    store.set_a2a_task_state(&row_id, "");
                    if let Some(mut row) = store.a2a_task(&row_id) {
                        append_history(&mut row, &message);
                        store.upsert_a2a_task(row);
                    }
                })
                .await?;
                let snap = snapshot_of(state).await?;
                let row = snap
                    .a2a_tasks
                    .iter()
                    .find(|r| r.id == task_id)
                    .ok_or_else(|| A2aError::task_not_found(&task_id))?;
                Ok(task_for(row, &snap, history_length))
            }
            ApprovalStatus::Rejected => {
                // Defensive fallback: a rejected approval
                // normally derives FAILED before this branch is
                // reached (handled above).
                fail_row(state, &row, &message, history_length).await
            }
        }
    } else {
        // In-flight follow-up: record the message, answer the
        // current task.
        let row_id = row.id.clone();
        with_store(state, move |store| {
            if let Some(mut row) = store.a2a_task(&row_id) {
                append_history(&mut row, &message);
                store.upsert_a2a_task(row);
            }
        })
        .await?;
        Ok(task)
    }
}

struct CreatedInbound {
    row_id: String,
    rejected: bool,
}

/// Create a new inbound task: policy check FIRST, then the board
/// task + queue item + A2A row, all in one store lock hold. A
/// refused/failed policy decision creates only a REJECTED row
/// (no board task, no queue item).
async fn create_inbound(
    state: &AppState,
    req: &SendMessageRequest,
    text: &str,
    agent_id: &str,
) -> Result<CreatedInbound, A2aError> {
    let snap = snapshot_of(state).await?;
    let agent_name = snap
        .agents
        .iter()
        .find(|a| a.id == agent_id)
        .map(|a| a.name.to_string())
        .ok_or_else(|| A2aError::invalid_params(format!("agent tidak dikenal: {agent_id}")))?;
    let first_project = snap.projects.first().map(|p| p.id.clone());
    let context_id = req
        .message
        .context_id
        .clone()
        .filter(|c| !c.trim().is_empty())
        .unwrap_or_else(|| format!("ctx-{}", random_hex()));
    let message = req.message.clone();
    let text = text.to_string();
    let agent_id = agent_id.to_string();
    let suffix = random_hex();
    let created = with_store(state, move |store| {
        let decision = store.evaluate_and_audit(
            "a2a_delegate",
            None,
            &agent_name,
            InitiatorKind::Agent,
            &text,
            first_project.as_deref(),
        );
        let n = store.take_next_a2a_num();
        let row_id = format!("a2a-{n}-{suffix}");
        let mut row = A2aTask {
            id: row_id.clone(),
            context_id: context_id.clone(),
            queue_id: None,
            paws_task_id: None,
            direction: A2aDirection::In,
            agent_id: agent_id.clone(),
            remote_agent_id: None,
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: serde_json::to_string(&vec![message.clone()])
                .unwrap_or_else(|_| "[]".to_string()),
            result_text: None,
            error: None,
        };
        match decision {
            PolicyDecision::Permitted => {
                let project_id = match store.projects().into_iter().next() {
                    Some(p) => p.id,
                    None => store.add_project("Paws Rewrite"),
                };
                let title: String = text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(120)
                    .collect();
                let title = if title.trim().is_empty() {
                    text.clone()
                } else {
                    title
                };
                let task_id = store.add_task(&project_id, &title);
                store.update_task(
                    &task_id,
                    paws_core::TaskUpdate {
                        description: Some(text.clone()),
                        ..Default::default()
                    },
                );
                store.delegate_task_with_runner(&task_id, &agent_name, None);
                let queue_id = store
                    .queue_items()
                    .into_iter()
                    .rev()
                    .find(|q| q.task_id.as_deref() == Some(task_id.as_str()))
                    .map(|q| q.id);
                row.queue_id = queue_id;
                row.paws_task_id = Some(task_id);
                store.upsert_a2a_task(row);
                CreatedInbound {
                    row_id,
                    rejected: false,
                }
            }
            PolicyDecision::Refused | PolicyDecision::Failed => {
                row.state = "rejected".to_string();
                store.upsert_a2a_task(row);
                CreatedInbound {
                    row_id,
                    rejected: true,
                }
            }
        }
    })
    .await?;
    if created.rejected {
        broadcast(state, "a2a.task", &created.row_id, "");
    } else {
        broadcast(state, "a2a.task", &created.row_id, "");
        broadcast(state, "task.created", "", "");
        broadcast(state, "queue.updated", "", "");
    }
    Ok(created)
}

/// Poll the store until the task is terminal/interrupted or the
/// block cap (`PAWS_A2A_BLOCK_SECS`) is hit, then answer with the
/// current task. The cap is a documented deviation: a blocking
/// send never hangs forever.
async fn poll_until_settled(
    state: &AppState,
    row_id: &str,
    history_length: Option<u32>,
) -> Result<Task, A2aError> {
    let block_secs = state.a2a_block_secs;
    let start = tokio::time::Instant::now();
    let mut last: Option<Task> = None;
    loop {
        if let Ok(snap) = snapshot_of(state).await {
            if let Some(row) = snap.a2a_tasks.iter().find(|r| r.id == row_id) {
                let task = task_for(row, &snap, history_length);
                let done = task.status.state.is_terminal() || task.status.state.is_interrupted();
                last = Some(task);
                if done {
                    break;
                }
            } else {
                break;
            }
        }
        if start.elapsed().as_secs() >= block_secs {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    last.ok_or_else(|| A2aError::task_not_found(row_id))
}

/// Shared SendMessage core: validate, follow up or create, then
/// block (unless `return_immediately`). Returns the task to
/// answer with.
async fn handle_send(state: &AppState, req: &SendMessageRequest) -> Result<Task, A2aError> {
    let (text, _message_id) = validate_send_request(req)?;
    let snap = snapshot_of(state).await?;
    let agent_id = resolve_tenant(req, &snap)?;
    let history_length = req.configuration.as_ref().and_then(|c| c.history_length);
    let return_immediately = req
        .configuration
        .as_ref()
        .map(|c| c.return_immediately())
        .unwrap_or(false);
    if req
        .message
        .task_id
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty())
    {
        return follow_up(state, req, &text, history_length).await;
    }
    let created = create_inbound(state, req, &text, &agent_id).await?;
    if created.rejected || return_immediately {
        let snap = snapshot_of(state).await?;
        let row = snap
            .a2a_tasks
            .iter()
            .find(|r| r.id == created.row_id)
            .ok_or_else(|| A2aError::task_not_found(&created.row_id))?;
        return Ok(task_for(row, &snap, history_length));
    }
    poll_until_settled(state, &created.row_id, history_length).await
}

// ---------------------------------------------------------------- streaming

/// SSE stream for one task: first frame `{"task": ...}`, then a
/// `{"statusUpdate": ...}` frame on every state change, an
/// `{"artifactUpdate": ...}` frame + a final `{"task": ...}` frame
/// on completion, and close at terminal/interrupted or at the
/// block cap (`PAWS_A2A_BLOCK_SECS`, same documented deviation as
/// the blocking send).
fn stream_task_response(state: AppState, row_id: String, first: Task) -> Response {
    let (tx, rx) = mpsc::channel::<Event>(16);
    let block_secs = state.a2a_block_secs;
    tokio::spawn(async move {
        let mut last_state = first.status.state;
        let first_frame = StreamResponse {
            task: Some(first),
            message: None,
            status_update: None,
            artifact_update: None,
        };
        if tx
            .send(Event::default().data(serde_json::to_string(&first_frame).unwrap_or_default()))
            .await
            .is_err()
        {
            return;
        }
        let start = tokio::time::Instant::now();
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let snap = match snapshot_of(&state).await {
                Ok(snap) => snap,
                Err(_) => {
                    if start.elapsed().as_secs() >= block_secs {
                        break;
                    }
                    continue;
                }
            };
            let Some(row) = snap.a2a_tasks.iter().find(|r| r.id == row_id) else {
                break;
            };
            let task = task_for(row, &snap, None);
            if task.status.state != last_state {
                let frame = StreamResponse {
                    task: None,
                    message: None,
                    status_update: Some(TaskStatusUpdateEvent {
                        task_id: row.id.clone(),
                        context_id: row.context_id.clone(),
                        status: task.status.clone(),
                        metadata: None,
                    }),
                    artifact_update: None,
                };
                if tx
                    .send(Event::default().data(serde_json::to_string(&frame).unwrap_or_default()))
                    .await
                    .is_err()
                {
                    return;
                }
                last_state = task.status.state;
            }
            if task.status.state.is_terminal() || task.status.state.is_interrupted() {
                // The terminal branch breaks right after the final
                // task frame, so the artifact is sent at most once
                // without a flag.
                if let Some(artifact) = task.artifacts.as_ref().and_then(|a| a.first()) {
                    let frame = StreamResponse {
                        task: None,
                        message: None,
                        status_update: None,
                        artifact_update: Some(TaskArtifactUpdateEvent {
                            task_id: row.id.clone(),
                            context_id: row.context_id.clone(),
                            artifact: artifact.clone(),
                            append: Some(false),
                            last_chunk: Some(true),
                            metadata: None,
                        }),
                    };
                    if tx
                        .send(
                            Event::default()
                                .data(serde_json::to_string(&frame).unwrap_or_default()),
                        )
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                let frame = StreamResponse {
                    task: Some(task),
                    message: None,
                    status_update: None,
                    artifact_update: None,
                };
                let _ = tx
                    .send(Event::default().data(serde_json::to_string(&frame).unwrap_or_default()))
                    .await;
                break;
            }
            if start.elapsed().as_secs() >= block_secs {
                let frame = StreamResponse {
                    task: Some(task),
                    message: None,
                    status_update: None,
                    artifact_update: None,
                };
                let _ = tx
                    .send(Event::default().data(serde_json::to_string(&frame).unwrap_or_default()))
                    .await;
                break;
            }
        }
    });
    let stream = ReceiverStream::new(rx).map(|event| Ok::<Event, std::convert::Infallible>(event));
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

// ---------------------------------------------------------------- shared reads

#[derive(Deserialize)]
pub(crate) struct GetTaskParams {
    id: Option<String>,
    #[serde(rename = "historyLength")]
    history_length: Option<u32>,
}

#[derive(Deserialize)]
pub(crate) struct ListTasksParams {
    #[serde(rename = "contextId")]
    context_id: Option<String>,
    status: Option<String>,
    #[serde(rename = "pageSize")]
    page_size: Option<u32>,
    #[serde(rename = "pageToken")]
    page_token: Option<String>,
}

#[derive(Deserialize)]
struct CancelParams {
    id: Option<String>,
}

fn list_tasks_response(snap: &Snapshot, params: &ListTasksParams) -> Result<Value, A2aError> {
    let status_filter = match &params.status {
        Some(s) => Some(
            TaskState::parse(s)
                .ok_or_else(|| A2aError::invalid_params(format!("status tidak dikenal: {s}")))?,
        ),
        None => None,
    };
    // v1 has no real pagination token: always the first page.
    let _ = &params.page_token;
    let page_size = params.page_size.unwrap_or(50).clamp(1, 100);
    let mut tasks: Vec<Task> = snap
        .a2a_tasks
        .iter()
        .filter(|r| r.direction == A2aDirection::In)
        .filter(|r| {
            params
                .context_id
                .as_deref()
                .map(|c| r.context_id == c)
                .unwrap_or(true)
        })
        .map(|r| task_for(r, snap, None))
        .filter(|t| status_filter.map(|s| t.status.state == s).unwrap_or(true))
        .collect();
    let total = tasks.len();
    tasks.truncate(page_size as usize);
    Ok(json!({
        "tasks": tasks,
        "totalSize": total,
        "pageSize": page_size,
        "nextPageToken": "",
    }))
}

async fn cancel_task(state: &AppState, id: &str) -> Result<Task, A2aError> {
    let snap = snapshot_of(state).await?;
    let row = snap
        .a2a_tasks
        .iter()
        .find(|r| r.id == id)
        .cloned()
        .ok_or_else(|| A2aError::task_not_found(id))?;
    let task = task_for(&row, &snap, None);
    if task.status.state.is_terminal() {
        return Err(A2aError::task_not_cancelable(id));
    }
    let row_id = row.id.clone();
    let queue_id = row.queue_id.clone();
    let paws_task_id = row.paws_task_id.clone();
    let row_id_for_store = row_id.clone();
    with_store(state, move |store| {
        // The queue item of an INPUT_REQUIRED task is already
        // Done, so `cancel_queue_item` refuses it; the stored
        // "canceled" override is what flips the derived state.
        if let Some(queue_id) = queue_id.as_deref() {
            store.cancel_queue_item(queue_id);
        }
        if let Some(task_id) = paws_task_id.as_deref() {
            store.move_task(task_id, CoreTaskStatus::Todo);
        }
        store.set_a2a_task_state(&row_id_for_store, "canceled");
    })
    .await?;
    broadcast(state, "a2a.task", &row_id, "");
    let snap = snapshot_of(state).await?;
    let row = snap
        .a2a_tasks
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| A2aError::task_not_found(id))?;
    Ok(task_for(row, &snap, None))
}

// ---------------------------------------------------------------- JSON-RPC

/// Auth failure over JSON-RPC: HTTP 401 with a JSON-RPC error
/// object. The code reuses -32001 (`TaskNotFoundError`): auth is
/// not in the A2A error table, and the task decision is to answer
/// 401 with this code rather than invent a new one.
const ERR_UNAUTHORIZED: i64 = -32001;

/// `POST /a2a/rpc`: JSON-RPC binding (§9). Application errors
/// carry the A2A code in the body and the §5.4 HTTP status on the
/// response (404 for TaskNotFound/MethodNotFound, 400 for the
/// rest, 500 for internal); the gate answers 503/401.
pub async fn json_rpc(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            return rpc_err(
                StatusCode::BAD_REQUEST,
                Value::Null,
                ERR_PARSE,
                "JSON tidak valid",
            );
        }
    };
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    if value.get("jsonrpc").and_then(|v| v.as_str()) != Some("2.0") {
        return rpc_err(
            StatusCode::BAD_REQUEST,
            id,
            ERR_INVALID_REQUEST,
            "jsonrpc harus \"2.0\"",
        );
    }
    let method = match value.get("method").and_then(|v| v.as_str()) {
        Some(method) => method.to_string(),
        None => {
            return rpc_err(
                StatusCode::BAD_REQUEST,
                id,
                ERR_INVALID_REQUEST,
                "method wajib diisi",
            );
        }
    };
    match a2a_gate(&state).await {
        Gate::NotConfigured => {
            return rpc_err(
                StatusCode::SERVICE_UNAVAILABLE,
                id,
                ERR_INTERNAL,
                "A2A server not configured",
            );
        }
        Gate::Disabled => {
            return rpc_err(
                StatusCode::SERVICE_UNAVAILABLE,
                id,
                ERR_INTERNAL,
                "A2A server disabled",
            );
        }
        Gate::Pass => {}
    }
    if let Err(err) = version_check(&headers) {
        return rpc_err_from(id, &err);
    }
    if !valid_bearer_token(&state.a2a_token, &headers) {
        return rpc_err(
            StatusCode::UNAUTHORIZED,
            id,
            ERR_UNAUTHORIZED,
            "Unauthorized: Bearer token A2A tidak valid",
        );
    }
    let params = value.get("params").cloned().unwrap_or(Value::Null);
    match method.as_str() {
        "SendMessage" => {
            let req: SendMessageRequest = match serde_json::from_value(params) {
                Ok(req) => req,
                Err(_) => {
                    return rpc_err(
                        StatusCode::BAD_REQUEST,
                        id,
                        ERR_INVALID_PARAMS,
                        "params harus SendMessageRequest",
                    );
                }
            };
            match handle_send(&state, &req).await {
                Ok(task) => rpc_ok(id, json!({"task": task})),
                Err(err) => rpc_err_from(id, &err),
            }
        }
        "SendStreamingMessage" => {
            let req: SendMessageRequest = match serde_json::from_value(params) {
                Ok(req) => req,
                Err(_) => {
                    return rpc_err(
                        StatusCode::BAD_REQUEST,
                        id,
                        ERR_INVALID_PARAMS,
                        "params harus SendMessageRequest",
                    );
                }
            };
            // Create exactly like SendMessage, then stream the
            // task instead of blocking on it.
            match handle_send_with_block(&state, &req, true).await {
                Ok(task) => stream_task_response(state, task.id.clone(), task),
                Err(err) => rpc_err_from(id, &err),
            }
        }
        "GetTask" => {
            let req: GetTaskParams = match serde_json::from_value(params) {
                Ok(req) => req,
                Err(_) => {
                    return rpc_err(
                        StatusCode::BAD_REQUEST,
                        id,
                        ERR_INVALID_PARAMS,
                        "params harus {id}",
                    );
                }
            };
            let Some(task_id) = req.id.filter(|t| !t.trim().is_empty()) else {
                return rpc_err(
                    StatusCode::BAD_REQUEST,
                    id,
                    ERR_INVALID_PARAMS,
                    "params.id wajib diisi",
                );
            };
            match snapshot_of(&state).await {
                Ok(snap) => match snap.a2a_tasks.iter().find(|r| r.id == task_id) {
                    Some(row) => rpc_ok(id, json!(task_for(row, &snap, req.history_length))),
                    None => rpc_err_from(id, &A2aError::task_not_found(&task_id)),
                },
                Err(err) => rpc_err_from(id, &err),
            }
        }
        "ListTasks" => {
            let req: ListTasksParams = match serde_json::from_value(params) {
                Ok(req) => req,
                Err(_) => {
                    return rpc_err(
                        StatusCode::BAD_REQUEST,
                        id,
                        ERR_INVALID_PARAMS,
                        "params harus ListTasks",
                    );
                }
            };
            match snapshot_of(&state).await {
                Ok(snap) => match list_tasks_response(&snap, &req) {
                    Ok(result) => rpc_ok(id, result),
                    Err(err) => rpc_err_from(id, &err),
                },
                Err(err) => rpc_err_from(id, &err),
            }
        }
        "CancelTask" => {
            let req: CancelParams = match serde_json::from_value(params) {
                Ok(req) => req,
                Err(_) => {
                    return rpc_err(
                        StatusCode::BAD_REQUEST,
                        id,
                        ERR_INVALID_PARAMS,
                        "params harus {id}",
                    );
                }
            };
            let Some(task_id) = req.id.filter(|t| !t.trim().is_empty()) else {
                return rpc_err(
                    StatusCode::BAD_REQUEST,
                    id,
                    ERR_INVALID_PARAMS,
                    "params.id wajib diisi",
                );
            };
            match cancel_task(&state, &task_id).await {
                Ok(task) => rpc_ok(id, json!(task)),
                Err(err) => rpc_err_from(id, &err),
            }
        }
        "SubscribeToTask" => {
            let req: GetTaskParams = match serde_json::from_value(params) {
                Ok(req) => req,
                Err(_) => {
                    return rpc_err(
                        StatusCode::BAD_REQUEST,
                        id,
                        ERR_INVALID_PARAMS,
                        "params harus {id}",
                    );
                }
            };
            let Some(task_id) = req.id.filter(|t| !t.trim().is_empty()) else {
                return rpc_err(
                    StatusCode::BAD_REQUEST,
                    id,
                    ERR_INVALID_PARAMS,
                    "params.id wajib diisi",
                );
            };
            match snapshot_of(&state).await {
                Ok(snap) => match snap.a2a_tasks.iter().find(|r| r.id == task_id) {
                    Some(row) => {
                        let task = task_for(row, &snap, req.history_length);
                        if task.status.state.is_terminal() {
                            rpc_err_from(
                                id,
                                &A2aError::unsupported_operation(
                                    "task sudah terminal, tidak bisa di-subscribe",
                                ),
                            )
                        } else {
                            stream_task_response(state, task.id.clone(), task)
                        }
                    }
                    None => rpc_err_from(id, &A2aError::task_not_found(&task_id)),
                },
                Err(err) => rpc_err_from(id, &err),
            }
        }
        "GetExtendedAgentCard" => rpc_err(
            StatusCode::BAD_REQUEST,
            id,
            ERR_UNSUPPORTED_OPERATION,
            "Extended Agent Card tidak dikonfigurasi",
        ),
        _ => rpc_err(
            StatusCode::NOT_FOUND,
            id,
            ERR_METHOD_NOT_FOUND,
            &format!("method tidak dikenal: {method}"),
        ),
    }
}

/// Shared SendMessage core with an explicit block switch: the
/// streaming entry point forces immediate return (it streams the
/// task instead of blocking on it).
async fn handle_send_with_block(
    state: &AppState,
    req: &SendMessageRequest,
    force_immediate: bool,
) -> Result<Task, A2aError> {
    let (text, _message_id) = validate_send_request(req)?;
    let snap = snapshot_of(state).await?;
    let agent_id = resolve_tenant(req, &snap)?;
    let history_length = req.configuration.as_ref().and_then(|c| c.history_length);
    let return_immediately = req
        .configuration
        .as_ref()
        .map(|c| c.return_immediately())
        .unwrap_or(false);
    if req
        .message
        .task_id
        .as_deref()
        .is_some_and(|t| !t.trim().is_empty())
    {
        return follow_up(state, req, &text, history_length).await;
    }
    let created = create_inbound(state, req, &text, &agent_id).await?;
    if created.rejected || return_immediately || force_immediate {
        let snap = snapshot_of(state).await?;
        let row = snap
            .a2a_tasks
            .iter()
            .find(|r| r.id == created.row_id)
            .ok_or_else(|| A2aError::task_not_found(&created.row_id))?;
        return Ok(task_for(row, &snap, history_length));
    }
    poll_until_settled(state, &created.row_id, history_length).await
}

// ---------------------------------------------------------------- REST

/// Gate + version + auth for the REST binding. `Err` is the
/// response to answer with (503/400/401, google.rpc.Status shape).
async fn rest_gate(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    match a2a_gate(state).await {
        Gate::NotConfigured => {
            return Err(rest_error(
                &A2aError::new(
                    ERR_INTERNAL,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "UNAVAILABLE",
                    "A2A server not configured".to_string(),
                ),
                None,
            ));
        }
        Gate::Disabled => {
            return Err(rest_error(
                &A2aError::new(
                    ERR_INTERNAL,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "UNAVAILABLE",
                    "A2A server disabled".to_string(),
                ),
                None,
            ));
        }
        Gate::Pass => {}
    }
    if let Err(err) = version_check(headers) {
        return Err(rest_error(&err, None));
    }
    if !valid_bearer_token(&state.a2a_token, headers) {
        return Err(rest_error(
            &A2aError::new(
                ERR_UNAUTHORIZED,
                StatusCode::UNAUTHORIZED,
                "UNAUTHENTICATED",
                "Unauthorized: Bearer token A2A tidak valid".to_string(),
            ),
            None,
        ));
    }
    Ok(())
}

/// `POST /message:send`: the REST binding of SendMessage.
/// Response `Content-Type: application/a2a+json`.
pub async fn rest_send_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Err(resp) = rest_gate(&state, &headers).await {
        return resp;
    }
    let req: SendMessageRequest = match serde_json::from_slice(&body) {
        Ok(req) => req,
        Err(_) => {
            return rest_error(&A2aError::invalid_params("body JSON tidak valid"), None);
        }
    };
    match handle_send(&state, &req).await {
        Ok(task) => rest_response(StatusCode::OK, json!({"task": task})),
        Err(err) => rest_error(&err, req.message.task_id.as_deref()),
    }
}

/// `POST /message:stream`: create like SendMessage, then SSE.
pub async fn rest_send_streaming(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    if let Err(resp) = rest_gate(&state, &headers).await {
        return resp;
    }
    let req: SendMessageRequest = match serde_json::from_slice(&body) {
        Ok(req) => req,
        Err(_) => {
            return rest_error(&A2aError::invalid_params("body JSON tidak valid"), None);
        }
    };
    match handle_send_with_block(&state, &req, true).await {
        Ok(task) => stream_task_response(state, task.id.clone(), task),
        Err(err) => rest_error(&err, req.message.task_id.as_deref()),
    }
}

/// `GET /tasks/{id}` (registered as `/tasks/{*rest}`; see the
/// module docs for why the suffix form cannot be literal).
pub async fn rest_get_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(rest): Path<String>,
    Query(query): Query<GetTaskParams>,
) -> Response {
    if let Err(resp) = rest_gate(&state, &headers).await {
        return resp;
    }
    if rest.contains('/') || rest.contains(':') || rest.trim().is_empty() {
        return rest_error(&A2aError::task_not_found(&rest), None);
    }
    match snapshot_of(&state).await {
        Ok(snap) => match snap.a2a_tasks.iter().find(|r| r.id == rest) {
            Some(row) => rest_response(
                StatusCode::OK,
                json!(task_for(row, &snap, query.history_length)),
            ),
            None => rest_error(&A2aError::task_not_found(&rest), Some(&rest)),
        },
        Err(err) => rest_error(&err, None),
    }
}

/// `GET /tasks?contextId&status&pageSize&pageToken`.
/// Phase 16 defect 2: this path is also the UI Tasks page, and
/// Axum routes win over the SPA fallback, so a bare `GET /tasks`
/// used to answer browsers with the A2A gate (503 disabled /
/// 401 no Bearer) instead of the app. Negotiate on `Accept`
/// before any gate: browsers always send `text/html`, A2A/HTTP
/// clients never do, so `text/html` gets the SPA (exactly the
/// `spa_fallback` code path, no duplicated dist logic) and
/// anything else gets the A2A list endpoint as before.
fn wants_spa(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map_or(false, |v| v.contains("text/html"))
}

pub async fn rest_list_tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    Query(query): Query<ListTasksParams>,
) -> Response {
    if wants_spa(&headers) {
        return crate::spa_fallback(uri).await;
    }
    if let Err(resp) = rest_gate(&state, &headers).await {
        return resp;
    }
    match snapshot_of(&state).await {
        Ok(snap) => match list_tasks_response(&snap, &query) {
            Ok(result) => rest_response(StatusCode::OK, result),
            Err(err) => rest_error(&err, None),
        },
        Err(err) => rest_error(&err, None),
    }
}

/// `POST /tasks/{id}:cancel` / `POST /tasks/{id}:subscribe`
/// (registered as `/tasks/{*rest}`; the suffix is parsed here).
pub async fn rest_task_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(rest): Path<String>,
) -> Response {
    if let Err(resp) = rest_gate(&state, &headers).await {
        return resp;
    }
    if let Some(id) = rest.strip_suffix(":cancel") {
        if id.contains('/') || id.trim().is_empty() {
            return rest_error(&A2aError::task_not_found(&rest), None);
        }
        return match cancel_task(&state, id).await {
            Ok(task) => rest_response(StatusCode::OK, json!(task)),
            Err(err) => rest_error(&err, Some(id)),
        };
    }
    if let Some(id) = rest.strip_suffix(":subscribe") {
        if id.contains('/') || id.trim().is_empty() {
            return rest_error(&A2aError::task_not_found(&rest), None);
        }
        return match snapshot_of(&state).await {
            Ok(snap) => match snap.a2a_tasks.iter().find(|r| r.id == id) {
                Some(row) => {
                    let task = task_for(row, &snap, None);
                    if task.status.state.is_terminal() {
                        rest_error(
                            &A2aError::unsupported_operation(
                                "task sudah terminal, tidak bisa di-subscribe",
                            ),
                            Some(id),
                        )
                    } else {
                        stream_task_response(state, task.id.clone(), task)
                    }
                }
                None => rest_error(&A2aError::task_not_found(id), Some(id)),
            },
            Err(err) => rest_error(&err, None),
        };
    }
    rest_error(&A2aError::task_not_found(&rest), None)
}

/// `GET /extendedAgentCard`: not configured, always
/// `UnsupportedOperationError` (HTTP 400, ErrorInfo
/// `UNSUPPORTED_OPERATION`).
pub async fn rest_extended_card(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(resp) = rest_gate(&state, &headers).await {
        return resp;
    }
    rest_error(
        &A2aError::unsupported_operation("Extended Agent Card tidak dikonfigurasi"),
        None,
    )
}

// ---------------------------------------------------------------- management API

fn public_base_url() -> Option<String> {
    std::env::var("PAWS_PUBLIC_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| v.trim_end_matches('/').to_string())
}

/// `GET /api/a2a/status` (Paws session): server status for the
/// Settings card. `server_url` is `PAWS_PUBLIC_URL` when set,
/// else null; `last_error` is the A2A client watcher's last
/// failure, else null.
pub async fn api_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let enabled = *state.a2a_enabled.lock().await;
    let last_error = state.a2a_last_error.lock().await.clone();
    let snap = snapshot_of(&state).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca state"})),
        )
    })?;
    Ok(Json(json!({
        "a2a_token_configured": state.a2a_token.is_some(),
        "enabled": enabled,
        "server_url": public_base_url(),
        "remote_count": snap.remote_agents.len(),
        "last_error": last_error,
    })))
}

#[derive(Deserialize)]
pub(crate) struct ToggleBody {
    enabled: bool,
}

/// `POST /api/a2a/toggle` (Paws session): flip the server on/off.
/// Like the Hermes switch, this is in-memory only (default OFF).
pub async fn api_toggle(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ToggleBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    *state.a2a_enabled.lock().await = body.enabled;
    tracing::info!(
        "A2A server {}",
        if body.enabled {
            "dinyalakan"
        } else {
            "dimatikan"
        }
    );
    Ok(Json(json!({"ok": true, "enabled": body.enabled})))
}

/// The public shape of one remote agent: the token value is never
/// included (only `has_token`).
pub fn remote_public_record(remote: &paws_core::RemoteAgent) -> Value {
    let skills: Vec<Value> = serde_json::from_str::<AgentCard>(&remote.card_json)
        .map(|card| {
            card.skills
                .into_iter()
                .map(|s| json!({"id": s.id, "name": s.name, "description": s.description}))
                .collect()
        })
        .unwrap_or_default();
    json!({
        "id": remote.id,
        "name": remote.name,
        "card_url": remote.card_url,
        "endpoint_url": remote.endpoint_url,
        "protocol_binding": remote.protocol_binding,
        "tenant": remote.tenant,
        "skills": skills,
        "has_token": remote.has_token,
    })
}

/// `GET /api/a2a/remotes` (Paws session).
pub async fn api_list_remotes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let snap = snapshot_of(&state).await.map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": "gagal membaca state"})),
        )
    })?;
    let remotes: Vec<Value> = snap
        .remote_agents
        .iter()
        .map(remote_public_record)
        .collect();
    Ok(Json(json!({"remotes": remotes})))
}

/// Validate a fetched agent card: required fields (`name`,
/// `version`, `supportedInterfaces` non-empty with `url` +
/// `protocolBinding` + `protocolVersion`, `skills` non-empty,
/// `capabilities`, `defaultInputModes`/`defaultOutputModes`
/// non-empty).
pub fn validate_agent_card(value: &Value) -> Result<AgentCard, String> {
    let card: AgentCard =
        serde_json::from_value(value.clone()).map_err(|e| format!("kartu tidak valid: {e}"))?;
    if card.name.trim().is_empty() {
        return Err("kartu tidak valid: name kosong".to_string());
    }
    if card.version.trim().is_empty() {
        return Err("kartu tidak valid: version kosong".to_string());
    }
    if card.supported_interfaces.is_empty() {
        return Err("kartu tidak valid: supportedInterfaces kosong".to_string());
    }
    for iface in &card.supported_interfaces {
        if iface.url.trim().is_empty()
            || iface.protocol_binding.trim().is_empty()
            || iface.protocol_version.trim().is_empty()
        {
            return Err("kartu tidak valid: supportedInterface tidak lengkap".to_string());
        }
    }
    if card.skills.is_empty() {
        return Err("kartu tidak valid: skills kosong".to_string());
    }
    for skill in &card.skills {
        if skill.id.trim().is_empty() || skill.name.trim().is_empty() {
            return Err("kartu tidak valid: skill tidak lengkap".to_string());
        }
    }
    if card.default_input_modes.is_empty() || card.default_output_modes.is_empty() {
        return Err("kartu tidak valid: defaultInputModes/defaultOutputModes kosong".to_string());
    }
    Ok(card)
}

/// Pick the endpoint for a remote card: the FIRST `HTTP+JSON`
/// interface when one exists, else the FIRST `JSONRPC` interface.
/// The choice is recorded as the remote's `endpoint_url` +
/// `protocol_binding`.
pub fn pick_endpoint(card: &AgentCard) -> Option<(String, String, Option<String>)> {
    let iface = card
        .supported_interfaces
        .iter()
        .find(|i| i.protocol_binding == "HTTP+JSON")
        .or_else(|| {
            card.supported_interfaces
                .iter()
                .find(|i| i.protocol_binding == "JSONRPC")
        })?;
    Some((
        iface.url.clone(),
        iface.protocol_binding.clone(),
        iface.tenant.clone(),
    ))
}

#[derive(Deserialize)]
pub(crate) struct AddRemoteBody {
    pub(crate) card_url: String,
    #[serde(default)]
    pub(crate) token: Option<String>,
}

fn remote_error(status: StatusCode, code: &str, message: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"error": message, "code": code})))
}

/// `POST /api/a2a/remotes` (Paws session): fetch the card
/// server-side (10s timeout, `A2A-Version: 1.0`), validate it,
/// store it with the optional token, and return the public
/// record. Invalid/unreachable → 400 `{error, code}`.
pub async fn api_add_remote(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AddRemoteBody>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let card_url = body.card_url.trim().to_string();
    if card_url.is_empty() {
        return Err(remote_error(
            StatusCode::BAD_REQUEST,
            "invalid_card",
            "card_url wajib diisi",
        ));
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| {
            remote_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "card_unreachable",
                "gagal membuat HTTP client",
            )
        })?;
    let resp = client
        .get(&card_url)
        .header("A2A-Version", "1.0")
        .send()
        .await
        .map_err(|_| {
            remote_error(
                StatusCode::BAD_REQUEST,
                "card_unreachable",
                "kartu tidak bisa dijangkau",
            )
        })?;
    if !resp.status().is_success() {
        return Err(remote_error(
            StatusCode::BAD_REQUEST,
            "card_unreachable",
            &format!("kartu menjawab HTTP {}", resp.status()),
        ));
    }
    let value: Value = resp
        .json()
        .await
        .map_err(|_| remote_error(StatusCode::BAD_REQUEST, "invalid_card", "kartu bukan JSON"))?;
    let card = validate_agent_card(&value)
        .map_err(|message| remote_error(StatusCode::BAD_REQUEST, "invalid_card", &message))?;
    let Some((endpoint_url, protocol_binding, tenant)) = pick_endpoint(&card) else {
        return Err(remote_error(
            StatusCode::BAD_REQUEST,
            "invalid_card",
            "kartu tidak punya supportedInterface JSONRPC atau HTTP+JSON",
        ));
    };
    let card_json = serde_json::to_string(&value).unwrap_or_default();
    let name = card.name.clone();
    let token = body.token.filter(|t| !t.trim().is_empty());
    let id = with_store(&state, move |store| {
        store.add_remote_agent(
            &name,
            &card_url,
            &card_json,
            &endpoint_url,
            &protocol_binding,
            tenant,
            token,
        )
    })
    .await
    .map_err(|_| {
        remote_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_card",
            "gagal menyimpan remote",
        )
    })?;
    let snap = snapshot_of(&state).await.map_err(|_| {
        remote_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_card",
            "gagal membaca state",
        )
    })?;
    let remote = snap
        .remote_agents
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| {
            remote_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "invalid_card",
                "remote tidak ditemukan setelah disimpan",
            )
        })?;
    Ok(Json(remote_public_record(remote)))
}

/// `DELETE /api/a2a/remotes/{id}` (Paws session): 404 when unknown.
pub async fn api_delete_remote(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    if authed_user(&state, &headers).await.is_none() {
        return Err(unauthorized());
    }
    let removed = with_store(&state, move |store| store.remove_remote_agent(&id))
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "gagal menghapus remote"})),
            )
        })?;
    if !removed {
        return Err((
            StatusCode::NOT_FOUND,
            Json(json!({"error": "remote tidak ditemukan", "code": "remote_not_found"})),
        ));
    }
    Ok(Json(json!({"ok": true})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hermes::HermesClient, iris::IrisClient, sebarin::SebarinClient, telegram::TelegramClient,
        zapsend::ZapsendClient, ServerStore,
    };
    use paws_core::{MemoryStore, PolicyEffect, ReportOutcome, RunnerApprovalRequest, RunnerId};
    use std::sync::Arc;
    use tokio::sync::{broadcast, Mutex};

    fn headers_with_token(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
        headers.insert("a2a-version", HeaderValue::from_static("1.0"));
        headers
    }

    async fn test_state(token: Option<&str>, enabled: bool) -> AppState {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let (events, _) = broadcast::channel(64);
        AppState {
            store: Arc::new(Mutex::new(ServerStore::Memory(MemoryStore::new()))),
            pool: pool.clone(),
            events,
            secret: Arc::new(vec![1u8; 32]),
            login_limiter: Arc::new(Mutex::new(crate::rate_limit::RateLimiter::new())),
            setup_limiter: Arc::new(Mutex::new(crate::rate_limit::RateLimiter::new())),
            agent_token_limiter: Arc::new(Mutex::new(
                crate::rate_limit::KeyRateLimiter::new(),
            )),
            credentials_key: None,
            oauth_refresh_locks: crate::oauth::new_refresh_locks(),
            oauth_mock_base: None,
            iris: Arc::new(IrisClient::from_env_with_pool(pool.clone())),
            sebarin: Arc::new(SebarinClient::from_env()),
            zapsend: Arc::new(ZapsendClient::from_env()),
            telegram: Arc::new(TelegramClient::from_env_with_pool(pool.clone())),
            hermes: Arc::new(HermesClient::from_env()),
            hermes_enabled: Arc::new(Mutex::new(false)),
            hermes_flight: Arc::new(Mutex::new(None)),
            chat_hermes_busy: Arc::new(Mutex::new(false)),
            runner_token: None,
            runner_lease_secs: 900,
            a2a_token: token.map(str::to_string),
            a2a_enabled: Arc::new(Mutex::new(enabled)),
            a2a_block_secs: 5,
            a2a_client_poll_secs: 10,
            a2a_client_timeout_secs: 900,
            a2a_flight: Arc::new(Mutex::new(None)),
            a2a_last_error: Arc::new(Mutex::new(None)),
        }
    }

    fn send_req(text: &str) -> SendMessageRequest {
        SendMessageRequest {
            tenant: Some("task-agent".to_string()),
            message: Message::text_message("m1", "ROLE_USER", text),
            configuration: Some(paws_core::phase16::SendMessageConfiguration {
                accepted_output_modes: None,
                history_length: None,
                return_immediately: Some(true),
                task_push_notification_config: None,
            }),
            metadata: None,
        }
    }

    #[test]
    fn a2a_token_compare_is_constant_time_shaped() {
        let expected = Some("token-rahasia".to_string());
        assert!(valid_bearer_token(
            &expected,
            &headers_with_token("token-rahasia")
        ));
        assert!(!valid_bearer_token(
            &expected,
            &headers_with_token("token-salah")
        ));
        assert!(!valid_bearer_token(&expected, &HeaderMap::new()));
        assert!(!valid_bearer_token(
            &None,
            &headers_with_token("token-rahasia")
        ));
        // Same length, one byte off: still rejected.
        assert!(!valid_bearer_token(
            &expected,
            &headers_with_token("token-rahasib")
        ));
    }

    #[test]
    fn a2a_error_codes_match_spec() {
        assert_eq!(A2aError::task_not_found("x").code, -32001);
        assert_eq!(A2aError::task_not_found("x").http, StatusCode::NOT_FOUND);
        assert_eq!(A2aError::task_not_cancelable("x").code, -32002);
        assert_eq!(A2aError::unsupported_operation("no").code, -32004);
        assert_eq!(A2aError::content_type_not_supported("no").code, -32005);
        assert_eq!(A2aError::version_not_supported().code, -32009);
        assert_eq!(A2aError::invalid_params("no").code, -32602);
        assert_eq!(A2aError::internal("no").code, -32603);
        // REST shape: google.rpc.Status with ErrorInfo.
        let body = rest_error_body(&A2aError::task_not_found("a2a-1-x"), Some("a2a-1-x"));
        assert_eq!(body["error"]["code"], 404);
        assert_eq!(body["error"]["status"], "NOT_FOUND");
        assert_eq!(
            body["error"]["details"][0]["@type"],
            "type.googleapis.com/google.rpc.ErrorInfo"
        );
        assert_eq!(body["error"]["details"][0]["reason"], "TASK_NOT_FOUND");
        assert_eq!(body["error"]["details"][0]["domain"], "a2a-protocol.org");
        assert_eq!(body["error"]["details"][0]["metadata"]["taskId"], "a2a-1-x");
    }

    #[test]
    fn a2a_iso_now_is_utc_zulu() {
        let now = iso_now();
        assert_eq!(now.len(), 20, "{now}");
        assert!(now.ends_with('Z'), "{now}");
        assert_eq!(&now[10..11], "T");
        assert!(now.starts_with("2026-"), "{now}");
    }

    #[test]
    fn a2a_origin_prefers_forwarded_proto() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("paws.meowlabs.id"));
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert_eq!(origin_from_headers(&headers), "https://paws.meowlabs.id");
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("127.0.0.1:3000"));
        assert_eq!(origin_from_headers(&headers), "http://127.0.0.1:3000");
    }

    #[test]
    fn a2a_card_validation_and_endpoint_pick() {
        let card = paws_agent_card("https://paws.example.com");
        let value = serde_json::to_value(&card).unwrap();
        let valid = validate_agent_card(&value).expect("good card");
        assert_eq!(valid.name, "Paws");
        // HTTP+JSON is preferred over JSONRPC.
        let (url, binding, tenant) = pick_endpoint(&valid).unwrap();
        assert_eq!(binding, "HTTP+JSON");
        assert_eq!(url, "https://paws.example.com/");
        assert_eq!(tenant.as_deref(), Some("task-agent"));
        // No HTTP+JSON interface: JSONRPC is picked.
        let mut rpc_only = valid.clone();
        rpc_only
            .supported_interfaces
            .retain(|i| i.protocol_binding == "JSONRPC");
        let (url, binding, _) = pick_endpoint(&rpc_only).unwrap();
        assert_eq!(binding, "JSONRPC");
        assert_eq!(url, "https://paws.example.com/a2a/rpc");
        // Missing skills → invalid.
        let mut bad = value.clone();
        bad["skills"] = json!([]);
        assert!(validate_agent_card(&bad).is_err());
        // Empty interfaces → invalid.
        let mut bad = value.clone();
        bad["supportedInterfaces"] = json!([]);
        assert!(validate_agent_card(&bad).is_err());
        // Missing name → invalid.
        let mut bad = value.clone();
        bad["name"] = json!("");
        assert!(validate_agent_card(&bad).is_err());
    }

    async fn rpc_body(resp: Response) -> Value {
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    fn rpc_call(method: &str, params: Value) -> axum::body::Bytes {
        axum::body::Bytes::from(
            serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": "req-1",
                "method": method,
                "params": params,
            }))
            .unwrap(),
        )
    }

    #[tokio::test]
    async fn a2a_rpc_error_code_mapping() {
        let state = test_state(Some("test-token"), true).await;
        let headers = headers_with_token("test-token");
        // Unknown task → -32001.
        let body = rpc_body(
            json_rpc(
                State(state.clone()),
                headers.clone(),
                rpc_call("GetTask", json!({"id": "a2a-tidak-ada"})),
            )
            .await,
        )
        .await;
        assert_eq!(body["error"]["code"], -32001);
        assert_eq!(body["id"], "req-1");
        // Unknown method → -32601.
        let body = rpc_body(
            json_rpc(
                State(state.clone()),
                headers.clone(),
                rpc_call("Nope", json!({})),
            )
            .await,
        )
        .await;
        assert_eq!(body["error"]["code"], -32601);
        // Bad version → -32009.
        let mut bad_version = headers_with_token("test-token");
        bad_version.insert("a2a-version", HeaderValue::from_static("0.3"));
        let body = rpc_body(
            json_rpc(
                State(state.clone()),
                bad_version,
                rpc_call("GetTask", json!({"id": "x"})),
            )
            .await,
        )
        .await;
        assert_eq!(body["error"]["code"], -32009);
        // Wrong token → HTTP 401 is on the response; the body
        // still carries the -32001 error object.
        let resp = json_rpc(
            State(state.clone()),
            headers_with_token("salah"),
            rpc_call("GetTask", json!({"id": "x"})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
        let body = rpc_body(resp).await;
        assert_eq!(body["error"]["code"], -32001);
        // Extended card → -32004.
        let body = rpc_body(
            json_rpc(
                State(state.clone()),
                headers.clone(),
                rpc_call("GetExtendedAgentCard", json!({})),
            )
            .await,
        )
        .await;
        assert_eq!(body["error"]["code"], -32004);
        // Malformed JSON → -32700.
        let body = rpc_body(
            json_rpc(
                State(state.clone()),
                headers.clone(),
                axum::body::Bytes::from("{bukan json"),
            )
            .await,
        )
        .await;
        assert_eq!(body["error"]["code"], -32700);
    }

    #[tokio::test]
    async fn a2a_rpc_gate_unconfigured_and_disabled() {
        // No token at all → 503 with -32603.
        let state = test_state(None, true).await;
        let resp = json_rpc(
            State(state),
            headers_with_token("apa-saja"),
            rpc_call("GetTask", json!({"id": "x"})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = rpc_body(resp).await;
        assert_eq!(body["error"]["code"], -32603);
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not configured"));
        // Token set but toggle off → 503 disabled.
        let state = test_state(Some("test-token"), false).await;
        let resp = json_rpc(
            State(state),
            headers_with_token("test-token"),
            rpc_call("GetTask", json!({"id": "x"})),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = rpc_body(resp).await;
        assert!(body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("disabled"));
    }

    #[tokio::test]
    async fn a2a_policy_refused_send_is_rejected_without_task() {
        // No allow rule for `a2a_delegate` exists in the seeds,
        // so the policy gateway refuses (fail-closed).
        let state = test_state(Some("test-token"), true).await;
        let task = handle_send(&state, &send_req("Buatkan ringkasan."))
            .await
            .expect("send");
        assert_eq!(task.status.state, TaskState::Rejected);
        let snap = snapshot_of(&state).await.unwrap();
        assert_eq!(snap.tasks.len(), 0, "no board task on refusal");
        assert_eq!(snap.queue_items.len(), 0, "no queue item on refusal");
        assert_eq!(snap.a2a_tasks.len(), 1);
        assert_eq!(snap.a2a_tasks[0].state, "rejected");
        assert_eq!(snap.a2a_tasks[0].direction, A2aDirection::In);
    }

    #[tokio::test]
    async fn a2a_permitted_send_and_approval_follow_up() {
        let state = test_state(Some("test-token"), true).await;
        // Arya allows A2A delegation for the Agent initiator.
        with_store(&state, |store| {
            store.add_policy_rule(
                "A2A boleh",
                "a2a_delegate",
                PolicyEffect::Allow,
                Some(InitiatorKind::Agent),
                None,
                None,
            )
        })
        .await
        .unwrap();
        let task = handle_send(&state, &send_req("Buatkan ringkasan."))
            .await
            .expect("send");
        assert_eq!(task.status.state, TaskState::Submitted);
        let row_id = task.id.clone();
        let snap = snapshot_of(&state).await.unwrap();
        assert_eq!(snap.tasks.len(), 1);
        assert_eq!(snap.tasks[0].description, "Buatkan ringkasan.");
        let qid = snap.queue_items[0].id.clone();
        // mus works it and needs approval → INPUT_REQUIRED.
        let now = paws_core::now_unix();
        with_store(&state, move |store| {
            store
                .claim_queue_item(&qid, RunnerId::Mus, now, 900)
                .expect("claim");
            store
                .report_runner_result(
                    &qid,
                    RunnerId::Mus,
                    ReportOutcome::Result,
                    "Draf ringkasan siap.",
                    "",
                    Some(RunnerApprovalRequest {
                        title: "Kirim email ringkasan".to_string(),
                        command: "kirim email ringkasan".to_string(),
                        reason: "Aksi sensitif.".to_string(),
                    }),
                    now + 10,
                )
                .expect("report");
        })
        .await
        .unwrap();
        let snap = snapshot_of(&state).await.unwrap();
        let row = snap.a2a_tasks.iter().find(|r| r.id == row_id).unwrap();
        assert_eq!(
            paws_core::phase16::build_task(row, &snap, None)
                .status
                .state,
            TaskState::InputRequired
        );
        // Approval still pending: follow-up answers the current
        // INPUT_REQUIRED task.
        let mut follow = send_req("Lanjutkan.");
        follow.message.task_id = Some(row_id.clone());
        follow.message.message_id = "m2".to_string();
        let task = handle_send(&state, &follow).await.expect("follow-up");
        assert_eq!(task.status.state, TaskState::InputRequired);
        // Arya approves: follow-up re-queues the item.
        let ap_id = snapshot_of(&state).await.unwrap().approvals[0].id.clone();
        with_store(&state, move |store| {
            assert!(store.decide_approval(&ap_id, true));
        })
        .await
        .unwrap();
        let task = handle_send(&state, &follow)
            .await
            .expect("follow-up approved");
        assert_eq!(task.status.state, TaskState::Submitted);
        let snap = snapshot_of(&state).await.unwrap();
        assert_eq!(snap.queue_items[0].status, paws_core::QueueStatus::Queued);
        // Second round: mus reports needing approval again, Arya
        // rejects it, follow-up fails the task.
        let qid = snap.queue_items[0].id.clone();
        with_store(&state, move |store| {
            let now = paws_core::now_unix();
            store
                .claim_queue_item(&qid, RunnerId::Mus, now, 900)
                .expect("claim 2");
            store
                .report_runner_result(
                    &qid,
                    RunnerId::Mus,
                    ReportOutcome::Result,
                    "Draf kedua siap.",
                    "",
                    Some(RunnerApprovalRequest {
                        title: "Kirim email kedua".to_string(),
                        command: "kirim email kedua".to_string(),
                        reason: "Aksi sensitif.".to_string(),
                    }),
                    now + 10,
                )
                .expect("report 2");
        })
        .await
        .unwrap();
        let snap = snapshot_of(&state).await.unwrap();
        let ap_id = snap
            .approvals
            .iter()
            .find(|a| a.status == ApprovalStatus::Pending)
            .unwrap()
            .id
            .clone();
        with_store(&state, move |store| {
            assert!(store.decide_approval(&ap_id, false));
        })
        .await
        .unwrap();
        let task = handle_send(&state, &follow)
            .await
            .expect("follow-up rejected");
        assert_eq!(task.status.state, TaskState::Failed);
    }

    async fn resp_bytes(resp: Response) -> Vec<u8> {
        axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    fn list_params() -> ListTasksParams {
        ListTasksParams {
            context_id: None,
            status: None,
            page_size: None,
            page_token: None,
        }
    }

    fn tasks_uri() -> Uri {
        "/tasks".parse().unwrap()
    }

    fn html_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static(
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            ),
        );
        headers
    }

    #[tokio::test]
    async fn a2a_list_tasks_browser_accept_gets_spa() {
        // Phase 16 defect 2: even with the A2A server unconfigured
        // (the gate would answer 503), a browser navigation to
        // /tasks must get the SPA, not A2A JSON.
        let dist = std::fs::canonicalize(format!("{}/../../dist", env!("CARGO_MANIFEST_DIR")))
            .expect("dist dir");
        std::env::set_var("PAWS_DIST_DIR", &dist);
        let state = test_state(None, false).await;
        let resp = rest_list_tasks(
            State(state),
            html_headers(),
            tasks_uri(),
            Query(list_params()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let content_type = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(content_type.starts_with("text/html"), "{content_type}");
        let body = String::from_utf8(resp_bytes(resp).await).unwrap();
        assert!(body.contains("<!DOCTYPE html>"));
        assert!(body.contains("Paws, Project and Agent Workspace System"));
    }

    #[tokio::test]
    async fn a2a_list_tasks_api_accept_gets_a2a_json() {
        let state = test_state(Some("test-token"), true).await;
        let mut headers = headers_with_token("test-token");
        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("application/a2a+json"),
        );
        let resp = rest_list_tasks(
            State(state.clone()),
            headers,
            tasks_uri(),
            Query(list_params()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let content_type = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        assert!(
            content_type.starts_with("application/a2a+json"),
            "{content_type}"
        );
        let body = rpc_body(resp).await;
        assert!(body.get("tasks").is_some(), "{body}");
        assert_eq!(body["totalSize"], 0);
        // `*/*` and no Accept at all (the p16 verify client sends
        // neither) also stay on the A2A path.
        let mut star = headers_with_token("test-token");
        star.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
        let resp = rest_list_tasks(
            State(state.clone()),
            star,
            tasks_uri(),
            Query(list_params()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(rpc_body(resp).await["totalSize"], 0);
        let resp = rest_list_tasks(
            State(state),
            headers_with_token("test-token"),
            tasks_uri(),
            Query(list_params()),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(rpc_body(resp).await["totalSize"], 0);
    }
}
