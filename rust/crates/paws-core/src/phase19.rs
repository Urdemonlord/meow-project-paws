//! Phase 19: routine watcher (D1, 25 Nov 2026).
//!
//! The Routines page has been a facade since FigCraft v8: the UI,
//! the guardrails, and the SQLite rows all exist, but no code ever
//! executed a routine when its schedule came due. This module is
//! the execution side, and the server watcher in
//! `crates/paws-server/src/main.rs` (`watch_routine`) is only a
//! thin tick loop around it: all decisions live here, pure
//! against `MemoryStore`, so they are unit-testable without a
//! server, a database, or a clock.
//!
//! Design decisions (recorded here because they are the kind of
//! thing a later reader will want to change without thinking):
//!
//! - Due time is durable, not a display string. `Routine` gains
//!   `next_due_epoch: Option<i64>` (Unix seconds, `None` =
//!   never scheduled). The watcher initialises `None` rows to
//!   now + the jittered interval, so routines created before the
//!   watcher do not all fire at once on upgrade, and advances
//!   the due time on EVERY terminal outcome (run, refused,
//!   busy, unavailable, below-floor, over-cap), so a due routine
//!   never spins once per poll tick.
//! - A routine run goes through the NORMAL delegation path:
//!   policy gateway first (`create_task`, initiator Routine,
//!   audit-before-action), then `add_task` + `update_task` +
//!   `delegate_task_with_runner` with runner `None` (first
//!   runner to claim, exactly like an A2A inbound task and the
//!   UI Delegasikan button; Phase 17 @mention routing does not
//!   apply because a routine names no runner). No policy or
//!   approval bypass exists for routines.
//! - Project: a routine has none, so its task goes to the FIRST
//!   project in store order (seed order: `paws-rewrite`), or a
//!   project named "Paws Rewrite" is created when the store has
//!   no project at all. Same rule as the A2A inbound path
//!   (`a2a.rs`, `create_inbound`).
//! - The only action a routine run performs is creating a task.
//!   That is what seed rule `pol11` permits (Routine +
//!   `create_task`). The Routine denies `pol1`-`pol3` still
//!   refuse `send_mail` / `publish_social` / `send_transfer`
//!   for routines, and `run_shell` is denied for everyone, so a
//!   routine can never send, publish, pay, or run a shell on its
//!   own. Anything risky a runner later tries with the queued
//!   task hits the gateway again under its own initiator. A
//!   policy refusal is NOT silently dropped: it is recorded as
//!   a routine failure (visible on the Routines page, counts
//!   toward the 10-failure auto-off), with the reason redacted
//!   through `redact_secrets` first. No separate Persetujuan
//!   item is created for a refused run, because the run itself
//!   attempted no risky action; the refusal IS the approval
//!   gate doing its job.
//! - Guardrail A8 is enforced at execution, not only at
//!   creation: a row with `schedule_minutes < 15` (impossible
//!   through `add_routine`, possible through a hand-edited
//!   snapshot) is skipped and recorded as a failure; a store
//!   holding more than 20 enabled routines (impossible through
//!   `add_routine` / `set_routine_enabled`, possible through a
//!   whole-snapshot push, which bypasses both) runs only the
//!   first 20 in store order and skips the rest, without
//!   counting the skip as a failure.
//! - A busy agent is not a failure: the run is skipped, the due
//!   time advances, and the failure counter is untouched (the
//!   Phase 11 diagnosis says so explicitly: "bukan kerusakan").
//! - Single-flight is the store lock, not a second mutex:
//!   `execute_routine` checks the due time, advances it, and
//!   creates the task in ONE lock hold, and the watcher loop is
//!   sequential, so a second tick can only ever see the
//!   advanced due time. A routine can therefore never fire
//!   twice for one due time, even if a tick is slow.
//! - Stale-snapshot protection lives in
//!   `Snapshot::merge_server_created` (Phase 14.1 pattern):
//!   the routine's execution fields (`next_due_epoch`,
//!   `last_run`, `next_run`, `failure_count`, `last_failure`,
//!   `diagnosis`) are server-owned and always win over a push;
//!   the user-owned fields (name, description, agent, schedule,
//!   `schedule_minutes`, `enabled`) come from the push, except
//!   that a push predating an auto-off (smaller `failure_count`
//!   than the server's, with the server at 10 and off) may not
//!   re-enable the routine. See the merge code and its test.

