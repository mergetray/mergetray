-- Give Manual and Semi-automatic deterministic step session defaults without
-- overwriting workflows a person has already edited.
CREATE TEMP TABLE step_session_defaults (
    workflow_id TEXT NOT NULL,
    step_id TEXT NOT NULL,
    session_from TEXT NOT NULL
);

INSERT INTO step_session_defaults (workflow_id, step_id, session_from) VALUES
    ('00000000-0000-7002-8000-000000000001', 'review', 'review'),
    ('00000000-0000-7002-8000-000000000001', 'fix', 'build'),
    ('00000000-0000-7002-8000-000000000001', 'pr-review', 'pr-review'),
    ('00000000-0000-7002-8000-000000000001', 'pr-fix', 'address'),
    ('00000000-0000-7002-8000-000000000002', 'review', 'review'),
    ('00000000-0000-7002-8000-000000000002', 'fix', 'fix'),
    ('00000000-0000-7002-8000-000000000002', 'pr-review', 'pr-review'),
    ('00000000-0000-7002-8000-000000000002', 'pr-fix', 'pr-fix');

UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(value)) FROM (
        SELECT CASE
            WHEN d.session_from IS NULL THEN n.value
            ELSE json_set(n.value, '$.body.sessionFrom', d.session_from)
        END AS value
        FROM json_each(workflows.definition_json, '$.nodes') n
        LEFT JOIN step_session_defaults d
            ON d.workflow_id = workflows.id
            AND d.step_id = json_extract(n.value, '$.id')
        ORDER BY CAST(n.key AS INTEGER)
    )
)))
WHERE id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002')
    AND revision = 1;

UPDATE workflow_approvals SET definition_json = (
    SELECT definition_json FROM workflows WHERE id = workflow_approvals.workflow_id
)
WHERE workflow_id IN (
    SELECT id FROM workflows
    WHERE id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002')
        AND revision = 1
        AND revision = workflow_approvals.revision
);

DROP TABLE step_session_defaults;
