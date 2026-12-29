-- Projection of finished final-answer session turns so list_streams (`all_summaries`),
-- stream detail (`tree_summaries`), session detail, and read-source queries avoid
-- scanning the full historical `session_turns` table on every refresh.

CREATE TABLE IF NOT EXISTS session_output_read_sources (
    session_id     TEXT NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    turn_id        TEXT NOT NULL,
    stream_id      TEXT NOT NULL,
    completed_at   INTEGER,
    turn_rowid     INTEGER NOT NULL,
    is_read        INTEGER NOT NULL DEFAULT 0 CHECK (is_read IN (0, 1)),
    workflow_owned INTEGER NOT NULL DEFAULT 0 CHECK (workflow_owned IN (0, 1)),
    PRIMARY KEY (session_id, turn_id)
) STRICT;

-- Covering partial index for the hot unscoped unread pass (`sources_by_stream(conn, None, true)`).
CREATE INDEX IF NOT EXISTS session_output_read_sources_unread
    ON session_output_read_sources (completed_at, turn_rowid, stream_id, session_id, turn_id)
    WHERE is_read = 0 AND workflow_owned = 0;

-- Covering partial index for scoped stream passes (`sources_by_stream(conn, Some(&[...]), ...)`).
CREATE INDEX IF NOT EXISTS session_output_read_sources_stream
    ON session_output_read_sources (stream_id, is_read, completed_at, turn_rowid, session_id, turn_id)
    WHERE workflow_owned = 0;

-- Covering partial index for per-session passes (`session_sources`, `sessions_by_stream`).
CREATE INDEX IF NOT EXISTS session_output_read_sources_session
    ON session_output_read_sources (session_id, stream_id, completed_at, turn_rowid, turn_id, is_read)
    WHERE workflow_owned = 0;

-- ---- session_turns triggers -------------------------------------------------

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_turn_insert_in_progress
AFTER INSERT ON session_turns
WHEN new.status = 'in_progress'
BEGIN
    DELETE FROM session_output_read_sources
    WHERE session_id = new.session_id
      AND turn_id = new.turn_id;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_turn_insert_finished
AFTER INSERT ON session_turns
WHEN new.status != 'in_progress'
BEGIN
    INSERT INTO session_output_read_sources (
        session_id, turn_id, stream_id, completed_at, turn_rowid, is_read, workflow_owned
    )
    SELECT
        new.session_id,
        new.turn_id,
        s.stream_id,
        new.completed_at,
        new.rowid,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = s.stream_id
              AND m.source = json_object(
                  'type', 'session_output',
                  'sessionId', new.session_id,
                  'turnId', new.turn_id
              )
        ),
        EXISTS (
            SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
            CROSS JOIN workflow_runs wr ON wr.id = step.run_id
            CROSS JOIN streams st ON st.id = s.stream_id
            WHERE step.stream_id = s.stream_id
              AND step.session_id = new.session_id
              AND step.turn_id = new.turn_id
              AND (wr.status != 'succeeded'
                   OR json_extract(wr.run_json, '$.needsAttention') = 1
                   OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                   OR st.attention = 'done')
        )
    FROM sessions s
    WHERE s.id = new.session_id
      AND EXISTS (
          SELECT 1 FROM session_items i
          WHERE i.session_id = new.session_id
            AND i.turn_id = new.turn_id
            AND json_extract(i.item_json, '$.type') = 'agent_message'
            AND json_extract(i.item_json, '$.finalAnswer') = 1
      )
    ON CONFLICT (session_id, turn_id) DO UPDATE SET
        stream_id = excluded.stream_id,
        completed_at = excluded.completed_at,
        turn_rowid = excluded.turn_rowid,
        is_read = excluded.is_read,
        workflow_owned = excluded.workflow_owned;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_turn_update
