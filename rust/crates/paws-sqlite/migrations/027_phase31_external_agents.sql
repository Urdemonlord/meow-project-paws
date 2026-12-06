-- 027, Phase 31: External Agent Join v1 (runner-relay).
-- Additive-only; 001-026 are NOT touched (an applied
-- migration's checksum must never change).
--
-- `external_agents`: one invited external agent (a friend's
-- Muse, via the relay runner) per row. `token_hash` is the
-- SHA-256 hex of the per-agent token; the raw token is shown
-- once, at creation, and is never stored anywhere (not in this
-- table, not in a snapshot, not in a log). `rooms_json` is the
-- room-scope allowlist (room ids; empty = the agent sees no
-- room, fail-closed). `tenants_json` is the tenant allowlist
-- (specialist-agent ids, e.g. `task-agent`; empty = nothing can
-- be delegated to this agent). `status` is
-- 'pending' | 'active' | 'revoked': Pending until the token is
-- used for the first claim, Revoked kills the token at once.
-- `require_approval` (default 1) holds the agent's results in
-- Persetujuan (task Review + Pending approval) instead of
-- marking them Done. `created_at` is Unix seconds.
CREATE TABLE IF NOT EXISTS external_agents (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    rooms_json TEXT NOT NULL DEFAULT '[]',
    tenants_json TEXT NOT NULL DEFAULT '["task-agent"]',
    status TEXT NOT NULL DEFAULT 'pending',
    require_approval INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_external_agents_status ON external_agents(status);
