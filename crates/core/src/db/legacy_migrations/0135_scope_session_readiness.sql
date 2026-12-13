-- Seek unended in-app sessions by stream, newest first within each stream.
DROP INDEX sessions_readiness;
CREATE INDEX sessions_readiness ON sessions (stream_id, created_at DESC, id DESC)
WHERE ended_at IS NULL AND runs_in_terminal = 0;
