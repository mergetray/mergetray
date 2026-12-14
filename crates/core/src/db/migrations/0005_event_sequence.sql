-- Keep event recorded_sequence strictly increasing even when events are deleted.
CREATE TABLE event_sequence (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    last_sequence INTEGER NOT NULL
) STRICT;

INSERT INTO event_sequence (id, last_sequence)
VALUES (1, (SELECT coalesce(max(recorded_sequence), 0) FROM events));
