-- Claude Code sessions: the agent runs in a terminal and reports through its
-- hooks. SQLite can't change a CHECK constraint, so the sessions table is
-- rebuilt with the new provider allowed (columns unchanged).
CREATE TABLE sessions_new (
    id                 TEXT PRIMARY KEY NOT NULL,
    stream_id          TEXT NOT NULL REFERENCES streams (id),
    environment_id     TEXT NOT NULL REFERENCES environments (id),
    provider           TEXT NOT NULL CHECK (provider IN ('codex', 'claude_code')),
    provider_thread_id TEXT NOT NULL UNIQUE,
    title              TEXT NOT NULL,
    brief              TEXT NOT NULL,
    state              TEXT NOT NULL CHECK (state IN (
        'starting', 'working', 'waiting_for_approval', 'waiting_for_input',
        'idle', 'interrupted', 'failed')),
    state_detail       TEXT,
    current_turn_id    TEXT,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    model              TEXT,
    reasoning_effort   TEXT,
    reviewed_turn_id   TEXT,
    ended_at           INTEGER
) STRICT;
INSERT INTO sessions_new (
    id, stream_id, environment_id, provider, provider_thread_id, title, brief, state,
    state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort,
    reviewed_turn_id, ended_at)
SELECT
    id, stream_id, environment_id, provider, provider_thread_id, title, brief, state,
    state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort,
    reviewed_turn_id, ended_at
FROM sessions;
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_stream ON sessions (stream_id, created_at);
CREATE INDEX sessions_environment ON sessions (environment_id);

-- The session a terminal runs, for agent terminals; NULL for plain shells.
ALTER TABLE terminals ADD COLUMN session_id TEXT REFERENCES sessions (id);
CREATE INDEX terminals_session ON terminals (session_id, started_at);
