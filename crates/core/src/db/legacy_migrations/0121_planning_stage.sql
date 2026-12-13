-- Investigate is now Planning. Stage changes in a stream's history use the
-- same names, so they change too.
UPDATE stream_workflows SET stage = 'planning' WHERE stage = 'investigate';
UPDATE events SET payload_json = json_set(payload_json, '$.stage', 'planning')
WHERE kind = 'stream_workflow_changed' AND json_extract(payload_json, '$.stage') = 'investigate';
