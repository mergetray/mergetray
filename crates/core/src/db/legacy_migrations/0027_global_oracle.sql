CREATE TABLE oracles_new (
    id TEXT PRIMARY KEY NOT NULL,
    stream_id TEXT REFERENCES streams(id),
    provider_thread_id TEXT NOT NULL UNIQUE,
    model TEXT, reasoning_effort TEXT,
    state TEXT NOT NULL CHECK(state IN ('starting','working','idle','interrupted','failed')),
    state_detail TEXT, current_turn_id TEXT, last_snapshot TEXT, last_asked_at INTEGER,
    created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, cleared_at INTEGER
) STRICT;
INSERT INTO oracles_new SELECT * FROM oracles;
DROP TABLE oracles;
ALTER TABLE oracles_new RENAME TO oracles;
CREATE UNIQUE INDEX oracles_current ON oracles(stream_id) WHERE cleared_at IS NULL;
CREATE UNIQUE INDEX oracles_global_current ON oracles((1)) WHERE stream_id IS NULL AND cleared_at IS NULL;
CREATE TABLE oracle_batches (
    id TEXT PRIMARY KEY NOT NULL,
    oracle_id TEXT NOT NULL REFERENCES oracles(id),
    data_json TEXT NOT NULL
) STRICT;
ALTER TABLE actions ADD COLUMN oracle_batch_id TEXT REFERENCES oracle_batches(id);
CREATE TABLE oracle_tool_results (
    oracle_id TEXT NOT NULL REFERENCES oracles(id),
    item_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    item_json TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    PRIMARY KEY (oracle_id, item_id)
) STRICT;
