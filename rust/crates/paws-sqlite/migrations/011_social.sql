-- 011, Sebarin social drafts (Phase 07). The store records
-- Paws-side drafts plus the Sebarin post id: content, target
-- account ids (Sebarin UUIDs), platform names for display,
-- scheduled time, Sebarin post id (NULL until the server watcher
-- creates the post in Sebarin), status, Sebarin's error text, the
-- linked Persetujuan item (`ap-social-<id>`), and creation time.
-- No Sebarin API key or account token is ever stored anywhere in
-- Paws; the key lives only in the server process env.
CREATE TABLE IF NOT EXISTS social_posts (
    id TEXT PRIMARY KEY,
    content TEXT NOT NULL,
    account_ids_json TEXT NOT NULL,
    platforms_json TEXT NOT NULL,
    scheduled_at TEXT,
    sebarin_post_id TEXT,
    status TEXT NOT NULL,
    error TEXT,
    approval_id TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_social_posts_status ON social_posts(status);
