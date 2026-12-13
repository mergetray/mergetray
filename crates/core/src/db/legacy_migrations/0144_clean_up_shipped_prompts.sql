-- Shorten and unify shipped workflow prompts, align PR fix actions with
-- uncommitted local review, fix Re-review PR, and prune unreferenced legacy
-- shared nodes left behind by earlier migrations.

CREATE TEMP TABLE cleaned_prompts (
    key TEXT PRIMARY KEY NOT NULL,
    instructions TEXT NOT NULL
);

INSERT INTO cleaned_prompts (key, instructions) VALUES
('build', 'Implement the stream''s intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.'),
('local_review', 'Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.'),
('address_comments', 'Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.'),
('conflicts', 'Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.'),
('address_review', 'Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.'),
('failing_checks', 'Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.'),
('merge_base', 'Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.'),
('rebase_branch', 'Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).'),
('review_pr', 'Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.'),
('rereview_pr', 'Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.');

-- Identify the shared nodes linked by the three shipped workflows (Manual,
-- Semi-automatic, and Teammate PR), plus their known shipped fallback IDs.
CREATE TEMP TABLE target_shared (
    node_id TEXT PRIMARY KEY NOT NULL,
    key TEXT NOT NULL
);

INSERT OR IGNORE INTO target_shared (node_id, key)
SELECT json_extract(n.value, '$.shared.nodeId'),
    CASE json_extract(n.value, '$.id')
        WHEN 'build' THEN 'build'
        WHEN 'review' THEN 'local_review'
        WHEN 'pr-review' THEN 'local_review'
        WHEN 'fix' THEN 'address_comments'
        WHEN 'pr-fix' THEN 'address_comments'
    END
FROM workflows w, json_each(w.definition_json, '$.nodes') n
WHERE w.id IN (
        '00000000-0000-7002-8000-000000000001',
        '00000000-0000-7002-8000-000000000002'
    )
    AND json_extract(n.value, '$.shared.nodeId') IS NOT NULL
    AND json_extract(n.value, '$.id') IN ('build', 'review', 'pr-review', 'fix', 'pr-fix');

INSERT OR IGNORE INTO target_shared (node_id, key)
SELECT json_extract(sa.value, '$.node.shared.nodeId'),
    CASE json_extract(sa.value, '$.id')
        WHEN 'pr-agent-review' THEN 'local_review'
        WHEN 'pr-conflicts' THEN 'conflicts'
        WHEN 'pr-failing-checks' THEN 'failing_checks'
        WHEN 'pr-changes-requested' THEN 'address_review'
        WHEN 'pr-review-comments' THEN 'address_review'
        WHEN 'pr-merge-base' THEN 'merge_base'
        WHEN 'pr-rebase-branch' THEN 'rebase_branch'
        WHEN 'review-requested' THEN 'review_pr'
        WHEN 'review-available' THEN 'review_pr'
        WHEN 'changed-since-review' THEN 'rereview_pr'
        WHEN 'rereview-available' THEN 'rereview_pr'
    END
FROM workflows w, json_each(w.definition_json, '$.attached.stateActions') sa
WHERE w.id IN (
        '00000000-0000-7002-8000-000000000001',
        '00000000-0000-7002-8000-000000000002',
        '00000000-0000-7002-8000-000000000003'
    )
    AND json_extract(sa.value, '$.node.shared.nodeId') IS NOT NULL
    AND json_extract(sa.value, '$.id') IN (
        'pr-agent-review', 'pr-conflicts', 'pr-failing-checks', 'pr-changes-requested',
        'pr-review-comments', 'pr-merge-base', 'pr-rebase-branch',
        'review-requested', 'review-available', 'changed-since-review', 'rereview-available'
    );

-- Fallback matching for shipped shared node IDs even if unlinked from shipped workflows.
INSERT OR IGNORE INTO target_shared (node_id, key)
SELECT s.id, f.key
FROM shared_nodes s
JOIN (
    SELECT '00000000-0000-7004-8000-000000000001' AS id, 'local_review' AS key
    UNION ALL SELECT '00000000-0000-7004-8000-000000000002', 'address_comments'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000003', 'build'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000010', 'conflicts'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000011', 'failing_checks'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000012', 'address_review'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000013', 'merge_base'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000014', 'rebase_branch'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000015', 'review_pr'
    UNION ALL SELECT '00000000-0000-7004-8000-000000000016', 'rereview_pr'
) f ON f.id = s.id;

