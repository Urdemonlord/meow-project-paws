-- 026, Phase 24: OAuth flows + OAuth columns on user_ai_accounts.
-- Additive-only in spirit; 024/025 are NOT touched (an applied
-- migration's checksum must never change).
--
-- `oauth_flows`: server-side, single-use OAuth flows. The browser
-- only ever holds the `flow_id`; `state` and `code_verifier`
-- never leave the server (unlike 9Router, which returns the
-- verifier to the browser). A row is deleted after use (exchange
-- success or failure) and swept lazily when a new flow starts.
-- `auth_method`: 'paste' | 'redirect' | 'device'. `device_code`
-- holds the upstream device auth id (`device_auth_id`, the
-- field the Codex device-code endpoint returns; the column
-- keeps the design's name) for device-code flows only.
-- `expires_at` is `created_at` + 600 (10 minutes).
--
-- `user_ai_accounts` gains the OAuth columns. API-key rows keep
-- `auth_type='api_key'` and their `credential_enc`; OAuth rows
-- have `credential_enc` NULL and carry the three tokens in the
-- new encrypted columns (same ChaCha20-Poly1305 format as
-- Fase 23, same server key). `last4` on an OAuth row is the last
-- 4 characters of the ACCESS token. `email` and
-- `provider_data_json` are display-only plaintext (never a
-- secret): the account id / plan / project id, not a token.
--
-- CORRECTION to the design (§4.2 said "credential_enc NULL"
-- for OAuth rows): 024 declared `credential_enc TEXT NOT
-- NULL`, so a plain ADD COLUMN cannot make OAuth rows NULL.
-- SQLite cannot ALTER a column's nullability in place, so the
-- table is rebuilt here exactly like 025 did for the NOCASE
-- unique constraint: new table with the intended definition,
-- copy the rows, drop the old table, rename. Live holds few
-- rows (all API-key rows, copied verbatim with
-- `auth_type='api_key'`); if the copy ever failed the
-- migration would abort instead of silently dropping an
-- account.
CREATE TABLE IF NOT EXISTS oauth_flows (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    provider TEXT NOT NULL,
    state TEXT NOT NULL,
    code_verifier TEXT,
    redirect_uri TEXT NOT NULL,
    auth_method TEXT NOT NULL,
    device_code TEXT,
    device_user_code TEXT,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_oauth_flows_user ON oauth_flows(username);
CREATE INDEX IF NOT EXISTS idx_oauth_flows_state ON oauth_flows(state);
CREATE TABLE user_ai_accounts_new (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    provider TEXT NOT NULL,
    label TEXT NOT NULL,
    base_url TEXT,
    model TEXT,
    credential_enc TEXT,
    last4 TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'Unknown',
    last_checked INTEGER,
    created_at INTEGER NOT NULL,
    auth_type TEXT NOT NULL DEFAULT 'api_key',
    access_token_enc TEXT,
    refresh_token_enc TEXT,
    id_token_enc TEXT,
    expires_at INTEGER,
    email TEXT,
    provider_data_json TEXT,
    last_refresh_at INTEGER,
    UNIQUE(username COLLATE NOCASE, provider)
);
INSERT INTO user_ai_accounts_new (id, username, provider, label, base_url, model, credential_enc, last4, status, last_checked, created_at, auth_type)
    SELECT id, username, provider, label, base_url, model, credential_enc, last4, status, last_checked, created_at, 'api_key' FROM user_ai_accounts;
DROP TABLE user_ai_accounts;
ALTER TABLE user_ai_accounts_new RENAME TO user_ai_accounts;
CREATE INDEX IF NOT EXISTS idx_user_ai_accounts_user ON user_ai_accounts(username);
