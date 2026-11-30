-- Phase 10: workspace settings (single row, key/value) and agent
-- profile capabilities on the stored agent definition.
CREATE TABLE IF NOT EXISTS workspace_settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
ALTER TABLE agent_definitions ADD COLUMN capabilities_json TEXT NOT NULL DEFAULT '[]';
