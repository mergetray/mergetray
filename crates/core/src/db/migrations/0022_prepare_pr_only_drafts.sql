-- Prepare PR only drafts: it no longer runs checks, edits files, or commits.
-- Bump the shipped Prepare PR shared
-- node to a new revision with the new instructions (only while it still has
-- the text 0018 seeded), then sync steps and State -> Action entries linked to
-- it that still carry the old text in saved workflows, their approved copies,
-- active runs, and queued switches.

CREATE TEMP TABLE prepare_pr_text (
    old TEXT NOT NULL,
    new TEXT NOT NULL
);

INSERT INTO prepare_pr_text (old, new) VALUES (
    'Prepare this branch to open a pull request. Follow the repository''s instructions (such as AGENTS.md or CLAUDE.md): run any required checks, update generated files or documentation if required, and fix any issues that come up. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Don''t push or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue).',
    'Draft a pull request for this branch. Inspect the changes against the base branch (including uncommitted changes) and read the repository''s pull request template if one exists. Only draft: don''t run checks, builds, or tests, don''t edit files, and don''t commit, merge, rebase, push, or open the pull request on GitHub. Return a JSON object with `title` (plain pull request title, no quotes or formatting) and `body` (Markdown pull request description following the repository''s template, or ## Summary, ## Changes, and ## Testing if there is no template; don''t add a line that closes an issue). List only testing you have evidence was done, and leave checklist items you can''t confirm unchecked.'
);

UPDATE shared_nodes
SET settings_json = json_set(settings_json, '$.instructions', (SELECT new FROM prepare_pr_text)),
    revision = revision + 1
WHERE id = '00000000-0000-7003-8000-000000000012'
    AND json_extract(settings_json, '$.instructions') = (SELECT old FROM prepare_pr_text);

-- One row only when the shared node has the new text; every sync below joins
-- it, so linked steps stay as they are when the node wasn't bumped.
CREATE TEMP TABLE prepare_pr_sync AS
SELECT t.old AS old, t.new AS new, s.revision AS revision
FROM prepare_pr_text t
JOIN shared_nodes s
    ON s.id = '00000000-0000-7003-8000-000000000012'
    AND json_extract(s.settings_json, '$.instructions') = t.new;

-- Linked Flow steps.
UPDATE workflows
SET definition_json = json_set(
        definition_json,
        '$.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(n.value, '$.body.instructions') = p.old
                    THEN json_set(n.value, '$.body.instructions', p.new, '$.shared.revision', p.revision)
                    ELSE n.value
                END AS val
                FROM json_each(workflows.definition_json, '$.nodes') n, prepare_pr_sync p
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE json_type(definition_json, '$.nodes') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n, prepare_pr_sync p
        WHERE json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(n.value, '$.body.instructions') = p.old
    );

UPDATE workflow_approvals
SET definition_json = json_set(
        definition_json,
        '$.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(n.value, '$.body.instructions') = p.old
                    THEN json_set(n.value, '$.body.instructions', p.new, '$.shared.revision', p.revision)
                    ELSE n.value
                END AS val
                FROM json_each(workflow_approvals.definition_json, '$.nodes') n, prepare_pr_sync p
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE json_type(definition_json, '$.nodes') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(workflow_approvals.definition_json, '$.nodes') n, prepare_pr_sync p
        WHERE json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(n.value, '$.body.instructions') = p.old
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.definition.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(n.value, '$.body.instructions') = p.old
                    THEN json_set(n.value, '$.body.instructions', p.new, '$.shared.revision', p.revision)
                    ELSE n.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.definition.nodes') n, prepare_pr_sync p
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.definition.nodes') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.definition.nodes') n, prepare_pr_sync p
        WHERE json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(n.value, '$.body.instructions') = p.old
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.switchTo.definition.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(n.value, '$.body.instructions') = p.old
                    THEN json_set(n.value, '$.body.instructions', p.new, '$.shared.revision', p.revision)
                    ELSE n.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.switchTo.definition.nodes') n, prepare_pr_sync p
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.switchTo.definition.nodes') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.switchTo.definition.nodes') n, prepare_pr_sync p
        WHERE json_extract(n.value, '$.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(n.value, '$.body.instructions') = p.old
    );

-- Linked State -> Action entries.
UPDATE workflows
SET definition_json = json_set(
        definition_json,
        '$.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(sa.value, '$.node.body.instructions') = p.old
                    THEN json_set(sa.value, '$.node.body.instructions', p.new, '$.node.shared.revision', p.revision)
                    ELSE sa.value
                END AS val
                FROM json_each(workflows.definition_json, '$.attached.stateActions') sa, prepare_pr_sync p
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE json_type(definition_json, '$.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(workflows.definition_json, '$.attached.stateActions') sa, prepare_pr_sync p
        WHERE json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(sa.value, '$.node.body.instructions') = p.old
    );

UPDATE workflow_approvals
SET definition_json = json_set(
        definition_json,
        '$.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(sa.value, '$.node.body.instructions') = p.old
                    THEN json_set(sa.value, '$.node.body.instructions', p.new, '$.node.shared.revision', p.revision)
                    ELSE sa.value
                END AS val
                FROM json_each(workflow_approvals.definition_json, '$.attached.stateActions') sa, prepare_pr_sync p
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE json_type(definition_json, '$.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(workflow_approvals.definition_json, '$.attached.stateActions') sa, prepare_pr_sync p
        WHERE json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(sa.value, '$.node.body.instructions') = p.old
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.definition.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(sa.value, '$.node.body.instructions') = p.old
                    THEN json_set(sa.value, '$.node.body.instructions', p.new, '$.node.shared.revision', p.revision)
                    ELSE sa.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.definition.attached.stateActions') sa, prepare_pr_sync p
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.definition.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.definition.attached.stateActions') sa, prepare_pr_sync p
        WHERE json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(sa.value, '$.node.body.instructions') = p.old
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.switchTo.definition.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
                        AND json_extract(sa.value, '$.node.body.instructions') = p.old
                    THEN json_set(sa.value, '$.node.body.instructions', p.new, '$.node.shared.revision', p.revision)
                    ELSE sa.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.switchTo.definition.attached.stateActions') sa, prepare_pr_sync p
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.switchTo.definition.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.switchTo.definition.attached.stateActions') sa, prepare_pr_sync p
        WHERE json_extract(sa.value, '$.node.shared.nodeId') = '00000000-0000-7003-8000-000000000012'
            AND json_extract(sa.value, '$.node.body.instructions') = p.old
    );

DROP TABLE prepare_pr_sync;
DROP TABLE prepare_pr_text;
