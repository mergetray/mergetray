-- A model or effort belongs to one agent. Steps left on the default agent ran
-- on Codex until 0116 made the default a setting, so pin the agent their model
-- was chosen for: Claude Code aliases and ids, Pi's provider/id, else Codex.
-- Continuations too: they can reuse or start a session of the default agent.
UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(
        json(CASE WHEN json_extract(node.value, '$.body.kind') = 'agent_task'
                  AND json_extract(node.value, '$.body.provider') IS NULL
                  AND (json_extract(node.value, '$.body.model') IS NOT NULL
                       OR json_extract(node.value, '$.body.effort') IS NOT NULL)
             THEN json_set(node.value, '$.body.provider',
                  CASE WHEN json_extract(node.value, '$.body.model') IN ('fable', 'opus', 'sonnet', 'haiku')
                            OR json_extract(node.value, '$.body.model') LIKE 'claude-%' THEN 'claude_code'
                       WHEN json_extract(node.value, '$.body.model') LIKE '%/%' THEN 'pi'
                       ELSE 'codex' END)
             ELSE node.value END)
        ORDER BY node.key)
    FROM json_each(workflows.definition_json, '$.nodes') node)))
WHERE EXISTS (
    SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') node
    WHERE json_extract(node.value, '$.body.kind') = 'agent_task'
      AND json_extract(node.value, '$.body.provider') IS NULL
      AND (json_extract(node.value, '$.body.model') IS NOT NULL
           OR json_extract(node.value, '$.body.effort') IS NOT NULL));
