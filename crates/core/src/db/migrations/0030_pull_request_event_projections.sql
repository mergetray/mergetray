-- Projections of pull_request_changed events so list_streams (`all_summaries`),
-- stream detail (`tree_summaries`), and read-source queries avoid scanning and
-- parsing the full historical `events` table on every refresh.

CREATE TABLE IF NOT EXISTS pull_request_read_sources (
    event_id          TEXT PRIMARY KEY NOT NULL REFERENCES events (id) ON DELETE CASCADE,
    stream_id         TEXT NOT NULL,
    recorded_sequence INTEGER NOT NULL,
    is_read           INTEGER NOT NULL DEFAULT 0 CHECK (is_read IN (0, 1))
) STRICT;

CREATE INDEX IF NOT EXISTS pull_request_read_sources_unread
    ON pull_request_read_sources (recorded_sequence, stream_id, event_id)
    WHERE is_read = 0;

CREATE INDEX IF NOT EXISTS pull_request_read_sources_stream_recorded
    ON pull_request_read_sources (stream_id, recorded_sequence, event_id, is_read);

CREATE TABLE IF NOT EXISTS pull_request_status_occurrences (
    stream_id         TEXT NOT NULL,
    change_type       TEXT NOT NULL CHECK (change_type IN (
        'conflicts_appeared',
        'checks_failed',
        'changes_requested',
        'viewer_review_requested'
    )),
    recorded_sequence INTEGER NOT NULL,
    PRIMARY KEY (stream_id, change_type)
) STRICT;

CREATE TRIGGER IF NOT EXISTS pull_request_events_projection_insert
AFTER INSERT ON events
WHEN new.kind = 'pull_request_changed' AND new.stream_id IS NOT NULL
BEGIN
    INSERT OR REPLACE INTO pull_request_read_sources (
        event_id, stream_id, recorded_sequence, is_read
    )
    SELECT
        new.id,
        new.stream_id,
        new.recorded_sequence,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = new.stream_id
              AND m.source = json_object('type', 'pull_request_update', 'eventId', new.id)
        )
    WHERE EXISTS (
        SELECT 1 FROM json_each(new.payload_json, '$.changes') c
        WHERE json_extract(c.value, '$.type') IN (
            'merged', 'merge_queue_rejected', 'closed', 'reopened',
            'viewer_mentioned', 'viewer_review_requested', 'approved',
            'changes_requested', 'checks_failed', 'checks_settled',
            'checks_passed', 'review_updated'
        )
    );

    INSERT INTO pull_request_status_occurrences (stream_id, change_type, recorded_sequence)
    SELECT new.stream_id, json_extract(c.value, '$.type'), new.recorded_sequence
    FROM json_each(new.payload_json, '$.changes') c
    WHERE json_extract(c.value, '$.type') IN (
        'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
    )
    GROUP BY json_extract(c.value, '$.type')
    ON CONFLICT (stream_id, change_type) DO UPDATE
    SET recorded_sequence = MAX(
        pull_request_status_occurrences.recorded_sequence,
        excluded.recorded_sequence
    );
END;

CREATE TRIGGER IF NOT EXISTS pull_request_events_projection_delete
AFTER DELETE ON events
WHEN old.kind = 'pull_request_changed' AND old.stream_id IS NOT NULL
BEGIN
    DELETE FROM pull_request_read_sources WHERE event_id = old.id;

    DELETE FROM pull_request_status_occurrences
    WHERE stream_id = old.stream_id
      AND recorded_sequence = old.recorded_sequence;

    INSERT INTO pull_request_status_occurrences (stream_id, change_type, recorded_sequence)
    SELECT e.stream_id, json_extract(c.value, '$.type'), MAX(e.recorded_sequence)
    FROM events e, json_each(e.payload_json, '$.changes') c
    WHERE e.stream_id = old.stream_id
      AND e.kind = 'pull_request_changed'
      AND json_extract(c.value, '$.type') IN (
          'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
      )
      AND EXISTS (
          SELECT 1 FROM json_each(old.payload_json, '$.changes') oc
          WHERE json_extract(oc.value, '$.type') IN (
              'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
          )
            AND NOT EXISTS (
                SELECT 1 FROM pull_request_status_occurrences o
                WHERE o.stream_id = old.stream_id
                  AND o.change_type = json_extract(oc.value, '$.type')
            )
      )
    GROUP BY json_extract(c.value, '$.type')
    ON CONFLICT (stream_id, change_type) DO UPDATE
    SET recorded_sequence = MAX(
        pull_request_status_occurrences.recorded_sequence,
        excluded.recorded_sequence
    );
END;

CREATE TRIGGER IF NOT EXISTS pull_request_events_projection_update
AFTER UPDATE OF stream_id, kind, payload_json, recorded_sequence ON events
WHEN (old.kind = 'pull_request_changed' AND old.stream_id IS NOT NULL)
  OR (new.kind = 'pull_request_changed' AND new.stream_id IS NOT NULL)