use crate::{
    phase11::{redact_secrets, routine_jittered_interval_minutes},
    phase14::today_from_unix,
    ActivityKind, InitiatorKind, MemoryStore, PolicyDecision, TaskUpdate, WorkspaceStore,
    MAX_ENABLED_ROUTINES, ROUTINE_MIN_MINUTES,
};

/// What one routine execution attempt did. `Ran` is the only
/// outcome that created anything; every other outcome is a skip
/// or a refusal, and all of them (except `NotDue` and
/// `SkippedDisabled`) advance the due time so the routine is
/// retried at its next interval, not on the next poll tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoutineRunOutcome {
    NotDue,
    Ran {
        task_id: String,
        queue_id: Option<String>,
    },
    SkippedDisabled,
    SkippedBusy,
    SkippedUnavailable,
    SkippedBelowFloor,
    SkippedOverCap,
    RefusedPolicy,
    FailedPolicy,
}

/// The next due time for one routine: now plus its jittered
/// interval (A17, floor 15 minutes), in Unix seconds.
pub fn routine_next_due_epoch(id: &str, schedule_minutes: u32, now: u64) -> i64 {
    now as i64 + i64::from(routine_jittered_interval_minutes(id, schedule_minutes)) * 60
}

/// Format a due epoch as the Routines page shows it: day, short
/// Indonesian month, WIB time (`"26 Nov 07:00 WIB"`). WIB is
/// UTC+7; the date is taken AFTER the +7h shift, so 23:30 UTC
/// correctly reads as the next day in WIB.
pub fn format_next_due_wib(epoch_secs: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
    ];
    let wib = epoch_secs.max(0) as u64 + 7 * 3600;
    let (_year, month, day) = today_from_unix(wib);
    let seconds_of_day = wib % 86_400;
    format!(
        "{} {} {:02}:{:02} WIB",
        day,
        MONTHS[(month - 1) as usize],
        seconds_of_day / 3600,
        (seconds_of_day % 3600) / 60
    )
}

impl MemoryStore {
    /// Advance one routine's due time to its next jittered
    /// interval and refresh its `next_run` display string. The
    /// display string is written at schedule time; it names the
    /// absolute WIB time, so it stays true until the run.
    fn set_routine_due(&mut self, id: &str, now: u64) {
        let Some(routine) = self.routines.iter_mut().find(|r| r.id == id) else {
            return;
        };
        let due = routine_next_due_epoch(&routine.id, routine.schedule_minutes, now);
        routine.next_due_epoch = Some(due);
        routine.next_run = format_next_due_wib(due);
    }

    /// Initialise due times for enabled routines that never had
    /// one (created before the watcher existed, or pushed in by
    /// an old snapshot): now + the jittered interval, so they do
    /// not all fire on the watcher's first tick. Returns the ids
    /// that were initialised. Disabled routines are left alone:
    /// re-enabling one later fires it on the next tick, which is
    /// the honest meaning of "run it again".
    pub fn init_routine_dues(&mut self, now: u64) -> Vec<String> {
        let mut inited = Vec::new();
        let ids: Vec<String> = self
            .routines
            .iter()
            .filter(|r| r.enabled && r.next_due_epoch.is_none())
            .map(|r| r.id.clone())
            .collect();
        for id in ids {
            self.set_routine_due(&id, now);
            inited.push(id);
        }
        inited
    }

