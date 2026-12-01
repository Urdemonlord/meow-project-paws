-- 010, IRIS mail metadata (Phase 06). The store records message
-- metadata only (see `EmailMessage` in paws-core): the IRIS message
-- id, mailbox id, sender, recipients, subject, preview, received
-- date, read/starred/draft flags, size, labels, and thread id.
-- Bodies and attachments are never stored: they are fetched live
-- from IRIS when a message is opened. No mailbox password is ever
-- stored anywhere in Paws. `related_email` on tasks is the IRIS
-- message id a task was converted from, or NULL.
CREATE TABLE IF NOT EXISTS emails (
    id TEXT PRIMARY KEY,
    mailbox_id TEXT NOT NULL,
    from_addr TEXT NOT NULL,
    to_json TEXT NOT NULL,
    subject TEXT NOT NULL,
    preview TEXT NOT NULL,
    received_at TEXT NOT NULL,
    is_read INTEGER NOT NULL,
    is_draft INTEGER NOT NULL,
    has_attachment INTEGER NOT NULL,
    size_bytes INTEGER NOT NULL,
    is_starred INTEGER NOT NULL,
    labels_json TEXT NOT NULL,
    thread_id TEXT
);
CREATE INDEX IF NOT EXISTS idx_emails_mailbox ON emails(mailbox_id);
ALTER TABLE tasks ADD COLUMN related_email TEXT;
