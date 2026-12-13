-- "Get an agent review" on your pull request: the default local review,
-- whose finished result is posted to the pull request. A copy of its default
-- graph, so editing either button leaves the other alone.
INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
SELECT '00000000-0000-7001-8000-000000000017',
    json_set(definition_json,
        '$.id', '00000000-0000-7001-8000-000000000017',
        '$.name', 'Agent review',
        '$.nodes[0].body.source.rule', 'pr_agent_review_needed',
        '$.nodes[1].label', 'Agent review'),
    1, 'enabled', 0, 0
FROM workflow_defaults WHERE workflow_id = '00000000-0000-7001-8000-000000000011';
INSERT INTO workflow_defaults SELECT id, definition_json FROM workflows
WHERE id = '00000000-0000-7001-8000-000000000017';
