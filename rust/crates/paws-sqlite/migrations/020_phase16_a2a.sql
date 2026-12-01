-- Phase 16 (A2A): task rows + remote agents, and the remote-agent
-- column on queue items.
--
-- `a2a_tasks` holds one row per A2A task, inbound (an external
-- client sent it to Paws) or outbound (Paws delegated it to a
-- remote agent). `id` is the A2A task id (`a2a-<n>-<16 hex>`).
-- `state` is a stored override only ("" = derive the live state
-- from the queue item / run / approval; "rejected" = policy-refused
-- with no queue item; "failed" / "canceled" / "input-required"
-- pin the state). `result_text` / `error` are reserved for the
-- client watcher; `created_at` / `updated_at` are kept as plain
-- text (unused in v1) so the table shape matches the spec notes.
-- `a2a_remote_agents` holds one row per remote agent added from
-- Settings (`ra<N>`). `auth_token` is the remote's Bearer token
-- when one was given: it is stored here only, never returned by
-- any API and never serialized into a snapshot.
-- `queue_items.remote_agent` is the `ra<N>` id a queue item is
-- delegated to, when it is routed to the `a2a` runner.
CREATE TABLE IF NOT EXISTS a2a_tasks (
    id TEXT PRIMARY KEY,
    context_id TEXT NOT NULL DEFAULT '',
    queue_id TEXT,
    paws_task_id TEXT,
    direction TEXT NOT NULL DEFAULT 'in',
    agent_id TEXT NOT NULL DEFAULT '',
    remote_agent_id TEXT,
    remote_task_id TEXT,
    state TEXT NOT NULL DEFAULT '',
    approval_id TEXT,
    result_text TEXT,
    error TEXT,
    history_json TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS a2a_remote_agents (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    card_url TEXT NOT NULL,
    card_json TEXT NOT NULL,
    endpoint_url TEXT NOT NULL,
    protocol_binding TEXT NOT NULL,
    tenant TEXT,
    auth_token TEXT,
    created_at TEXT NOT NULL DEFAULT ''
);
ALTER TABLE queue_items ADD COLUMN remote_agent TEXT;
