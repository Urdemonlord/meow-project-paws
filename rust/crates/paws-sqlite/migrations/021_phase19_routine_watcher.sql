-- 021, Phase 19: routine watcher (D1). Durable due time per
-- routine + the policy rule that lets a routine create tasks.
--
-- `routines.next_due_epoch` (Unix seconds, NULL = never
-- scheduled) is the watcher's durable schedule state. The
-- display strings `last_run` / `next_run` stay as they are;
-- the watcher sets `next_run` from this epoch when it schedules
-- a run. NULL rows (routines created before the watcher) are
-- initialised by the watcher to now + the jittered interval on
-- its first tick, so old routines do not all fire at once on
-- upgrade. The column lives in the `routines` table, and the
-- snapshot merge keeps the server's copy of it (see
-- `Snapshot::merge_server_created`, Phase 19), so a stale tab
-- push can never rewind a due time.
--
-- `pol11` lets a routine create tasks through the policy
-- gateway (initiator Routine, tool `create_task`); it is the
-- only new capability a routine gains. The Routine denies
-- pol1-pol3 still refuse `send_mail` / `publish_social` /
-- `send_transfer` for routines. `INSERT OR IGNORE` so the
-- migration is safe on a database that already has the rule
-- (id is the primary key).
ALTER TABLE routines ADD COLUMN next_due_epoch INTEGER;
INSERT OR IGNORE INTO policy_rules (id, name, tool, intent, agent, initiator, project, pattern, effect, always_allow)
VALUES ('pol11', 'Routine boleh buat task', 'create_task', NULL, NULL, 'Routine', NULL, NULL, 'Allow', 0);
