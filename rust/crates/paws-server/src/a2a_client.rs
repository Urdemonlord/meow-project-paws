//! Phase 16: the A2A client watcher (outbound).
//!
//! Paws as an A2A *client*: when Arya delegates a board task to a
//! remote agent (queue item routed to the `a2a` runner), this
//! watcher claims the item, sends it to the remote over REST
//! `message:send` (`returnImmediately: true`, `A2A-Version: 1.0`,
//! Bearer token when one is stored), then follows the remote task:
//! SSE `POST /tasks/{id}:subscribe` first when the remote card
//! says `capabilities.streaming`, falling back to polling `GET
//! /tasks/{id}` on ANY SSE failure/timeout, every
//! `PAWS_A2A_CLIENT_POLL_SECS` (default 10).
//!
//! At most one A2A flight runs at a time (same guard as Hermes).
//! Results go through the standard runner report, so the Room
//! message + task Done/Review and the Persetujuan flow are the
//! same as for mus/Hermes; nothing is ever fabricated: a transport
//! error, a remote failure, or the overall timeout
//! (`PAWS_A2A_CLIENT_TIMEOUT_SECS`, default 900) reports Failed
//! with the real error text.
//!
//! A remote `INPUT_REQUIRED` creates a Pending Persetujuan item
//! (via `report_runner_result` with `needs_approval`, so the
//! standard approval path applies) and the watcher STOPS polling
//! that row. When Arya approves, the watcher sends a follow-up
//! `message:send` (`taskId` = remote id, text "Lanjutkan.") and
//! resumes polling; when he rejects, it cancels the remote task
//! and reports Failed ("Ditolak di Persetujuan").
//!
//! Failed reports re-queue the item (retryable by design), so the
//! claim step skips items that already have a terminal outbound
//! row (failed/completed): without that guard a deterministically
//! failing remote would be re-sent forever.

use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};

use paws_core::{
    phase16::{derive_status, A2aDirection, A2aTask, Task as A2aProtocolTask, TaskState},
    QueueStatus, ReportOutcome, RunnerApprovalRequest, RunnerId, Snapshot,
};

use crate::{
    a2a::{random_hex, snapshot_of, with_store},
    broadcast, AppState,
};

/// One outbound A2A run in flight: the local queue item, the
/// remote agent + task, when it started (overall timeout), and
/// whether SSE already failed over to polling.
#[derive(Clone, Debug)]
pub struct A2aFlight {
    pub queue_id: String,
    pub remote_agent_id: String,
    pub remote_task_id: String,
    pub started_at: u64,
    pub use_polling: bool,
}

