-- 018, Phase 13: two external runners (mus + Hermes). New tables
-- only, plus two additive columns on queue_items; a Phase 12
-- database opens unchanged (old queue rows get no runner target
-- and no linked task, i.e. "first runner to claim", no task side
-- effects on claim/report).
--
-- runner_claims: one row per claimed queue item (the active claim
-- only; a report or an expired lease deletes the row). The lease
-- is Unix seconds: a claim whose lease_until has passed is
-- reaped, its item returns to Queued, and its run is Failed.
-- runner_runs: one row per run (Running, then Completed/Failed),
-- keyed by run id (`run<n>`); a queue item can have several runs
-- across retries. summary/error/approval_id are filled on report.
-- runner_state: one row per runner (mus, hermes), from its
-- heartbeats; a runner that never heartbeated has no row.
-- queue_items.runner: the routed runner ("mus"/"hermes") or NULL
-- for unrouted; queue_items.task_id: the board task the item was
-- delegated from, or NULL for queue items created before Phase 13.
CREATE TABLE IF NOT EXISTS runner_claims (
    queue_id TEXT PRIMARY KEY,
    runner TEXT NOT NULL,
    claimed_at INTEGER NOT NULL,
    lease_until INTEGER NOT NULL,
    heartbeat_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS runner_runs (
    id TEXT PRIMARY KEY,
    queue_id TEXT NOT NULL,
    runner TEXT NOT NULL,
    status TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    summary TEXT NOT NULL DEFAULT '',
    error TEXT,
    approval_id TEXT
);
CREATE INDEX IF NOT EXISTS idx_runner_runs_queue ON runner_runs(queue_id);
CREATE TABLE IF NOT EXISTS runner_state (
    runner TEXT PRIMARY KEY,
    status TEXT NOT NULL,
    last_seen INTEGER NOT NULL,
    last_task TEXT,
    last_error TEXT
);
ALTER TABLE queue_items ADD COLUMN runner TEXT;
ALTER TABLE queue_items ADD COLUMN task_id TEXT;
