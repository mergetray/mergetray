-- Next Up follows the stream's lifecycle. Default buttons are named for
-- the step they take. Names a person changed stay as they left them; restore
-- graphs take the new names. A saved graph may list its nodes in any order,
-- so nodes are found by kind, not position.
WITH renames(id, before, after) AS (VALUES
    ('00000000-0000-7001-8000-000000000011', 'Review locally', 'Agent review'),
    ('00000000-0000-7001-8000-000000000006', 'Address review', 'Address comments'),
    ('00000000-0000-7001-8000-000000000016', 'Address local comments', 'Address comments'))
UPDATE workflows SET definition_json = json_set(definition_json,
    '$.name', (SELECT after FROM renames WHERE renames.id = workflows.id))
WHERE id IN (SELECT id FROM renames)
    AND json_extract(definition_json, '$.name') = (SELECT before FROM renames WHERE renames.id = workflows.id);
WITH renames(id, before, after) AS (VALUES
    ('00000000-0000-7001-8000-000000000011', 'Review locally', 'Agent review'),
    ('00000000-0000-7001-8000-000000000006', 'Address review', 'Address comments'),
    ('00000000-0000-7001-8000-000000000016', 'Address local comments', 'Address comments'))
UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(CASE
        WHEN json_extract(n.value, '$.body.kind') = 'agent_task'
            AND json_extract(n.value, '$.label') = renames.before
        THEN json_set(n.value, '$.label', renames.after) ELSE n.value END))
    FROM json_each(definition_json, '$.nodes') n, renames WHERE renames.id = workflows.id)))
WHERE id IN (SELECT id FROM renames);
WITH renames(id, after) AS (VALUES
    ('00000000-0000-7001-8000-000000000011', 'Agent review'),
    ('00000000-0000-7001-8000-000000000006', 'Address comments'),
    ('00000000-0000-7001-8000-000000000016', 'Address comments'))
UPDATE workflow_defaults SET definition_json = json_set(definition_json,
    '$.name', (SELECT after FROM renames WHERE renames.id = workflow_defaults.workflow_id),
    '$.nodes', json((
        SELECT json_group_array(json(CASE WHEN json_extract(n.value, '$.body.kind') = 'agent_task'
            THEN json_set(n.value, '$.label', renames.after) ELSE n.value END))
        FROM json_each(definition_json, '$.nodes') n, renames
        WHERE renames.id = workflow_defaults.workflow_id)))
WHERE workflow_id IN (SELECT id FROM renames);

-- Re-review buttons: copies of the review they follow, keeping its prompt
-- edits and lifecycle, so editing either button leaves the other alone. The
-- copy's trigger answers the re-review rule and its task says Re-review.
CREATE TEMP TABLE next_up_copies(id TEXT PRIMARY KEY, source TEXT NOT NULL, rule TEXT NOT NULL);
INSERT INTO next_up_copies VALUES
    ('00000000-0000-7001-8000-000000000018', '00000000-0000-7001-8000-000000000011', 'local_re_review_available'),
    ('00000000-0000-7001-8000-000000000019', '00000000-0000-7001-8000-000000000017', 'pr_agent_re_review_needed');
INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
SELECT c.id, json_set(w.definition_json, '$.id', c.id, '$.name', 'Re-review', '$.nodes', json((
        SELECT json_group_array(json(CASE json_extract(n.value, '$.body.kind')
            WHEN 'trigger' THEN json_set(n.value, '$.body.source.rule', c.rule)
            WHEN 'agent_task' THEN json_set(n.value, '$.label', 'Re-review')
            ELSE n.value END))
        FROM json_each(w.definition_json, '$.nodes') n))),
    1, w.state, 0, 0
FROM next_up_copies c JOIN workflows w ON w.id = c.source;
INSERT INTO workflow_defaults (workflow_id, definition_json)
SELECT c.id, json_set(d.definition_json, '$.id', c.id, '$.name', 'Re-review', '$.nodes', json((
        SELECT json_group_array(json(CASE json_extract(n.value, '$.body.kind')
            WHEN 'trigger' THEN json_set(n.value, '$.body.source.rule', c.rule)
            WHEN 'agent_task' THEN json_set(n.value, '$.label', 'Re-review')
            ELSE n.value END))
        FROM json_each(d.definition_json, '$.nodes') n)))
FROM next_up_copies c JOIN workflow_defaults d ON d.workflow_id = c.source;
DROP TABLE next_up_copies;

-- The Claude /code-review buttons on a pull request awaiting or lacking
-- reviewers repeated Agent review after the agent had reviewed the head.
-- Untouched copies retire; Restore default brings one back.
UPDATE workflows SET state = 'archived',
    state_reason = 'Replaced by Agent review and Re-review on your pull request.'
WHERE id IN ('00000000-0000-7001-8000-000000000008', '00000000-0000-7001-8000-000000000009')
    AND state = 'enabled'
    AND json(definition_json) = (SELECT json(definition_json) FROM workflow_defaults
        WHERE workflow_defaults.workflow_id = workflows.id);
