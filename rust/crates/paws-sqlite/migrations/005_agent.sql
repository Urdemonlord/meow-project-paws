-- 005, Agent (BSD 005), including the 6-agent specialist catalog.
-- `responsibilities` and `tools` are JSON arrays; `progress` is NULL
-- for idle agents.
CREATE TABLE IF NOT EXISTS agents (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    specialty TEXT NOT NULL,
    color TEXT NOT NULL,
    status TEXT NOT NULL,
    responsibilities_json TEXT NOT NULL,
    tools_json TEXT NOT NULL,
    current_task TEXT NOT NULL,
    progress INTEGER
);
