-- Manual and Semi-automatic use shared nodes for their agent steps. A step
-- only links to a node whose settings are exactly what MergeTray ships, so
-- an automatic step never starts using a prompt nobody turned on. If there
-- isn't one, the shipped settings become their own node.
CREATE TEMP TABLE shipped_agents AS
SELECT placed.step, placed.fallback_id, w.created_at AS created_at,
    json_object(
        'name', placed.name,
        'purpose', json_extract(n.value, '$.body.purpose'),
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', replace(replace(json_extract(n.value, '$.body.instructions'),
            'Use mark_reviewed to report the files you actually inspected. Call complete_review only after finishing the review, even if there are no findings.',
            'Use report_review_coverage to report the files you actually inspected. Set complete to true only after finishing the review, even if there are no findings.'),
            'Answer questions with reply_to_review_comment and leave them open.',
            'Answer questions with update_review_comment using commentId and reply only. Leave them open.'),
        'prompt', json(placed.prompt),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    ) AS settings
FROM (
    SELECT 'review' AS step, 'Agent review' AS name,
        '00000000-0000-7004-8000-000000000001' AS fallback_id,
        '{"plainText":false,"parameters":[],"resultSchema":null}' AS prompt
    UNION ALL SELECT 'fix', 'Address comments', '00000000-0000-7004-8000-000000000002',
        '{"plainText":false,"parameters":[],"resultSchema":null}'
    UNION ALL SELECT 'build', 'Build', '00000000-0000-7004-8000-000000000003', 'null'
    UNION ALL SELECT 'address', 'Address with an agent',
        '00000000-0000-7004-8000-000000000004', 'null'
) placed
JOIN workflows w ON w.id = '00000000-0000-7002-8000-000000000002',
    json_each(w.definition_json, '$.nodes') n
WHERE json_extract(n.value, '$.id') = placed.step;

INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at)
SELECT fallback_id, 1, settings, created_at, created_at FROM shipped_agents
WHERE settings NOT IN (SELECT settings_json FROM shared_nodes);

-- Several nodes can have the same settings. Each step links to one of them,
-- at that node's current revision.
CREATE TEMP TABLE linked_steps AS
SELECT a.step, s.id AS node_id, s.revision FROM shipped_agents a
JOIN shared_nodes s ON s.id = (
    SELECT min(id) FROM shared_nodes WHERE settings_json = a.settings
);
INSERT INTO linked_steps SELECT 'pr-' || step, node_id, revision FROM linked_steps
WHERE step IN ('review', 'fix');

UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(value)) FROM (
        SELECT CASE WHEN l.node_id IS NULL THEN n.value ELSE json_set(n.value, '$.shared',
            json_object('nodeId', l.node_id, 'revision', l.revision, 'overrides', json_array())) END AS value
        FROM json_each(workflows.definition_json, '$.nodes') n
        LEFT JOIN linked_steps l ON l.step = json_extract(n.value, '$.id')
        ORDER BY CAST(n.key AS INTEGER)
    )
)))
WHERE id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002');

UPDATE workflow_approvals SET definition_json = (
    SELECT definition_json FROM workflows WHERE id = workflow_approvals.workflow_id
)
WHERE workflow_id IN (
    SELECT id FROM workflows
    WHERE id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002')
        AND revision = workflow_approvals.revision
);

DROP TABLE linked_steps;
DROP TABLE shipped_agents;