-- 1. Update shared_nodes with the cleaned prompts and bump their revisions.
UPDATE shared_nodes
SET settings_json = json_set(
        settings_json,
        '$.instructions',
        (
            SELECT p.instructions
            FROM target_shared t
            JOIN cleaned_prompts p ON p.key = t.key
            WHERE t.node_id = shared_nodes.id
        )
    ),
    revision = revision + 1
WHERE id IN (SELECT node_id FROM target_shared);

-- 2. Sync linked Flow nodes and State -> Action nodes across all workflows.
UPDATE workflows
SET definition_json = json_set(
        definition_json,
        '$.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        n.value,
                        '$.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.shared.revision', s.revision
                    )
                    ELSE n.value
                END AS val
                FROM json_each(workflows.definition_json, '$.nodes') n
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(n.value, '$.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE EXISTS (
    SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n
    WHERE json_extract(n.value, '$.shared.nodeId') IN (SELECT node_id FROM target_shared)
);

UPDATE workflows
SET definition_json = json_set(
        definition_json,
        '$.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        sa.value,
                        '$.node.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.node.shared.revision', s.revision
                    )
                    ELSE sa.value
                END AS val
                FROM json_each(workflows.definition_json, '$.attached.stateActions') sa
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(sa.value, '$.node.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE json_type(definition_json, '$.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(workflows.definition_json, '$.attached.stateActions') sa
        WHERE json_extract(sa.value, '$.node.shared.nodeId') IN (SELECT node_id FROM target_shared)
    );

-- 3. Sync workflow_approvals for any linked shared node.
UPDATE workflow_approvals
SET definition_json = json_set(
        definition_json,
        '$.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        n.value,
                        '$.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.shared.revision', s.revision
                    )
                    ELSE n.value
                END AS val
                FROM json_each(workflow_approvals.definition_json, '$.nodes') n
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(n.value, '$.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE EXISTS (
    SELECT 1 FROM json_each(workflow_approvals.definition_json, '$.nodes') n
    WHERE json_extract(n.value, '$.shared.nodeId') IN (SELECT node_id FROM target_shared)
);

UPDATE workflow_approvals
SET definition_json = json_set(
        definition_json,
        '$.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        sa.value,
                        '$.node.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.node.shared.revision', s.revision
                    )
                    ELSE sa.value
                END AS val
                FROM json_each(workflow_approvals.definition_json, '$.attached.stateActions') sa
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(sa.value, '$.node.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE json_type(definition_json, '$.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(workflow_approvals.definition_json, '$.attached.stateActions') sa
        WHERE json_extract(sa.value, '$.node.shared.nodeId') IN (SELECT node_id FROM target_shared)
    );

-- 4. Sync active stream_runs so open streams use the updated prompts right away.
UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.definition.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        n.value,
                        '$.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.shared.revision', s.revision
                    )
                    ELSE n.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.definition.nodes') n
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(n.value, '$.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.definition.nodes') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.definition.nodes') n
        WHERE json_extract(n.value, '$.shared.nodeId') IN (SELECT node_id FROM target_shared)
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.definition.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        sa.value,
                        '$.node.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.node.shared.revision', s.revision
                    )
                    ELSE sa.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.definition.attached.stateActions') sa
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(sa.value, '$.node.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.definition.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.definition.attached.stateActions') sa
        WHERE json_extract(sa.value, '$.node.shared.nodeId') IN (SELECT node_id FROM target_shared)
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.switchTo.definition.nodes',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        n.value,
                        '$.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.shared.revision', s.revision
                    )
                    ELSE n.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.switchTo.definition.nodes') n
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(n.value, '$.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(n.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.switchTo.definition.nodes') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.switchTo.definition.nodes') n
        WHERE json_extract(n.value, '$.shared.nodeId') IN (SELECT node_id FROM target_shared)
    );

UPDATE stream_runs
SET run_json = json_set(
        run_json,
        '$.switchTo.definition.attached.stateActions',
        json((
            SELECT coalesce(json_group_array(json(val)), json_array())
            FROM (
                SELECT CASE
                    WHEN s.id IS NOT NULL THEN json_set(
                        sa.value,
                        '$.node.body.instructions', json_extract(s.settings_json, '$.instructions'),
                        '$.node.shared.revision', s.revision
                    )
                    ELSE sa.value
                END AS val
                FROM json_each(stream_runs.run_json, '$.switchTo.definition.attached.stateActions') sa
                LEFT JOIN shared_nodes s
                    ON s.id = json_extract(sa.value, '$.node.shared.nodeId')
                    AND s.id IN (SELECT node_id FROM target_shared)
                ORDER BY CAST(sa.key AS INTEGER)
            )
        ))
    )
