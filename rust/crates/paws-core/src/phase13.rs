//! Phase 13: two external agent runners, mus and Hermes.
//!
//! Arya, 23 Nov 2026: "kamu juga runnernya", lalu "kamu dan
//! hermes". Paws does not execute agent work itself: a runner
//! (mus, the human-driven agent, or Hermes, the Hermes agent
//! server) claims a queued job, works on it outside Paws, and
//! reports the result back through the Runner API. One task is
//! never worked by two runners: a claim is atomic, single-owner,
//! leased (default 15 minutes), and an expired lease requeues
//! the item automatically.
//!
//! Hard rules:
//! - No real agent execution here, no model calls, no fake
//!   replies. Claim / progress / report are state machines over
//!   the store; the Hermes executor (server `hermes.rs`) only
//!   calls the Hermes chat API and reports what it answered.
//! - A runner NEVER executes a sensitive action (send mail, send
//!   file, shell) through Paws. When its result needs one, the
//!   report carries `needs_approval` and the run stops with a
//!   Pending Persetujuan item instead of bypassing the gate
//!   (policy gateway + A4 per-tool approval still apply).
//! - Timestamps are Unix seconds (`u64`), passed in as `now` so
//!   every rule is deterministic in tests. The server passes
//!   `now_unix()`; nothing here reads a clock except that helper.

use serde::{Deserialize, Serialize};

use crate::{
    ActivityKind, MemoryStore, PolicyDecision, ProgressCard, ProgressState, ProgressStep,
    ProgressStepState, QueueStatus, TaskStatus, WorkspaceStore,
};

/// Default claim lease in seconds: 15 minutes. The server reads
/// `PAWS_RUNNER_LEASE_SECS` (same default); the value lives here
/// so core tests and the server agree.
pub const RUNNER_LEASE_SECS: u64 = 900;

/// A runner is "offline" for display when no heartbeat arrived
/// in this many seconds. Heartbeats are cheap; 5 minutes means a
/// dead runner stops looking alive quickly without flapping on a
/// slow poll.
pub const RUNNER_OFFLINE_AFTER_SECS: u64 = 300;

/// Seconds since the Unix epoch, from the system clock. Server
/// use only; core logic takes `now` as a parameter. Delegates to
/// `now_ms()` so no second `SystemTime::now()` lives in this
/// crate: that call panics on wasm32, and this crate compiles
/// into the browser.
pub fn now_unix() -> u64 {
    (crate::now_ms() / 1000).max(0) as u64
}

/// Which external runner works a queue item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunnerId {
    Mus,
    Hermes,
    /// Phase 16: the server-side A2A client watcher. Never a
    /// value the HTTP Runner API accepts (see `parse_runner_api`),
    /// and never listed by `runner_status_views` (mus/hermes only).
    A2a,
    /// Phase 31: an invited external agent (a friend's Muse) via
    /// the relay runner. Several external agents share this one
    /// value; the per-agent separation is the queue item's
    /// `remote_agent` (`ea<N>`), checked by the server before
    /// claim/report/progress, and the item's `runner` target here
    /// in core (mus/Hermes claims are refused `WrongRunner`).
    /// Never a value the HTTP Runner API accepts from a body
    /// (see `parse_runner_api`): the server derives it from the
    /// agent token instead. Parseable from the stored label so a
    /// reload round-trips it (see `RunnerId::parse`).
    External,
}

impl RunnerId {
    pub fn label(&self) -> &'static str {
        match self {
            RunnerId::Mus => "mus",
            RunnerId::Hermes => "Hermes",
            RunnerId::A2a => "a2a",
            RunnerId::External => "external",
        }
    }

    /// The Room sender name for this runner's result messages.
    /// mus is the member "mus"; Hermes is the member "Meow" in
    /// Paws (the Hermes agent's display name since Phase 01).
    /// The A2A runner reports as "a2a". An external agent has no
    /// fixed sender: reports go through
    /// `report_runner_result_named` with the agent's display name
    /// instead, and this fallback is never shown for one.
    pub fn sender(&self) -> &'static str {
        match self {
            RunnerId::Mus => "mus",
            RunnerId::Hermes => "Meow",
            RunnerId::A2a => "a2a",
            RunnerId::External => "external",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "mus" => Some(RunnerId::Mus),
            "hermes" | "meow" => Some(RunnerId::Hermes),
            "a2a" => Some(RunnerId::A2a),
            "external" => Some(RunnerId::External),
            _ => None,
        }
    }

    /// The HTTP Runner API (`/api/runner/*`) only ever accepts
    /// mus / hermes: `RunnerId::parse` also accepts "a2a" and
    /// "external", but an A2A queue item is claimed by the
    /// server-side A2A client watcher, never by an HTTP caller,
    /// so the runner endpoints keep answering 400 `bad_runner`
    /// for it (Phase 16); and an external queue item is claimed
    /// by its agent token, with the server deriving
    /// `RunnerId::External` from the token instead of trusting
    /// the body's `runner` field (Phase 31).
    pub fn parse_runner_api(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "mus" => Some(RunnerId::Mus),
            "hermes" | "meow" => Some(RunnerId::Hermes),
            _ => None,
        }
    }
}

/// What a runner reports as its own liveness. The display status
/// is derived from this plus `last_seen` (see `RunnerStateView`):
/// a runner that stops heartbeating reads "Tidak terlihat" even
/// when its last heartbeat said Active.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunnerStatus {
    Active,
    Idle,
}

impl RunnerStatus {
    pub fn label(&self) -> &'static str {
        match self {
            RunnerStatus::Active => "Aktif",
            RunnerStatus::Idle => "Idle",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "active" | "aktif" => Some(RunnerStatus::Active),
            "idle" => Some(RunnerStatus::Idle),
            _ => None,
        }
    }
}

/// One active claim: which runner owns which queue item, and
/// until when. At most one claim per queue item, ever: a second
/// claim is refused until this one is released (report) or its
/// lease expires (requeue).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerClaim {
    pub queue_id: String,
    pub runner: RunnerId,
    pub claimed_at: u64,
    pub lease_until: u64,
    pub heartbeat_at: u64,
}

/// Outcome of one runner run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunnerRunStatus {
    Running,
    Completed,
    Failed,
}

