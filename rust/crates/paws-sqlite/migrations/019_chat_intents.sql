-- 019, Phase 14: chat-to-task di Room. One dedupe record per
-- processed Room message (keyed by message id): a message is
-- never processed twice, so a restart or a second watcher tick
-- cannot create a second task or a second reply from one
-- message. New table only; every older database opens
-- unchanged (no rows = nothing processed yet).
--
-- chat_intents: message_id (the Room message), room_id,
-- intent ("create_task"/"greeting"/"question"/"ambiguous"/
-- "ignored"), status ("done"/"answered"/"pending_hermes"/
-- "ignored"), task_id + queue_id (when a task was created),
-- reply_message_id (the agent reply in the Room, when any).
CREATE TABLE IF NOT EXISTS chat_intents (
    message_id TEXT PRIMARY KEY,
    room_id TEXT NOT NULL,
    intent TEXT NOT NULL,
    status TEXT NOT NULL,
    task_id TEXT,
    queue_id TEXT,
    reply_message_id TEXT
);
