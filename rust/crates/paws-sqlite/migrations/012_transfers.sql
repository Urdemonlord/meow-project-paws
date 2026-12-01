-- 012, Zapsend file transfers (Phase 08). The store records
-- Paws-side transfers only: file name (bare name, never a path),
-- size in bytes (NULL when unknown at draft time), direction
-- (Send/Receive), target host name (NULL for received files),
-- status, the CLI's error text, the linked Persetujuan item
-- (`ap-zapsend-<id>` for sends, empty for receives), and creation
-- / receive times. No PIN, fingerprint, or host secret is ever
-- stored anywhere in Paws; those stay in the zapsend hosts file
-- (`ZAPSEND_CONFIG`), managed by the CLI itself.
CREATE TABLE IF NOT EXISTS transfers (
    id TEXT PRIMARY KEY,
    file_name TEXT NOT NULL,
    size_bytes INTEGER,
    direction TEXT NOT NULL,
    target_host TEXT,
    status TEXT NOT NULL,
    error TEXT,
    approval_id TEXT NOT NULL,
    created_at TEXT NOT NULL,
    received_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_transfers_status ON transfers(status);
CREATE INDEX IF NOT EXISTS idx_transfers_direction ON transfers(direction);
