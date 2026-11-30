-- 004, Document (BSD 004). The Markdown body is stored as TEXT in
-- `body`. BSD open question 16 (file in `body_path` vs a DB column)
-- is answered for this phase as: the DB column is the source of
-- truth; there is no local-first file sync yet.
CREATE TABLE IF NOT EXISTS documents (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    title TEXT NOT NULL,
    owner TEXT NOT NULL,
    updated TEXT NOT NULL,
    status TEXT NOT NULL,
    tag TEXT NOT NULL,
    body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_documents_project ON documents(project_id, updated);