BEGIN
    DELETE FROM pull_request_read_sources WHERE event_id = old.id;

    DELETE FROM pull_request_status_occurrences
    WHERE old.kind = 'pull_request_changed'
      AND old.stream_id IS NOT NULL
      AND stream_id = old.stream_id
      AND recorded_sequence = old.recorded_sequence;

    INSERT INTO pull_request_status_occurrences (stream_id, change_type, recorded_sequence)
    SELECT e.stream_id, json_extract(c.value, '$.type'), MAX(e.recorded_sequence)
    FROM events e, json_each(e.payload_json, '$.changes') c
    WHERE old.kind = 'pull_request_changed'
      AND old.stream_id IS NOT NULL
      AND e.stream_id = old.stream_id
      AND e.kind = 'pull_request_changed'
      AND json_extract(c.value, '$.type') IN (
          'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
      )
      AND EXISTS (
          SELECT 1 FROM json_each(
              CASE WHEN old.kind = 'pull_request_changed' THEN old.payload_json ELSE '{}' END,
              '$.changes'
          ) oc
          WHERE json_extract(oc.value, '$.type') IN (
              'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
          )
            AND NOT EXISTS (
                SELECT 1 FROM pull_request_status_occurrences o
                WHERE o.stream_id = old.stream_id
                  AND o.change_type = json_extract(oc.value, '$.type')
            )
      )
    GROUP BY json_extract(c.value, '$.type')
    ON CONFLICT (stream_id, change_type) DO UPDATE
    SET recorded_sequence = MAX(
        pull_request_status_occurrences.recorded_sequence,
        excluded.recorded_sequence
    );

    INSERT OR REPLACE INTO pull_request_read_sources (
        event_id, stream_id, recorded_sequence, is_read
    )
    SELECT
        new.id,
        new.stream_id,
        new.recorded_sequence,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = new.stream_id
              AND m.source = json_object('type', 'pull_request_update', 'eventId', new.id)
        )
    WHERE new.kind = 'pull_request_changed'
      AND new.stream_id IS NOT NULL
      AND EXISTS (
          SELECT 1 FROM json_each(
              CASE WHEN new.kind = 'pull_request_changed' THEN new.payload_json ELSE '{}' END,
              '$.changes'
          ) c
          WHERE json_extract(c.value, '$.type') IN (
              'merged', 'merge_queue_rejected', 'closed', 'reopened',
              'viewer_mentioned', 'viewer_review_requested', 'approved',
              'changes_requested', 'checks_failed', 'checks_settled',
              'checks_passed', 'review_updated'
          )
      );

    INSERT INTO pull_request_status_occurrences (stream_id, change_type, recorded_sequence)
    SELECT new.stream_id, json_extract(c.value, '$.type'), new.recorded_sequence
    FROM json_each(
        CASE WHEN new.kind = 'pull_request_changed' THEN new.payload_json ELSE '{}' END,
        '$.changes'
    ) c
    WHERE new.kind = 'pull_request_changed'
      AND new.stream_id IS NOT NULL
      AND json_extract(c.value, '$.type') IN (
          'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
      )
    GROUP BY json_extract(c.value, '$.type')
    ON CONFLICT (stream_id, change_type) DO UPDATE
    SET recorded_sequence = MAX(
        pull_request_status_occurrences.recorded_sequence,
        excluded.recorded_sequence
    );
END;

CREATE TRIGGER IF NOT EXISTS pull_request_read_sources_mark_read
AFTER INSERT ON read_marks
WHEN json_extract(new.source, '$.type') = 'pull_request_update'
BEGIN
    UPDATE pull_request_read_sources
    SET is_read = 1
    WHERE event_id = json_extract(new.source, '$.eventId')
      AND stream_id = new.stream_id
      AND is_read = 0;
END;

CREATE TRIGGER IF NOT EXISTS pull_request_read_sources_mark_unread
AFTER DELETE ON read_marks
WHEN json_extract(old.source, '$.type') = 'pull_request_update'
BEGIN
    UPDATE pull_request_read_sources
    SET is_read = 0
    WHERE event_id = json_extract(old.source, '$.eventId')
      AND stream_id = old.stream_id
      AND is_read = 1;
END;

CREATE TRIGGER IF NOT EXISTS pull_request_read_sources_mark_update
AFTER UPDATE OF stream_id, source ON read_marks
WHEN json_extract(old.source, '$.type') = 'pull_request_update'
  OR json_extract(new.source, '$.type') = 'pull_request_update'
BEGIN
    UPDATE pull_request_read_sources
    SET is_read = EXISTS (
        SELECT 1 FROM read_marks m
        WHERE m.stream_id = pull_request_read_sources.stream_id
          AND m.source = json_object(
              'type', 'pull_request_update',
              'eventId', pull_request_read_sources.event_id
          )
    )
    WHERE event_id IN (
        json_extract(old.source, '$.eventId'),
        json_extract(new.source, '$.eventId')
    );
END;

INSERT OR REPLACE INTO pull_request_read_sources (
    event_id, stream_id, recorded_sequence, is_read
)
SELECT
    e.id,
    e.stream_id,
    e.recorded_sequence,
    EXISTS (
        SELECT 1 FROM read_marks m
        WHERE m.stream_id = e.stream_id
          AND m.source = json_object('type', 'pull_request_update', 'eventId', e.id)
    )
FROM events e
WHERE e.kind = 'pull_request_changed'
  AND e.stream_id IS NOT NULL
  AND EXISTS (
      SELECT 1 FROM json_each(e.payload_json, '$.changes') c
      WHERE json_extract(c.value, '$.type') IN (
          'merged', 'merge_queue_rejected', 'closed', 'reopened',
          'viewer_mentioned', 'viewer_review_requested', 'approved',
          'changes_requested', 'checks_failed', 'checks_settled',
          'checks_passed', 'review_updated'
      )
  );

INSERT OR REPLACE INTO pull_request_status_occurrences (
    stream_id, change_type, recorded_sequence
)
SELECT e.stream_id, json_extract(c.value, '$.type'), MAX(e.recorded_sequence)
FROM events e, json_each(e.payload_json, '$.changes') c
WHERE e.kind = 'pull_request_changed'
  AND e.stream_id IS NOT NULL
  AND json_extract(c.value, '$.type') IN (
      'conflicts_appeared', 'checks_failed', 'changes_requested', 'viewer_review_requested'
  )
GROUP BY e.stream_id, json_extract(c.value, '$.type');
