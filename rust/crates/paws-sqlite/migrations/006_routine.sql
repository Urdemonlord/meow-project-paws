-- 006, Routine (BSD 006). Routines run from a schedule only;
-- event-based routines stay off by design.
CREATE TABLE IF NOT EXISTS routines (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT NOT NULL,
    agent TEXT NOT NULL,
    initials TEXT NOT NULL,
    schedule TEXT NOT NULL,
    last_run TEXT NOT NULL,
    next_run TEXT NOT NULL,
    enabled INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_routines_agent ON routines(agent, next_run);