fn http_client(timeout_secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

async fn set_last_error(state: &AppState, error: Option<String>) {
    *state.a2a_last_error.lock().await = error;
}

async fn get_flight(state: &AppState) -> Option<A2aFlight> {
    state.a2a_flight.lock().await.clone()
}

async fn set_flight(state: &AppState, flight: Option<A2aFlight>) {
    *state.a2a_flight.lock().await = flight;
}

async fn report_a2a(
    state: &AppState,
    queue_id: &str,
    outcome: ReportOutcome,
    summary: &str,
    detail: &str,
    needs_approval: Option<RunnerApprovalRequest>,
) -> Result<(), String> {
    let now = paws_core::now_unix();
    let queue_id = queue_id.to_string();
    let summary = summary.to_string();
    let detail = detail.to_string();
    let queue_id_for_store = queue_id.clone();
    let inner = with_store(state, move |store| {
        store.report_runner_result(
            &queue_id_for_store,
            RunnerId::A2a,
            outcome,
            &summary,
            &detail,
            needs_approval,
            now,
        )
    })
    .await
    .map_err(|_| "gagal menulis laporan".to_string())?;
    inner.map_err(|e| e.message())?;
    broadcast(state, "runner.reported", &queue_id, "a2a");
    broadcast(state, "queue.updated", &queue_id, "");
    broadcast(state, "task.updated", &queue_id, "");
    broadcast(state, "message.sent", &queue_id, "a2a");
    Ok(())
}

async fn set_row_state(state: &AppState, row_id: &str, new_state: &str) {
    let row_id = row_id.to_string();
    let new_state = new_state.to_string();
    let _ = with_store(state, move |store| {
        store.set_a2a_task_state(&row_id, &new_state)
    })
    .await;
}

async fn set_row_approval(state: &AppState, row_id: &str, approval_id: &str) {
    let row_id = row_id.to_string();
    let approval_id = approval_id.to_string();
    let _ = with_store(state, move |store| {
        if let Some(mut row) = store.a2a_task(&row_id) {
            row.approval_id = Some(approval_id);
            store.upsert_a2a_task(row);
        }
    })
    .await;
}

/// The first text part of the first artifact, if any.
fn artifact_text(task: &A2aProtocolTask) -> Option<String> {
    task.artifacts
        .as_ref()?
        .first()?
        .parts
        .iter()
        .find_map(|p| p.text.clone())
        .filter(|t| !t.trim().is_empty())
}

/// The status message text, if any.
fn status_text(task: &A2aProtocolTask) -> Option<String> {
    task.status
        .message
        .as_ref()
        .and_then(|m| m.text())
        .filter(|t| !t.trim().is_empty())
}

/// `true` when the queue item already has an outbound row that is
/// terminal (failed/completed/canceled/rejected): the claim step
/// must not pick it up again.
fn has_terminal_outbound_row(snap: &Snapshot, queue_id: &str) -> bool {
    snap.a2a_tasks.iter().any(|row| {
        row.direction == A2aDirection::Out
            && row.queue_id.as_deref() == Some(queue_id)
            && derive_status(row, snap).state.is_terminal()
    })
}

fn remote_card_streaming(remote: &paws_core::RemoteAgent) -> bool {
    serde_json::from_str::<paws_core::phase16::AgentCard>(&remote.card_json)
        .map(|card| card.capabilities.streaming.unwrap_or(false))
        .unwrap_or(false)
}

/// POST `{endpoint}/message:send` with `returnImmediately: true`.
/// Returns the raw response JSON.
async fn remote_send(
    remote: &paws_core::RemoteAgent,
    message_id: &str,
    text: &str,
    task_id: Option<&str>,
) -> Result<Value, String> {
    let mut message = json!({
        "messageId": message_id,
        "role": "ROLE_USER",
        "parts": [{"text": text}],
    });
    if let Some(task_id) = task_id {
        message["taskId"] = json!(task_id);
    }
    let mut body = json!({
        "message": message,
        "configuration": {"returnImmediately": true},
    });
    if let Some(tenant) = &remote.tenant {
        body["tenant"] = json!(tenant);
    }
    let mut req = http_client(30)
        .post(format!(
            "{}/message:send",
            remote.endpoint_url.trim_end_matches('/')
        ))
        .header("A2A-Version", "1.0")
        .json(&body);
    if let Some(token) = &remote.auth_token {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.map_err(|e| {
        if e.is_timeout() {
            "Remote timeout (30 detik) saat message:send".to_string()
        } else {
            format!("Remote tidak terjangkau: {}", e)
        }
    })?;
    let status = resp.status();
    let value: Value = resp
        .json()
        .await
        .map_err(|_| format!("Remote menjawab bukan JSON di message:send (HTTP {status})"))?;
    if !status.is_success() {
        let message = value
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("Remote menolak message:send")
            .to_string();
        return Err(format!("Remote menjawab HTTP {status}: {message}"));
    }
    Ok(value)
}

/// GET `{endpoint}/tasks/{id}`.
async fn remote_get_task(
    remote: &paws_core::RemoteAgent,
    remote_task_id: &str,
) -> Result<Value, String> {
    let mut req = http_client(10)
        .get(format!(
            "{}/tasks/{}",
            remote.endpoint_url.trim_end_matches('/'),
            remote_task_id
        ))
        .header("A2A-Version", "1.0");
    if let Some(token) = &remote.auth_token {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.map_err(|e| {
        if e.is_timeout() {
            "Remote timeout (10 detik) saat GET task".to_string()
        } else {
            format!("Remote tidak terjangkau: {}", e)
        }
    })?;
    let status = resp.status();
    let value: Value = resp
        .json()
        .await
        .map_err(|_| format!("Remote menjawab bukan JSON di GET task (HTTP {status})"))?;
    if !status.is_success() {
        let message = value
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("Remote menolak GET task")
            .to_string();
        return Err(format!("Remote menjawab HTTP {status}: {message}"));
    }
    Ok(value)
}

/// POST `{endpoint}/tasks/{id}:subscribe` (SSE), read with a 5s
/// budget. Returns the parsed `data:` frames, or an error when
/// nothing usable arrived (the caller falls back to polling).
async fn remote_subscribe(
    remote: &paws_core::RemoteAgent,
    remote_task_id: &str,
) -> Result<Vec<Value>, String> {
    let mut req = http_client(10)
        .post(format!(
            "{}/tasks/{}:subscribe",
            remote.endpoint_url.trim_end_matches('/'),
            remote_task_id
        ))
        .header("A2A-Version", "1.0");
    if let Some(token) = &remote.auth_token {
        req = req.bearer_auth(token);
    }
    let resp = req.send().await.map_err(|e| {
        if e.is_timeout() {
            "Remote timeout (10 detik) saat subscribe".to_string()
        } else {
            format!("Remote tidak terjangkau: {}", e)
        }
    })?;
    if !resp.status().is_success() {
        return Err(format!(
            "Remote menjawab HTTP {} saat subscribe",
            resp.status()
        ));
    }
    let mut frames = Vec::new();
    let mut buf = String::new();
    let read = async {
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("SSE putus: {e}"))?;
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find('\n') {
                let line = buf[..pos].trim().to_string();
                buf.drain(..=pos);
                if let Some(data) = line.strip_prefix("data:") {
                    let data = data.trim();
                    if data.is_empty() || data == "[DONE]" {
                        continue;
                    }
                    if let Ok(value) = serde_json::from_str::<Value>(data) {
                        frames.push(value);
                    }
                }
            }
            // A task frame already tells us the state; no need to
            // keep the stream open for the whole budget.
            if frames
                .iter()
                .any(|f| f.get("task").is_some() || f.get("statusUpdate").is_some())
            {
                break;
            }
        }
        Ok::<(), String>(())
    };
    match tokio::time::timeout(Duration::from_secs(5), read).await {
        Ok(Ok(())) => Ok(frames),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            if frames.is_empty() {
                Err("Remote subscribe timeout (5 detik, tanpa frame)".to_string())
            } else {
                Ok(frames)
            }
        }
    }
}

/// POST `{endpoint}/tasks/{id}:cancel` (best effort; errors are
/// swallowed by the caller).
async fn remote_cancel(remote: &paws_core::RemoteAgent, remote_task_id: &str) {
    let mut req = http_client(10)
        .post(format!(
            "{}/tasks/{}:cancel",
            remote.endpoint_url.trim_end_matches('/'),
            remote_task_id
        ))
        .header("A2A-Version", "1.0");
    if let Some(token) = &remote.auth_token {
        req = req.bearer_auth(token);
    }
    let _ = req.send().await;
}

