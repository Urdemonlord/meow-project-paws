-- 002, Project and Room (BSD 002).
CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    owner TEXT NOT NULL,
    status TEXT NOT NULL,
    progress INTEGER NOT NULL,
    todo INTEGER NOT NULL,
    done INTEGER NOT NULL,
    rooms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS rooms (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id),
    name TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_rooms_project ON rooms(project_id);

-- Messages live in rooms. The BSD does not model Message as an
-- entity (open question 11), but the store has one, so it gets a
-- table here, with its room.
CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    room_id TEXT NOT NULL REFERENCES rooms(id),
    sender TEXT NOT NULL,
    sender_color TEXT NOT NULL,
    is_agent INTEGER NOT NULL,
    text TEXT NOT NULL,
    time TEXT NOT NULL,
    reply_to TEXT,
    pinned INTEGER NOT NULL,
    saved INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_messages_room ON messages(room_id);
