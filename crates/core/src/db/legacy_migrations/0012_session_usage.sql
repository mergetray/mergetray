-- Tokens agents used, per session turn and model, as the agents report them.
-- Input counts everything the model read, cached input included; output
-- includes reasoning. `model` is empty when the agent didn't say.
CREATE TABLE session_usage (
    session_id          TEXT NOT NULL REFERENCES sessions (id),
    -- The provider conversation the counts belong to (a Codex thread, or a
    -- Claude Code conversation; `/clear` starts another).
    conversation_id     TEXT NOT NULL,
    turn_id             TEXT NOT NULL,
    model               TEXT NOT NULL,
    input_tokens        INTEGER NOT NULL CHECK (input_tokens >= 0),
    cached_input_tokens INTEGER NOT NULL CHECK (cached_input_tokens >= 0),
    output_tokens       INTEGER NOT NULL CHECK (output_tokens >= 0),
    reasoning_tokens    INTEGER NOT NULL CHECK (reasoning_tokens >= 0),
    recorded_at         INTEGER NOT NULL,
    PRIMARY KEY (session_id, conversation_id, turn_id, model)
) STRICT;
CREATE INDEX session_usage_recorded ON session_usage (recorded_at);
