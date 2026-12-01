-- 001, Workspace and Member (BSD 001). Workspace itself is a single
-- row in spirit only: the app has one workspace ("Meow Labs") and no
-- workspace table is needed until a second workspace exists. `meta`
-- holds the id counters so reopened stores hand out the same next ids.
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS members (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    role TEXT NOT NULL,
    color TEXT NOT NULL,
    presence TEXT NOT NULL
);