AFTER UPDATE OF session_id, turn_id, status, completed_at ON session_turns
WHEN old.status != 'in_progress' OR new.status != 'in_progress'
BEGIN
    DELETE FROM session_output_read_sources
    WHERE session_id = old.session_id
      AND turn_id = old.turn_id
      AND (old.session_id != new.session_id
           OR old.turn_id != new.turn_id
           OR new.status = 'in_progress');

    INSERT INTO session_output_read_sources (
        session_id, turn_id, stream_id, completed_at, turn_rowid, is_read, workflow_owned
    )
    SELECT
        new.session_id,
        new.turn_id,
        s.stream_id,
        new.completed_at,
        new.rowid,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = s.stream_id
              AND m.source = json_object(
                  'type', 'session_output',
                  'sessionId', new.session_id,
                  'turnId', new.turn_id
              )
        ),
        EXISTS (
            SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
            CROSS JOIN workflow_runs wr ON wr.id = step.run_id
            CROSS JOIN streams st ON st.id = s.stream_id
            WHERE step.stream_id = s.stream_id
              AND step.session_id = new.session_id
              AND step.turn_id = new.turn_id
              AND (wr.status != 'succeeded'
                   OR json_extract(wr.run_json, '$.needsAttention') = 1
                   OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                   OR st.attention = 'done')
        )
    FROM sessions s
    WHERE new.status != 'in_progress'
      AND s.id = new.session_id
      AND EXISTS (
          SELECT 1 FROM session_items i
          WHERE i.session_id = new.session_id
            AND i.turn_id = new.turn_id
            AND json_extract(i.item_json, '$.type') = 'agent_message'
            AND json_extract(i.item_json, '$.finalAnswer') = 1
      )
    ON CONFLICT (session_id, turn_id) DO UPDATE SET
        stream_id = excluded.stream_id,
        completed_at = excluded.completed_at,
        turn_rowid = excluded.turn_rowid,
        is_read = excluded.is_read,
        workflow_owned = excluded.workflow_owned;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_turn_delete
AFTER DELETE ON session_turns
BEGIN
    DELETE FROM session_output_read_sources
    WHERE session_id = old.session_id
      AND turn_id = old.turn_id;
END;

-- ---- session_items triggers -------------------------------------------------

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_item_insert
AFTER INSERT ON session_items
WHEN json_extract(new.item_json, '$.type') = 'agent_message'
 AND json_extract(new.item_json, '$.finalAnswer') = 1
BEGIN
    INSERT INTO session_output_read_sources (
        session_id, turn_id, stream_id, completed_at, turn_rowid, is_read, workflow_owned
    )
    SELECT
        t.session_id,
        t.turn_id,
        s.stream_id,
        t.completed_at,
        t.rowid,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = s.stream_id
              AND m.source = json_object(
                  'type', 'session_output',
                  'sessionId', t.session_id,
                  'turnId', t.turn_id
              )
        ),
        EXISTS (
            SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
            CROSS JOIN workflow_runs wr ON wr.id = step.run_id
            CROSS JOIN streams st ON st.id = s.stream_id
            WHERE step.stream_id = s.stream_id
              AND step.session_id = t.session_id
              AND step.turn_id = t.turn_id
              AND (wr.status != 'succeeded'
                   OR json_extract(wr.run_json, '$.needsAttention') = 1
                   OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                   OR st.attention = 'done')
        )
    FROM session_turns t
    JOIN sessions s ON s.id = t.session_id
    WHERE t.session_id = new.session_id
      AND t.turn_id = new.turn_id
      AND t.status != 'in_progress'
    ON CONFLICT (session_id, turn_id) DO UPDATE SET
        stream_id = excluded.stream_id,
        completed_at = excluded.completed_at,
        turn_rowid = excluded.turn_rowid,
        is_read = excluded.is_read,
        workflow_owned = excluded.workflow_owned;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_item_delete
AFTER DELETE ON session_items
WHEN json_extract(old.item_json, '$.type') = 'agent_message'
 AND json_extract(old.item_json, '$.finalAnswer') = 1
