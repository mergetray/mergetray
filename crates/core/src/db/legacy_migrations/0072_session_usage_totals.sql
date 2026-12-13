-- Retain the provider's running total independently from charged token counts.
CREATE TABLE session_usage_totals (
    session_id      TEXT NOT NULL REFERENCES sessions (id),
    conversation_id TEXT NOT NULL,
    turn_id         TEXT NOT NULL,
    total_json      TEXT NOT NULL,
    PRIMARY KEY (session_id, conversation_id)
) STRICT;

-- Existing conversations have only accumulated usage to use as a baseline.
INSERT INTO session_usage_totals (session_id, conversation_id, turn_id, total_json)
SELECT usage.session_id, usage.conversation_id, latest.turn_id,
       json_object('input', SUM(usage.input_tokens),
                   'cached_input', SUM(usage.cached_input_tokens),
                   'output', SUM(usage.output_tokens),
                   'reasoning', SUM(usage.reasoning_tokens))
FROM session_usage AS usage
JOIN session_usage AS latest ON latest.rowid = (
    SELECT MAX(rowid) FROM session_usage
    WHERE session_id = usage.session_id AND conversation_id = usage.conversation_id
)
GROUP BY usage.session_id, usage.conversation_id;
