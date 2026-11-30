//! Server-Sent Events for Paws, Phase 05.
//!
//! One-way, server to client, at `/api/events`. The client
//! subscribes and re-fetches the affected data over `/api/state`;
//! it never patches its own state from an event payload. There is
//! no WebSocket yet.
//!
//! Event kinds (the `event:` field; the `data:` is the JSON event):
//!
//! - `task.created` — a task id the client did not have before.
//! - `task.moved` — a task changed status column.
//! - `task.updated` — a task changed in any other way.
//! - `message.sent` — a new room message.
//! - `approval.decided` — a pending approval became approved or
//!   rejected.
//! - `notification.created` — a new notification (drives the bell).
//! - `delegation.created` — a new delegation log row.
//! - `mail.received` — a new IRIS message arrived (Phase 06). The
//!   server mail watcher broadcasts this when its inbox poll finds
//!   a message id the store did not have; the client re-fetches
//!   and the `NewMail` notification arrives with the state. The
//!   watcher also sends `notification.created` for the same id.
//! - `social.scheduled` — an approved draft was created in
//!   Sebarin by the server social watcher (Phase 07). The client
//!   re-fetches and the `SocialPublished` notification arrives
//!   with the state. The watcher also sends
//!   `notification.created` for the same id.
//! - `social.status` — a Sebarin post's read-back status became
//!   terminal (published, partial, failed, or canceled, Phase 07).
//!   The client re-fetches; the watcher also sends
//!   `notification.created`.
//! - `zapsend.sent` — an approved transfer was sent (or failed)
//!   by the server Zapsend watcher (Phase 08). The client
//!   re-fetches and the `TransferSent` notification arrives with
//!   the state. The watcher also sends `notification.created`.
//! - `zapsend.received` — a new file arrived in the Zapsend
//!   inbox directory and the server watcher recorded it (Phase
//!   08). The client re-fetches and the `TransferReceived`
//!   notification arrives with the state. The watcher also sends
//!   `notification.created`.
//! - `progress.updated` — a progress card was created or changed
//!   state/steps (Phase 09).
//! - `queue.updated` — a FIFO queue item was created or changed
//!   status (Phase 09).
//! - `handoff.updated` — a room handoff state changed: hops or a
//!   held handoff (Phase 09).
//! - `policy.audit` — a new policy gateway audit row (Phase 09).
//! - `telegram.received` — a new Telegram message arrived in a
//!   linked room (Phase 12). The server Telegram watcher
//!   broadcasts this when its long-poll finds a message for an
//!   allowed chat; the client re-fetches and the notification
//!   arrives with the state. The watcher also sends
//!   `message.sent` + `notification.created` for the same id.
//! - `a2a.task` — an inbound A2A task row was created or its
//!   stored state changed (Phase 16).
//! - `a2a.remote` — an outbound A2A task row was created or its
//!   stored state changed (Phase 16).
//! - `chat.intent` — a Room chat message was processed by the
//!   Phase 14 chat-to-task watcher (task created, reply posted,
//!   or handed to Hermes). The client re-fetches and the new
//!   task / reply arrives with the state; the watcher also sends
//!   `message.sent` / `task.created` for the same ids.
//! - `agent.connected` — an agent connection became
//!   Connected (Phase 21, probe/test result).
//! - `thread.updated` — an agent thread was created or changed
//!   (Phase 21).
//! - `diff.ready` — a thread turn was recorded or its review
//!   status changed (Phase 21).
//! - `approval.mode` — a thread's approval mode changed
//!   (Phase 21, AskFirst/Bypass).
//! - `turn.started` — an agent turn started on a thread
//!   (Phase 22, `id` is the thread id, `title` is the
//!   prompt's first 120 characters).
//! - `turn.progress` — streamed agent progress for a running
//!   turn (Phase 22, `id` is the thread id, `title` is one
//!   chunk of agent text / tool activity, truncated to 500
//!   characters; the client re-fetches and shows the latest
//!   chunk, it never patches state from the payload).
//! - `turn.failed` — a running turn ended in failure or
//!   timeout with no turn recorded (Phase 22).
//! - `state.changed` — anything else changed (a fallback so no
//!   push is ever silent).
//!
//! The server derives these by diffing the snapshot before and
//! after a `/api/state` push (`diff_snapshots`). The browser never
//! tells the server what changed; the diff is the source of truth,
//! so a client that pushes a snapshot it built any other way still
//! produces correct events.

