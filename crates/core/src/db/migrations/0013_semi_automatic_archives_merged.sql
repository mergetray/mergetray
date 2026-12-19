-- Semi-automatic archives its stream when the pull request merges: its
-- shipped Merged end step now marks the stream Done. Only the shipped step is
-- changed (id `merged`, a succeeded End that doesn't resolve the stream), in
-- the saved workflow, its approved copy, active runs on open streams, and a
-- switch to it that an active run has queued.

UPDATE workflows
SET definition_json = json_set(
        definition_json,
        '$.nodes[' || (
            SELECT n.key FROM json_each(workflows.definition_json, '$.nodes') n
            WHERE json_extract(n.value, '$.id') = 'merged'
                AND json_extract(n.value, '$.body.kind') = 'end'
                AND json_extract(n.value, '$.body.outcome') = 'succeeded'
                AND json_extract(n.value, '$.body.resolveStream') = 0
        ) || '].body.resolveStream',
        json('true')
    )
WHERE id = '00000000-0000-7002-8000-000000000002'
    AND EXISTS (
        SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n
        WHERE json_extract(n.value, '$.id') = 'merged'
            AND json_extract(n.value, '$.body.kind') = 'end'
            AND json_extract(n.value, '$.body.outcome') = 'succeeded'
            AND json_extract(n.value, '$.body.resolveStream') = 0
    );

UPDATE workflow_approvals
SET definition_json = json_set(
        definition_json,
        '$.nodes[' || (
            SELECT n.key FROM json_each(workflow_approvals.definition_json, '$.nodes') n
            WHERE json_extract(n.value, '$.id') = 'merged'
                AND json_extract(n.value, '$.body.kind') = 'end'
                AND json_extract(n.value, '$.body.outcome') = 'succeeded'
                AND json_extract(n.value, '$.body.resolveStream') = 0
        ) || '].body.resolveStream',
        json('true')
    )
WHERE workflow_id = '00000000-0000-7002-8000-000000000002'
    AND EXISTS (
        SELECT 1 FROM json_each(workflow_approvals.definition_json, '$.nodes') n
        WHERE json_extract(n.value, '$.id') = 'merged'
            AND json_extract(n.value, '$.body.kind') = 'end'
            AND json_extract(n.value, '$.body.outcome') = 'succeeded'
            AND json_extract(n.value, '$.body.resolveStream') = 0
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.definition.nodes[' || (
            SELECT n.key FROM json_each(stream_runs.run_json, '$.definition.nodes') n
            WHERE json_extract(n.value, '$.id') = 'merged'
                AND json_extract(n.value, '$.body.kind') = 'end'
                AND json_extract(n.value, '$.body.outcome') = 'succeeded'
                AND json_extract(n.value, '$.body.resolveStream') = 0
        ) || '].body.resolveStream',
        json('true')
    )
WHERE active = 1
    AND workflow_id = '00000000-0000-7002-8000-000000000002'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.definition.nodes') n
        WHERE json_extract(n.value, '$.id') = 'merged'
            AND json_extract(n.value, '$.body.kind') = 'end'
            AND json_extract(n.value, '$.body.outcome') = 'succeeded'
            AND json_extract(n.value, '$.body.resolveStream') = 0
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.switchTo.definition.nodes[' || (
            SELECT n.key FROM json_each(stream_runs.run_json, '$.switchTo.definition.nodes') n
            WHERE json_extract(n.value, '$.id') = 'merged'
                AND json_extract(n.value, '$.body.kind') = 'end'
                AND json_extract(n.value, '$.body.outcome') = 'succeeded'
                AND json_extract(n.value, '$.body.resolveStream') = 0
        ) || '].body.resolveStream',
        json('true')
    )
WHERE active = 1
    AND json_extract(run_json, '$.switchTo.definition.id') = '00000000-0000-7002-8000-000000000002'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.switchTo.definition.nodes') n
        WHERE json_extract(n.value, '$.id') = 'merged'
            AND json_extract(n.value, '$.body.kind') = 'end'
            AND json_extract(n.value, '$.body.outcome') = 'succeeded'
            AND json_extract(n.value, '$.body.resolveStream') = 0
    );