    /// Execute one routine, if it is due. One call is one lock
    /// hold in the server: the due check, the due advance, and
    /// the task creation cannot interleave with another tick or
    /// a snapshot push, so a due time fires at most once.
    pub fn execute_routine(&mut self, id: &str, now: u64) -> RoutineRunOutcome {
        let Some(routine) = self.routines.iter().find(|r| r.id == id).cloned() else {
            return RoutineRunOutcome::SkippedDisabled;
        };
        if !routine.enabled {
            return RoutineRunOutcome::SkippedDisabled;
        }
        // A8, execution-time cap: only the first 20 enabled
        // routines (store order) run. A whole-snapshot push
        // bypasses `add_routine` / `set_routine_enabled`, so the
        // cap has to be checked here too, not only at creation.
        let position = self
            .routines
            .iter()
            .filter(|r| r.enabled)
            .position(|r| r.id == id)
            .unwrap_or(usize::MAX);
        if position >= MAX_ENABLED_ROUTINES {
            self.set_routine_due(id, now);
            self.log_activity(
                "",
                &routine.agent,
                ActivityKind::RunStatus,
                &format!(
                    "Routine {} dilewati: sudah {MAX_ENABLED_ROUTINES} routine aktif, routine ke-{} tidak jalan.",
                    routine.name,
                    position + 1
                ),
                None,
            );
            return RoutineRunOutcome::SkippedOverCap;
        }
        // A8, execution-time floor: a row below 15 minutes never
        // runs. Recorded as a failure (visible, counts toward
        // auto-off) because a row in this state is corrupt, not
        // merely early.
        if routine.schedule_minutes < ROUTINE_MIN_MINUTES {
            self.set_routine_due(id, now);
            let reason = format!(
                "Jadwal routine {} di bawah batas: {} menit (minimal {ROUTINE_MIN_MINUTES} menit).",
                routine.name, routine.schedule_minutes
            );
            let (reason, _) = redact_secrets(&reason);
            self.record_routine_failure(id, &reason);
            return RoutineRunOutcome::SkippedBelowFloor;
        }
        // Not due yet: nothing to do, and the due time is left
        // exactly as it is.
        if let Some(due) = routine.next_due_epoch {
            if due > now as i64 {
                return RoutineRunOutcome::NotDue;
            }
        }
        // `routine_fire` logs the busy / unavailable skips
        // itself; both advance the due time without touching the
        // failure counter.
        match self.routine_fire(id) {
            crate::RoutineFire::Disabled => return RoutineRunOutcome::SkippedDisabled,
            crate::RoutineFire::SkippedBusy => {
                self.set_routine_due(id, now);
                return RoutineRunOutcome::SkippedBusy;
            }
            crate::RoutineFire::SkippedUnavailable => {
                self.set_routine_due(id, now);
                return RoutineRunOutcome::SkippedUnavailable;
            }
            crate::RoutineFire::Run => {}
        }
        // Policy gateway FIRST (audit-before-action), initiator
        // Routine, tool `create_task`. The project is the first
        // in store order; a routine has no project of its own.
        let project_id = match self.projects.first() {
            Some(project) => project.id.clone(),
            None => self.add_project("Paws Rewrite"),
        };
        let title: String = routine
            .name
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(120)
            .collect();
        let title = if title.is_empty() {
            routine.name.clone()
        } else {
            title
        };
        let command = format!("task.create {title}");
        let decision = self.evaluate_and_audit(
            "create_task",
            None,
            &routine.agent,
            InitiatorKind::Routine,
            &command,
            Some(&project_id),
        );
        if decision != PolicyDecision::Permitted {
            self.set_routine_due(id, now);
            let audit_reason = self
                .policy_audit()
                .last()
                .map(|a| a.reason.clone())
                .unwrap_or_else(|| format!("Ditolak policy gateway: {}.", decision.label()));
            let reason = format!(
                "Policy gateway menolak routine {}: {audit_reason}",
                routine.name
            );
            let (reason, _) = redact_secrets(&reason);
            self.record_routine_failure(id, &reason);
            return if decision == PolicyDecision::Failed {
                RoutineRunOutcome::FailedPolicy
            } else {
                RoutineRunOutcome::RefusedPolicy
            };
        }
        // Permitted: the normal delegation path. Title from the
        // routine name, body from its description, assignee the
        // routine's agent, runner `None` (first runner to claim).
        let task_id = self.add_task(&project_id, &title);
        self.update_task(
            &task_id,
            TaskUpdate {
                description: Some(format!(
                    "{}\nDibuat otomatis oleh routine {} ({}).",
                    routine.description, routine.name, routine.id
                )),
                assignee: Some(routine.agent.clone()),
                ..Default::default()
            },
        );
        self.delegate_task_with_runner(&task_id, &routine.agent, None);
        let queue_id = self
            .queue_items()
            .into_iter()
            .rev()
            .find(|q| q.task_id.as_deref() == Some(task_id.as_str()))
            .map(|q| q.id);
        self.record_routine_success(id);
        self.set_routine_due(id, now);
        self.log_activity(
            "",
            &routine.agent,
            ActivityKind::RunStatus,
            &format!(
                "Routine {} jalan: task \"{title}\" ({task_id}) dibuat di proyek {project_id} dan diantrekan ke {}.",
                routine.name, routine.agent
            ),
            None,
        );
        RoutineRunOutcome::Ran { task_id, queue_id }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Routine, Snapshot, WorkspaceStore};