impl RunnerRunStatus {
    pub fn label(&self) -> &'static str {
        match self {
            RunnerRunStatus::Running => "Berjalan",
            RunnerRunStatus::Completed => "Selesai",
            RunnerRunStatus::Failed => "Gagal",
        }
    }
}

/// One finished (or in-flight) runner run: the durable record of
/// who worked what, when, and with what result. A failed run
/// keeps its error text; a run that needs approval keeps the
/// approval id it created.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerRun {
    pub id: String,
    pub queue_id: String,
    pub runner: RunnerId,
    pub status: RunnerRunStatus,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub summary: String,
    pub error: Option<String>,
    pub approval_id: Option<String>,
}

/// Last-known state of one runner, from its heartbeats. One row
/// per runner; created on the first heartbeat, never seeded as
/// "alive": a runner that never heartbeated has no row and reads
/// "Belum pernah terlihat" in the UI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerState {
    pub runner: RunnerId,
    pub status: RunnerStatus,
    pub last_seen: u64,
    pub last_task: Option<String>,
    pub last_error: Option<String>,
}

/// The display status of one runner, derived at read time from
/// its last heartbeat. `never` means no heartbeat ever arrived.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerStateView {
    pub runner: RunnerId,
    /// "active" | "idle" | "offline" | "never".
    pub display: String,
    pub last_seen: Option<u64>,
    /// Seconds since the last heartbeat, when known.
    pub secs_ago: Option<u64>,
    pub last_task: Option<String>,
    pub last_error: Option<String>,
}

/// A sensitive action a runner's result needs, turned into a
/// Pending Persetujuan item by the report instead of executed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunnerApprovalRequest {
    pub title: String,
    pub command: String,
    pub reason: String,
}

/// Why a claim was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimError {
    NotFound,
    NotQueued,
    WrongRunner { expected: RunnerId },
    AlreadyClaimed { by: RunnerId, lease_until: u64 },
}

impl ClaimError {
    /// Short stable code for the API error body.
    pub fn code(&self) -> &'static str {
        match self {
            ClaimError::NotFound => "queue_not_found",
            ClaimError::NotQueued => "queue_not_queued",
            ClaimError::WrongRunner { .. } => "wrong_runner",
            ClaimError::AlreadyClaimed { .. } => "already_claimed",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ClaimError::NotFound => "queue item tidak ditemukan".to_string(),
            ClaimError::NotQueued => {
                "queue item tidak lagi Menunggu (sudah Berjalan/Selesai/Dibatalkan)".to_string()
            }
            ClaimError::WrongRunner { expected } => {
                format!("queue item ini ditujukan ke runner {}", expected.label())
            }
            ClaimError::AlreadyClaimed { by, lease_until } => {
                format!(
                    "sudah di-claim oleh {} (lease sampai {lease_until})",
                    by.label()
                )
            }
        }
    }
}

/// What a successful claim hands back: the lease, the linked
/// task, the room the result message goes to, and the progress
/// card the runner advances (when a room could be resolved).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimReceipt {
    pub queue_id: String,
    pub runner: RunnerId,
    pub lease_until: u64,
    pub task_id: Option<String>,
    pub room_id: Option<String>,
    pub progress_card_id: Option<String>,
}

/// Which outcome a report carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportOutcome {
    Result,
    Failed,
}

impl ReportOutcome {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "result" => Some(ReportOutcome::Result),
            "failed" => Some(ReportOutcome::Failed),
            _ => None,
        }
    }
}

/// Why a report was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReportError {
    NotFound,
    NotClaimed,
    WrongRunner { by: RunnerId },
    /// Phase 31: an external agent's submission was refused by
    /// Policy (a matching Deny rule for
    /// `external_agent_submit`, or the per-tool approval flag).
    /// The matching rule id, if a rule matched.
    PolicyRefused { rule_id: Option<String> },
}

impl ReportError {
    pub fn code(&self) -> &'static str {
        match self {
            ReportError::NotFound => "queue_not_found",
            ReportError::NotClaimed => "not_claimed",
            ReportError::WrongRunner { .. } => "wrong_runner",
            ReportError::PolicyRefused { .. } => "policy_refused",
        }
    }

    pub fn message(&self) -> String {
        match self {
            ReportError::NotFound => "queue item tidak ditemukan".to_string(),
            ReportError::NotClaimed => "queue item ini tidak sedang di-claim siapa pun".to_string(),
            ReportError::WrongRunner { by } => {
                format!("queue item ini di-claim oleh {}, bukan kamu", by.label())
            }
            ReportError::PolicyRefused { rule_id } => match rule_id {
                Some(id) => format!("Ditolak oleh Policy (aturan {id}): kiriman agent luar ditutup"),
                None => "Ditolak oleh Policy: kiriman agent luar ditutup".to_string(),
            },
        }
    }
}

/// Why a progress update was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerProgressError {
    NotFound,
    NotClaimed,
    WrongRunner { by: RunnerId },
    NoCard,
}

impl RunnerProgressError {
    pub fn code(&self) -> &'static str {
        match self {
            RunnerProgressError::NotFound => "queue_not_found",
            RunnerProgressError::NotClaimed => "not_claimed",
            RunnerProgressError::WrongRunner { .. } => "wrong_runner",
            RunnerProgressError::NoCard => "no_progress_card",
        }
    }

    pub fn message(&self) -> String {
        match self {
            RunnerProgressError::NotFound => "queue item tidak ditemukan".to_string(),
            RunnerProgressError::NotClaimed => {
                "queue item ini tidak sedang di-claim siapa pun".to_string()
            }
            RunnerProgressError::WrongRunner { by } => {
                format!("queue item ini di-claim oleh {}, bukan kamu", by.label())
            }
            RunnerProgressError::NoCard => "tidak ada kartu progres untuk run ini".to_string(),
        }
    }
}