BEGIN
    DELETE FROM session_output_read_sources
    WHERE session_id = old.session_id
      AND turn_id = old.turn_id
      AND NOT EXISTS (
          SELECT 1 FROM session_items i
          WHERE i.session_id = old.session_id
            AND i.turn_id = old.turn_id
            AND json_extract(i.item_json, '$.type') = 'agent_message'
            AND json_extract(i.item_json, '$.finalAnswer') = 1
      );
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_item_update
AFTER UPDATE OF session_id, turn_id, item_json ON session_items
WHEN (json_extract(old.item_json, '$.type') = 'agent_message'
      AND json_extract(old.item_json, '$.finalAnswer') = 1)
  OR (json_extract(new.item_json, '$.type') = 'agent_message'
      AND json_extract(new.item_json, '$.finalAnswer') = 1)
BEGIN
    DELETE FROM session_output_read_sources
    WHERE session_id = old.session_id
      AND turn_id = old.turn_id
      AND NOT EXISTS (
          SELECT 1 FROM session_items i
          WHERE i.session_id = old.session_id
            AND i.turn_id = old.turn_id
            AND json_extract(i.item_json, '$.type') = 'agent_message'
            AND json_extract(i.item_json, '$.finalAnswer') = 1
      );

    INSERT INTO session_output_read_sources (
        session_id, turn_id, stream_id, completed_at, turn_rowid, is_read, workflow_owned
    )
    SELECT
        t.session_id,
        t.turn_id,
        s.stream_id,
        t.completed_at,
        t.rowid,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = s.stream_id
              AND m.source = json_object(
                  'type', 'session_output',
                  'sessionId', t.session_id,
                  'turnId', t.turn_id
              )
        ),
        EXISTS (
            SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
            CROSS JOIN workflow_runs wr ON wr.id = step.run_id
            CROSS JOIN streams st ON st.id = s.stream_id
            WHERE step.stream_id = s.stream_id
              AND step.session_id = t.session_id
              AND step.turn_id = t.turn_id
              AND (wr.status != 'succeeded'
                   OR json_extract(wr.run_json, '$.needsAttention') = 1
                   OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                   OR st.attention = 'done')
        )
    FROM session_turns t
    JOIN sessions s ON s.id = t.session_id
    WHERE json_extract(new.item_json, '$.type') = 'agent_message'
      AND json_extract(new.item_json, '$.finalAnswer') = 1
      AND t.session_id = new.session_id
      AND t.turn_id = new.turn_id
      AND t.status != 'in_progress'
    ON CONFLICT (session_id, turn_id) DO UPDATE SET
        stream_id = excluded.stream_id,
        completed_at = excluded.completed_at,
        turn_rowid = excluded.turn_rowid,
        is_read = excluded.is_read,
        workflow_owned = excluded.workflow_owned;
END;

-- ---- sessions triggers ------------------------------------------------------

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_session_insert
AFTER INSERT ON sessions
BEGIN
    INSERT INTO session_output_read_sources (
        session_id, turn_id, stream_id, completed_at, turn_rowid, is_read, workflow_owned
    )
    SELECT
        t.session_id,
        t.turn_id,
        new.stream_id,
        t.completed_at,
        t.rowid,
        EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = new.stream_id
              AND m.source = json_object(
                  'type', 'session_output',
                  'sessionId', t.session_id,
                  'turnId', t.turn_id
              )
        ),
        EXISTS (
            SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
            CROSS JOIN workflow_runs wr ON wr.id = step.run_id
            CROSS JOIN streams st ON st.id = new.stream_id
            WHERE step.stream_id = new.stream_id
              AND step.session_id = t.session_id
              AND step.turn_id = t.turn_id
              AND (wr.status != 'succeeded'
                   OR json_extract(wr.run_json, '$.needsAttention') = 1
                   OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                   OR st.attention = 'done')
        )
    FROM session_turns t
    WHERE t.session_id = new.id
      AND t.status != 'in_progress'
      AND EXISTS (
          SELECT 1 FROM session_items i
          WHERE i.session_id = t.session_id
            AND i.turn_id = t.turn_id
            AND json_extract(i.item_json, '$.type') = 'agent_message'
            AND json_extract(i.item_json, '$.finalAnswer') = 1
      )
    ON CONFLICT (session_id, turn_id) DO UPDATE SET
        stream_id = excluded.stream_id,
        completed_at = excluded.completed_at,
        turn_rowid = excluded.turn_rowid,
        is_read = excluded.is_read,
        workflow_owned = excluded.workflow_owned;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_session_delete
