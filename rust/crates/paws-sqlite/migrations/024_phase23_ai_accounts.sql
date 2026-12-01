-- 024, Phase 23: per-user AI accounts + ACP argv on connections.
-- Additive-only.
--
-- `agent_connections.cli_args_json`: JSON array of argv for the
-- ACP command (`["acp"]` for OpenCode/Cursor/Antigravity, `[]`
-- for adapters and for rows written before Phase 23). The load
-- path reads a missing or malformed value as `[]`, so a Phase 22
-- database opens unchanged.
--
-- `user_ai_accounts`: one row per AI account a Paws user
-- connected with their own API key (BYO, ala 9Router). This table
-- is deliberately NOT part of the workspace snapshot: the server
-- reads it directly through the pool (like `users`/`sessions`),
-- it is never synced to browsers, and the API never returns the
-- key. `credential_enc` holds the key encrypted (ChaCha20-Poly1305,
-- nonce prepended, base64) under the server credentials key
-- (`PAWS_AI_CREDENTIALS_KEY` env, else `.paws_ai_credentials_key`
-- file 0600 next to the DB). `last4` is the last 4 characters of
-- the key, for display only. `UNIQUE(username COLLATE NOCASE,
-- provider)`: one account per provider per user. `NOCASE`
-- matches the case-insensitive lookups
-- (`LOWER(username) = LOWER(?)`, like `find_user`): without
-- it "Arya" and "ARYA" could hold two rows for one provider
-- while the SELECT fast path sees only one of them.
ALTER TABLE agent_connections ADD COLUMN cli_args_json TEXT NOT NULL DEFAULT '[]';
CREATE TABLE IF NOT EXISTS user_ai_accounts (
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
CREATE INDEX IF NOT EXISTS idx_user_ai_accounts_user ON user_ai_accounts(username);
