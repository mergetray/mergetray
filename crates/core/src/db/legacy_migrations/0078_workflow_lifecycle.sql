ALTER TABLE workflows ADD COLUMN state_reason TEXT;
ALTER TABLE workflows ADD COLUMN enabled_at INTEGER;
UPDATE workflows SET enabled_at = updated_at WHERE state = 'enabled';
ALTER TABLE workflow_runs ADD COLUMN request_id TEXT;
CREATE UNIQUE INDEX workflow_runs_request ON workflow_runs(workflow_id, request_id) WHERE request_id IS NOT NULL;
UPDATE workflow_runs SET run_json = json_set(run_json, '$.trigger',
    CASE WHEN json_extract(run_json, '$.triggeringEvent') IS NOT NULL THEN 'event' ELSE 'scheduled' END,
    '$.retryOf', NULL);
