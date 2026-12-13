-- Legacy monitor tables and payloads remain available for historical decoding.
ALTER TABLE automations ADD COLUMN progress_json TEXT NOT NULL DEFAULT
 '{"generation":0,"outcome":null,"latest":null,"latestRunId":null,"assessedAt":null,"needsAttention":false}';
ALTER TABLE automation_runs ADD COLUMN result_generation INTEGER NOT NULL DEFAULT 0;
ALTER TABLE automation_runs ADD COLUMN result_consumed_at INTEGER;
UPDATE automation_runs SET result_consumed_at = monitor_evaluated_at;
UPDATE task_mappings SET rule = 'automation_finding' WHERE rule = 'monitor_finding';
UPDATE task_mappings SET rule = 'automation_unresolved' WHERE rule = 'monitor_active';
