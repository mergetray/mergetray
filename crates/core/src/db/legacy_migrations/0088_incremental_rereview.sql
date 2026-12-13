ALTER TABLE code_reviews ADD COLUMN previous_review_id TEXT REFERENCES code_reviews(id);
ALTER TABLE code_reviews ADD COLUMN verified_comment_ids TEXT NOT NULL DEFAULT '[]';

-- Enable reviewer continuation only on untouched default task nodes.
-- Prompt edits, graph structure, provider choices and workflow lifecycle survive.
UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(CASE WHEN json_extract(n.value, '$.body.kind') = 'agent_task'
        AND json_extract(n.value, '$.body.purpose') = 'local_review'
        AND EXISTS (SELECT 1 FROM workflow_defaults d, json_each(d.definition_json, '$.nodes') original
            WHERE d.workflow_id = workflows.id AND json_extract(original.value, '$.id') = json_extract(n.value, '$.id')
            AND json(n.value) = json(original.value))
        THEN json_set(n.value, '$.body.continueSession', json('true')) ELSE n.value END))
    FROM json_each(definition_json, '$.nodes') n)))
WHERE id IN (SELECT workflow_id FROM workflow_defaults);
UPDATE workflow_defaults SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(CASE WHEN json_extract(n.value, '$.body.kind') = 'agent_task'
        AND json_extract(n.value, '$.body.purpose') = 'local_review'
        THEN json_set(n.value, '$.body.continueSession', json('true')) ELSE n.value END))
    FROM json_each(definition_json, '$.nodes') n)));
