-- 008, Notification and Activity (BSD 008), plus the Phase 04
-- additions the BSD did not model as entities (AgentSkill, Memory,
-- AgentPermission, Delegation). `grp` is the display bucket
-- ("Hari ini" / "Kemarin"); the column is named `grp` because
-- `group` is a SQL keyword. `target_json` is the serialized
-- NotificationTarget. Activity has no table: the app derives the
-- activity stream from tasks, messages, and approvals, exactly as
-- Phases 02-04 did, so there is no stored Activity row to persist.
CREATE TABLE IF NOT EXISTS notifications (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    target_json TEXT NOT NULL,
    read INTEGER NOT NULL,
    grp TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_notifications_read ON notifications(read);
CREATE TABLE IF NOT EXISTS agent_skills (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    agent TEXT NOT NULL,
    learned_from TEXT NOT NULL,
    used_count INTEGER NOT NULL,
    status TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS memories (
    id TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    source TEXT NOT NULL,
    reviewed INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS agent_permissions (
    agent_id TEXT PRIMARY KEY,
    move_todo INTEGER NOT NULL,
    prioritize INTEGER NOT NULL,
    send_without_approval INTEGER NOT NULL,
    delete_task INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS delegations (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    task_title TEXT NOT NULL,
    time TEXT NOT NULL,
    result TEXT NOT NULL
);
