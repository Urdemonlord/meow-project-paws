-- 017, Phase 12 (A21): Telegram adapter state. Additive tables
-- only; a Phase 11 database opens unchanged.
--
-- telegram_state: one row (id = 1), the getUpdates offset. The
-- offset is max(update_id) + 1, so a restart never re-processes
-- an update it already handled.
-- telegram_chats: one row per allowed Telegram chat, mapping the
-- chat to its persistent Paws room (regnull/openbot pattern: one
-- thread per Telegram user) plus the id of the last room message
-- relayed back to Telegram, so a restart does not re-send it.
-- telegram_denied: one row per chat that wrote to the bot while
-- not on the allowlist (counted, never given a room, never
-- answered).
CREATE TABLE IF NOT EXISTS telegram_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    last_update_id INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS telegram_chats (
    chat_id INTEGER PRIMARY KEY,
    room_id TEXT NOT NULL,
    chat_title TEXT NOT NULL DEFAULT '',
    last_relayed_message_id TEXT NOT NULL DEFAULT '',
    updated_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS telegram_denied (
    chat_id INTEGER PRIMARY KEY,
    first_seen INTEGER NOT NULL DEFAULT 0,
    last_seen INTEGER NOT NULL DEFAULT 0,
    hits INTEGER NOT NULL DEFAULT 0
);
