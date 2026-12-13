-- Restoring a default workflow uses a shared node with the shipped settings.
-- If every live copy was customized, give the shipped settings their own node.
CREATE TEMP TABLE default_agents AS
SELECT d.workflow_id, n.key AS position, w.created_at,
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
FROM workflow_defaults d
JOIN workflows w ON w.id = d.workflow_id, json_each(d.definition_json, '$.nodes') n
WHERE json_extract(n.value, '$.body.kind') = 'agent_task';

INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at)
SELECT printf('00000000-0000-7003-8001-%012d', row_number() OVER (ORDER BY settings)),
    1, settings, min(created_at), min(created_at)
FROM default_agents
WHERE settings NOT IN (SELECT settings_json FROM shared_nodes)
GROUP BY settings;

UPDATE workflow_defaults SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(value)) FROM (
        SELECT CASE WHEN s.id IS NULL THEN n.value ELSE json_set(n.value, '$.shared',
            json_object('nodeId', s.id, 'revision', s.revision, 'overrides', json_array())) END AS value
        FROM json_each(workflow_defaults.definition_json, '$.nodes') n
        LEFT JOIN default_agents a
            ON a.workflow_id = workflow_defaults.workflow_id AND a.position = n.key
        LEFT JOIN shared_nodes s ON s.settings_json = a.settings
        ORDER BY CAST(n.key AS INTEGER)
    )
)))
WHERE workflow_id IN (SELECT workflow_id FROM default_agents);

DROP TABLE default_agents;