WHERE active = 1
    AND json_type(run_json, '$.switchTo.definition.attached.stateActions') = 'array'
    AND EXISTS (
        SELECT 1 FROM json_each(stream_runs.run_json, '$.switchTo.definition.attached.stateActions') sa
        WHERE json_extract(sa.value, '$.node.shared.nodeId') IN (SELECT node_id FROM target_shared)
    );

-- 5. Keep legacy task_definitions in sync for fallback callers.
UPDATE task_definitions
SET definition_json = json_set(
        definition_json,
        '$.template',
        (
            SELECT p.instructions
            FROM (
                SELECT '00000000-0000-7000-8000-000000000001' AS id, 'review_pr' AS key
                UNION ALL SELECT '00000000-0000-7000-8000-000000000002', 'conflicts'
                UNION ALL SELECT '00000000-0000-7000-8000-000000000003', 'address_review'
                UNION ALL SELECT '00000000-0000-7000-8000-000000000004', 'failing_checks'
                UNION ALL SELECT '00000000-0000-7000-8000-000000000005', 'local_review'
                UNION ALL SELECT '00000000-0000-7000-8000-000000000006', 'merge_base'
                UNION ALL SELECT '00000000-0000-7000-8000-000000000007', 'rebase_branch'
                UNION ALL SELECT '00000000-0000-7000-8000-000000000009', 'rereview_pr'
            ) m
            JOIN cleaned_prompts p ON p.key = m.key
            WHERE m.id = task_definitions.id
        ),
        '$.parameters',
        CASE
            WHEN id = '00000000-0000-7000-8000-000000000005' THEN json('[]')
            ELSE json(json_extract(definition_json, '$.parameters'))
        END
    )
WHERE id IN (
    '00000000-0000-7000-8000-000000000001',
    '00000000-0000-7000-8000-000000000002',
    '00000000-0000-7000-8000-000000000003',
    '00000000-0000-7000-8000-000000000004',
    '00000000-0000-7000-8000-000000000005',
    '00000000-0000-7000-8000-000000000006',
    '00000000-0000-7000-8000-000000000007',
    '00000000-0000-7000-8000-000000000009'
);

-- 6. Prune unreferenced shipped orphan shared nodes left behind by 0138.
CREATE TEMP TABLE referenced_shared (node_id TEXT PRIMARY KEY NOT NULL);

INSERT OR IGNORE INTO referenced_shared (node_id)
SELECT json_extract(n.value, '$.shared.nodeId')
FROM workflows w, json_each(w.definition_json, '$.nodes') n
WHERE json_extract(n.value, '$.shared.nodeId') IS NOT NULL;

INSERT OR IGNORE INTO referenced_shared (node_id)
SELECT json_extract(sa.value, '$.node.shared.nodeId')
FROM workflows w, json_each(w.definition_json, '$.attached.stateActions') sa
WHERE json_type(w.definition_json, '$.attached.stateActions') = 'array'
    AND json_extract(sa.value, '$.node.shared.nodeId') IS NOT NULL;

INSERT OR IGNORE INTO referenced_shared (node_id)
SELECT json_extract(n.value, '$.shared.nodeId')
FROM workflow_approvals wa, json_each(wa.definition_json, '$.nodes') n
WHERE json_extract(n.value, '$.shared.nodeId') IS NOT NULL;

INSERT OR IGNORE INTO referenced_shared (node_id)
SELECT json_extract(sa.value, '$.node.shared.nodeId')
FROM workflow_approvals wa, json_each(wa.definition_json, '$.attached.stateActions') sa
WHERE json_type(wa.definition_json, '$.attached.stateActions') = 'array'
    AND json_extract(sa.value, '$.node.shared.nodeId') IS NOT NULL;

INSERT OR IGNORE INTO referenced_shared (node_id)
SELECT json_extract(n.value, '$.shared.nodeId')
FROM workflow_defaults wd, json_each(wd.definition_json, '$.nodes') n
WHERE json_extract(n.value, '$.shared.nodeId') IS NOT NULL;

DELETE FROM shared_nodes
WHERE (id LIKE '00000000-0000-7003-%' OR id LIKE '00000000-0000-7004-%')
    AND id NOT IN (SELECT node_id FROM referenced_shared);

DROP TABLE referenced_shared;
DROP TABLE target_shared;
DROP TABLE cleaned_prompts;
