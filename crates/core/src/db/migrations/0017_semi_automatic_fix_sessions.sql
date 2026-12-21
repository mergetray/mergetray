-- Edits advance the revision. Active runs and queued switches pin their own copies.
CREATE TEMP TABLE semi_fix_sessions AS
WITH definitions(kind, owner, revision, definition) AS (
    SELECT 'workflow', id, revision, definition_json FROM workflows
    UNION ALL SELECT 'approval', workflow_id, revision, definition_json FROM workflow_approvals
    UNION ALL SELECT 'run', id, run_json ->> '$.revision', run_json -> '$.definition'
        FROM stream_runs WHERE active = 1
    UNION ALL SELECT 'switch', id, run_json ->> '$.switchTo.revision', run_json -> '$.switchTo.definition'
        FROM stream_runs WHERE active = 1
)
SELECT kind, owner, json_set(definition,
    fix.fullkey || '.body.sessionFrom', 'build',
    pr.fullkey || '.body.sessionFrom', 'build'
) AS updated
FROM definitions, json_each(definition, '$.nodes') fix, json_each(definition, '$.nodes') pr
WHERE revision = 1 AND definition ->> '$.id' = '00000000-0000-7002-8000-000000000002'
    AND fix.value ->> '$.id' = 'fix'
    AND fix.value ->> '$.body.sessionFrom' = 'fix'
    AND pr.value ->> '$.id' = 'pr-fix'
    AND pr.value ->> '$.body.sessionFrom' = 'pr-fix';

UPDATE workflows SET definition_json = updated
FROM semi_fix_sessions WHERE kind = 'workflow' AND id = owner;

UPDATE workflow_approvals SET definition_json = updated
FROM semi_fix_sessions WHERE kind = 'approval' AND workflow_id = owner;

UPDATE stream_runs SET run_json = json_set(run_json, '$.definition', json(updated))
FROM semi_fix_sessions WHERE kind = 'run' AND id = owner;

UPDATE stream_runs SET run_json = json_set(run_json, '$.switchTo.definition', json(updated))
FROM semi_fix_sessions WHERE kind = 'switch' AND id = owner;

DROP TABLE semi_fix_sessions;