    /// A store with one project and a routine that is due now.
    /// `pol11` (Routine may `create_task`) is in the seed, so
    /// the happy path is permitted unless the test adds a deny.
    fn due_store(now: u64) -> (MemoryStore, String) {
        let mut store = MemoryStore::new();
        store.add_project("Paws Rewrite");
        let id = store.add_routine("Cek harian", "Task Agent", 60).unwrap();
        assert!(store.set_routine_enabled(&id, true));
        // Make it due: directly set the due time in the past.
        // (`add_routine` leaves it `None`; the watcher would
        // initialise it, the test wants it due now.)
        let routine = store.routines.iter_mut().find(|r| r.id == id).unwrap();
        routine.next_due_epoch = Some(now as i64 - 60);
        (store, id)
    }

    #[test]
    fn routine_next_due_uses_jittered_interval_and_wib_format() {
        // 2026-11-24 00:00 UTC == 07:00 WIB, verified against
        // `today_from_unix(1_795_478_400) == (2026, 11, 24)`.
        assert_eq!(format_next_due_wib(1_795_478_400), "24 Nov 07:00 WIB");
        // 23:30 UTC is already the next day in WIB.
        assert_eq!(
            format_next_due_wib(1_795_478_400 + 23 * 3600 + 1800),
            "25 Nov 06:30 WIB"
        );
        // Due time is deterministic for one routine id.
        let now = 1_795_478_400u64;
        let first = routine_next_due_epoch("r6", 60, now);
        assert_eq!(first, routine_next_due_epoch("r6", 60, now));
        let interval = routine_jittered_interval_minutes("r6", 60);
        assert_eq!(first, now as i64 + i64::from(interval) * 60);
        assert!(interval >= 15, "floor holds: {interval}");
    }

