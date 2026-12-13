-- Migration 0138 deleted legacy one-step workflows, their workflow_runs, and
-- their workflow_run_session_steps without recording read_marks first. Before
-- 0138, WORKFLOW_OWNED_TURN_SQL hid turns on archived streams (and non-succeeded
-- or reviewed runs) from unread_sources; once those run rows were removed, the
-- historical turns surfaced as unread and pulled archived streams back into
-- Needs you. Backfill read_marks from the append-only actions log for runs that
-- no longer exist in workflow_runs.

CREATE TEMP TABLE deleted_workflow_run_actions AS
SELECT
    json_extract(a.outcome_json, '$.run.status') AS run_status,
    coalesce(json_extract(a.outcome_json, '$.run.needsAttention'), 0) AS needs_attention,
    json_extract(a.outcome_json, '$.run.reviewedAt') AS reviewed_at,
    a.outcome_json
FROM actions a
WHERE a.kind IN (
    'advance_workflow_run',
    'review_workflow_run',
    'answer_workflow_review',
    'cancel_workflow_run',
    'expire_workflow_run'
)
  AND a.status = 'succeeded'
  AND a.outcome_json IS NOT NULL
  AND json_extract(a.outcome_json, '$.type') = 'workflow_run_updated'
  AND json_extract(a.outcome_json, '$.run.id') IS NOT NULL
  AND json_type(a.outcome_json, '$.run.steps') = 'array'
  AND NOT EXISTS (
      SELECT 1 FROM workflow_runs wr
      WHERE wr.id = json_extract(a.outcome_json, '$.run.id')
  );

CREATE TEMP TABLE deleted_workflow_run_steps AS
SELECT
    d.run_status,
    d.needs_attention,
    d.reviewed_at,
    json_extract(step.value, '$.sessionId') AS session_id,
    json_extract(step.value, '$.turnId') AS turn_id,
    json_extract(step.value, '$.previousTurnId') AS previous_turn_id
FROM deleted_workflow_run_actions d,
     json_each(d.outcome_json, '$.run.steps') step
WHERE json_extract(step.value, '$.sessionId') IS NOT NULL;

INSERT OR IGNORE INTO read_marks (stream_id, source)
SELECT DISTINCT
    s.stream_id,
    json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id)
FROM deleted_workflow_run_steps step
JOIN sessions s ON s.id = step.session_id
JOIN streams st ON st.id = s.stream_id
JOIN session_turns t ON t.session_id = s.id AND t.status != 'in_progress'
WHERE s.runs_in_terminal = 0
  AND EXISTS (
      SELECT 1 FROM session_items i
      WHERE i.session_id = t.session_id
        AND i.turn_id = t.turn_id
        AND json_extract(i.item_json, '$.type') = 'agent_message'
        AND json_extract(i.item_json, '$.finalAnswer') = 1
  )
  AND (
      (
          step.turn_id IS NOT NULL
          AND t.turn_id = step.turn_id
          AND (
              st.attention = 'done'
              OR step.run_status IN ('failed', 'interrupted', 'cancelled', 'skipped', 'attention', 'review')
              OR step.needs_attention = 1
              OR step.reviewed_at IS NOT NULL
          )
      )
      OR (
          step.turn_id IS NULL
          AND st.attention = 'done'
          AND (
              step.previous_turn_id IS NULL
              OR t.rowid > COALESCE(
                  (SELECT prev.rowid FROM session_turns prev
                   WHERE prev.session_id = s.id AND prev.turn_id = step.previous_turn_id),
                  0
              )
          )
      )
  );

DROP TABLE deleted_workflow_run_steps;
DROP TABLE deleted_workflow_run_actions;
