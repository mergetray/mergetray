-- Agent sessions: one provider thread (for example a Codex thread) attached
-- to a stream and run in the stream's environment.
CREATE TABLE sessions (
    id                 TEXT PRIMARY KEY NOT NULL,
    stream_id          TEXT NOT NULL REFERENCES streams (id),
    environment_id     TEXT NOT NULL REFERENCES environments (id),
    provider           TEXT NOT NULL CHECK (provider IN ('codex')),
    provider_thread_id TEXT NOT NULL UNIQUE,
    title              TEXT NOT NULL,
    brief              TEXT NOT NULL,
    state              TEXT NOT NULL CHECK (state IN (
        'starting', 'working', 'waiting_for_approval', 'waiting_for_input',
        'idle', 'interrupted', 'failed')),
    state_detail       TEXT,
    current_turn_id    TEXT,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL
) STRICT;
CREATE INDEX sessions_stream ON sessions (stream_id, created_at);
CREATE INDEX sessions_environment ON sessions (environment_id);

-- Turns as the provider reports them.
CREATE TABLE session_turns (
    session_id   TEXT NOT NULL REFERENCES sessions (id),
    turn_id      TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('in_progress', 'completed', 'interrupted', 'failed')),
    error        TEXT,
    started_at   INTEGER NOT NULL,
    completed_at INTEGER,
    PRIMARY KEY (session_id, turn_id)
) STRICT;

-- Completed transcript items, normalized, so a session can be understood
-- without the provider running. `seq` preserves arrival order.
CREATE TABLE session_items (
    session_id   TEXT NOT NULL REFERENCES sessions (id),
    item_id      TEXT NOT NULL,
    turn_id      TEXT NOT NULL,
    seq          INTEGER NOT NULL,
    item_json    TEXT NOT NULL,
    completed_at INTEGER NOT NULL,
    PRIMARY KEY (session_id, item_id)
) STRICT;
CREATE INDEX session_items_order ON session_items (session_id, seq);

-- Requests from the agent that need a person: command, file change, or
-- permission approvals.
CREATE TABLE approvals (
    id                    TEXT PRIMARY KEY NOT NULL,
    session_id            TEXT NOT NULL REFERENCES sessions (id),
    turn_id               TEXT NOT NULL,
    kind                  TEXT NOT NULL CHECK (kind IN ('command', 'file_change', 'permissions')),
    rpc_request_id        TEXT NOT NULL,
    connection_generation INTEGER NOT NULL,
    request_json          TEXT NOT NULL,
    status                TEXT NOT NULL CHECK (status IN ('pending', 'accepted', 'declined', 'expired')),
    decision              TEXT,
    created_at            INTEGER NOT NULL,
    resolved_at           INTEGER
) STRICT;
CREATE INDEX approvals_session ON approvals (session_id, created_at);
