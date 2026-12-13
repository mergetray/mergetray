-- Only live definitions change. Immutable runs, sessions and action history keep their snapshots.
CREATE TABLE automation_tasks (
    automation_id TEXT PRIMARY KEY REFERENCES automations(id),
    task_id TEXT NOT NULL REFERENCES task_definitions(id)
);
INSERT INTO task_definitions (id, definition_json)
SELECT id, json_object('id', id, 'revision', 1,
    'name', json_extract(definition_json, '$.name'),
    'template', json_extract(definition_json, '$.instructions'),
    'plainText', json('true'), 'parameters', json('[]'), 'resultSchema', NULL,
    'executionPolicy', json(coalesce(json_extract(definition_json, '$.executionPolicy'), '{"kind":"ordinary"}')))
FROM automations
WHERE json_extract(definition_json, '$.taskDefinitionId') IS NULL
    AND json_extract(definition_json, '$.directAction') IS NULL;
INSERT INTO automation_tasks SELECT id, id FROM automations
WHERE json_extract(definition_json, '$.taskDefinitionId') IS NULL
    AND json_extract(definition_json, '$.directAction') IS NULL;
UPDATE automations SET definition_json = json_set(definition_json, '$.taskDefinitionId', id, '$.instructions', ''), revision = revision + 1
WHERE id IN (SELECT automation_id FROM automation_tasks);

CREATE TABLE automation_requests (
    request_id TEXT PRIMARY KEY,
    automation_id TEXT NOT NULL REFERENCES automations(id)
);
-- The last consumed condition version, independent of temporary execution guards.
CREATE TABLE automation_conditions (
    automation_id TEXT NOT NULL REFERENCES automations(id),
    stream_id TEXT NOT NULL REFERENCES streams(id),
    fingerprint TEXT,
    PRIMARY KEY (automation_id, stream_id)
);

ALTER TABLE automation_runs ADD COLUMN condition_key TEXT;

-- Conditions retain their source event but deduplicate by consumed PR facts.
DROP INDEX automation_runs_event;
CREATE UNIQUE INDEX automation_runs_event ON automation_runs (automation_id, event_id)
    WHERE run_trigger = 'event' AND condition_key IS NULL;