    #[test]
    fn execute_routine_runs_through_policy_and_delegates() {
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        let outcome = store.execute_routine(&id, now);
        let (task_id, queue_id) = match outcome {
            RoutineRunOutcome::Ran { task_id, queue_id } => (task_id, queue_id),
            other => panic!("expected Ran, got {other:?}"),
        };
        // Task: title from the routine name, body from its
        // description, in the first project, assigned to the
        // routine's agent.
        let task = store.task(&task_id).unwrap();
        assert_eq!(task.title, "Cek harian");
        // First project in store order (a fresh store has no
        // seed projects; `due_store` added one).
        assert_eq!(task.project_id, store.projects()[0].id);
        assert!(
            task.description.contains("Routine baru."),
            "{}",
            task.description
        );
        assert!(
            task.description.contains("routine Cek harian"),
            "{}",
            task.description
        );
        assert_eq!(task.assignee, "Task Agent");
        // Queue: one item, linked to the task, unrouted (first
        // runner to claim), and the delegation + ownership
        // records the normal path writes.
        let queue_id = queue_id.expect("queue item");
        let item = store
            .queue_items()
            .into_iter()
            .find(|q| q.id == queue_id)
            .unwrap();
        assert_eq!(item.task_id.as_deref(), Some(task_id.as_str()));
        assert_eq!(item.agent, "Task Agent");
        assert!(item.runner.is_none());
        assert_eq!(store.task_owner(&task_id).unwrap().owner, "Task Agent");
        // Policy audit: one Permitted row for create_task,
        // initiator Routine, before the action.
        let audit = store.policy_audit();
        let row = audit
            .iter()
            .find(|a| a.tool == "create_task" && a.initiator == InitiatorKind::Routine)
            .expect("audit row");
        assert_eq!(row.decision, PolicyDecision::Permitted);
        assert_eq!(row.rule_id.as_deref(), Some("pol11"));
        // Success state: failure counter reset, last run fresh,
        // due time advanced by exactly the jittered interval.
        let routine = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(routine.failure_count, 0);
        assert_eq!(routine.last_run, "baru saja");
        assert_eq!(
            routine.next_due_epoch,
            Some(now as i64 + i64::from(routine_jittered_interval_minutes(&id, 60)) * 60)
        );
        assert!(routine.next_run.contains("WIB"), "{}", routine.next_run);
        // Activity log records the run.
        assert!(store
            .activity_for_agent("Task Agent")
            .iter()
            .any(|e| e.text.contains("Routine Cek harian jalan")));
        // Second call in the same tick is NotDue: no double fire.
        let again = store.execute_routine(&id, now);
        assert_eq!(again, RoutineRunOutcome::NotDue);
        assert_eq!(store.tasks().len(), 1);
    }

    #[test]
    fn execute_routine_not_due_disabled_and_init() {
        let now = 1_795_478_400u64;
        let mut store = MemoryStore::new();
        store.add_project("Paws Rewrite");
        let id = store.add_routine("Nanti", "Task Agent", 60).unwrap();
        // Never scheduled: init sets a future due time, no run.
        let inited = store.init_routine_dues(now);
        assert_eq!(inited, vec![id.clone()]);
        let routine = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert!(routine.next_due_epoch.unwrap() > now as i64);
        assert_eq!(store.execute_routine(&id, now), RoutineRunOutcome::NotDue);
        assert!(store.tasks().is_empty());
        // Disabled: init leaves it alone, execute skips it.
        let off = store.add_routine("Mati", "Task Agent", 60).unwrap();
        assert!(store.set_routine_enabled(&off, false));
        assert!(store.init_routine_dues(now).is_empty());
        assert_eq!(
            store.execute_routine(&off, now),
            RoutineRunOutcome::SkippedDisabled
        );
    }