/// Handle one remote task state for a flight. Returns `true` when
/// the flight is done (reported, or waiting on approval).
async fn handle_remote_task(
    state: &AppState,
    flight: &A2aFlight,
    _remote: &paws_core::RemoteAgent,
    row_id: &str,
    task: &A2aProtocolTask,
) -> bool {
    match task.status.state {
        TaskState::Completed => {
            let full = artifact_text(task)
                .or_else(|| status_text(task))
                .unwrap_or_else(|| "Selesai.".to_string());
            let summary: String = full.chars().take(500).collect();
            if report_a2a(
                state,
                &flight.queue_id,
                ReportOutcome::Result,
                &summary,
                &full,
                None,
            )
            .await
            .is_ok()
            {
                set_last_error(state, None).await;
            } else {
                set_last_error(state, Some("gagal melaporkan hasil remote".to_string())).await;
            }
            set_row_state(state, row_id, "").await;
            broadcast(state, "a2a.remote", row_id, "");
            true
        }
        TaskState::Failed => {
            let text = status_text(task).unwrap_or_else(|| "Remote gagal.".to_string());
            let _ = report_a2a(
                state,
                &flight.queue_id,
                ReportOutcome::Failed,
                &text,
                "",
                None,
            )
            .await;
            set_last_error(state, Some(text)).await;
            set_row_state(state, row_id, "failed").await;
            broadcast(state, "a2a.remote", row_id, "");
            true
        }
        TaskState::Canceled => {
            let _ = report_a2a(
                state,
                &flight.queue_id,
                ReportOutcome::Failed,
                "Remote membatalkan task.",
                "",
                None,
            )
            .await;
            set_last_error(state, Some("Remote membatalkan task.".to_string())).await;
            set_row_state(state, row_id, "failed").await;
            broadcast(state, "a2a.remote", row_id, "");
            true
        }
        TaskState::Rejected => {
            let _ = report_a2a(
                state,
                &flight.queue_id,
                ReportOutcome::Failed,
                "Remote menolak task.",
                "",
                None,
            )
            .await;
            set_last_error(state, Some("Remote menolak task.".to_string())).await;
            set_row_state(state, row_id, "failed").await;
            broadcast(state, "a2a.remote", row_id, "");
            true
        }
        TaskState::AuthRequired => {
            let _ = report_a2a(
                state,
                &flight.queue_id,
                ReportOutcome::Failed,
                "Remote meminta autentikasi.",
                "",
                None,
            )
            .await;
            set_last_error(state, Some("Remote meminta autentikasi.".to_string())).await;
            set_row_state(state, row_id, "failed").await;
            broadcast(state, "a2a.remote", row_id, "");
            true
        }
        TaskState::InputRequired => {
            let text =
                status_text(task).unwrap_or_else(|| "Remote butuh info tambahan.".to_string());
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
            let command = format!("a2a lanjutkan {}", flight.remote_task_id);
            let reported = report_a2a(
                state,
                &flight.queue_id,
                ReportOutcome::Result,
                &title,
                &text,
                Some(RunnerApprovalRequest {
                    title: title.clone(),
                    command,
                    reason: text.clone(),
                }),
            )
            .await;
            if reported.is_err() {
                set_last_error(state, Some("gagal melaporkan input-required".to_string())).await;
            }
            // The approval id comes from the run the report just
            // finished; the row needs it for the resume path.
            if let Ok(snap) = snapshot_of(state).await {
                if let Some(run) = snap
                    .runner_runs
                    .iter()
                    .filter(|r| r.queue_id == flight.queue_id)
                    .last()
                {
                    if let Some(ap_id) = run.approval_id.clone() {
                        set_row_approval(state, row_id, &ap_id).await;
                    }
                }
            }
            set_row_state(state, row_id, "input-required").await;
            broadcast(state, "a2a.remote", row_id, "");
            true
        }
        TaskState::Submitted | TaskState::Working | TaskState::Unspecified => false,
    }
}

/// Follow one in-flight remote task for this tick: SSE subscribe
/// first when the card says streaming, else GET polling. Returns
/// `true` when the flight is done.
async fn follow_flight(
    state: &AppState,
    flight: &mut A2aFlight,
    remote: &paws_core::RemoteAgent,
    row_id: &str,
) -> bool {
    if !flight.use_polling && remote_card_streaming(remote) {
        match remote_subscribe(remote, &flight.remote_task_id).await {
            Ok(frames) => {
                for frame in &frames {
                    if let Some(task_value) = frame.get("task") {
                        if let Ok(task) =
                            serde_json::from_value::<A2aProtocolTask>(task_value.clone())
                        {
                            if handle_remote_task(state, flight, remote, row_id, &task).await {
                                return true;
                            }
                        }
                    }
                    if let Some(update) = frame.get("statusUpdate") {
                        if let Some(status) = update.get("status") {
                            if let Ok(status) = serde_json::from_value::<
                                paws_core::phase16::TaskStatus,
                            >(status.clone())
                            {
                                if status.state.is_terminal() || status.state.is_interrupted() {
                                    break;
                                }
                            }
                        }
                    }
                }
                // Frames without a terminal state mean the stream
                // ended early: fall through to polling this tick.
                flight.use_polling = true;
            }
            Err(e) => {
                tracing::debug!("A2A watch: subscribe gagal, fallback polling: {e}");
                flight.use_polling = true;
            }
        }
        set_flight(state, Some(flight.clone())).await;
    }
    match remote_get_task(remote, &flight.remote_task_id).await {
        Ok(value) => match serde_json::from_value::<A2aProtocolTask>(value) {
            Ok(task) => handle_remote_task(state, flight, remote, row_id, &task).await,
            Err(_) => {
                set_last_error(
                    state,
                    Some("Remote menjawab task yang tidak bisa dibaca.".to_string()),
                )
                .await;
                false
            }
        },
        Err(e) => {
            set_last_error(state, Some(e)).await;
            false
        }
    }
}

