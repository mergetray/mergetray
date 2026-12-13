-- Pi sessions run inside MergeTray (`pi --mode rpc`). SQLite can't change a
-- CHECK constraint, so the sessions table is rebuilt with the new provider
-- allowed (columns unchanged).
CREATE TABLE sessions_new (
    id                 TEXT PRIMARY KEY NOT NULL,
    stream_id          TEXT NOT NULL REFERENCES streams (id),
    environment_id     TEXT NOT NULL REFERENCES environments (id),
    provider           TEXT NOT NULL CHECK (provider IN ('codex', 'claude_code', 'pi')),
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
    ended_at           INTEGER,
    task               TEXT,
    execution_policy   TEXT NOT NULL DEFAULT '{"kind":"ordinary"}',
    runs_in_terminal   INTEGER NOT NULL DEFAULT 0
) STRICT;
INSERT INTO sessions_new (
    id, stream_id, environment_id, provider, provider_thread_id, title, brief, state,
    state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort,
    reviewed_turn_id, ended_at, task, execution_policy, runs_in_terminal)
SELECT
    id, stream_id, environment_id, provider, provider_thread_id, title, brief, state,
    state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort,
    reviewed_turn_id, ended_at, task, execution_policy, runs_in_terminal
FROM sessions;
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_stream ON sessions (stream_id, created_at);
CREATE INDEX sessions_environment ON sessions (environment_id);