AFTER DELETE ON sessions
BEGIN
    DELETE FROM session_output_read_sources
    WHERE session_id = old.id;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_session_update
AFTER UPDATE OF stream_id ON sessions
WHEN old.stream_id != new.stream_id
BEGIN
    UPDATE session_output_read_sources
    SET stream_id = new.stream_id,
        is_read = EXISTS (
            SELECT 1 FROM read_marks m
            WHERE m.stream_id = new.stream_id
              AND m.source = json_object(
                  'type', 'session_output',
                  'sessionId', session_output_read_sources.session_id,
                  'turnId', session_output_read_sources.turn_id
              )
        ),
        workflow_owned = EXISTS (
            SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
            CROSS JOIN workflow_runs wr ON wr.id = step.run_id
            CROSS JOIN streams st ON st.id = new.stream_id
            WHERE step.stream_id = new.stream_id
              AND step.session_id = session_output_read_sources.session_id
              AND step.turn_id = session_output_read_sources.turn_id
              AND (wr.status != 'succeeded'
                   OR json_extract(wr.run_json, '$.needsAttention') = 1
                   OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
                   OR st.attention = 'done')
        )
    WHERE session_id = new.id;
END;

-- ---- read_marks triggers ----------------------------------------------------

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_mark_read
AFTER INSERT ON read_marks
WHEN json_extract(new.source, '$.type') = 'session_output'
BEGIN
    UPDATE session_output_read_sources
    SET is_read = 1
    WHERE session_id = json_extract(new.source, '$.sessionId')
      AND turn_id = json_extract(new.source, '$.turnId')
      AND stream_id = new.stream_id
      AND is_read = 0;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_mark_unread
AFTER DELETE ON read_marks
WHEN json_extract(old.source, '$.type') = 'session_output'
BEGIN
    UPDATE session_output_read_sources
    SET is_read = 0
    WHERE session_id = json_extract(old.source, '$.sessionId')
      AND turn_id = json_extract(old.source, '$.turnId')
      AND stream_id = old.stream_id
      AND is_read = 1;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_mark_update
AFTER UPDATE OF stream_id, source ON read_marks
WHEN json_extract(old.source, '$.type') = 'session_output'
  OR json_extract(new.source, '$.type') = 'session_output'
BEGIN
    UPDATE session_output_read_sources
    SET is_read = EXISTS (
        SELECT 1 FROM read_marks m
        WHERE m.stream_id = session_output_read_sources.stream_id
          AND m.source = json_object(
              'type', 'session_output',
              'sessionId', session_output_read_sources.session_id,
              'turnId', session_output_read_sources.turn_id
          )
    )
    WHERE session_id = json_extract(old.source, '$.sessionId')
      AND turn_id = json_extract(old.source, '$.turnId');

    UPDATE session_output_read_sources
    SET is_read = EXISTS (
        SELECT 1 FROM read_marks m
        WHERE m.stream_id = session_output_read_sources.stream_id
          AND m.source = json_object(
              'type', 'session_output',
              'sessionId', session_output_read_sources.session_id,
              'turnId', session_output_read_sources.turn_id
          )
    )
    WHERE session_id = json_extract(new.source, '$.sessionId')
      AND turn_id = json_extract(new.source, '$.turnId');
END;

-- ---- workflow ownership triggers --------------------------------------------

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_step_insert
AFTER INSERT ON workflow_run_session_steps
WHEN new.turn_id IS NOT NULL
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE session_id = new.session_id
      AND turn_id = new.turn_id
      AND stream_id = new.stream_id;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_step_delete
AFTER DELETE ON workflow_run_session_steps
WHEN old.turn_id IS NOT NULL
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE session_id = old.session_id
      AND turn_id = old.turn_id
      AND stream_id = old.stream_id;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_step_update
