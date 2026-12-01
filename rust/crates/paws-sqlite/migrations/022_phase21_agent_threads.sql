-- 022, Phase 21: external agent connections, agent threads,
-- and thread turns. New tables only; a Phase 20 database opens
-- unchanged (no rows here, and `from_snapshot` seeds the 11
-- builtin connections, so the Connections page is never empty).
--
-- `agent_connections`: one row per external coding agent known
-- to Paws. `id` is `ac-<slug>` (builtin slug or custom slug);
-- `agent_id` is the slug the API uses (`custom:<slug>` for
-- custom agents). `kind` is "Builtin" or "Custom".
-- `cli_command` / `acp_endpoint` / `default_model` are NULL
-- when unknown: no guessed command, no invented model (only
-- Cursor "Auto" and Muse Code "Muse Spark 1.2" are verified).
-- `status` is the last probe result ("Connected", "Working",
-- "Idle", "NotLoggedIn", "Unknown"); `last_checked` is Unix
-- seconds of the last probe, NULL when never probed.
-- `login_hint` is what the probe learned about logging in.
--
-- `agent_threads`: one row per unit of agent work in a channel.
-- `id` is `th<N>`; `branch` is `agent/<slug>`;
-- `worktree_path` is NULL when the project has no repo linked
-- (chat-only thread). `turn_count` is the denormalized count of
-- rows in `thread_turns` for this thread; `max_turns` defaults
-- to 5. `status` is "Active", "Done", or "Archived";
-- `approval_mode` is "AskFirst" or "Bypass". `handoff_json`
-- is the handoff history (`[{from_agent, to_agent, at_turn}]`,
-- `[]` when the thread never changed agent); it lives on the
-- thread row, not in a fourth table.
--
-- `thread_turns`: one row per finished turn. `id` is
-- `<thread-id>-turn-<n>`; `agent_id` is the thread's agent at
-- the time of the turn. `files_changed` / `added` / `removed`
-- are the diff numbers the server measured for the turn;
-- `base_commit` / `head_commit` are the commit range the turn
-- diff covers (NULL when the thread has no repo). `status` is
-- "PendingReview", "Approved", or "Rejected".
CREATE TABLE IF NOT EXISTS agent_connections (
    id TEXT PRIMARY KEY,
    agent_id TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    cli_command TEXT,
    acp_endpoint TEXT,
    default_model TEXT,
    status TEXT NOT NULL DEFAULT 'NotLoggedIn',
    last_checked INTEGER,
    login_hint TEXT
);
CREATE TABLE IF NOT EXISTS agent_threads (
    id TEXT PRIMARY KEY,
    channel_room_id TEXT NOT NULL,
    project_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    title TEXT NOT NULL,
    branch TEXT NOT NULL,
    worktree_path TEXT,
    turn_count INTEGER NOT NULL DEFAULT 0,
    max_turns INTEGER NOT NULL DEFAULT 5,
    status TEXT NOT NULL DEFAULT 'Active',
    approval_mode TEXT NOT NULL DEFAULT 'AskFirst',
    handoff_json TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX IF NOT EXISTS idx_agent_threads_room ON agent_threads(channel_room_id);
CREATE TABLE IF NOT EXISTS thread_turns (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    n INTEGER NOT NULL,
    agent_id TEXT NOT NULL,
    summary TEXT NOT NULL DEFAULT '',
    files_changed INTEGER NOT NULL DEFAULT 0,
    added INTEGER NOT NULL DEFAULT 0,
    removed INTEGER NOT NULL DEFAULT 0,
    base_commit TEXT,
    head_commit TEXT,
    status TEXT NOT NULL DEFAULT 'PendingReview'
);
CREATE INDEX IF NOT EXISTS idx_thread_turns_thread ON thread_turns(thread_id);
