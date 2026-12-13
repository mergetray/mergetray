-- Keep existing bounded work's exact expiry. Draft copies get a duration
-- without starting their clock; historical run and action snapshots stay intact.
UPDATE automations
SET progress_json = json_set(progress_json, '$.startedAt',
        CASE WHEN state <> 'draft' OR EXISTS (
            SELECT 1 FROM automation_runs WHERE automation_id = automations.id
        ) THEN created_at ELSE NULL END),
    definition_json = json_remove(json_set(definition_json, '$.deadlineAfterMillis',
        MAX(1, json_extract(definition_json, '$.deadline') - created_at)), '$.deadline')
WHERE json_type(definition_json, '$.deadline') = 'integer';

-- Previously indefinite work uses its earliest available enable/admission time.
UPDATE automations
SET progress_json = json_set(progress_json, '$.startedAt', (
    SELECT MIN(started_at) FROM (
        SELECT enabled_at AS started_at
        UNION ALL SELECT queued_at FROM automation_runs WHERE automation_id = automations.id
    )
))
WHERE json_extract(progress_json, '$.startedAt') IS NULL;
