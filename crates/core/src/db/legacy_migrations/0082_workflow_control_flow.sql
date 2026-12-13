ALTER TABLE workflows ADD COLUMN started_at INTEGER;
UPDATE workflows SET started_at = (SELECT min(queued_at) FROM workflow_runs WHERE workflow_id = workflows.id);
