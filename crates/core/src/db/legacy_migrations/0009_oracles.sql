-- The Stream Oracle: an ongoing, read-only conversation about a stream, run as
-- a Codex thread. Not an agent session: no readiness, no events. "Start over"
-- clears the current one (kept, with `cleared_at` set) and the next question
-- starts another.
CREATE TABLE oracles (
    id                 TEXT PRIMARY KEY NOT NULL,
    stream_id          TEXT NOT NULL REFERENCES streams (id),
    provider_thread_id TEXT NOT NULL UNIQUE,
    model              TEXT,
    reasoning_effort   TEXT,
    state              TEXT NOT NULL CHECK (state IN (
        'starting', 'working', 'idle', 'interrupted', 'failed')),
    state_detail       TEXT,
    current_turn_id    TEXT,
    -- What the Oracle was last shown, and when; the next snapshot lists what
    -- changed since then.
    last_snapshot      TEXT,
    last_asked_at      INTEGER,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    cleared_at         INTEGER
) STRICT;
-- At most one current conversation per stream.
CREATE UNIQUE INDEX oracles_current ON oracles (stream_id) WHERE cleared_at IS NULL;

-- Completed transcript items, in MergeTray's normalized shape (as for sessions).
CREATE TABLE oracle_items (
    oracle_id    TEXT NOT NULL REFERENCES oracles (id),
    item_id      TEXT NOT NULL,
    turn_id      TEXT NOT NULL,
    seq          INTEGER NOT NULL,
    item_json    TEXT NOT NULL,
    completed_at INTEGER NOT NULL,
    PRIMARY KEY (oracle_id, item_id)
) STRICT;
CREATE INDEX oracle_items_order ON oracle_items (oracle_id, seq);
