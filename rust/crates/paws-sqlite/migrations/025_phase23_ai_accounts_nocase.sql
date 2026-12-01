-- 025, Phase 23 follow-up: apply the NOCASE unique constraint that the
-- review fix tried to put into 024.
--
-- 024 (as applied on every live database) created `user_ai_accounts`
-- with a case-sensitive UNIQUE(username, provider). Commit e1d2eaf
-- edited 024 in place to UNIQUE(username COLLATE NOCASE, provider),
-- which sqlx refuses on an already-applied migration
-- (Migrate(VersionMismatch(24))): an applied migration's checksum
-- must never change. 024 is therefore left at its original bytes and
-- the intended change lands here instead.
--
-- SQLite cannot ALTER a UNIQUE constraint in place, so the table is
-- rebuilt: new table with the intended definition, copy the rows,
-- drop the old table, rename. The lookups in user_ai.rs match
-- case-insensitively (LOWER(username) = LOWER(?)), so without NOCASE
-- "Arya" and "ARYA" could hold two rows for one provider while the
-- SELECT fast path sees only one of them, and the duplicate-race
-- guard (UNIQUE violation -> 409 Duplicate) would miss the
-- case-variant race.
--
-- Live holds 0 rows in this table today, so the copy cannot
-- conflict. If a database somehow already holds case-conflicting
-- rows, the INSERT fails loudly and the migration aborts instead of
-- silently dropping an account.
CREATE TABLE user_ai_accounts_new (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    provider TEXT NOT NULL,
    label TEXT NOT NULL,
    base_url TEXT,
    model TEXT,
    credential_enc TEXT NOT NULL,
    last4 TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'Unknown',
    last_checked INTEGER,
    created_at INTEGER NOT NULL,
    UNIQUE(username COLLATE NOCASE, provider)
);
INSERT INTO user_ai_accounts_new (id, username, provider, label, base_url, model, credential_enc, last4, status, last_checked, created_at)
    SELECT id, username, provider, label, base_url, model, credential_enc, last4, status, last_checked, created_at FROM user_ai_accounts;
DROP TABLE user_ai_accounts;
ALTER TABLE user_ai_accounts_new RENAME TO user_ai_accounts;
CREATE INDEX IF NOT EXISTS idx_user_ai_accounts_user ON user_ai_accounts(username);