/// One watcher tick: resume decided approvals, follow the flight,
/// or claim the next A2A item. Factored out of the loop so tests
/// can drive it directly.
pub async fn a2a_client_tick(state: &AppState) {
    let now = paws_core::now_unix();
    let lease_secs = state.runner_lease_secs;
    let timeout_secs = state.a2a_client_timeout_secs;
    // Reap expired claims first (same as the Hermes watcher).
    let _ = with_store(state, move |store| {
        store.reap_expired_claims(now);
    })
    .await;
    // (e) Outbound rows waiting on an approval Arya decided.
    // Only when no flight is running: a resume starts a flight.
    if get_flight(state).await.is_none() {
        let snap = match snapshot_of(state).await {
            Ok(snap) => snap,
            Err(_) => return,
        };
        let waiting: Vec<A2aTask> = snap
            .a2a_tasks
            .iter()
            .filter(|r| {
                r.direction == A2aDirection::Out
                    && r.state == "input-required"
                    && r.approval_id.is_some()
                    && r.remote_task_id.is_some()
                    && r.queue_id.is_some()
            })
            .cloned()
            .collect();
        for row in waiting {
            let Some(approval) = row
                .approval_id
                .as_deref()
                .and_then(|ap| snap.approvals.iter().find(|a| a.id == ap))
            else {
                continue;
            };
            if approval.status == paws_core::ApprovalStatus::Pending {
                continue;
            }
            let Some(remote) = row
                .remote_agent_id
                .as_deref()
                .and_then(|ra| snap.remote_agents.iter().find(|r| r.id == ra))
                .cloned()
            else {
                continue;
            };
            let queue_id = row.queue_id.clone().unwrap();
            let remote_task_id = row.remote_task_id.clone().unwrap();
            let row_id = row.id.clone();
            if approval.status == paws_core::ApprovalStatus::Rejected {
                remote_cancel(&remote, &remote_task_id).await;
                let queue_id_for_report = queue_id.clone();
                let claimed = with_store(state, move |store| {
                    store.requeue_queue_item(&queue_id_for_report);
                    store.claim_queue_item(&queue_id_for_report, RunnerId::A2a, now, lease_secs)
                })
                .await;
                if let Ok(Ok(_)) = claimed {
                    let _ = report_a2a(
                        state,
                        &queue_id,
                        ReportOutcome::Failed,
                        "Ditolak di Persetujuan.",
                        "Arya menolak tindak lanjut dari remote.",
                        None,
                    )
                    .await;
                }
                set_last_error(state, Some("Ditolak di Persetujuan.".to_string())).await;
                set_row_state(state, &row_id, "failed").await;
                broadcast(state, "a2a.remote", &row_id, "");
                continue;
            }
            // Approved: re-queue + claim, send the follow-up,
            // resume polling with a fresh timeout window.
            let queue_id_for_claim = queue_id.clone();
            let claimed = with_store(state, move |store| {
                store.requeue_queue_item(&queue_id_for_claim);
                store.claim_queue_item(&queue_id_for_claim, RunnerId::A2a, now, lease_secs)
            })
            .await;
            let Ok(Ok(_)) = claimed else {
                continue;
            };
            let message_id = format!("m-followup-{}", random_hex());
            match remote_send(&remote, &message_id, "Lanjutkan.", Some(&remote_task_id)).await {
                Ok(value) => {
                    let remote_task = value
                        .get("task")
                        .and_then(|t| serde_json::from_value::<A2aProtocolTask>(t.clone()).ok());
                    match remote_task {
                        Some(task) => {
                            let flight = A2aFlight {
                                queue_id: queue_id.clone(),
                                remote_agent_id: remote.id.clone(),
                                remote_task_id: remote_task_id.clone(),
                                started_at: now,
                                use_polling: false,
                            };
                            set_row_state(state, &row_id, "").await;
                            if task.status.state.is_terminal() || task.status.state.is_interrupted()
                            {
                                handle_remote_task(state, &flight, &remote, &row_id, &task).await;
                            } else {
                                set_flight(state, Some(flight)).await;
                            }
                        }
                        None => {
                            let _ = report_a2a(
                                state,
                                &queue_id,
                                ReportOutcome::Failed,
                                "Remote tidak mengembalikan task.",
                                "",
                                None,
                            )
                            .await;
                            set_last_error(
                                state,
                                Some("Remote tidak mengembalikan task.".to_string()),
                            )
                            .await;
                            set_row_state(state, &row_id, "failed").await;
                        }
                    }
                }
                Err(e) => {
                    let _ = report_a2a(state, &queue_id, ReportOutcome::Failed, &e, "", None).await;
                    set_last_error(state, Some(e)).await;
                    set_row_state(state, &row_id, "failed").await;
                }
            }
            // One resume per tick: the flight guard is single.
            break;
        }
    }
    // Follow the flight, if any.
    if let Some(mut flight) = get_flight(state).await {
        // The item was cancelled (or finished) outside the
        // watcher: drop the flight instead of reporting on it.
        let snap = match snapshot_of(state).await {
            Ok(snap) => snap,
            Err(_) => return,
        };
        let item_gone = snap
            .queue_items
            .iter()
            .find(|q| q.id == flight.queue_id)
            .map(|q| q.status == QueueStatus::Canceled || q.status == QueueStatus::Done)
            .unwrap_or(true);
        if item_gone {
            set_flight(state, None).await;
            return;
        }
        // Renew the lease so a slow-but-alive run is never reaped.
        let queue_id_for_touch = flight.queue_id.clone();
        let _ = with_store(state, move |store| {
            store.touch_runner_claim(&queue_id_for_touch, RunnerId::A2a, now, lease_secs)
        })
        .await;
        if now.saturating_sub(flight.started_at) > timeout_secs {
            let queue_id = flight.queue_id.clone();
            let _ = report_a2a(
                state,
                &queue_id,
                ReportOutcome::Failed,
                &format!("Timeout setelah {timeout_secs} detik: remote tidak menyelesaikan task."),
                "",
                None,
            )
            .await;
            set_last_error(
                state,
                Some(format!("Timeout setelah {timeout_secs} detik.")),
            )
            .await;
            if let Some(row) = snap
                .a2a_tasks
                .iter()
                .find(|r| r.queue_id.as_deref() == Some(queue_id.as_str()))
            {
                set_row_state(state, &row.id, "failed").await;
            }
            set_flight(state, None).await;
            return;
        }
        let Some(remote) = snap
            .remote_agents
            .iter()
            .find(|r| r.id == flight.remote_agent_id)
            .cloned()
        else {
            set_flight(state, None).await;
            return;
        };
        let row_id = snap
            .a2a_tasks
            .iter()
            .find(|r| r.queue_id.as_deref() == Some(flight.queue_id.as_str()))
            .map(|r| r.id.clone());
        let Some(row_id) = row_id else {
            set_flight(state, None).await;
            return;
        };
        let done = follow_flight(state, &mut flight, &remote, &row_id).await;
        if done {
            set_flight(state, None).await;
        } else {
            set_flight(state, Some(flight)).await;
        }
        return;
    }
    // (a) Claim the oldest Queued A2A item, skipping items whose
    // outbound row already resolved (the Failed-report re-queue
    // guard).
    let snap = match snapshot_of(state).await {
        Ok(snap) => snap,
        Err(_) => return,
    };
    let Some(item) = snap
        .queue_items
        .iter()
        .filter(|q| q.status == QueueStatus::Queued && q.runner == Some(RunnerId::A2a))
        .filter(|q| !has_terminal_outbound_row(&snap, &q.id))
        .cloned()
        .next()
    else {
        return;
    };
    let Some(remote_agent_id) = item.remote_agent.clone() else {
        tracing::warn!(
            "A2A watch: antrean {} routed ke a2a tanpa remote_agent, dilewati",
            item.id
        );
        return;
    };
    let Some(remote) = snap
        .remote_agents
        .iter()
        .find(|r| r.id == remote_agent_id)
        .cloned()
    else {
        tracing::warn!(
            "A2A watch: remote {} untuk antrean {} tidak ditemukan, dilewati",
            remote_agent_id,
            item.id
        );
        return;
    };
    let queue_id = item.id.clone();
    let claimed = with_store(state, {
        let queue_id = queue_id.clone();
        move |store| store.claim_queue_item(&queue_id, RunnerId::A2a, now, lease_secs)
    })
    .await;
    let Ok(Ok(receipt)) = claimed else {
        return;
    };
    broadcast(state, "runner.claimed", &receipt.queue_id, "a2a");
    broadcast(state, "queue.updated", &receipt.queue_id, "");
    // Task text for the remote: title + description.
    let task = receipt
        .task_id
        .as_deref()
        .and_then(|t| snap.tasks.iter().find(|t2| t2.id == t));
    let title = task
        .map(|t| t.title.clone())
        .unwrap_or_else(|| item.title.clone());
    let description = task.map(|t| t.description.clone()).unwrap_or_default();
    let text = if description.trim().is_empty() {
        title.clone()
    } else {
        format!("{title}\n\n{description}")
    };
    // (b) Create the outbound row first (so a transport failure
    // still leaves a failed row the claim guard can see), then
    // send.
    let suffix = random_hex();
    let context_id = format!("ctx-{}", random_hex());
    let row_id = with_store(state, {
        let queue_id = queue_id.clone();
        let task_id = receipt.task_id.clone();
        let remote_agent_id = remote_agent_id.clone();
        move |store| {
            let n = store.take_next_a2a_num();
            let row_id = format!("a2a-{n}-{suffix}");
            store.upsert_a2a_task(A2aTask {
                id: row_id.clone(),
                context_id,
                queue_id: Some(queue_id),
                paws_task_id: task_id,
                direction: A2aDirection::Out,
                agent_id: item.agent.clone(),
                remote_agent_id: Some(remote_agent_id),
                remote_task_id: None,
                state: String::new(),
                approval_id: None,
                history_json: "[]".to_string(),
                result_text: None,
                error: None,
            });
            row_id
        }
    })
    .await;
    let Ok(row_id) = row_id else {
        return;
    };
    let message_id = format!("m-{}", queue_id);
    match remote_send(&remote, &message_id, &text, None).await {
        Ok(value) => {
            let remote_task = value
                .get("task")
                .and_then(|t| serde_json::from_value::<A2aProtocolTask>(t.clone()).ok());
            match remote_task {
                Some(task) => {
                    let remote_task_id = task.id.clone();
                    let row_id_for_update = row_id.clone();
                    let _ = with_store(state, move |store| {
                        if let Some(mut row) = store.a2a_task(&row_id_for_update) {
                            row.remote_task_id = Some(remote_task_id);
                            store.upsert_a2a_task(row);
                        }
                    })
                    .await;
                    if task.status.state.is_terminal() || task.status.state.is_interrupted() {
                        let flight = A2aFlight {
                            queue_id: queue_id.clone(),
                            remote_agent_id: remote.id.clone(),
                            remote_task_id: task.id.clone(),
                            started_at: now,
                            use_polling: false,
                        };
                        handle_remote_task(state, &flight, &remote, &row_id, &task).await;
                    } else {
                        set_flight(
                            state,
                            Some(A2aFlight {
                                queue_id,
                                remote_agent_id: remote.id.clone(),
                                remote_task_id: task.id.clone(),
                                started_at: now,
                                use_polling: false,
                            }),
                        )
                        .await;
                    }
                }
                None => {
                    let _ = report_a2a(
                        state,
                        &queue_id,
                        ReportOutcome::Failed,
                        "Remote tidak mengembalikan task.",
                        "",
                        None,
                    )
                    .await;
                    set_last_error(state, Some("Remote tidak mengembalikan task.".to_string()))
                        .await;
                    set_row_state(state, &row_id, "failed").await;
                }
            }
        }
        Err(e) => {
            let _ = report_a2a(state, &queue_id, ReportOutcome::Failed, &e, "", None).await;
            set_last_error(state, Some(e)).await;
            set_row_state(state, &row_id, "failed").await;
        }
    }
}