    #[test]
    fn execute_routine_policy_refusal_is_a_counted_failure() {
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        // Deny wins over the pol11 allow: the run is refused.
        // The audit cites the rule by id (auto-issued pol10:
        // pol11 already exists, so the counter skips it), not
        // by the name given here.
        let rule_id = store.add_policy_rule(
            "tolak-routine",
            "create_task",
            crate::PolicyEffect::Deny,
            Some(InitiatorKind::Routine),
            None,
            None,
        );
        let outcome = store.execute_routine(&id, now);
        assert_eq!(outcome, RoutineRunOutcome::RefusedPolicy);
        assert!(store.tasks().is_empty());
        assert!(store.queue_items().is_empty());
        let routine = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(routine.failure_count, 1);
        assert!(routine.last_failure.as_deref().unwrap().contains(&rule_id));
        assert!(routine.diagnosis.is_some());
        // The due time still advanced: no per-tick spin.
        assert!(routine.next_due_epoch.unwrap() > now as i64);
        // A secret in the routine name is redacted from the
        // stored failure reason, never kept verbatim.
        let mut store2 = MemoryStore::new();
        store2.add_project("Paws Rewrite");
        // Fake key built from parts so secret scanners do not flag
        // this test literal as a real credential.
        let sneaky_name = ["Laporan sk-", "abcdefghij1234567890"].concat();
        let sneaky = store2.add_routine(&sneaky_name, "Task Agent", 60).unwrap();
        store2.add_policy_rule(
            "tolak-lagi",
            "create_task",
            crate::PolicyEffect::Deny,
            Some(InitiatorKind::Routine),
            None,
            None,
        );
        let routine = store2.routines.iter_mut().find(|r| r.id == sneaky).unwrap();
        routine.next_due_epoch = Some(now as i64 - 60);
        assert_eq!(
            store2.execute_routine(&sneaky, now),
            RoutineRunOutcome::RefusedPolicy
        );
        let routine = store2
            .routines()
            .into_iter()
            .find(|r| r.id == sneaky)
            .unwrap();
        let reason = routine.last_failure.unwrap();
        // Build the fake key from parts so secret scanners do not
        // flag this test literal as a real credential.
        let fake_key = ["sk-", "abcdefghij"].concat();
        assert!(!reason.contains(&fake_key), "{reason}");
        assert!(reason.contains("[kredensial disamarkan]"), "{reason}");
    }

    #[test]
    fn execute_routine_auto_off_after_ten_refusals() {
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        store.add_policy_rule(
            "tolak-routine",
            "create_task",
            crate::PolicyEffect::Deny,
            Some(InitiatorKind::Routine),
            None,
            None,
        );
        for n in 1..=10u32 {
            // Each refusal advances the due time; make it due
            // again so the next tick fires.
            let routine = store.routines.iter_mut().find(|r| r.id == id).unwrap();
            routine.next_due_epoch = Some(now as i64 - 60);
            assert_eq!(
                store.execute_routine(&id, now),
                RoutineRunOutcome::RefusedPolicy
            );
            let routine = store.routines().into_iter().find(|r| r.id == id).unwrap();
            assert_eq!(routine.failure_count, n);
        }
        let routine = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert!(!routine.enabled, "auto-off after 10");
        assert!(store
            .activity_events()
            .iter()
            .any(|e| e.text.contains("dimatikan otomatis")));
    }

