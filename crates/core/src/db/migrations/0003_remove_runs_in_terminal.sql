-- Drop the unused sessions.runs_in_terminal column and rebuild its partial index.
DROP INDEX IF EXISTS sessions_readiness;
ALTER TABLE sessions DROP COLUMN runs_in_terminal;
CREATE INDEX sessions_readiness ON sessions (stream_id, created_at DESC, id DESC)
WHERE ended_at IS NULL;