/// The watcher loop: one tick every `PAWS_A2A_CLIENT_POLL_SECS`
/// (default 10, min 2). It never blocks server startup, and it
/// no-ops when there is no A2A work (no toggle gates the client:
/// the toggle gates the inbound server only).
pub async fn watch_a2a_client(state: AppState) {
    let interval_secs: u64 = state.a2a_client_poll_secs.max(2);
    loop {
        tokio::time::sleep(Duration::from_secs(interval_secs)).await;
        a2a_client_tick(&state).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hermes::HermesClient, iris::IrisClient, sebarin::SebarinClient, telegram::TelegramClient,
        zapsend::ZapsendClient, ServerStore,
    };
    use paws_core::{ApprovalStatus, MemoryStore, QueueStatus, TaskStatus as CoreTaskStatus};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::sync::{broadcast, Mutex};

    async fn test_state() -> AppState {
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
            a2a_token: None,
            a2a_enabled: Arc::new(Mutex::new(false)),
            a2a_block_secs: 5,
            a2a_client_poll_secs: 10,
            a2a_client_timeout_secs: 900,
            a2a_flight: Arc::new(Mutex::new(None)),
            a2a_last_error: Arc::new(Mutex::new(None)),
        }
    }

    fn remote_card_json(endpoint: &str) -> String {
        remote_card_json_streaming(endpoint, false)
    }

    fn remote_card_json_streaming(endpoint: &str, streaming: bool) -> String {
        serde_json::to_string(&json!({
            "name": "Remote",
            "description": "Remote test agent",
            "version": "0.1.0",
            "supportedInterfaces": [
                {"url": endpoint, "protocolBinding": "HTTP+JSON", "protocolVersion": "1.0"}
            ],
            "capabilities": {"streaming": streaming},
            "skills": [{"id": "s1", "name": "Kerja", "description": "Kerja remote", "tags": ["kerja"]}],
            "defaultInputModes": ["text/plain"],
            "defaultOutputModes": ["text/plain"],
        }))
        .unwrap()
    }

    /// One board task delegated to a remote: returns (queue_id, task_id).
    async fn setup_outbound(state: &AppState, endpoint: &str) -> (String, String) {
        setup_outbound_streaming(state, endpoint, false).await
    }

    async fn setup_outbound_streaming(
        state: &AppState,
        endpoint: &str,
        streaming: bool,
    ) -> (String, String) {
        let endpoint = endpoint.to_string();
        let card_json = remote_card_json_streaming(&endpoint, streaming);
        let remote_id = with_store(&state, move |store| {
            store.add_remote_agent(
                "Remote",
                &format!("{endpoint}/card"),
                &card_json,
                &endpoint,
                "HTTP+JSON",
                None,
                None,
            )
        })
        .await
        .unwrap();
        let project_id = with_store(&state, |store| store.add_project("Paws Rewrite"))
            .await
            .unwrap();
        // Reports post the result into the run room, which the
        // fallback finds as the first room of the project: a
        // project without a room would swallow the message.
        let project_id_for_room = project_id.clone();
        with_store(&state, move |store| {
            store.add_room(&project_id_for_room, "paws-rewrite");
        })
        .await
        .unwrap();
        let task_id = with_store(&state, move |store| {
            store.add_task(&project_id, "Tulis ringkasan")
        })
        .await
        .unwrap();
        let task_id_for_store = task_id.clone();
        let queue_id = with_store(&state, move |store| {
            store.delegate_task_a2a(&task_id_for_store, "Task Agent", &remote_id)
        })
        .await
        .unwrap()
        .expect("delegate to remote");
        (queue_id, task_id)
    }

    fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    /// Loopback mock A2A server. The handler sees (path, body,
    /// port) and returns (status, body). Returns (port, request
    /// count).
    fn spawn_mock<F>(handler: F) -> (u16, Arc<AtomicUsize>)
    where
        F: Fn(&str, &str, u16) -> (u16, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let count = Arc::new(AtomicUsize::new(0));
        let count2 = count.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buf: Vec<u8> = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let Some(header_end) = header_end else {
                    continue;
                };
                let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
                let content_length: usize = header_text
                    .lines()
                    .find_map(|l| {
                        l.split_once(':').and_then(|(k, v)| {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                v.trim().parse().ok()
                            } else {
                                None
                            }
                        })
                    })
                    .unwrap_or(0);
                let mut body = buf[header_end..].to_vec();
                while body.len() < content_length {
                    match stream.read(&mut tmp) {
                        Ok(0) => break,
                        Ok(n) => body.extend_from_slice(&tmp[..n]),
                        Err(_) => break,
                    }
                }
                let request_line = header_text.lines().next().unwrap_or("");
                let path = request_line
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                count2.fetch_add(1, Ordering::SeqCst);
                let (status, resp_body) = handler(&path, &String::from_utf8_lossy(&body), port);
                let reason = if status == 200 { "OK" } else { "Error" };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/a2a+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });
        (port, count)
    }

    const COMPLETED_TASK: &str = r#"{"task":{"id":"remote-t1","contextId":"ctx-1","status":{"state":"TASK_STATE_COMPLETED"},"artifacts":[{"artifactId":"art-1","parts":[{"text":"Hasil remote lengkap."}]}]}}"#;
    // GET /tasks/{id} returns the bare task (A2A §5.4), unlike
    // message:send which wraps it in {"task": ...}.
    const COMPLETED_TASK_BARE: &str = r#"{"id":"remote-t1","contextId":"ctx-1","status":{"state":"TASK_STATE_COMPLETED"},"artifacts":[{"artifactId":"art-1","parts":[{"text":"Hasil remote lengkap."}]}]}"#;
    const INPUT_REQUIRED_TASK: &str = r#"{"task":{"id":"remote-t1","contextId":"ctx-1","status":{"state":"TASK_STATE_INPUT_REQUIRED","message":{"messageId":"rm1","role":"ROLE_AGENT","parts":[{"text":"Butuh info tambahan: pilih warna."}]}}}}"#;
    const FAILED_TASK: &str = r#"{"task":{"id":"remote-t1","contextId":"ctx-1","status":{"state":"TASK_STATE_FAILED","message":{"messageId":"rm1","role":"ROLE_AGENT","parts":[{"text":"Remote kehabisan kuota."}]}}}}"#;

    #[test]
    fn a2a_client_artifact_text_prefers_first_text_part() {
        // The fixtures are SendMessageResponse bodies
        // ({"task": ...}), so the task is the inner object.
        let task: A2aProtocolTask = serde_json::from_value(
            serde_json::from_str::<Value>(COMPLETED_TASK).unwrap()["task"].clone(),
        )
        .unwrap();
        assert_eq!(
            artifact_text(&task).as_deref(),
            Some("Hasil remote lengkap.")
        );
        let no_artifact: A2aProtocolTask = serde_json::from_value(
            serde_json::from_str::<Value>(FAILED_TASK).unwrap()["task"].clone(),
        )
        .unwrap();
        assert!(artifact_text(&no_artifact).is_none());
        assert_eq!(
            status_text(&no_artifact).as_deref(),
            Some("Remote kehabisan kuota.")
        );
    }

    #[tokio::test]
    async fn a2a_client_tick_completed_remote_reports_result() {
        let (port, hits) = spawn_mock(|path, _body, _port| {
            if path == "/message:send" {
                (200, COMPLETED_TASK.to_string())
            } else {
                (
                    404,
                    r#"{"error":{"code":404,"message":"not found"}}"#.to_string(),
                )
            }
        });
        let state = test_state().await;
        let endpoint = format!("http://127.0.0.1:{port}");
        let (queue_id, task_id) = setup_outbound(&state, &endpoint).await;
        a2a_client_tick(&state).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1, "one send only");
        let snap = snapshot_of(&state).await.unwrap();
        let item = snap.queue_items.iter().find(|q| q.id == queue_id).unwrap();
        assert_eq!(item.status, QueueStatus::Done);
        let task = snap.tasks.iter().find(|t| t.id == task_id).unwrap();
        assert_eq!(task.status, CoreTaskStatus::Done);
        let run = snap
            .runner_runs
            .iter()
            .find(|r| r.queue_id == queue_id)
            .unwrap();
        assert!(run.summary.contains("Hasil remote lengkap."));
        assert!(snap
            .messages
            .iter()
            .any(|m| m.text.contains("Hasil remote lengkap.")));
        assert!(state.a2a_last_error.lock().await.is_none());
    }

    #[tokio::test]
    async fn a2a_client_tick_failed_remote_reports_failed_and_does_not_loop() {
        let (port, hits) = spawn_mock(|path, _body, _port| {
            if path == "/message:send" {
                (200, FAILED_TASK.to_string())
            } else {
                (
                    404,
                    r#"{"error":{"code":404,"message":"not found"}}"#.to_string(),
                )
            }
        });
        let state = test_state().await;
        let endpoint = format!("http://127.0.0.1:{port}");
        let (queue_id, _task_id) = setup_outbound(&state, &endpoint).await;
        a2a_client_tick(&state).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let snap = snapshot_of(&state).await.unwrap();
        let item = snap.queue_items.iter().find(|q| q.id == queue_id).unwrap();
        // Failed reports re-queue the item (retryable by design).
        assert_eq!(item.status, QueueStatus::Queued);
        let run = snap
            .runner_runs
            .iter()
            .find(|r| r.queue_id == queue_id)
            .unwrap();
        assert!(run.summary.contains("Remote kehabisan kuota."));
        let row = snap
            .a2a_tasks
            .iter()
            .find(|r| r.queue_id.as_deref() == Some(queue_id.as_str()))
            .unwrap();
        assert_eq!(row.state, "failed");
        // A second tick must NOT re-send: the terminal-row guard.
        a2a_client_tick(&state).await;
        assert_eq!(hits.load(Ordering::SeqCst), 1, "no re-send after failure");
        let snap = snapshot_of(&state).await.unwrap();
        assert_eq!(
            snap.runner_runs
                .iter()
                .filter(|r| r.queue_id == queue_id)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn a2a_client_tick_transport_failure_reports_failed() {
        // Bind then drop: the port is closed when the tick runs.
        let closed_port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let state = test_state().await;
        let endpoint = format!("http://127.0.0.1:{closed_port}");
        let (queue_id, _task_id) = setup_outbound(&state, &endpoint).await;
        a2a_client_tick(&state).await;
        let snap = snapshot_of(&state).await.unwrap();
        let run = snap
            .runner_runs
            .iter()
            .find(|r| r.queue_id == queue_id)
            .expect("a failed run");
        assert!(run.summary.contains("tidak terjangkau"), "{}", run.summary);
        let row = snap
            .a2a_tasks
            .iter()
            .find(|r| r.queue_id.as_deref() == Some(queue_id.as_str()))
            .unwrap();
        assert_eq!(row.state, "failed");
        assert!(state.a2a_last_error.lock().await.is_some());
        // And it does not loop on the next tick.
        a2a_client_tick(&state).await;
        let snap = snapshot_of(&state).await.unwrap();
        assert_eq!(
            snap.runner_runs
                .iter()
                .filter(|r| r.queue_id == queue_id)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn a2a_client_tick_input_required_then_approved_resumes() {
        let (port, hits) = spawn_mock(|path, body, _port| {
            if path == "/message:send" && body.contains("Lanjutkan.") {
                (200, COMPLETED_TASK.to_string())
            } else if path == "/message:send" {
                (200, INPUT_REQUIRED_TASK.to_string())
            } else if path.starts_with("/tasks/") {
                (200, COMPLETED_TASK_BARE.to_string())
            } else {
                (
                    404,
                    r#"{"error":{"code":404,"message":"not found"}}"#.to_string(),
                )
            }
        });
        let state = test_state().await;
        let endpoint = format!("http://127.0.0.1:{port}");
        let (queue_id, task_id) = setup_outbound(&state, &endpoint).await;
        a2a_client_tick(&state).await;
        let snap = snapshot_of(&state).await.unwrap();
        let item = snap.queue_items.iter().find(|q| q.id == queue_id).unwrap();
        assert_eq!(item.status, QueueStatus::Done);
        let task = snap.tasks.iter().find(|t| t.id == task_id).unwrap();
        assert_eq!(task.status, CoreTaskStatus::Review);
        let approval = snap
            .approvals
            .iter()
            .find(|a| a.status == ApprovalStatus::Pending)
            .expect("approval created");
        assert_eq!(approval.command, "a2a lanjutkan remote-t1");
        let row = snap
            .a2a_tasks
            .iter()
            .find(|r| r.queue_id.as_deref() == Some(queue_id.as_str()))
            .unwrap();
        assert_eq!(row.state, "input-required");
        assert_eq!(row.approval_id.as_deref(), Some(approval.id.as_str()));
        // While the approval is pending the watcher stops polling.
        let hits_before = hits.load(Ordering::SeqCst);
        a2a_client_tick(&state).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            hits_before,
            "no polling while waiting"
        );
        // Arya approves: the watcher sends the follow-up and the
        // remote completes.
        let approval_id = approval.id.clone();
        with_store(&state, move |store| {
            assert!(store.decide_approval(&approval_id, true));
        })
        .await
        .unwrap();
        a2a_client_tick(&state).await;
        let snap = snapshot_of(&state).await.unwrap();
        let item = snap.queue_items.iter().find(|q| q.id == queue_id).unwrap();
        assert_eq!(item.status, QueueStatus::Done);
        let task = snap.tasks.iter().find(|t| t.id == task_id).unwrap();
        assert_eq!(task.status, CoreTaskStatus::Done);
        assert!(snap
            .messages
            .iter()
            .any(|m| m.text.contains("Hasil remote lengkap.")));
    }

    #[tokio::test]
    async fn api_add_remote_fetches_validates_and_stores_card() {
        use axum::{
            extract::State,
            http::{header, HeaderMap, HeaderValue, StatusCode},
            Json,
        };
        // Mock card server: a good card, everything else 404.
        let (port, _hits) = spawn_mock(|path, _body, port| {
            if path == "/good/card.json" {
                let endpoint = format!("http://127.0.0.1:{port}");
                (200, remote_card_json(&endpoint))
            } else {
                (404, r#"{"error":"not found"}"#.to_string())
            }
        });
        let state = test_state().await;
        // Session auth: the test pool has no tables, so create
        // just the sessions table the auth layer needs (same
        // columns as migration 009).
        sqlx::query(
            "CREATE TABLE sessions (token_hash TEXT PRIMARY KEY, username TEXT NOT NULL, expires_at INTEGER NOT NULL)",
        )
        .execute(&state.pool)
        .await
        .unwrap();
        let token = crate::auth::create_session(&state.pool, "arya")
            .await
            .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_str(&format!(
                "paws_session={}",
                crate::auth::cookie_value(&state.secret, &token)
            ))
            .unwrap(),
        );
        // Good card → stored, token never returned.
        let card_url = format!("http://127.0.0.1:{port}/good/card.json");
        let record = crate::a2a::api_add_remote(
            State(state.clone()),
            headers.clone(),
            Json(crate::a2a::AddRemoteBody {
                card_url: card_url.clone(),
                token: Some("remote-secret".to_string()),
            }),
        )
        .await
        .expect("good card stored")
        .0;
        assert_eq!(record["name"], "Remote");
        assert_eq!(record["endpoint_url"], format!("http://127.0.0.1:{port}"));
        assert_eq!(record["protocol_binding"], "HTTP+JSON");
        assert_eq!(record["has_token"], true);
        assert!(record.get("auth_token").is_none());
        assert!(record.get("token").is_none());
        let snap = snapshot_of(&state).await.unwrap();
        assert_eq!(snap.remote_agents.len(), 1);
        assert_eq!(
            snap.remote_agents[0].auth_token.as_deref(),
            Some("remote-secret")
        );
        // Unreachable card → 400 card_unreachable.
        let err = crate::a2a::api_add_remote(
            State(state.clone()),
            headers.clone(),
            Json(crate::a2a::AddRemoteBody {
                card_url: "http://127.0.0.1:1/nope.json".to_string(),
                token: None,
            }),
        )
        .await
        .expect_err("unreachable card");
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        assert_eq!(err.1 .0["code"], "card_unreachable");
        // No session → 401.
        let err = crate::a2a::api_add_remote(
            State(state.clone()),
            HeaderMap::new(),
            Json(crate::a2a::AddRemoteBody {
                card_url,
                token: None,
            }),
        )
        .await
        .expect_err("no session");
        assert_eq!(err.0, StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn a2a_client_tick_subscribe_failure_falls_back_to_polling() {
        const WORKING_TASK: &str = r#"{"task":{"id":"remote-t1","contextId":"ctx-1","status":{"state":"TASK_STATE_WORKING"}}}"#;
        let (port, hits) = spawn_mock(|path, _body, _port| {
            if path == "/message:send" {
                (200, WORKING_TASK.to_string())
            } else if path == "/tasks/remote-t1:subscribe" {
                (
                    500,
                    r#"{"error":{"code":500,"message":"subscribe rusak"}}"#.to_string(),
                )
            } else if path.starts_with("/tasks/") {
                (200, COMPLETED_TASK_BARE.to_string())
            } else {
                (
                    404,
                    r#"{"error":{"code":404,"message":"not found"}}"#.to_string(),
                )
            }
        });
        let state = test_state().await;
        let endpoint = format!("http://127.0.0.1:{port}");
        let (queue_id, task_id) = setup_outbound_streaming(&state, &endpoint, true).await;
        // Tick 1: send returns WORKING → a flight starts.
        a2a_client_tick(&state).await;
        assert!(state.a2a_flight.lock().await.is_some());
        // Tick 2: subscribe fails (500) → fall back to GET polling,
        // which sees COMPLETED.
        a2a_client_tick(&state).await;
        assert_eq!(
            hits.load(Ordering::SeqCst),
            3,
            "send + subscribe + GET poll"
        );
        assert!(state.a2a_flight.lock().await.is_none());
        let snap = snapshot_of(&state).await.unwrap();
        let task = snap.tasks.iter().find(|t| t.id == task_id).unwrap();
        assert_eq!(task.status, CoreTaskStatus::Done);
        assert!(snap
            .messages
            .iter()
            .any(|m| m.text.contains("Hasil remote lengkap.")));
        let _ = queue_id;
    }

    #[tokio::test]
    async fn a2a_client_tick_rejected_approval_cancels_remote() {
        let (port, hits) = spawn_mock(|path, body, _port| {
            if path == "/message:send" {
                (200, INPUT_REQUIRED_TASK.to_string())
            } else if path == "/tasks/remote-t1:cancel" {
                (200, COMPLETED_TASK.to_string())
            } else if path.starts_with("/tasks/") {
                (200, COMPLETED_TASK.to_string())
            } else {
                let _ = body;
                (
                    404,
                    r#"{"error":{"code":404,"message":"not found"}}"#.to_string(),
                )
            }
        });
        let state = test_state().await;
        let endpoint = format!("http://127.0.0.1:{port}");
        let (queue_id, _task_id) = setup_outbound(&state, &endpoint).await;
        a2a_client_tick(&state).await;
        let snap = snapshot_of(&state).await.unwrap();
        let approval_id = snap
            .approvals
            .iter()
            .find(|a| a.status == ApprovalStatus::Pending)
            .expect("approval created")
            .id
            .clone();
        with_store(&state, move |store| {
            assert!(store.decide_approval(&approval_id, false));
        })
        .await
        .unwrap();
        let hits_before = hits.load(Ordering::SeqCst);
        a2a_client_tick(&state).await;
        // The tick cancelled the remote and reported Failed.
        assert!(hits.load(Ordering::SeqCst) > hits_before);
        let snap = snapshot_of(&state).await.unwrap();
        let run = snap
            .runner_runs
            .iter()
            .filter(|r| r.queue_id == queue_id)
            .last()
            .unwrap();
        assert!(
            run.summary.contains("Ditolak di Persetujuan"),
            "{}",
            run.summary
        );
        let row = snap
            .a2a_tasks
            .iter()
            .find(|r| r.queue_id.as_deref() == Some(queue_id.as_str()))
            .unwrap();
        assert_eq!(row.state, "failed");
    }
}
