-- 009, Auth (Phase 05, not in the BSD 001-008 set). One founder
-- account, password sessions. `password_hash` is an Argon2id PHC
-- string, never a plaintext password. Sessions store only the
-- SHA-256 of the token; the raw token lives in the HttpOnly cookie.
CREATE TABLE IF NOT EXISTS users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    token_hash TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    expires_at INTEGER NOT NULL
);