    #[test]
    fn execute_routine_enforces_floor_and_cap_at_run_time() {
        let now = 1_795_478_400u64;
        // Below-floor row, crafted through a snapshot (the UI
        // can never create one: `add_routine` rejects it).
        let mut store = MemoryStore::new();
        store.add_project("Paws Rewrite");
        let mut snap: Snapshot = store.snapshot();
        snap.routines.push(Routine {
            id: "r-corrupt".to_string(),
            name: "Terlalu cepat".to_string(),
            description: "d".to_string(),
            agent: "Task Agent".to_string(),
            initials: "TA".to_string(),
            schedule: "Setiap 5 menit".to_string(),
            last_run: "Belum pernah".to_string(),
            next_run: "Berikutnya".to_string(),
            enabled: true,
            schedule_minutes: 5,
            failure_count: 0,
            last_failure: None,
            diagnosis: None,
            next_due_epoch: Some(now as i64 - 60),
        });
        store = MemoryStore::from_snapshot(snap);
        assert_eq!(
            store.execute_routine("r-corrupt", now),
            RoutineRunOutcome::SkippedBelowFloor
        );
        assert!(store.tasks().is_empty());
        let routine = store
            .routines()
            .into_iter()
            .find(|r| r.id == "r-corrupt")
            .unwrap();
        assert_eq!(routine.failure_count, 1);
        assert!(routine.next_due_epoch.unwrap() > now as i64);
        // Over-cap: 21 enabled routines, all due. The first 20
        // run; the 21st is skipped without a failure count.
        let mut store = MemoryStore::new();
        store.add_project("Paws Rewrite");
        let mut ids = Vec::new();
        for i in 0..21 {
            let id = store
                .add_routine(&format!("Rutin {i}"), "Task Agent", 60)
                .unwrap();
            // `add_routine` already leaves the 21st disabled;
            // force it on through a snapshot to simulate a push
            // that bypassed creation-time enforcement.
            ids.push(id);
        }
        let mut snap: Snapshot = store.snapshot();
        for row in snap.routines.iter_mut() {
            row.enabled = true;
            row.next_due_epoch = Some(now as i64 - 60);
        }
        store = MemoryStore::from_snapshot(snap);
        assert_eq!(store.routines().iter().filter(|r| r.enabled).count(), 21);
        let mut ran = 0;
        for id in &ids {
            if matches!(
                store.execute_routine(id, now),
                RoutineRunOutcome::Ran { .. }
            ) {
                ran += 1;
            }
        }
        // Only Ran counts as a run; the 21st returns
        // SkippedOverCap. Count tasks instead of outcomes: the
        // Ran variant carries ids, the count is what matters.
        assert_eq!(store.tasks().len(), 20, "ran={ran}");
        let last = store
            .routines()
            .into_iter()
            .find(|r| r.id == ids[20])
            .unwrap();
        assert_eq!(last.failure_count, 0, "over-cap is not a failure");
        assert!(last.next_due_epoch.unwrap() > now as i64, "due advanced");
    }

    #[test]
    fn execute_routine_busy_and_unavailable_skip_without_failure() {
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        let _run = store.start_progress("Task Agent", "room-1", "Kerja", vec!["A".to_string()], "");
        assert_eq!(
            store.execute_routine(&id, now),
            RoutineRunOutcome::SkippedBusy
        );
        let routine = store.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(routine.failure_count, 0);
        assert!(routine.next_due_epoch.unwrap() > now as i64);
        assert!(store.tasks().is_empty());
        // Unknown agent: skipped, not failed.
        let ghost = store.add_routine("Hantu", "Agent Tidak Ada", 60).unwrap();
        let routine = store.routines.iter_mut().find(|r| r.id == ghost).unwrap();
        routine.next_due_epoch = Some(now as i64 - 60);
        assert_eq!(
            store.execute_routine(&ghost, now),
            RoutineRunOutcome::SkippedUnavailable
        );
        let routine = store
            .routines()
            .into_iter()
            .find(|r| r.id == ghost)
            .unwrap();
        assert_eq!(routine.failure_count, 0);
    }

    #[test]
    fn merge_server_created_keeps_routine_execution_state() {
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        assert!(matches!(
            store.execute_routine(&id, now),
            RoutineRunOutcome::Ran { .. }
        ));
        let current = store.snapshot();
        // A stale tab: loaded before the run (due in the past,
        // no failure, no task), toggles nothing, pushes.
        let mut stale = current.clone();
        let row = stale.routines.iter_mut().find(|r| r.id == id).unwrap();
        row.next_due_epoch = Some(now as i64 - 60);
        row.last_run = "Belum pernah".to_string();
        row.next_run = "Berikutnya".to_string();
        row.failure_count = 0;
        stale.tasks.clear();
        stale.queue_items.clear();
        let merged = Snapshot::merge_server_created(&current, stale);
        let row = merged.routines.iter().find(|r| r.id == id).unwrap();
        assert!(row.next_due_epoch.unwrap() > now as i64, "due kept");
        assert_eq!(row.last_run, "baru saja");
        assert!(row.next_run.contains("WIB"));
        // The server-created task survives through the linked
        // queue item (Phase 16 carve-out).
        assert_eq!(merged.tasks.len(), 1);
        assert_eq!(merged.queue_items.len(), 1);
        // A stale push cannot re-fire the routine: it is not due.
        let mut store2 = MemoryStore::from_snapshot(merged);
        assert_eq!(store2.execute_routine(&id, now), RoutineRunOutcome::NotDue);
    }