use paws_core::{AgentConnectionStatus, ApprovalStatus, Snapshot};

use serde::{Deserialize, Serialize};

/// One broadcast event. `id` is the entity id, `title` a short
/// human label (task title, message room, approval title).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreEvent {
    pub kind: String,
    pub id: String,
    pub title: String,
}

fn event(kind: &str, id: &str, title: &str) -> StoreEvent {
    StoreEvent {
        kind: kind.to_string(),
        id: id.to_string(),
        title: title.to_string(),
    }
}

/// Diff two snapshots into the events a client should hear about.
/// Order is stable: tasks, messages, approvals, notifications,
/// delegations, then the `state.changed` fallback when nothing
/// more specific fired.
pub fn diff_snapshots(old: &Snapshot, new: &Snapshot) -> Vec<StoreEvent> {
    let mut out: Vec<StoreEvent> = Vec::new();
    for task in &new.tasks {
        match old.tasks.iter().find(|t| t.id == task.id) {
            None => out.push(event("task.created", &task.id, &task.title)),
            Some(prev) if prev.status != task.status => out.push(event(
                "task.moved",
                &task.id,
                &format!("{} -> {}", prev.status.label(), task.status.label()),
            )),
            Some(prev) if prev != task => {
                out.push(event("task.updated", &task.id, &task.title));
            }
            _ => {}
        }
    }
    for message in &new.messages {
        if old.messages.iter().all(|m| m.id != message.id) {
            out.push(event("message.sent", &message.id, &message.room_id));
        }
    }
    for approval in &new.approvals {
        if let Some(prev) = old.approvals.iter().find(|a| a.id == approval.id) {
            if prev.status == ApprovalStatus::Pending && approval.status != ApprovalStatus::Pending
            {
                out.push(event("approval.decided", &approval.id, &approval.title));
            }
        }
    }
    for notification in &new.notifications {
        if old.notifications.iter().all(|n| n.id != notification.id) {
            out.push(event(
                "notification.created",
                &notification.id,
                &notification.title,
            ));
        }
    }
    for delegation in &new.delegations {
        if old.delegations.iter().all(|d| d.id != delegation.id) {
            out.push(event(
                "delegation.created",
                &delegation.id,
                &delegation.task_title,
            ));
        }
    }
    // Phase 09: progress cards, FIFO queue, handoffs, policy audit.
    for card in &new.progress_cards {
        match old.progress_cards.iter().find(|c| c.id == card.id) {
            None => out.push(event("progress.updated", &card.id, &card.title)),
            Some(prev) if prev != card => {
                out.push(event("progress.updated", &card.id, &card.title));
            }
            _ => {}
        }
    }
    for item in &new.queue_items {
        match old.queue_items.iter().find(|q| q.id == item.id) {
            None => out.push(event("queue.updated", &item.id, &item.title)),
            Some(prev) if prev.status != item.status => {
                out.push(event("queue.updated", &item.id, &item.title));
            }
            _ => {}
        }
    }
    for handoff in &new.handoffs {
        match old.handoffs.iter().find(|h| h.room_id == handoff.room_id) {
            None => out.push(event("handoff.updated", &handoff.room_id, "")),
            Some(prev) if prev != handoff => {
                out.push(event("handoff.updated", &handoff.room_id, ""));
            }
            _ => {}
        }
    }
    for audit in &new.policy_audit {
        if old.policy_audit.iter().all(|a| a.id != audit.id) {
            out.push(event("policy.audit", &audit.id, &audit.tool));
        }
    }
    // Phase 13: runner claims and runs. A new claim is
    // `runner.claimed`; a new or finished run is
    // `runner.reported` (progress cards already emit
    // `progress.updated` above). Heartbeats write
    // `runner_states` but emit no event: they are too noisy,
    // and the Settings page polls `/api/runner/status`.
    for claim in &new.runner_claims {
        if old
            .runner_claims
            .iter()
            .all(|c| c.queue_id != claim.queue_id)
        {
            out.push(event(
                "runner.claimed",
                &claim.queue_id,
                claim.runner.label(),
            ));
        }
    }
    for run in &new.runner_runs {
        match old.runner_runs.iter().find(|r| r.id == run.id) {
            None => out.push(event("runner.reported", &run.queue_id, run.runner.label())),
            Some(prev) if prev.status != run.status => {
                out.push(event("runner.reported", &run.queue_id, run.runner.label()));
            }
            _ => {}
        }
    }
    // Phase 14: processed Room chat intents (a new record, or
    // a PendingHermes record resolved to Done/Answered).
    for intent in &new.chat_intents {
        match old
            .chat_intents
            .iter()
            .find(|r| r.message_id == intent.message_id)
        {
            None => out.push(event(
                "chat.intent",
                &intent.message_id,
                intent.intent.label(),
            )),
            Some(prev) if prev.status != intent.status => out.push(event(
                "chat.intent",
                &intent.message_id,
                intent.intent.label(),
            )),
            _ => {}
        }
    }
    // Phase 16: A2A task rows. A new row, or a stored-state
    // change, is `a2a.task` for inbound rows and `a2a.remote`
    // for outbound rows (live state is derived on read, so only
    // the stored state is diffed here).
    for row in &new.a2a_tasks {
        let kind = match row.direction {
            paws_core::phase16::A2aDirection::In => "a2a.task",
            paws_core::phase16::A2aDirection::Out => "a2a.remote",
        };
        match old.a2a_tasks.iter().find(|r| r.id == row.id) {
            None => out.push(event(kind, &row.id, &row.agent_id)),
            Some(prev) if prev.state != row.state => {
                out.push(event(kind, &row.id, &row.agent_id));
            }
            _ => {}
        }
    }
    // Phase 21: agent connections, threads, turns.
    // - A connection whose status becomes Connected is
    //   `agent.connected`; any other status change is covered
    //   by the `state.changed` fallback below when nothing
    //   else fired (a probe result is data, not a new entity).
    // - A new or changed thread is `thread.updated`, except a
    //   pure approval-mode change, which is `approval.mode`.
    // - A new turn, or a turn whose review status changed, is
    //   `diff.ready` (the Diff view re-fetches).
    for conn in &new.agent_connections {
        match old.agent_connections.iter().find(|c| c.id == conn.id) {
            Some(prev)
                if prev.status != conn.status
                    && conn.status == AgentConnectionStatus::Connected =>
            {
                out.push(event("agent.connected", &conn.id, &conn.name));
            }
            _ => {}
        }
    }
    for thread in &new.agent_threads {
        match old.agent_threads.iter().find(|t| t.id == thread.id) {
            None => out.push(event("thread.updated", &thread.id, &thread.title)),
            Some(prev) if prev != thread => {
                if prev.approval_mode != thread.approval_mode {
                    out.push(event(
                        "approval.mode",
                        &thread.id,
                        thread.approval_mode.label(),
                    ));
                } else {
                    out.push(event("thread.updated", &thread.id, &thread.title));
                }
            }
            _ => {}
        }
    }
    for turn in &new.thread_turns {
        match old.thread_turns.iter().find(|t| t.id == turn.id) {
            None => out.push(event("diff.ready", &turn.thread_id, &turn.id)),
            Some(prev) if prev.status != turn.status => {
                out.push(event("diff.ready", &turn.thread_id, &turn.id));
            }
            _ => {}
        }
    }
    if out.is_empty() && old != new {
        out.push(event("state.changed", "", ""));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::{MemoryStore, TaskStatus, WorkspaceStore};

    #[test]
    fn diff_names_each_mutation_kind() {
        // The old snapshot holds the approval still Pending (a
        // draft was already made); the new one decides it, adds a
        // task, a mention, and a delegation.
        let mut old_store = MemoryStore::new();
        let pid = old_store.add_project("Paws Rewrite");
        let rid = old_store.add_room(&pid, "paws-rewrite");
        let mid = old_store.add_message(&rid, "Arya", "Pengumuman rilis.", None);
        let draft = old_store.message_to_social_draft(&mid).unwrap();
        let ap = old_store.social_post(&draft).unwrap().approval_id;
        let old = old_store.snapshot();
        let mut new = MemoryStore::new();
        let pid = new.add_project("Paws Rewrite");
        let rid = new.add_room(&pid, "paws-rewrite");
        let tid = new.add_task(&pid, "Tugas diff");
        new.add_message(&rid, "Arya", "Pesan diff @Arya", None);
        let mid = new.add_message(&rid, "Arya", "Pengumuman rilis.", None);
        let draft = new.message_to_social_draft(&mid).unwrap();
        assert_eq!(new.social_post(&draft).unwrap().approval_id, ap);
        new.decide_approval(&ap, true);
        new.delegate_task(&tid, "Code Agent");
        let new = new.snapshot();
        let events = diff_snapshots(&old, &new);
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"task.created"), "{kinds:?}");
        assert!(kinds.contains(&"message.sent"), "{kinds:?}");
        assert!(kinds.contains(&"approval.decided"), "{kinds:?}");
        assert!(kinds.contains(&"delegation.created"), "{kinds:?}");
        assert!(kinds.contains(&"notification.created"), "{kinds:?}");
        // The created task id is the one the event names.
        let created = events
            .into_iter()
            .find(|e| e.kind == "task.created")
            .unwrap();
        assert_eq!(created.id, tid);
    }

    #[test]
    fn diff_move_reports_old_and_new_status() {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Paws Rewrite");
        let tid = store.add_task(&pid, "Tugas diff");
        let old = store.snapshot();
        store.move_task(&tid, TaskStatus::Done);
        let events = diff_snapshots(&old, &store.snapshot());
        let moved = events.iter().find(|e| e.kind == "task.moved").unwrap();
        assert_eq!(moved.id, tid);
        assert!(moved.title.contains("Todo"), "{}", moved.title);
        assert!(moved.title.contains("Done"), "{}", moved.title);
    }

    #[test]
    fn diff_empty_when_nothing_changed() {
        let snap = MemoryStore::new().snapshot();
        assert!(diff_snapshots(&snap, &snap).is_empty());
    }

    #[test]
    fn diff_phase13_runner_claim_and_report() {
        use paws_core::{ReportOutcome, RunnerId};
        let old = MemoryStore::new().snapshot();
        let mut store = MemoryStore::new();
        let pid = store.add_project("Paws Rewrite");
        let rid = store.add_room(&pid, "room-runner");
        let tid = store.add_task(&pid, "Tugas diff runner");
        assert!(store.delegate_task(&tid, "Task Agent"));
        let qid = store.queue_for_agent("Task Agent")[0].id.clone();
        store
            .claim_queue_item(&qid, RunnerId::Mus, 1_700_000_000, 900)
            .expect("claim");
        let events = diff_snapshots(&old, &store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"runner.claimed"), "{kinds:?}");
        assert!(kinds.contains(&"queue.updated"), "{kinds:?}");
        assert!(kinds.contains(&"progress.updated"), "{kinds:?}");
        let _ = rid;
        // Report finishes the run: runner.reported fires.
        let mid = store.snapshot();
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Result,
                "Selesai.",
                "",
                None,
                1_700_000_010,
            )
            .expect("report");
        let events = diff_snapshots(&mid, &store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"runner.reported"), "{kinds:?}");
    }

    #[test]
    fn diff_phase14_chat_intent() {
        use paws_core::{ChatIntentKind, ChatIntentStatus};
        let old = MemoryStore::new().snapshot();
        let mut store = MemoryStore::new();
        let pid = store.add_project("Kirana");
        let rid = store.add_room(&pid, "umum");
        let mid = store.add_message(&rid, "Arya", "buatkan task cek antrean", None);
        store.process_chat_message(&mid, (2026, 11, 24), false);
        let events = diff_snapshots(&old, &store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"chat.intent"), "{kinds:?}");
        assert!(kinds.contains(&"task.created"), "{kinds:?}");
        assert!(kinds.contains(&"message.sent"), "{kinds:?}");
        let intent = events.iter().find(|e| e.kind == "chat.intent").unwrap();
        assert_eq!(intent.id, mid);
        assert_eq!(intent.title, ChatIntentKind::CreateTask.label());
        let _ = (ChatIntentStatus::Done, rid);
    }

    #[test]
    fn diff_phase09_progress_queue_handoff_policy() {
        use paws_core::{InitiatorKind, PolicyDecision};
        let old = MemoryStore::new().snapshot();
        let mut store = MemoryStore::new();
        let run = store
            .start_progress(
                "Task Agent",
                "paws-rewrite",
                "Kerja",
                vec!["Satu".to_string()],
                "ctx",
            )
            .unwrap();
        store.enqueue("Task Agent", "Tugas antrean");
        store.request_handoff("paws-rewrite", "Arya", "Task Agent", "lanjut");
        assert_eq!(
            store.evaluate_and_audit(
                "send_mail",
                None,
                "Arya",
                InitiatorKind::Person,
                "kirim",
                None,
            ),
            PolicyDecision::Permitted
        );
        let _ = run;
        let events = diff_snapshots(&old, &store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"progress.updated"), "{kinds:?}");
        assert!(kinds.contains(&"queue.updated"), "{kinds:?}");
        assert!(kinds.contains(&"handoff.updated"), "{kinds:?}");
        assert!(kinds.contains(&"policy.audit"), "{kinds:?}");
    }
    #[test]
    fn diff_phase16_a2a_task_and_remote() {
        let old_store = MemoryStore::new();
        let old = old_store.snapshot();
        let mut new_store = MemoryStore::new();
        new_store.upsert_a2a_task(paws_core::phase16::A2aTask {
            id: "a2a-1-aaaa".to_string(),
            context_id: "ctx-1".to_string(),
            queue_id: None,
            paws_task_id: None,
            direction: paws_core::phase16::A2aDirection::In,
            agent_id: "Task Agent".to_string(),
            remote_agent_id: None,
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: "[]".to_string(),
            result_text: None,
            error: None,
        });
        new_store.upsert_a2a_task(paws_core::phase16::A2aTask {
            id: "a2a-2-bbbb".to_string(),
            context_id: "ctx-2".to_string(),
            queue_id: None,
            paws_task_id: None,
            direction: paws_core::phase16::A2aDirection::Out,
            agent_id: "Task Agent".to_string(),
            remote_agent_id: Some("ra1".to_string()),
            remote_task_id: None,
            state: String::new(),
            approval_id: None,
            history_json: "[]".to_string(),
            result_text: None,
            error: None,
        });
        let events = diff_snapshots(&old, &new_store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"a2a.task"), "{kinds:?}");
        assert!(kinds.contains(&"a2a.remote"), "{kinds:?}");
        // A stored-state change re-fires the same kind.
        let mid = new_store.snapshot();
        new_store.set_a2a_task_state("a2a-2-bbbb", "failed");
        let events = diff_snapshots(&mid, &new_store.snapshot());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "a2a.remote");
        assert_eq!(events[0].id, "a2a-2-bbbb");
    }

    #[test]
    fn diff_phase21_agent_connected_thread_diff_approval_mode() {
        use paws_core::{AgentConnectionStatus, ApprovalMode, ExternalAgentId};
        let old = MemoryStore::new().snapshot();
        let mut store = MemoryStore::new();
        let pid = store.add_project("Paws Rewrite");
        let rid = store.add_room(&pid, "umum");
        // Probe flips one connection to Connected.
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
        let events = diff_snapshots(&old, &store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"agent.connected"), "{kinds:?}");
        assert!(kinds.contains(&"thread.updated"), "{kinds:?}");
        assert!(kinds.contains(&"diff.ready"), "{kinds:?}");
        let connected = events.iter().find(|e| e.kind == "agent.connected").unwrap();
        assert_eq!(connected.id, "ac-claude-code");
        // A mode flip is approval.mode, not thread.updated.
        let mid = store.snapshot();
        assert!(store.set_thread_approval_mode(&th, ApprovalMode::Bypass));
        let events = diff_snapshots(&mid, &store.snapshot());
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].kind, "approval.mode");
        assert_eq!(events[0].id, th);
        // Approving the turn re-fires diff.ready (the Diff view
        // re-fetches) and approval.decided comes from the
        // Approvals-queue item, not from here. The item must
        // exist Pending in the `mid` snapshot for the diff to
        // see the Pending -> Approved transition.
        store.ensure_thread_approval(&th, 1).unwrap();
        let mid = store.snapshot();
        store.decide_approval("ap-thread-th1-1", true);
        assert!(store.approve_thread_turn(&th, 1));
        let events = diff_snapshots(&mid, &store.snapshot());
        let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"diff.ready"), "{kinds:?}");
        assert!(kinds.contains(&"approval.decided"), "{kinds:?}");
        // A probe that leaves status NotLoggedIn emits nothing
        // new: no fake "connected" event.
        let old = MemoryStore::new().snapshot();
        let mut store2 = MemoryStore::new();
        store2.set_agent_connection_status(
            "ac-codex",
            AgentConnectionStatus::Unknown,
            Some(1_795_478_400),
        );
        let events = diff_snapshots(&old, &store2.snapshot());
        assert!(
            !events.iter().any(|e| e.kind == "agent.connected"),
            "{events:?}"
        );
    }
}
