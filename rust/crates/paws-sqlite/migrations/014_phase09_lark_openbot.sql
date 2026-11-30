-- 014, Lark / OpenBot adoption (Phase 09). New tables only; no
-- 001-013 table is recreated. The ALTERs below add Phase 09 columns
-- to existing tables (new columns, never a rewrite):
-- agent_skills.version (revision guard), routines.schedule_minutes
-- + routines.failure_count (guardrails), approvals.command (exact
-- command on the card), transfers.manifest_json (transfer manifest).
CREATE TABLE IF NOT EXISTS external_actors (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    handle TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS inbox_items (
    id TEXT PRIMARY KEY,
    actor_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    text TEXT NOT NULL,
    kind TEXT NOT NULL,
    read INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_inbox_actor ON inbox_items(actor_id);
CREATE TABLE IF NOT EXISTS room_handoffs (
    room_id TEXT PRIMARY KEY,
    hops INTEGER NOT NULL,
    held_from TEXT,
    held_to TEXT,
    held_text TEXT
);
CREATE TABLE IF NOT EXISTS policy_rules (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    tool TEXT NOT NULL,
    intent TEXT,
    agent TEXT,
    initiator TEXT,
    project TEXT,
    pattern TEXT,
    effect TEXT NOT NULL,
    always_allow INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS policy_audit (
    id TEXT PRIMARY KEY,
    time TEXT NOT NULL,
    tool TEXT NOT NULL,
    intent TEXT NOT NULL,
    agent TEXT NOT NULL,
    initiator TEXT NOT NULL,
    command TEXT NOT NULL,
    decision TEXT NOT NULL,
    rule_id TEXT,
    reason TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS queue_items (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    title TEXT NOT NULL,
    status TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_queue_agent ON queue_items(agent, status);
CREATE TABLE IF NOT EXISTS task_owners (
    task_id TEXT PRIMARY KEY,
    owner TEXT NOT NULL,
    state TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS thread_todos (
    id TEXT PRIMARY KEY,
    room_id TEXT NOT NULL,
    text TEXT NOT NULL,
    done INTEGER NOT NULL,
    created_by TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_todos_room ON thread_todos(room_id);
CREATE TABLE IF NOT EXISTS skill_drafts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    agent TEXT NOT NULL,
    saved INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS skill_revisions (
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    agent TEXT NOT NULL,
    learned_from TEXT NOT NULL,
    used_count INTEGER NOT NULL,
    status TEXT NOT NULL,
    version INTEGER NOT NULL,
    PRIMARY KEY (id, version)
);
CREATE TABLE IF NOT EXISTS mcp_tools (
    name TEXT PRIMARY KEY,
    server TEXT NOT NULL,
    loaded INTEGER NOT NULL,
    schema_json TEXT
);
CREATE TABLE IF NOT EXISTS mcp_loads (
    agent TEXT NOT NULL,
    tool TEXT NOT NULL,
    PRIMARY KEY (agent, tool)
);
CREATE TABLE IF NOT EXISTS progress_cards (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    room_id TEXT NOT NULL,
    title TEXT NOT NULL,
    steps_json TEXT NOT NULL,
    state TEXT NOT NULL,
    context TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_progress_room ON progress_cards(room_id);
CREATE TABLE IF NOT EXISTS commands (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    layer TEXT NOT NULL,
    command TEXT NOT NULL,
    dry_run INTEGER NOT NULL,
    domain TEXT NOT NULL,
    skill_pack TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS activity_events (
    id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    time TEXT NOT NULL,
    run_id TEXT
);
CREATE INDEX IF NOT EXISTS idx_activity_thread ON activity_events(thread_id);
CREATE INDEX IF NOT EXISTS idx_activity_actor ON activity_events(actor);
CREATE TABLE IF NOT EXISTS agent_definitions (
    agent_id TEXT PRIMARY KEY,
    runtime TEXT NOT NULL,
    workspace_path TEXT NOT NULL,
    tools_json TEXT NOT NULL,
    pose TEXT NOT NULL,
    colour TEXT NOT NULL,
    instructions TEXT NOT NULL,
    repo_instructions TEXT NOT NULL
);
-- New columns on existing tables (idempotent: sqlx runs each
-- migration once, so plain ADD COLUMN is safe here).
ALTER TABLE agent_skills ADD COLUMN version INTEGER NOT NULL DEFAULT 1;
ALTER TABLE routines ADD COLUMN schedule_minutes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE routines ADD COLUMN failure_count INTEGER NOT NULL DEFAULT 0;
ALTER TABLE approvals ADD COLUMN command TEXT NOT NULL DEFAULT '';
ALTER TABLE transfers ADD COLUMN manifest_json TEXT;
