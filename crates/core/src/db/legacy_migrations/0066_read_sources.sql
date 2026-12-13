-- Exact acknowledgments are independent of the legacy review/acceptance cursor.
CREATE TABLE read_marks (
    stream_id TEXT NOT NULL REFERENCES streams(id),
    source TEXT NOT NULL,
    PRIMARY KEY (stream_id, source)
) STRICT;

-- Preserve the history covered by the old cursor, including ended sessions.
INSERT INTO read_marks
SELECT s.stream_id, json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id)
FROM session_turns t JOIN sessions s ON s.id = t.session_id
JOIN session_turns reviewed ON reviewed.session_id = s.id AND reviewed.turn_id = s.reviewed_turn_id
WHERE t.status != 'in_progress' AND t.rowid <= reviewed.rowid;

-- Introducing external unread does not replay the entire existing PR history.
INSERT INTO read_marks
SELECT stream_id, json_object('type', 'pull_request_update', 'eventId', id)
FROM events WHERE kind = 'pull_request_changed' AND stream_id IS NOT NULL;
