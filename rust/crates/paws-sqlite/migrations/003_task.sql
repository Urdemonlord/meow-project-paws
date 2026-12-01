-- 003, Task (BSD 003), including status Todo, In Progress, Review,
-- Done. Checklist items and comments live in their own tables;
-- `related_doc` / `related_room` are the task-to-document and
-- task-to-room relations from Phase 03.
CREATE TABLE IF NOT EXISTS tasks (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    title TEXT NOT NULL,
    tag TEXT NOT NULL,
    assignee TEXT NOT NULL,
    status TEXT NOT NULL,
    due TEXT NOT NULL,
    description TEXT NOT NULL,
    priority TEXT NOT NULL,
    related_doc TEXT,
    related_room TEXT
);
CREATE TABLE IF NOT EXISTS task_checklist_items (
    task_id TEXT NOT NULL REFERENCES tasks(id),
    item_id TEXT NOT NULL,
    text TEXT NOT NULL,
    done INTEGER NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (task_id, item_id)
);
CREATE TABLE IF NOT EXISTS task_comments (
    task_id TEXT NOT NULL REFERENCES tasks(id),
    comment_id TEXT NOT NULL,
    author TEXT NOT NULL,
    text TEXT NOT NULL,
    time TEXT NOT NULL,
    position INTEGER NOT NULL,
    PRIMARY KEY (task_id, comment_id)
);
CREATE INDEX IF NOT EXISTS idx_tasks_project_status ON tasks(project_id, status);
CREATE INDEX IF NOT EXISTS idx_tasks_assignee ON tasks(assignee, status);
