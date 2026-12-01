-- 013, IRIS session persistence (durable fix for the app-password leak).
-- One row (id = 1): the current IRIS web session cookie + CSRF token,
-- so Paws reuses the same session across restarts and polls instead
-- of logging in every 30 minutes (each login mints a new Stalwart
-- app password, quota 5, and the old ones were never revoked).
-- Only the cookie + CSRF token + established_at live here: NEVER the
-- mailbox password or any other secret. Managed directly by
-- paws-server (INSERT OR REPLACE / SELECT / DELETE); NOT part of the
-- workspace snapshot, so whole-state persists never touch this table.
CREATE TABLE IF NOT EXISTS iris_session (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    session_cookie TEXT NOT NULL,
    csrf_token TEXT NOT NULL,
    established_at INTEGER NOT NULL
);