/// The `BUTUH PERSETUJUAN:` marker a runner (today: the Hermes
/// executor's system prompt) ends its result with when its work
/// needs a sensitive action. The line after the marker is the
/// action title; the executor passes it through as the approval
/// request instead of executing anything. `None` when the text
/// carries no marker: plain results never create approvals.
/// The match is a line that starts with the marker (case
/// sensitive, the prompt writes it exactly); the rest of the
/// line is the title, the following non-empty line is the
/// command, anything after is the reason. A marker with no title
/// is ignored.
pub fn parse_needs_approval(text: &str) -> Option<RunnerApprovalRequest> {
    const MARKER: &str = "BUTUH PERSETUJUAN:";
    for line in text.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(MARKER) else {
            continue;
        };
        let title = rest.trim().to_string();
        if title.is_empty() {
            return None;
        }
        // The command is the next non-empty line after the marker;
        // the reason is everything after it. When there is no
        // command line, the title alone is the request.
        let mut after = false;
        let mut command = String::new();
        let mut reason_lines: Vec<&str> = Vec::new();
        for next in text.lines() {
            if !after {
                if next.trim().starts_with(MARKER) {
                    after = true;
                }
                continue;
            }
            let t = next.trim();
            if command.is_empty() {
                if t.is_empty() {
                    continue;
                }
                command = t.to_string();
            } else {
                reason_lines.push(next);
            }
        }
        let reason = reason_lines.join("\n").trim().to_string();
        return Some(RunnerApprovalRequest {
            title,
            command,
            reason,
        });
    }
    None
}

/// Default progress steps for a claimed run. The runner advances
/// them with `/api/runner/progress`; the report closes the card.
pub fn default_run_steps() -> Vec<String> {
    vec![
        "Mulai".to_string(),
        "Kerjakan".to_string(),
        "Laporan hasil".to_string(),
    ]
}

impl MemoryStore {
    /// The room a run reports into: the linked task's
    /// `related_room`, else the first room of the task's project,
    /// else `None` (the run still works, it just has no room
    /// message and no progress card).
    pub(crate) fn run_room_for_task(&self, task_id: Option<&str>) -> Option<String> {
        let task_id = task_id?;
        let task = self.tasks.iter().find(|t| t.id == task_id)?;
        if let Some(room) = &task.related_room {
            if self.rooms.iter().any(|r| r.id == *room) {
                return Some(room.clone());
            }
        }
        self.rooms
            .iter()
            .find(|r| r.project_id == task.project_id)
            .map(|r| r.id.clone())
    }

    fn touch_runner_state(
        &mut self,
        runner: RunnerId,
        now: u64,
        task: Option<String>,
        error: Option<String>,
    ) {
        match self.runner_states.iter_mut().find(|s| s.runner == runner) {
            Some(state) => {
                state.last_seen = now;
                if task.is_some() {
                    state.last_task = task;
                }
                if error.is_some() {
                    state.last_error = error;
                }
            }
            None => self.runner_states.push(RunnerState {
                runner,
                status: RunnerStatus::Idle,
                last_seen: now,
                last_task: task,
                last_error: error,
            }),
        }
    }

    /// Clear a runner's last error. Called when a run reports a
    /// result: the error belongs to the previous run, and showing
    /// it after a success is stale (seen live since q5, where a
    /// 429 stayed on the runner status after the first
    /// successful Hermes run). A failure still records its error
    /// through `touch_runner_state`, and a later failure
    /// overwrites it; only a success clears it.
    fn clear_runner_error(&mut self, runner: RunnerId) {
        if let Some(state) = self.runner_states.iter_mut().find(|s| s.runner == runner) {
            state.last_error = None;
        }
    }

    fn finish_run(
        &mut self,
        queue_id: &str,
        status: RunnerRunStatus,
        now: u64,
        summary: &str,
        error: Option<String>,
        approval_id: Option<String>,
    ) {
        if let Some(run) = self
            .runner_runs
            .iter_mut()
            .find(|r| r.queue_id == queue_id && r.status == RunnerRunStatus::Running)
        {
            run.status = status;
            run.finished_at = Some(now);
            run.summary = summary.to_string();
            run.error = error;
            run.approval_id = approval_id;
        }
    }

    fn close_run_card(&mut self, queue_id: &str, done: bool) {
        // The run's card is the Running/Interrupted card whose
        // context names the queue id (set at claim time). A queue
        // item that failed and was re-claimed has TWO cards with
        // the same marker, so the first match is the wrong one:
        // it is already Done, and closing it again leaves the
        // live card Running forever (found by p20 verify: the
        // stuck card kept `agent_busy` true, so every routine
        // for that agent was SkippedBusy on every tick). Take
        // the NEWEST card with the marker that is not Done yet;
        // only if every card is already Done fall back to the
        // first match (the old behaviour, a no-op for Done).
        let marker = format!("runner:{queue_id}");
        let idx = self
            .progress_cards
            .iter()
            .rposition(|c| c.context.contains(&marker) && c.state != ProgressState::Done)
            .or_else(|| {
                self.progress_cards
                    .iter()
                    .position(|c| c.context.contains(&marker))
            });
        if let Some(idx) = idx {
            let card = &mut self.progress_cards[idx];
            if done {
                for step in card.steps.iter_mut() {
                    step.state = ProgressStepState::Done;
                }
                card.state = ProgressState::Done;
            } else {
                card.state = ProgressState::Interrupted;
            }
        }
    }

