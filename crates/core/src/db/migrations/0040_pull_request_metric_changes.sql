-- Projections and indexes for Core::metrics so historical queries skip
-- scanning and JSON-parsing the full pull_request_changed event history and
-- avoid full-table scans over historical session_turns.

CREATE TABLE IF NOT EXISTS pull_request_metric_changes (
    event_id        TEXT NOT NULL REFERENCES events (id) ON DELETE CASCADE,
    change_index    INTEGER NOT NULL,
    stream_id       TEXT NOT NULL,
    pull_request_id TEXT NOT NULL,
    change_type     TEXT NOT NULL CHECK (change_type IN (
        'merged',
        'checks_failed',
        'changes_requested'
    )),
    occurred_at     INTEGER NOT NULL,
    PRIMARY KEY (event_id, change_index)
) STRICT;

-- Covering index for unscoped metrics queries ordered by occurred_at.
CREATE INDEX IF NOT EXISTS pull_request_metric_changes_occurred
    ON pull_request_metric_changes (occurred_at, stream_id, pull_request_id, change_type);

-- Covering index for repository-scoped metrics queries joining streams.
CREATE INDEX IF NOT EXISTS pull_request_metric_changes_stream_occurred
    ON pull_request_metric_changes (stream_id, occurred_at, pull_request_id, change_type);

-- Covering index for time-bounded metrics queries over session_turns.
CREATE INDEX IF NOT EXISTS session_turns_completed
    ON session_turns (completed_at, session_id, started_at, status);

CREATE TRIGGER IF NOT EXISTS pull_request_metric_changes_insert
AFTER INSERT ON events
WHEN new.kind = 'pull_request_changed' AND new.stream_id IS NOT NULL
BEGIN
    INSERT INTO pull_request_metric_changes (
        event_id, change_index, stream_id, pull_request_id, change_type, occurred_at
    )
    SELECT
        new.id,
        CAST(c.key AS INTEGER),
        new.stream_id,
        json_extract(new.payload_json, '$.pullRequestId'),
        json_extract(c.value, '$.type'),
        new.occurred_at
    FROM json_each(new.payload_json, '$.changes') c
    WHERE json_extract(new.payload_json, '$.pullRequestId') IS NOT NULL
      AND json_extract(c.value, '$.type') IN (
          'merged', 'checks_failed', 'changes_requested'
      )
    ON CONFLICT (event_id, change_index) DO UPDATE SET
        stream_id = excluded.stream_id,
        pull_request_id = excluded.pull_request_id,
        change_type = excluded.change_type,
        occurred_at = excluded.occurred_at;
END;

CREATE TRIGGER IF NOT EXISTS pull_request_metric_changes_delete
AFTER DELETE ON events
WHEN old.kind = 'pull_request_changed'
BEGIN
    DELETE FROM pull_request_metric_changes WHERE event_id = old.id;
END;

CREATE TRIGGER IF NOT EXISTS pull_request_metric_changes_update
AFTER UPDATE OF id, stream_id, kind, payload_json, occurred_at ON events
WHEN old.kind = 'pull_request_changed' OR new.kind = 'pull_request_changed'
BEGIN
    DELETE FROM pull_request_metric_changes WHERE event_id = old.id;

    INSERT INTO pull_request_metric_changes (
        event_id, change_index, stream_id, pull_request_id, change_type, occurred_at
    )
    SELECT
        new.id,
        CAST(c.key AS INTEGER),
        new.stream_id,
        json_extract(new.payload_json, '$.pullRequestId'),
        json_extract(c.value, '$.type'),
        new.occurred_at
    FROM json_each(
        CASE WHEN new.kind = 'pull_request_changed' THEN new.payload_json ELSE '{}' END,
        '$.changes'
    ) c
    WHERE new.kind = 'pull_request_changed'
      AND new.stream_id IS NOT NULL
      AND json_extract(new.payload_json, '$.pullRequestId') IS NOT NULL
      AND json_extract(c.value, '$.type') IN (
          'merged', 'checks_failed', 'changes_requested'
      )
    ON CONFLICT (event_id, change_index) DO UPDATE SET
        stream_id = excluded.stream_id,
        pull_request_id = excluded.pull_request_id,
        change_type = excluded.change_type,
        occurred_at = excluded.occurred_at;
END;

DELETE FROM pull_request_metric_changes;

INSERT INTO pull_request_metric_changes (
    event_id, change_index, stream_id, pull_request_id, change_type, occurred_at
)
SELECT
    e.id,
    CAST(c.key AS INTEGER),
    e.stream_id,
    json_extract(e.payload_json, '$.pullRequestId'),
    json_extract(c.value, '$.type'),
    e.occurred_at
FROM events e, json_each(e.payload_json, '$.changes') c
WHERE e.kind = 'pull_request_changed'
  AND e.stream_id IS NOT NULL
  AND json_extract(e.payload_json, '$.pullRequestId') IS NOT NULL
  AND json_extract(c.value, '$.type') IN (
      'merged', 'checks_failed', 'changes_requested'
  )
ON CONFLICT (event_id, change_index) DO UPDATE SET
    stream_id = excluded.stream_id,
    pull_request_id = excluded.pull_request_id,
    change_type = excluded.change_type,
    occurred_at = excluded.occurred_at;
