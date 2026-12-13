-- Readiness loads unended in-app sessions newest first on each refresh.
CREATE INDEX sessions_readiness ON sessions (created_at DESC, id DESC)
WHERE ended_at IS NULL AND runs_in_terminal = 0;
