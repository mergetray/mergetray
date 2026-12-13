-- Correct already-seeded defaults without replacing edited graphs or task definitions.
CREATE TEMP TABLE default_workflow_preferences AS
SELECT 'saved' AS kind, w.id AS workflow_id, w.definition_json, d.definition_json AS original_json
FROM workflows w JOIN workflow_defaults d ON d.workflow_id = w.id
UNION ALL
SELECT 'default', workflow_id, definition_json, definition_json FROM workflow_defaults;

UPDATE default_workflow_preferences SET definition_json = json_set(definition_json,
    '$.failurePolicy', 'keep_enabled', '$.memoryEnabled', json('false'),
    '$.nodes', json((SELECT json_group_array(json(CASE
        WHEN json_extract(node.value, '$.id') = 'task' AND json_extract(node.value, '$.body.kind') = 'agent_task' THEN
            json_set(node.value,
                '$.body.provider', CASE
                    WHEN json_extract(node.value, '$.body.provider') = 'codex'
                        AND json_extract(original_json, '$.nodes[1].body.provider') = 'codex' THEN NULL
                    ELSE json_extract(node.value, '$.body.provider') END,
                '$.body.continueSession', json(CASE
                    WHEN workflow_id != '00000000-0000-7001-8000-000000000015'
                        AND json_extract(node.value, '$.body.purpose') IS NOT NULL
                        AND json_extract(node.value, '$.body.continueSession') IS json_extract(original_json, '$.nodes[1].body.continueSession') THEN 'null'
                    WHEN json_extract(node.value, '$.body.continueSession') = 1 THEN 'true'
                    WHEN json_extract(node.value, '$.body.continueSession') = 0 THEN 'false'
                    ELSE 'null' END))
        ELSE node.value END)) FROM json_each(definition_json, '$.nodes') node)));

UPDATE workflows SET definition_json = (SELECT definition_json FROM default_workflow_preferences p
    WHERE p.workflow_id = workflows.id AND p.kind = 'saved')
WHERE id IN (SELECT workflow_id FROM workflow_defaults);
UPDATE workflow_defaults SET definition_json = (SELECT definition_json FROM default_workflow_preferences p
    WHERE p.workflow_id = workflow_defaults.workflow_id AND p.kind = 'default');
DROP TABLE default_workflow_preferences;
