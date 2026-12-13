-- Legacy definitions and run snapshots remain as history. Workflows are the
-- only executable automation model; old definitions are never rescheduled.
UPDATE automations
SET state = 'archived', next_due_at = NULL,
    state_reason = 'Legacy automations have been retired. Create a workflow to continue this work.'
WHERE state != 'archived';

UPDATE automation_runs
SET status = 'cancelled',
    finished_at = COALESCE(finished_at, CAST(strftime('%s', 'now') AS INTEGER) * 1000),
    detail = 'Legacy automation execution has been retired. The saved run is kept as history.'
WHERE status IN ('queued', 'preparing', 'running');