AFTER UPDATE OF run_id, stream_id, session_id, turn_id ON workflow_run_session_steps
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE old.turn_id IS NOT NULL
      AND session_id = old.session_id
      AND turn_id = old.turn_id
      AND stream_id = old.stream_id;

    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE new.turn_id IS NOT NULL
      AND session_id = new.session_id
      AND turn_id = new.turn_id
      AND stream_id = new.stream_id;
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_workflow_run_update
AFTER UPDATE OF status, stream_id, run_json ON workflow_runs
WHEN old.status != new.status
  OR old.stream_id IS NOT new.stream_id
  OR json_extract(old.run_json, '$.needsAttention') IS NOT json_extract(new.run_json, '$.needsAttention')
  OR json_extract(old.run_json, '$.reviewedAt') IS NOT json_extract(new.run_json, '$.reviewedAt')
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE (session_id, turn_id) IN (
        SELECT step.session_id, step.turn_id
        FROM workflow_run_session_steps step
        WHERE step.run_id = new.id
          AND step.turn_id IS NOT NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_workflow_run_delete
AFTER DELETE ON workflow_runs
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE (session_id, turn_id) IN (
        SELECT json_extract(step.value, '$.sessionId'), json_extract(step.value, '$.turnId')
        FROM json_each(old.run_json, '$.steps') step
        WHERE json_extract(step.value, '$.sessionId') IS NOT NULL
          AND json_extract(step.value, '$.turnId') IS NOT NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_stream_attention
AFTER UPDATE OF attention ON streams
WHEN (old.attention = 'done') != (new.attention = 'done')
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE (session_id, turn_id) IN (
        SELECT step.session_id, step.turn_id
        FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        WHERE step.stream_id = new.id
          AND step.turn_id IS NOT NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_stream_delete
AFTER DELETE ON streams
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = 0
    WHERE (session_id, turn_id) IN (
        SELECT step.session_id, step.turn_id
        FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        WHERE step.stream_id = old.id
          AND step.turn_id IS NOT NULL
    );
END;

CREATE TRIGGER IF NOT EXISTS session_output_read_sources_stream_insert
AFTER INSERT ON streams
BEGIN
    UPDATE session_output_read_sources
    SET workflow_owned = EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = session_output_read_sources.stream_id
        WHERE step.stream_id = session_output_read_sources.stream_id
          AND step.session_id = session_output_read_sources.session_id
          AND step.turn_id = session_output_read_sources.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
    WHERE (session_id, turn_id) IN (
        SELECT step.session_id, step.turn_id
        FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        WHERE step.stream_id = new.id
          AND step.turn_id IS NOT NULL
    );
END;

-- ---- backfill ---------------------------------------------------------------

INSERT OR REPLACE INTO session_output_read_sources (
    session_id, turn_id, stream_id, completed_at, turn_rowid, is_read, workflow_owned
)
SELECT
    t.session_id,
    t.turn_id,
    s.stream_id,
    t.completed_at,
    t.rowid,
    EXISTS (
        SELECT 1 FROM read_marks m
        WHERE m.stream_id = s.stream_id
          AND m.source = json_object(
              'type', 'session_output',
              'sessionId', t.session_id,
              'turnId', t.turn_id
          )
    ),
    EXISTS (
        SELECT 1 FROM workflow_run_session_steps step INDEXED BY workflow_run_session_steps_lookup
        CROSS JOIN workflow_runs wr ON wr.id = step.run_id
        CROSS JOIN streams st ON st.id = s.stream_id
        WHERE step.stream_id = s.stream_id
          AND step.session_id = t.session_id
          AND step.turn_id = t.turn_id
          AND (wr.status != 'succeeded'
               OR json_extract(wr.run_json, '$.needsAttention') = 1
               OR json_extract(wr.run_json, '$.reviewedAt') IS NOT NULL
               OR st.attention = 'done')
    )
FROM session_turns t
JOIN sessions s ON s.id = t.session_id
WHERE t.status != 'in_progress'
  AND EXISTS (
      SELECT 1 FROM session_items i
      WHERE i.session_id = t.session_id
        AND i.turn_id = t.turn_id
        AND json_extract(i.item_json, '$.type') = 'agent_message'
        AND json_extract(i.item_json, '$.finalAnswer') = 1
  );
