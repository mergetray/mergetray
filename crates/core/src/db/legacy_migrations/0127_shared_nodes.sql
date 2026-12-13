-- Nodes that several workflows can use. Each step that uses one is linked to it.
CREATE TABLE shared_nodes (
    id TEXT PRIMARY KEY NOT NULL,
    revision INTEGER NOT NULL,
    settings_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

-- The agent steps in the workflows that came with MergeTray, as people have
-- them now. Ones with exactly the same settings share a node. When each one's
-- button shows, and whether it's on, stays with its workflow.
CREATE TEMP TABLE placed_agents AS
SELECT w.id AS workflow_id, CAST(n.key AS INTEGER) AS position, w.created_at AS created_at,
    json_object(
        'name', json_extract(n.value, '$.label'),
        'purpose', json_extract(n.value, '$.body.purpose'),
        'provider', json_extract(n.value, '$.body.provider'),
        'model', json_extract(n.value, '$.body.model'),
        'effort', json_extract(n.value, '$.body.effort'),
        'instructions', json_extract(n.value, '$.body.instructions'),
        'prompt', json(coalesce(n.value -> '$.body.prompt', 'null')),
        'taskDefinitionId', json_extract(n.value, '$.body.taskDefinitionId'),
        'executionPolicy', json(n.value -> '$.body.executionPolicy'),
        'resultSchema', json_extract(n.value, '$.body.resultSchema'),
        'outputs', json(coalesce(n.value -> '$.body.outputs', '[]'))
    ) AS settings
FROM workflows w
JOIN workflow_defaults d ON d.workflow_id = w.id, json_each(w.definition_json, '$.nodes') n
WHERE json_extract(n.value, '$.body.kind') = 'agent_task';

INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at)
SELECT printf('00000000-0000-7003-8000-%012d', row_number() OVER (
        ORDER BY min(created_at), min(workflow_id || printf('%06d', position)))),
    1, settings, min(created_at), min(created_at)
FROM placed_agents GROUP BY settings;

UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(value)) FROM (
        SELECT CASE WHEN s.id IS NULL THEN n.value ELSE json_set(n.value, '$.shared',
            json_object('nodeId', s.id, 'revision', 1, 'overrides', json_array())) END AS value
        FROM json_each(workflows.definition_json, '$.nodes') n
        LEFT JOIN placed_agents p ON p.workflow_id = workflows.id AND p.position = n.key
        LEFT JOIN shared_nodes s ON s.settings_json = p.settings
        ORDER BY CAST(n.key AS INTEGER)
    )
)))
WHERE id IN (SELECT workflow_id FROM placed_agents);

DROP TABLE placed_agents;
