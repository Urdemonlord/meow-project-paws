-- 016, Phase 11: Zapsend pull + per-tool approval (A4) + routine
-- diagnosis (A17). Additive columns only; old rows get the
-- defaults (no pull filter, tool not flagged, no failure record),
-- so a Phase 10 database opens unchanged.
ALTER TABLE transfers ADD COLUMN pull_filter TEXT;
ALTER TABLE routines ADD COLUMN last_failure TEXT;
ALTER TABLE routines ADD COLUMN diagnosis TEXT;
ALTER TABLE mcp_tools ADD COLUMN requires_approval INTEGER NOT NULL DEFAULT 0;
