ALTER TABLE oracles ADD COLUMN is_briefing INTEGER NOT NULL DEFAULT 0 CHECK(is_briefing IN (0, 1));
DROP INDEX oracles_current;
CREATE UNIQUE INDEX oracles_current ON oracles(stream_id, is_briefing) WHERE cleared_at IS NULL;

CREATE TABLE oracle_usage (
    oracle_id TEXT NOT NULL REFERENCES oracles(id),
    turn_id TEXT NOT NULL,
    model TEXT NOT NULL,
    input_tokens INTEGER NOT NULL,
    cached_input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    reasoning_tokens INTEGER NOT NULL,
    recorded_at INTEGER NOT NULL,
    total_json TEXT NOT NULL,
    PRIMARY KEY (oracle_id, turn_id)
) STRICT;