    #[test]
    fn merge_server_created_stale_push_cannot_undo_auto_off() {
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        // Drive it to auto-off: 10 failures.
        for _ in 0..10 {
            assert!(store.record_routine_failure(&id, "timeout"));
        }
        let current = store.snapshot();
        let server_row = current.routines.iter().find(|r| r.id == id).unwrap();
        assert!(!server_row.enabled);
        assert_eq!(server_row.failure_count, 10);
        // Stale tab (loaded at 9 failures, still enabled) pushes.
        let mut stale = current.clone();
        let row = stale.routines.iter_mut().find(|r| r.id == id).unwrap();
        row.enabled = true;
        row.failure_count = 9;
        let merged = Snapshot::merge_server_created(&current, stale);
        let row = merged.routines.iter().find(|r| r.id == id).unwrap();
        assert!(!row.enabled, "stale re-enable ignored");
        assert_eq!(row.failure_count, 10);
        // Fresh re-enable (tab loaded after the auto-off, same
        // failure count) IS honoured.
        let mut fresh = current.clone();
        let row = fresh.routines.iter_mut().find(|r| r.id == id).unwrap();
        row.enabled = true;
        assert_eq!(row.failure_count, 10);
        let merged = Snapshot::merge_server_created(&current, fresh);
        let row = merged.routines.iter().find(|r| r.id == id).unwrap();
        assert!(row.enabled, "fresh re-enable honoured");
        // A legitimate user edit (name) from a stale tab still
        // lands: user-owned fields come from the push.
        let mut edited = current.clone();
        let row = edited.routines.iter_mut().find(|r| r.id == id).unwrap();
        row.name = "Cek harian baru".to_string();
        row.failure_count = 9;
        let merged = Snapshot::merge_server_created(&current, edited);
        let row = merged.routines.iter().find(|r| r.id == id).unwrap();
        assert_eq!(row.name, "Cek harian baru");
        assert_eq!(row.failure_count, 10, "server count kept");
    }

    #[test]
    fn merge_server_created_fresh_re_enable_resets_failure_record() {
        // Phase 20: a routine re-enabled after auto-off starts
        // over (count 0, reason + diagnosis cleared), so one
        // more failure does not switch it straight off again.
        let now = 1_795_478_400u64;
        let (mut store, id) = due_store(now);
        for _ in 0..10 {
            assert!(store.record_routine_failure(&id, "timeout"));
        }
        let current = store.snapshot();
        let server_row = current.routines.iter().find(|r| r.id == id).unwrap();
        assert!(!server_row.enabled);
        assert_eq!(server_row.failure_count, 10);
        assert!(server_row.last_failure.is_some());
        assert!(server_row.diagnosis.is_some());
        // Fresh re-enable (tab loaded after the auto-off).
        let mut fresh = current.clone();
        let row = fresh.routines.iter_mut().find(|r| r.id == id).unwrap();
        row.enabled = true;
        let merged = Snapshot::merge_server_created(&current, fresh);
        let row = merged.routines.iter().find(|r| r.id == id).unwrap();
        assert!(row.enabled, "fresh re-enable honoured");
        assert_eq!(row.failure_count, 0, "count reset");
        assert!(row.last_failure.is_none(), "reason cleared");
        assert!(row.diagnosis.is_none(), "diagnosis cleared");
        // ...and one failure afterwards only counts to 1.
        let mut store2 = MemoryStore::from_snapshot(merged);
        assert!(store2.record_routine_failure(&id, "timeout"));
        let row = store2.routines().into_iter().find(|r| r.id == id).unwrap();
        assert_eq!(row.failure_count, 1);
        assert!(row.enabled, "still on after one failure");
    }
}
