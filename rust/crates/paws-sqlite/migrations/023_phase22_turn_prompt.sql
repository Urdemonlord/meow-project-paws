-- 023, Phase 22: store the user prompt on each thread turn.
-- Additive-only: a new `prompt` column on `thread_turns`
-- (default ''), so a Phase 21 database opens unchanged and
-- old turns simply show no prompt. `AgentThread.running_turn`
-- is deliberately NOT a column: it is memory-only run state,
-- and the load path always reads it as `None`, so a restarted
-- server never inherits a stuck "running" flag from a dead
-- agent process.
ALTER TABLE thread_turns ADD COLUMN prompt TEXT NOT NULL DEFAULT '';
