-- Keep existing answer-to-edge mappings while giving each answer a stable id.
UPDATE workflows SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(CASE
        WHEN json_extract(node.value, '$.body.kind') = 'human_review' THEN
            json_set(node.value, '$.body.choices', json((
                SELECT json_group_array(json_object('id', 'choice-' || choice.key, 'label', choice.value))
                FROM json_each(node.value, '$.body.choices') AS choice
            )))
        ELSE node.value
    END))
    FROM json_each(workflows.definition_json, '$.nodes') AS node
)));
