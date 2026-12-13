-- Inline saved prompt contracts without changing historical run snapshots.
UPDATE automations SET definition_json = json_set(definition_json,
 '$.prompt', json((SELECT json_object('context', NULLIF(json_extract(automations.definition_json, '$.instructions'), ''), 'plainText', json(CASE WHEN json_extract(definition_json, '$.plainText') THEN 'true' ELSE 'false' END), 'parameters', json(json_extract(definition_json, '$.parameters')), 'resultSchema', json(json_extract(definition_json, '$.resultSchema'))) FROM task_definitions WHERE id = json_extract(automations.definition_json, '$.taskDefinitionId'))),
 '$.instructions', (SELECT json_extract(definition_json, '$.template') FROM task_definitions WHERE id = json_extract(automations.definition_json, '$.taskDefinitionId')),
 '$.executionPolicy', json(COALESCE((SELECT json_extract(definition_json, '$.executionPolicy') FROM task_definitions WHERE id = json_extract(automations.definition_json, '$.taskDefinitionId')), '{"kind":"ordinary"}')),
 '$.taskDefinitionId', NULL)
 WHERE json_extract(definition_json, '$.taskDefinitionId') IS NOT NULL;
UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
 SELECT json_group_array(json(CASE WHEN json_extract(node.value, '$.body.taskDefinitionId') IS NOT NULL THEN
 json_set(node.value, '$.body.prompt', json_object('plainText', json(CASE WHEN json_extract(task.definition_json, '$.plainText') THEN 'true' ELSE 'false' END), 'parameters', json(json_extract(task.definition_json, '$.parameters')), 'resultSchema', NULL),
 '$.body.instructions', json_extract(task.definition_json, '$.template'),
 '$.body.executionPolicy', json(COALESCE(json_extract(task.definition_json, '$.executionPolicy'), '{"kind":"ordinary"}')),
 '$.body.resultSchema', COALESCE(json_extract(node.value, '$.body.resultSchema'), json_extract(task.definition_json, '$.resultSchema') || ''),
 '$.body.taskDefinitionId', NULL) ELSE node.value END))
 FROM json_each(workflows.definition_json, '$.nodes') node
 LEFT JOIN task_definitions task ON task.id = json_extract(node.value, '$.body.taskDefinitionId')
)));
UPDATE workflow_defaults SET definition_json = json_set(definition_json, '$.nodes', json((
 SELECT json_group_array(json(CASE WHEN json_extract(node.value, '$.body.taskDefinitionId') IS NOT NULL THEN
 json_set(node.value, '$.body.prompt', json_object('plainText', json(CASE WHEN json_extract(task.definition_json, '$.plainText') THEN 'true' ELSE 'false' END), 'parameters', json(json_extract(task.definition_json, '$.parameters')), 'resultSchema', NULL),
 '$.body.instructions', json_extract(task.definition_json, '$.template'),
 '$.body.executionPolicy', json(COALESCE(json_extract(task.definition_json, '$.executionPolicy'), '{"kind":"ordinary"}')),
 '$.body.resultSchema', COALESCE(json_extract(node.value, '$.body.resultSchema'), json_extract(task.definition_json, '$.resultSchema') || ''),
 '$.body.taskDefinitionId', NULL) ELSE node.value END))
 FROM json_each(workflow_defaults.definition_json, '$.nodes') node
 LEFT JOIN task_definitions task ON task.id = json_extract(node.value, '$.body.taskDefinitionId')
)));