    /// Claim one queue item for one runner, atomically: the
    /// check and the state change happen in this single
    /// `&mut self` call, so no second runner can slip between
    /// them (the server holds one store lock around the call).
    /// An expired lease is reaped first: the old run is marked
    /// Failed ("lease habis"), the item returns to Queued, and
    /// the new claim proceeds. The claim starts a run record, a
    /// progress card in the task's room, and marks the linked
    /// task In Progress.
    pub fn claim_queue_item(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> Result<ClaimReceipt, ClaimError> {
        self.reap_expired_claims(now);
        let Some(item) = self.queue_items.iter().find(|q| q.id == queue_id) else {
            return Err(ClaimError::NotFound);
        };
        if let Some(target) = item.runner {
            if target != runner {
                return Err(ClaimError::WrongRunner { expected: target });
            }
        }
        // A live claim answers `already_claimed` even though the
        // item is already Running: the second runner needs to
        // know WHO holds it (and until when), not just that it
        // is no longer Queued. A Running item with no live claim
        // (crashed between flip and claim write, or reaped this
        // tick) is the only `not_queued` case here.
        if let Some(claim) = self.runner_claims.iter().find(|c| c.queue_id == queue_id) {
            return Err(ClaimError::AlreadyClaimed {
                by: claim.runner,
                lease_until: claim.lease_until,
            });
        }
        if item.status != QueueStatus::Queued {
            return Err(ClaimError::NotQueued);
        }
        let lease_secs = lease_secs.max(1);
        let lease_until = now.saturating_add(lease_secs);
        let task_id = item.task_id.clone();
        let agent = item.agent.clone();
        let title = item.title.clone();
        // Flip the item first: a second claim in the same call
        // cannot see it as Queued anymore.
        if let Some(item) = self.queue_items.iter_mut().find(|q| q.id == queue_id) {
            item.status = QueueStatus::Running;
        }
        self.runner_claims.push(RunnerClaim {
            queue_id: queue_id.to_string(),
            runner,
            claimed_at: now,
            lease_until,
            heartbeat_at: now,
        });
        let run_id = format!("run{}", self.next_run_num);
        self.next_run_num += 1;
        self.runner_runs.push(RunnerRun {
            id: run_id.clone(),
            queue_id: queue_id.to_string(),
            runner,
            status: RunnerRunStatus::Running,
            started_at: now,
            finished_at: None,
            summary: String::new(),
            error: None,
            approval_id: None,
        });
        if let Some(task_id) = task_id.as_deref() {
            if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                task.status = TaskStatus::InProgress;
            }
        }
        // Progress card in the run's room. Built directly (not
        // via `start_progress`): the queue item is already
        // Running, so the one-run-per-agent guard would refuse a
        // second run for the same agent.
        let room_id = self.run_room_for_task(task_id.as_deref());
        let mut progress_card_id = None;
        if let Some(room_id) = room_id.clone() {
            let ids: Vec<String> = self.progress_cards.iter().map(|p| p.id.clone()).collect();
            let (id, next) = self.p9_id("pr", self.next_progress_num, &ids);
            self.next_progress_num = next;
            let mut steps: Vec<ProgressStep> = default_run_steps()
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
                agent: agent.clone(),
                room_id,
                title: title.clone(),
                steps,
                state: ProgressState::Running,
                context: format!("runner:{queue_id} oleh {}", runner.label()),
            });
            progress_card_id = Some(id);
        }
        self.log_activity(
            room_id.as_deref().unwrap_or(""),
            runner.label(),
            ActivityKind::Pickup,
            &format!("{} mengambil antrean: {title}", runner.label()),
            Some(run_id),
        );
        self.touch_runner_state(runner, now, Some(title), None);
        Ok(ClaimReceipt {
            queue_id: queue_id.to_string(),
            runner,
            lease_until,
            task_id,
            room_id,
            progress_card_id,
        })
    }

    /// Drop every claim whose lease has passed. Each expired run
    /// is marked Failed ("lease habis"), its item returns to
    /// Queued for another runner, and its card is interrupted
    /// (context preserved, per A15). Returns the requeued ids.
    /// Called at the start of every claim / queue read, and by
    /// the Hermes watcher each tick, so expiry requeues even
    /// when nobody tries to claim.
    pub fn reap_expired_claims(&mut self, now: u64) -> Vec<String> {
        let expired: Vec<RunnerClaim> = self
            .runner_claims
            .iter()
            .filter(|c| c.lease_until <= now)
            .cloned()
            .collect();
        let mut requeued = Vec::new();
        for claim in expired {
            self.runner_claims.retain(|c| c.queue_id != claim.queue_id);
            if let Some(item) = self
                .queue_items
                .iter_mut()
                .find(|q| q.id == claim.queue_id && q.status == QueueStatus::Running)
            {
                item.status = QueueStatus::Queued;
            }
            self.finish_run(
                &claim.queue_id,
                RunnerRunStatus::Failed,
                now,
                "",
                Some("lease habis, runner tidak menyelesaikan tepat waktu".to_string()),
                None,
            );
            self.close_run_card(&claim.queue_id, false);
            self.log_activity(
                "",
                claim.runner.label(),
                ActivityKind::RunStatus,
                &format!("Lease habis, antrean {} kembali Menunggu", claim.queue_id),
                None,
            );
            requeued.push(claim.queue_id);
        }
        requeued
    }

    /// Extend a live claim's lease (the Hermes watcher calls this
    /// every tick while its run is in flight). `false` when there
    /// is no live claim for this runner on this item.
    pub fn touch_runner_claim(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        now: u64,
        lease_secs: u64,
    ) -> bool {
        match self
            .runner_claims
            .iter_mut()
            .find(|c| c.queue_id == queue_id && c.runner == runner)
        {
            Some(claim) => {
                claim.heartbeat_at = now;
                claim.lease_until = now.saturating_add(lease_secs.max(1));
                true
            }
            None => false,
        }
    }

    /// Record a runner heartbeat. Creates the runner's state row
    /// on first sight; never invents a heartbeat for a runner
    /// that never sent one.
    pub fn runner_heartbeat(&mut self, runner: RunnerId, status: RunnerStatus, now: u64) {
        match self.runner_states.iter_mut().find(|s| s.runner == runner) {
            Some(state) => {
                state.status = status;
                state.last_seen = now;
            }
            None => self.runner_states.push(RunnerState {
                runner,
                status,
                last_seen: now,
                last_task: None,
                last_error: None,
            }),
        }
    }

    /// Both runners' display state, derived at read time. A
    /// runner with no row reads "never"; one whose last heartbeat
    /// is older than `RUNNER_OFFLINE_AFTER_SECS` reads "offline"
    /// even when it last said Active.
    pub fn runner_status_views(&self, now: u64) -> Vec<RunnerStateView> {
        [RunnerId::Mus, RunnerId::Hermes]
            .iter()
            .map(
                |runner| match self.runner_states.iter().find(|s| s.runner == *runner) {
                    None => RunnerStateView {
                        runner: *runner,
                        display: "never".to_string(),
                        last_seen: None,
                        secs_ago: None,
                        last_task: None,
                        last_error: None,
                    },
                    Some(state) => {
                        let secs_ago = now.saturating_sub(state.last_seen);
                        let display = if secs_ago > RUNNER_OFFLINE_AFTER_SECS {
                            "offline".to_string()
                        } else {
                            match state.status {
                                RunnerStatus::Active => "active".to_string(),
                                RunnerStatus::Idle => "idle".to_string(),
                            }
                        };
                        RunnerStateView {
                            runner: *runner,
                            display,
                            last_seen: Some(state.last_seen),
                            secs_ago: Some(secs_ago),
                            last_task: state.last_task.clone(),
                            last_error: state.last_error.clone(),
                        }
                    }
                },
            )
            .collect()
    }

    /// Report a claimed run's outcome. Only the claiming runner
    /// may report. A result writes the room message (from the
    /// runner's member name), marks the task Done, closes the
    /// card, finishes the run, and releases the claim. A failure
    /// writes the room message too, returns the task to Todo and
    /// the item to Queued (retryable by either runner), and
    /// interrupts the card. A result that needs a sensitive
    /// action creates a Pending Persetujuan item instead of
    /// finishing the task: the task goes to Review and the queue
    /// item to Done (the work is done, the action waits).
    /// The room message is sent from the runner's member name.
    pub fn report_runner_result(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        outcome: ReportOutcome,
        summary: &str,
        detail: &str,
        needs_approval: Option<RunnerApprovalRequest>,
        now: u64,
    ) -> Result<(), ReportError> {
        self.report_runner_result_named(
            queue_id,
            runner,
            runner.sender(),
            outcome,
            summary,
            detail,
            needs_approval,
            now,
        )
    }

    /// Same as `report_runner_result`, but the room message (and
    /// the approval's agent field, and the activity actor) use
    /// the given display name instead of the runner's member
    /// name. Phase 31: an external agent reports as its own
    /// name ("Muse Budi"), never as the shared "external"
    /// fallback. For mus / Hermes / a2a the caller passes
    /// `runner.sender()`, so behaviour there is unchanged.
    #[allow(clippy::too_many_arguments)]
    pub fn report_runner_result_named(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        sender: &str,
        outcome: ReportOutcome,
        summary: &str,
        detail: &str,
        mut needs_approval: Option<RunnerApprovalRequest>,
        now: u64,
    ) -> Result<(), ReportError> {
        let Some(item) = self.queue_items.iter().find(|q| q.id == queue_id).cloned() else {
            return Err(ReportError::NotFound);
        };
        let Some(claim) = self
            .runner_claims
            .iter()
            .find(|c| c.queue_id == queue_id)
            .cloned()
        else {
            return Err(ReportError::NotClaimed);
        };
        if claim.runner != runner {
            return Err(ReportError::WrongRunner { by: claim.runner });
        }
        // Phase 31: this item belongs to an external agent when
        // its `remote_agent` names one. Only then do the
        // external-agent gates run: the Policy check for the
        // submission, and the holding gate that turns a plain
        // Result into a Persetujuan item instead of Done.
        // mus/Hermes/a2a items never have an `ea<N>` remote
        // agent, so their reports are untouched by this block.
        let mut synthesized_approval = false;
        if let Some(agent) = self
            .external_agents
            .iter()
            .find(|a| Some(&a.id) == item.remote_agent.as_ref())
            .cloned()
        {
            let task_project = item
                .task_id
                .as_deref()
                .and_then(|t| self.tasks.iter().find(|task| task.id == t))
                .map(|t| t.project_id.clone());
            let (decision, rule_id) = self.audit_external_agent_submit(
                &agent.name,
                queue_id,
                task_project.as_deref(),
            );
            if decision != PolicyDecision::Permitted {
                return Err(ReportError::PolicyRefused { rule_id });
            }
            if agent.require_approval
                && matches!(outcome, ReportOutcome::Result)
                && needs_approval.is_none()
            {
                needs_approval = Some(RunnerApprovalRequest {
                    title: format!("Terima hasil {}", agent.name),
                    command: format!(
                        "Tandai task {} selesai di Board",
                        item.task_id.as_deref().unwrap_or(queue_id)
                    ),
                    reason: format!(
                        "Hasil {} untuk \"{}\": {summary}",
                        agent.name, item.title
                    ),
                });
                synthesized_approval = true;
            }
        }
        let task_id = item.task_id.clone();
        let room_id = self.run_room_for_task(task_id.as_deref());
        let title = item.title.clone();
        let sender = sender.to_string();
        // The display name in the activity log and on the
        // approval card: the runner label for mus/Hermes/a2a
        // (unchanged), the agent's own name for an external
        // agent (never the shared "external" fallback).
        let display = if runner == RunnerId::External {
            sender.clone()
        } else {
            runner.label().to_string()
        };
        self.runner_claims.retain(|c| c.queue_id != queue_id);
        match outcome {
            ReportOutcome::Result => {
                let mut approval_id = None;
                if let Some(req) = needs_approval {
                    let run_id = self
                        .runner_runs
                        .iter()
                        .find(|r| r.queue_id == queue_id && r.status == RunnerRunStatus::Running)
                        .map(|r| r.id.clone())
                        .unwrap_or_else(|| format!("run{}", self.next_run_num));
                    let ap_id = format!("ap-{run_id}");
                    self.approvals.push(crate::Approval {
                        id: ap_id.clone(),
                        agent: display.clone(),
                        time: "baru saja".to_string(),
                        title: req.title.clone(),
                        reason: format!(
                            "{}\n\nAntrean {queue_id}, task: {title}. Hasil runner:\n{summary}",
                            req.reason
                        ),
                        risk: crate::RiskLevel::Medium,
                        status: crate::ApprovalStatus::Pending,
                        decided: String::new(),
                        command: req.command.clone(),
                    });
                    approval_id = Some(ap_id);
                }
                if let Some(item) = self.queue_items.iter_mut().find(|q| q.id == queue_id) {
                    item.status = QueueStatus::Done;
                }
                if let Some(task_id) = task_id.as_deref() {
                    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        task.status = if approval_id.is_some() {
                            TaskStatus::Review
                        } else {
                            TaskStatus::Done
                        };
                    }
                }
                self.close_run_card(queue_id, true);
                self.finish_run(
                    queue_id,
                    RunnerRunStatus::Completed,
                    now,
                    summary,
                    None,
                    approval_id.clone(),
                );
                if let Some(room_id) = room_id.clone() {
                    let text = if let Some(ap_id) = &approval_id {
                        if synthesized_approval {
                            format!(
                                "{summary}\n\nHasil dari {sender} menunggu persetujuan Arya (lihat Persetujuan {ap_id}). Detail:\n{detail}"
                            )
                        } else {
                            format!(
                                "{summary}\n\nButuh persetujuan sebelum aksi sensitif dijalankan (lihat Persetujuan {ap_id}). Detail:\n{detail}"
                            )
                        }
                    } else if detail.is_empty() {
                        summary.to_string()
                    } else {
                        format!("{summary}\n\n{detail}")
                    };
                    self.add_message(&room_id, &sender, &text, None);
                }
                self.log_activity(
                    room_id.as_deref().unwrap_or(""),
                    &display,
                    ActivityKind::Settlement,
                    &format!("{display} selesai: {title}"),
                    None,
                );
                self.touch_runner_state(runner, now, Some(title), None);
                // Phase 20: a success clears the previous run's
                // error (see `clear_runner_error`). Without this
                // the status kept showing the last failure even
                // after the runner completed a run.
                self.clear_runner_error(runner);
            }
            ReportOutcome::Failed => {
                if let Some(item) = self.queue_items.iter_mut().find(|q| q.id == queue_id) {
                    item.status = QueueStatus::Queued;
                }
                if let Some(task_id) = task_id.as_deref() {
                    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) {
                        task.status = TaskStatus::Todo;
                    }
                }
                self.close_run_card(queue_id, false);
                self.finish_run(
                    queue_id,
                    RunnerRunStatus::Failed,
                    now,
                    summary,
                    Some(if detail.is_empty() {
                        summary.to_string()
                    } else {
                        detail.to_string()
                    }),
                    None,
                );
                if let Some(room_id) = room_id.clone() {
                    let text = if detail.is_empty() {
                        format!("Gagal: {summary}")
                    } else {
                        format!("Gagal: {summary}\n\n{detail}")
                    };
                    self.add_message(&room_id, &sender, &text, None);
                }
                self.log_activity(
                    room_id.as_deref().unwrap_or(""),
                    &display,
                    ActivityKind::RunStatus,
                    &format!("{display} gagal: {title}"),
                    None,
                );
                self.touch_runner_state(runner, now, Some(title), Some(summary.to_string()));
            }
        }
        Ok(())
    }

    /// Advance one step on the claiming runner's progress card.
    /// When `step_label` names a Pending step, that step becomes
    /// In Progress (any earlier In Progress step is marked Done);
    /// otherwise the card advances one step like
    /// `advance_progress`. The card is found through the run's
    /// `runner:<queue_id>` context marker, so a runner can only
    /// move its own run's card.
    pub fn runner_progress(
        &mut self,
        queue_id: &str,
        runner: RunnerId,
        step_label: &str,
        now: u64,
    ) -> Result<ProgressCard, RunnerProgressError> {
        if self.queue_items.iter().all(|q| q.id != queue_id) {
            return Err(RunnerProgressError::NotFound);
        }
        let Some(claim) = self
            .runner_claims
            .iter()
            .find(|c| c.queue_id == queue_id)
            .cloned()
        else {
            return Err(RunnerProgressError::NotClaimed);
        };
        if claim.runner != runner {
            return Err(RunnerProgressError::WrongRunner { by: claim.runner });
        }
        let marker = format!("runner:{queue_id}");
        let Some(card) = self
            .progress_cards
            .iter_mut()
            .find(|c| c.context.contains(&marker) && c.state == ProgressState::Running)
        else {
            return Err(RunnerProgressError::NoCard);
        };
        let step_label = step_label.trim();
        if !step_label.is_empty() {
            if let Some(pos) = card
                .steps
                .iter()
                .position(|s| s.label == step_label && s.state == ProgressStepState::Pending)
            {
                for step in card.steps.iter_mut() {
                    if step.state == ProgressStepState::InProgress {
                        step.state = ProgressStepState::Done;
                    }
                }
                card.steps[pos].state = ProgressStepState::InProgress;
            }
        } else {
            // Advance one step: current In Progress becomes Done,
            // the next Pending becomes In Progress, all-Done closes.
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
        }
        let out = card.clone();
        self.touch_runner_state(runner, now, None, None);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkspaceStore;

    /// A store with one project, one room, and one task delegated
    /// to Task Agent, ready to claim. Returns (store, queue_id,
    /// task_id, room_id).
    fn claimed_setup() -> (MemoryStore, String, String, String) {
        let mut store = MemoryStore::new();
        let pid = store.add_project("Proyek Runner");
        let rid = store.add_room(&pid, "room-runner");
        let tid = store.add_task(&pid, "Tugas runner");
        assert!(store.delegate_task(&tid, "Task Agent"));
        let qid = store.queue_for_agent("Task Agent")[0].id.clone();
        (store, qid, tid, rid)
    }

    #[test]
    fn phase13_claim_is_atomic_and_single_owner() {
        let (mut store, qid, tid, _rid) = claimed_setup();
        let now = 1_700_000_000;
        let receipt = store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("first claim");
        assert_eq!(receipt.runner, RunnerId::Mus);
        assert_eq!(receipt.lease_until, now + 900);
        assert_eq!(receipt.task_id.as_deref(), Some(tid.as_str()));
        assert!(receipt.room_id.is_some());
        assert!(receipt.progress_card_id.is_some());
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Running
        );
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::InProgress);
        // Second runner cannot claim the same item: the answer
        // names the holder (already_claimed), not just "not
        // queued".
        let err = store
            .claim_queue_item(&qid, RunnerId::Hermes, now, 900)
            .unwrap_err();
        assert_eq!(
            err,
            ClaimError::AlreadyClaimed {
                by: RunnerId::Mus,
                lease_until: now + 900
            }
        );
        // Same runner cannot claim it twice either.
        let err = store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .unwrap_err();
        assert_eq!(
            err,
            ClaimError::AlreadyClaimed {
                by: RunnerId::Mus,
                lease_until: now + 900
            }
        );
        // Unknown queue id.
        assert_eq!(
            store
                .claim_queue_item("tidak-ada", RunnerId::Mus, now, 900)
                .unwrap_err(),
            ClaimError::NotFound
        );
    }

    #[test]
    fn phase13_targeted_runner_is_enforced() {
        let (mut store, qid, _tid, _rid) = claimed_setup();
        assert!(store.set_queue_runner(&qid, Some(RunnerId::Hermes)));
        let err = store
            .claim_queue_item(&qid, RunnerId::Mus, 1_700_000_000, 900)
            .unwrap_err();
        assert_eq!(
            err,
            ClaimError::WrongRunner {
                expected: RunnerId::Hermes
            }
        );
        assert!(store
            .claim_queue_item(&qid, RunnerId::Hermes, 1_700_000_000, 900)
            .is_ok());
        // Clearing the target lets either runner claim next time.
        let (mut store, qid, _tid, _rid) = claimed_setup();
        assert!(store.set_queue_runner(&qid, Some(RunnerId::Hermes)));
        assert!(store.set_queue_runner(&qid, None));
        assert!(store
            .claim_queue_item(&qid, RunnerId::Mus, 1_700_000_000, 900)
            .is_ok());
    }

    #[test]
    fn phase13_lease_expiry_requeues_and_second_runner_can_claim() {
        let (mut store, qid, tid, _rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 60)
            .expect("claim");
        // Still leased one second before expiry.
        assert!(store.reap_expired_claims(now + 59).is_empty());
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Running
        );
        // At expiry the item requeues and the run fails.
        let requeued = store.reap_expired_claims(now + 60);
        assert_eq!(requeued, vec![qid.clone()]);
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Queued
        );
        let runs = store.runner_runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunnerRunStatus::Failed);
        assert!(runs[0].error.as_deref().unwrap().contains("lease habis"));
        // The other runner can now claim it.
        assert!(store
            .claim_queue_item(&qid, RunnerId::Hermes, now + 61, 900)
            .is_ok());
        // And the task is In Progress again (re-claimed).
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::InProgress);
    }

    #[test]
    fn phase13_report_result_writes_room_message_and_completes_task() {
        let (mut store, qid, tid, rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        // Only the claiming runner may report.
        let err = store
            .report_runner_result(
                &qid,
                RunnerId::Hermes,
                ReportOutcome::Result,
                "Selesai",
                "",
                None,
                now + 10,
            )
            .unwrap_err();
        assert_eq!(err, ReportError::WrongRunner { by: RunnerId::Mus });
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Result,
                "Ringkasan hasil kerja.",
                "Detail langkah yang dikerjakan.",
                None,
                now + 10,
            )
            .expect("report");
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Done
        );
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::Done);
        assert!(store.runner_claims().is_empty());
        let messages = store.messages_for_room(&rid);
        assert!(messages
            .iter()
            .any(|m| m.sender == "mus" && m.text.contains("Ringkasan hasil kerja.")));
        let runs = store.runner_runs();
        assert_eq!(runs[0].status, RunnerRunStatus::Completed);
        assert_eq!(runs[0].summary, "Ringkasan hasil kerja.");
        // Reporting again is refused: the claim is gone.
        assert_eq!(
            store
                .report_runner_result(
                    &qid,
                    RunnerId::Mus,
                    ReportOutcome::Result,
                    "Lagi",
                    "",
                    None,
                    now + 20
                )
                .unwrap_err(),
            ReportError::NotClaimed
        );
    }

    #[test]
    fn phase13_report_failed_requeues_and_returns_task_to_todo() {
        let (mut store, qid, tid, rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Hermes, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Hermes,
                ReportOutcome::Failed,
                "Tidak bisa membuka file sumber.",
                "File tidak ada di repo.",
                None,
                now + 30,
            )
            .expect("report failed");
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Queued
        );
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::Todo);
        let messages = store.messages_for_room(&rid);
        assert!(messages
            .iter()
            .any(|m| m.sender == "Meow" && m.text.contains("Tidak bisa membuka file sumber.")));
        let runs = store.runner_runs();
        assert_eq!(runs[0].status, RunnerRunStatus::Failed);
        assert!(runs[0].error.as_deref().unwrap().contains("File tidak ada"));
        // Either runner may retry it now.
        assert!(store
            .claim_queue_item(&qid, RunnerId::Mus, now + 31, 900)
            .is_ok());
    }

    #[test]
    fn phase20_successful_report_clears_stale_last_error() {
        // Phase 20: a failed run records last_error; the next
        // successful run by the SAME runner clears it. Before
        // this, the error stayed on the runner status forever
        // (live since q5: a 429 outlived the first success).
        let (mut store, qid, _tid, _rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Hermes, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Hermes,
                ReportOutcome::Failed,
                "FreeUsageLimitError",
                "429 dari provider.",
                None,
                now + 30,
            )
            .expect("report failed");
        let views = store.runner_status_views(now + 30);
        let hermes = views.iter().find(|v| v.runner == RunnerId::Hermes).unwrap();
        assert_eq!(hermes.last_error.as_deref(), Some("FreeUsageLimitError"));
        // The same runner retries and succeeds.
        store
            .claim_queue_item(&qid, RunnerId::Hermes, now + 31, 900)
            .expect("re-claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Hermes,
                ReportOutcome::Result,
                "Selesai.",
                "",
                None,
                now + 40,
            )
            .expect("report result");
        let views = store.runner_status_views(now + 40);
        let hermes = views.iter().find(|v| v.runner == RunnerId::Hermes).unwrap();
        assert!(hermes.last_error.is_none(), "stale error cleared");
        assert_eq!(hermes.last_task.as_deref(), Some("Tugas runner"));
    }

    #[test]
    fn phase20_reclaim_closes_the_new_card_not_the_old_one() {
        // Phase 20 (defect found by p20 verify): a queue item
        // that failed and was re-claimed has two progress cards
        // with the same `runner:{queue_id}` marker. The old
        // `close_run_card` took the FIRST match, so the second
        // report closed the already-Done card and the live card
        // stayed Running forever; `agent_busy` then stayed true
        // and every routine for that agent was SkippedBusy.
        let (mut store, qid, _tid, _rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Hermes, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Hermes,
                ReportOutcome::Failed,
                "FreeUsageLimitError",
                "429 dari provider.",
                None,
                now + 30,
            )
            .expect("report failed");
        store
            .claim_queue_item(&qid, RunnerId::Hermes, now + 31, 900)
            .expect("re-claim");
        assert_eq!(
            store.progress_cards.len(),
            2,
            "one card per claim: {:?}",
            store.progress_cards
        );
        store
            .report_runner_result(
                &qid,
                RunnerId::Hermes,
                ReportOutcome::Result,
                "Selesai.",
                "",
                None,
                now + 40,
            )
            .expect("report result");
        // First run failed (Interrupted), second run succeeded
        // (Done). Before the fix the second card stayed Running.
        let states: Vec<ProgressState> = store.progress_cards.iter().map(|c| c.state).collect();
        assert_eq!(
            states,
            vec![ProgressState::Interrupted, ProgressState::Done],
            "first card Interrupted, second Done: {:?}",
            store.progress_cards
        );
        assert!(!store.agent_busy("Task Agent"), "agent free again");
    }

    #[test]
    fn phase13_report_with_needs_approval_creates_pending_approval() {
        let (mut store, qid, tid, _rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        store
            .report_runner_result(
                &qid,
                RunnerId::Mus,
                ReportOutcome::Result,
                "Draf email siap.",
                "Subjek: laporan mingguan.",
                Some(RunnerApprovalRequest {
                    title: "Kirim email laporan ke 3 prospek".to_string(),
                    command: "kirim email ringkasan ke 3 prospek".to_string(),
                    reason: "Pengiriman email adalah aksi sensitif.".to_string(),
                }),
                now + 10,
            )
            .expect("report");
        // Task waits in Review, queue is Done, approval is Pending.
        assert_eq!(store.task(&tid).unwrap().status, TaskStatus::Review);
        assert_eq!(
            store.queue_for_agent("Task Agent")[0].status,
            QueueStatus::Done
        );
        let approvals = store.approvals();
        assert_eq!(approvals.len(), 1);
        assert_eq!(approvals[0].title, "Kirim email laporan ke 3 prospek");
        assert_eq!(approvals[0].command, "kirim email ringkasan ke 3 prospek");
        assert_eq!(approvals[0].status, crate::ApprovalStatus::Pending);
        assert_eq!(approvals[0].agent, "mus");
        let runs = store.runner_runs();
        assert_eq!(
            runs[0].approval_id.as_deref(),
            Some(approvals[0].id.as_str())
        );
    }

    #[test]
    fn phase13_progress_advances_only_the_claiming_runner_card() {
        let (mut store, qid, _tid, rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        // Wrong runner cannot move the card.
        assert_eq!(
            store
                .runner_progress(&qid, RunnerId::Hermes, "Kerjakan", now)
                .unwrap_err(),
            RunnerProgressError::WrongRunner { by: RunnerId::Mus }
        );
        let card = store
            .runner_progress(&qid, RunnerId::Mus, "Kerjakan", now)
            .expect("progress");
        assert_eq!(card.steps[0].state, ProgressStepState::Done);
        assert_eq!(card.steps[1].state, ProgressStepState::InProgress);
        assert_eq!(card.state, ProgressState::Running);
        // Empty step advances one step as well.
        let card = store
            .runner_progress(&qid, RunnerId::Mus, "", now)
            .expect("progress");
        assert_eq!(card.steps[1].state, ProgressStepState::Done);
        assert_eq!(card.steps[2].state, ProgressStepState::InProgress);
        assert_eq!(store.progress_for_room(&rid)[0].id, card.id);
    }

    #[test]
    fn phase13_heartbeat_and_offline_display() {
        let mut store = MemoryStore::new();
        let now = 1_700_000_000;
        // Never seen: both runners read "never".
        let views = store.runner_status_views(now);
        assert!(views.iter().all(|v| v.display == "never"));
        store.runner_heartbeat(RunnerId::Mus, RunnerStatus::Active, now);
        let views = store.runner_status_views(now + 10);
        let mus = views.iter().find(|v| v.runner == RunnerId::Mus).unwrap();
        assert_eq!(mus.display, "active");
        assert_eq!(mus.secs_ago, Some(10));
        // Past the offline window the same heartbeat reads offline.
        let views = store.runner_status_views(now + RUNNER_OFFLINE_AFTER_SECS + 1);
        let mus = views.iter().find(|v| v.runner == RunnerId::Mus).unwrap();
        assert_eq!(mus.display, "offline");
        // Hermes still never seen.
        let hermes = views.iter().find(|v| v.runner == RunnerId::Hermes).unwrap();
        assert_eq!(hermes.display, "never");
    }

    #[test]
    fn phase13_needs_approval_marker_parsing() {
        let text = "Hasil riset selesai.\n\nBUTUH PERSETUJUAN: Kirim email laporan\nkirim email ringkasan ke 3 prospek\nAlasan: pengiriman email sensitif.";
        let req = parse_needs_approval(text).expect("marker");
        assert_eq!(req.title, "Kirim email laporan");
        assert_eq!(req.command, "kirim email ringkasan ke 3 prospek");
        assert!(req.reason.contains("sensitif"));
        assert!(parse_needs_approval("Hasil biasa tanpa marker.").is_none());
        assert!(parse_needs_approval("BUTUH PERSETUJUAN:   \n").is_none());
    }

    #[test]
    fn phase13_snapshot_round_trip_keeps_runner_collections() {
        let (mut store, qid, _tid, _rid) = claimed_setup();
        let now = 1_700_000_000;
        store
            .claim_queue_item(&qid, RunnerId::Mus, now, 900)
            .expect("claim");
        store.runner_heartbeat(RunnerId::Hermes, RunnerStatus::Idle, now);
        let json = serde_json::to_string(&store.snapshot()).unwrap();
        let restored = MemoryStore::from_snapshot(serde_json::from_str(&json).unwrap());
        assert_eq!(restored.runner_claims().len(), 1);
        assert_eq!(restored.runner_runs().len(), 1);
        assert_eq!(restored.runner_states().len(), 2);
        assert_eq!(
            restored
                .queue_items()
                .into_iter()
                .find(|q| q.id == qid)
                .unwrap()
                .status,
            QueueStatus::Running
        );
    }
}
