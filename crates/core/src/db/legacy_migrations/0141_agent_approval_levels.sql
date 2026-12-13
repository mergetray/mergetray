ALTER TABLE settings ADD COLUMN approval_levels TEXT NOT NULL DEFAULT '[]';

-- Preserve any workflow-level approval overrides already saved on shared steps
-- before shared nodes could carry their own approval level.
UPDATE workflows
SET definition_json = json_set(
    definition_json,
    '$.nodes',
    json((
        SELECT COALESCE(json_group_array(
            CASE
                WHEN json_extract(n.value, '$.shared') IS NOT NULL
                 AND json_extract(n.value, '$.body.approvalLevel') IS NOT NULL
                 AND NOT EXISTS (
                     SELECT 1 FROM json_each(n.value, '$.shared.overrides') o
                     WHERE o.value = 'approval'
                 )
                THEN json_set(
                    n.value,
                    '$.shared.overrides',
                    json_insert(
                        COALESCE(json_extract(n.value, '$.shared.overrides'), json('[]')),
                        '$[#]',
                        'approval'
                    )
                )
                ELSE json(n.value)
            END
        ), json('[]'))
        FROM json_each(workflows.definition_json, '$.nodes') n
    ))
)
WHERE EXISTS (
    SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n
    WHERE json_extract(n.value, '$.shared') IS NOT NULL
      AND json_extract(n.value, '$.body.approvalLevel') IS NOT NULL
);
