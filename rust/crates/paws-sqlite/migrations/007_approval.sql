-- 007, Approval (BSD 007). One queue; decided rows are the history.
CREATE TABLE IF NOT EXISTS approvals (
    id TEXT PRIMARY KEY,
    agent TEXT NOT NULL,
    time TEXT NOT NULL,
    title TEXT NOT NULL,
    reason TEXT NOT NULL,
    risk TEXT NOT NULL,
    status TEXT NOT NULL,
    decided TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_approvals_status ON approvals(status);
