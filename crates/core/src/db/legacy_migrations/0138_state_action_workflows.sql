-- Unify stream workflows with State -> Action rules, ship an explicit
-- Teammate PR workflow with per-repository defaults, and delete legacy
-- person_started / pr_condition one-step workflows.

CREATE TABLE repository_review_workflows (
    repository_id TEXT PRIMARY KEY NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    workflow_id TEXT NOT NULL REFERENCES workflows(id)
) STRICT;

-- Ensure shipped shared nodes exist for PR & teammate-PR state actions.
CREATE TEMP TABLE state_action_shared (
    key TEXT PRIMARY KEY NOT NULL,
    fallback_id TEXT NOT NULL,
    settings_json TEXT NOT NULL
);

INSERT INTO state_action_shared (key, fallback_id, settings_json) VALUES
(
    'conflicts',
    '00000000-0000-7004-8000-000000000010',
    json_object(
        'name', 'Resolve conflicts',
        'purpose', 'resolve_merge_conflicts',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Resolve the merge conflicts on #{{pr_number}}' || char(10) || char(10) || 'Resolve the merge conflicts on the current branch/PR. Fetch the remote, identify the pull request''s base branch, and merge that remote base branch into the current branch without rebasing. Resolve each conflict based on the intended behavior of both sides, then run the project''s checks. Commit the merge and push it to the remote branch. Don''t force-push' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
),
(
    'failing_checks',
    '00000000-0000-7004-8000-000000000011',
    json_object(
        'name', 'Fix failing checks',
        'purpose', 'fix_failing_checks',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Fix the failing checks on #{{pr_number}}' || char(10) || char(10) || 'Look at the failing CI checks on the current branch/PR (for example with `gh pr checks` and `gh run view --log-failed`). Find the cause of each failure, reproduce it locally if you can, and fix the code rather than the check. Run the project''s checks locally before pushing, then push the fix to the remote branch. If a failure isn''t caused by this branch (a flaky test or a broken main), say so instead of working around it' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
),
(
    'address_review',
    '00000000-0000-7004-8000-000000000012',
    json_object(
        'name', 'Address review',
        'purpose', 'address_review',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Address the review on #{{pr_number}}' || char(10) || char(10) || 'Read all open review comments on the current branch/PR. For each one, assess if it''s still valid and true for the current state of code, and fix it if so. If not, simply indicate why and move on to the next one. If you do make changes, push those changes back to the remote branch when satisfied with the fix' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
),
(
    'merge_base',
    '00000000-0000-7004-8000-000000000013',
    json_object(
        'name', 'Merge base branch',
        'purpose', 'merge_base_branch',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Merge base branch for #{{pr_number}}' || char(10) || char(10) || 'Inspect #{{pr_number}} with gh and fetch its head and actual base branch, including the correct remotes for a fork. Confirm the PR is still open and this worktree is on its head branch. Refuse if there are local changes, an unfinished git operation, divergent remote history, or another agent working in this worktree. Never discard local work or reset the branch. Fast-forward to the fetched PR head when needed. If the fetched base is already an ancestor of HEAD, report that the branch is up to date and make no changes. Merge the fetched PR base into the head branch without rebasing. If conflicts occur, abort the merge and report them so the Resolve conflicts task can handle them. Run the repository checks, then push normally to the PR head branch. Don''t force-push. Refresh the attached pull request after pushing and report the result.' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
),
(
    'rebase_branch',
    '00000000-0000-7004-8000-000000000014',
    json_object(
        'name', 'Rebase branch',
        'purpose', 'rebase_branch',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Rebase branch for #{{pr_number}}' || char(10) || char(10) || 'Inspect #{{pr_number}} with gh and fetch its head and actual base branch, including the correct remotes for a fork. Confirm the PR is still open and this worktree is on its head branch. Refuse if there are local changes, an unfinished git operation, divergent remote history, or another agent working in this worktree. Never discard local work or reset the branch. Fast-forward to the fetched PR head when needed. If the fetched base is already an ancestor of HEAD, report that the branch is up to date and make no changes. Record the fetched remote head SHA before rebasing. Rebase the head branch onto the fetched PR base. If conflicts occur, abort the rebase and report them. Run the repository checks, then push to the PR head branch with --force-with-lease using the explicit recorded remote head SHA as the expected value. Never use --force or retry with a newer lease after a rejected push. Report any protected-branch or permission error without working around it. Refresh the attached pull request after pushing and report the result.' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
),
(
    'review_pr',
    '00000000-0000-7004-8000-000000000015',
    json_object(
        'name', 'Review PR',
        'purpose', 'review_pull_request',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Review #{{pr_number}}' || char(10) || char(10) || 'Review this pull request as a careful senior reviewer. This worktree is on its branch: first bring it up to date with the remote (`git pull --ff-only`), then read the description (`gh pr view`) and the full diff against its base. Look for bugs, unhandled edge cases, missing tests, security problems, and code that doesn''t fit the surrounding code. Run the project''s checks and tests locally where practical. Report your findings most severe first, each with its file and line, what''s wrong, and a suggested fix; say plainly if you found nothing that matters. Don''t change, commit, or push code, and don''t post anything to GitHub unless I ask' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
),
(
    'rereview_pr',
    '00000000-0000-7004-8000-000000000016',
    json_object(
        'name', 'Re-review PR',
        'purpose', 'review_pull_request',
        'provider', NULL,
        'model', NULL,
        'effort', NULL,
        'instructions', 'Review #{{pr_number}}' || char(10) || char(10) || 'Review this pull request as a careful senior reviewer. This worktree is on its branch: first bring it up to date with the remote (`git pull --ff-only`), then read the description (`gh pr view`) and the full diff against its base. Look for bugs, unhandled edge cases, missing tests, security problems, and code that doesn''t fit the surrounding code. Run the project''s checks and tests locally where practical. Report your findings most severe first, each with its file and line, what''s wrong, and a suggested fix; say plainly if you found nothing that matters. Don''t change, commit, or push code, and don''t post anything to GitHub unless I ask' || char(10) || char(10) || 'The pull request: {{pr_url}}',
        'prompt', json('{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null}'),
        'taskDefinitionId', NULL,
        'executionPolicy', json('{"kind":"ordinary"}'),
        'resultSchema', NULL,
        'outputs', json('[]')
    )
);

INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at)
SELECT fallback_id, 1, settings_json, 0, 0
FROM state_action_shared
WHERE settings_json NOT IN (SELECT settings_json FROM shared_nodes);

CREATE TEMP TABLE resolved_shared AS
SELECT a.key, s.id AS node_id, s.revision, s.settings_json
FROM state_action_shared a
JOIN shared_nodes s ON s.id = (
    SELECT min(id) FROM shared_nodes WHERE settings_json = a.settings_json
);

-- Build a helper function-like temp view of node JSON for each resolved shared key.
CREATE TEMP TABLE state_action_nodes AS
SELECT key,
    json_object(
        'id', key,
        'label', json_extract(settings_json, '$.name'),
        'shared', json_object('nodeId', node_id, 'revision', revision, 'overrides', json_array()),
        'body', json_object(
            'kind', 'agent_task',
            'prompt', json(coalesce(settings_json -> '$.prompt', 'null')),
            'taskDefinitionId', NULL,
            'purpose', json_extract(settings_json, '$.purpose'),
            'instructions', json_extract(settings_json, '$.instructions'),
            'provider', json_extract(settings_json, '$.provider'),
            'continueSession', json('false'),
            'executionPolicy', json(settings_json -> '$.executionPolicy'),
            'model', json_extract(settings_json, '$.model'),
            'effort', json_extract(settings_json, '$.effort'),
            'resultSchema', NULL,
            'outputs', json('[]')
        )
    ) AS node_json
FROM resolved_shared;

-- 1. Ship the Teammate PR workflow (pure State -> Action, no Flow canvas).
INSERT OR IGNORE INTO workflows (id, definition_json, revision, state, created_at, updated_at)
VALUES (
    '00000000-0000-7002-8000-000000000003',
    json_object(
        'id', '00000000-0000-7002-8000-000000000003',
        'name', 'Teammate PR',
        'repositoryIds', json_array(),
        'target', json_object('kind', 'trigger_stream'),
        'failurePolicy', 'keep_enabled',
        'memoryEnabled', json('false'),
        'requiresReview', json('false'),
        'attached', json_object(
            'start', NULL,
            'nodes', json_object(),
            'loops', json_object(),
            'stateActions', json_array(
                json_object(
                    'id', 'review-requested',
                    'state', 'pr_review_requested_from_you',
                    'automatic', json('false'),
                    'thenNode', NULL,
                    'timeLimitMinutes', NULL,
                    'node', json((SELECT json_set(node_json, '$.id', 'review-requested') FROM state_action_nodes WHERE key = 'review_pr'))
                ),
                json_object(
                    'id', 'changed-since-review',
                    'state', 'pr_changed_since_your_review',
                    'automatic', json('false'),
                    'thenNode', NULL,
                    'timeLimitMinutes', NULL,
                    'node', json((SELECT json_set(node_json, '$.id', 'changed-since-review') FROM state_action_nodes WHERE key = 'rereview_pr'))
                ),
                json_object(
                    'id', 'review-available',
                    'state', 'pr_review_available',
                    'automatic', json('false'),
                    'thenNode', NULL,
                    'timeLimitMinutes', NULL,
                    'node', json((SELECT json_set(node_json, '$.id', 'review-available') FROM state_action_nodes WHERE key = 'review_pr'))
                ),
                json_object(
                    'id', 'rereview-available',
                    'state', 'pr_re_review_available',
                    'automatic', json('false'),
                    'thenNode', NULL,
                    'timeLimitMinutes', NULL,
                    'node', json((SELECT json_set(node_json, '$.id', 'rereview-available') FROM state_action_nodes WHERE key = 'rereview_pr'))
                )
            )
        ),
        'nodes', json_array(),
        'edges', json_array()
    ),
    1,
    'enabled',
    0,
    0
);

INSERT OR IGNORE INTO workflow_approvals (workflow_id, revision, definition_json, approved_at)
SELECT id, revision, definition_json, 0
FROM workflows
WHERE id = '00000000-0000-7002-8000-000000000003';

-- 2. Add PR state actions to shipped Manual and Semi-automatic workflows, and
--    remove their old generic `address` node + edges. Compute `thenNode` per
--    workflow row so customized workflows that removed or renamed `pr-review`
--    do not get a dangling `thenNode`.
UPDATE workflows
SET definition_json = json_set(
    json_remove(definition_json, '$.attached.nodes.address'),
    '$.attached.stateActions', json_array(
        json_object(
            'id', 'pr-conflicts',
            'state', 'pr_conflicts',
            'automatic', json('false'),
            'thenNode', NULL,
            'timeLimitMinutes', NULL,
            'node', json((SELECT json_set(node_json, '$.id', 'pr-conflicts') FROM state_action_nodes WHERE key = 'conflicts'))
        ),
        json_object(
            'id', 'pr-failing-checks',
            'state', 'pr_checks_failing',
            'automatic', json('false'),
            'thenNode', CASE
                WHEN EXISTS (
                    SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n
                    WHERE json_extract(n.value, '$.id') = 'pr-review'
                ) THEN 'pr-review'
                ELSE NULL
            END,
            'timeLimitMinutes', NULL,
            'node', json((SELECT json_set(node_json, '$.id', 'pr-failing-checks') FROM state_action_nodes WHERE key = 'failing_checks'))
        ),
        json_object(
            'id', 'pr-changes-requested',
            'state', 'pr_changes_requested',
            'automatic', json('false'),
            'thenNode', CASE
                WHEN EXISTS (
                    SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n
                    WHERE json_extract(n.value, '$.id') = 'pr-review'
                ) THEN 'pr-review'
                ELSE NULL
            END,
            'timeLimitMinutes', NULL,
            'node', json((SELECT json_set(node_json, '$.id', 'pr-changes-requested') FROM state_action_nodes WHERE key = 'address_review'))
        ),
        json_object(
            'id', 'pr-review-comments',
            'state', 'pr_review_comments_open',
            'automatic', json('false'),
            'thenNode', CASE
                WHEN EXISTS (
                    SELECT 1 FROM json_each(workflows.definition_json, '$.nodes') n
                    WHERE json_extract(n.value, '$.id') = 'pr-review'
                ) THEN 'pr-review'
                ELSE NULL
            END,
            'timeLimitMinutes', NULL,
            'node', json((SELECT json_set(node_json, '$.id', 'pr-review-comments') FROM state_action_nodes WHERE key = 'address_review'))
        ),
        json_object(
            'id', 'pr-merge-base',
            'state', 'pr_branch_update_available',
            'automatic', json('false'),
            'thenNode', NULL,
            'timeLimitMinutes', NULL,
            'node', json((SELECT json_set(node_json, '$.id', 'pr-merge-base') FROM state_action_nodes WHERE key = 'merge_base'))
        ),
        json_object(
            'id', 'pr-rebase-branch',
            'state', 'pr_branch_update_available',
            'automatic', json('false'),
            'thenNode', NULL,
            'timeLimitMinutes', NULL,
            'node', json((SELECT json_set(node_json, '$.id', 'pr-rebase-branch') FROM state_action_nodes WHERE key = 'rebase_branch'))
        )
    ),
    '$.nodes', json((
        SELECT coalesce(json_group_array(json(
            CASE
                WHEN json_extract(n.value, '$.body.sessionFrom') = 'address'
                THEN json_set(n.value, '$.body.sessionFrom', NULL)
                ELSE n.value
            END
        )), json_array())
        FROM json_each(workflows.definition_json, '$.nodes') n
        WHERE json_extract(n.value, '$.id') <> 'address'
    )),
    '$.edges', json((
        SELECT coalesce(json_group_array(json(e.value)), json_array())
        FROM json_each(workflows.definition_json, '$.edges') e
        WHERE json_extract(e.value, '$.from') <> 'address'
          AND json_extract(e.value, '$.to') <> 'address'
    ))
)
WHERE id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002')
  AND coalesce(json_array_length(definition_json, '$.attached.stateActions'), 0) = 0;

UPDATE workflow_approvals
SET definition_json = (
    SELECT definition_json FROM workflows WHERE id = workflow_approvals.workflow_id
)
WHERE workflow_id IN (
    SELECT id FROM workflows
    WHERE id IN ('00000000-0000-7002-8000-000000000001', '00000000-0000-7002-8000-000000000002')
      AND revision = workflow_approvals.revision
);

-- 3. Backfill active stream_runs for existing open repository PR streams that
--    have no active run (e.g. teammate PR streams discovered before this
--    migration). Own PRs get the repository's own-stream default at the
--    pull_request stage; teammate PRs get the repository's Teammate PR default.
CREATE TEMP TABLE backfill_pr_runs AS
SELECT
    lower(
        hex(randomblob(4)) || '-' ||
        hex(randomblob(2)) || '-4' ||
        substr(hex(randomblob(2)), 2) || '-' ||
        substr('89ab', 1 + abs(random() % 4), 1) ||
        substr(hex(randomblob(2)), 2) || '-' ||
        hex(randomblob(6))
    ) AS run_id,
    resolved.stream_id,
    resolved.workflow_id,
    wa.revision,
    wa.definition_json,
    resolved.started_at,
    CASE
        WHEN json_extract(wa.definition_json, '$.attached.start') IS NOT NULL
          OR coalesce(json_array_length(wa.definition_json, '$.nodes'), 0) > 0
        THEN (
            SELECT p.key
            FROM json_each(wa.definition_json, '$.attached.nodes') p
            WHERE json_extract(p.value, '$.stage') = 'pull_request'
              AND json_extract(p.value, '$.startsStage') = 1
            LIMIT 1
        )
        ELSE NULL
    END AS target_cursor,
    CASE
        WHEN json_extract(wa.definition_json, '$.attached.start') IS NOT NULL
          OR coalesce(json_array_length(wa.definition_json, '$.nodes'), 0) > 0
        THEN 1
        ELSE 0
    END AS has_flow
FROM (
    SELECT
        s.id AS stream_id,
        pr.created_at AS started_at,
        CASE
            WHEN json_extract(pr.snapshot_json, '$.viewerIsAuthor') = 1 THEN coalesce(
                (SELECT rw.workflow_id FROM repository_workflows rw WHERE rw.repository_id = s.repository_id),
                '00000000-0000-7002-8000-000000000001'
            )
            ELSE coalesce(
                (SELECT rrw.workflow_id FROM repository_review_workflows rrw WHERE rrw.repository_id = s.repository_id),
                '00000000-0000-7002-8000-000000000003'
            )
        END AS workflow_id
    FROM pull_requests pr
    JOIN streams s ON s.id = pr.stream_id
    WHERE pr.state = 'open'
      AND s.repository_id IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM stream_runs sr
          WHERE sr.stream_id = s.id AND sr.active = 1
      )
) resolved
JOIN workflows w ON w.id = resolved.workflow_id AND w.state = 'enabled'
JOIN workflow_approvals wa ON wa.workflow_id = w.id;

INSERT OR IGNORE INTO stream_runs (id, stream_id, workflow_id, active, started_at, run_json)
SELECT
    b.run_id,
    b.stream_id,
    b.workflow_id,
    1,
    b.started_at,
    json_object(
        'id', b.run_id,
        'streamId', b.stream_id,
        'workflowId', b.workflow_id,
        'revision', b.revision,
        'definition', json(b.definition_json),
        'cursor', b.target_cursor,
        'stateActionFingerprints', json_object(),
        'visit', 1,
        'state', CASE
            WHEN b.target_cursor IS NOT NULL AND (
                EXISTS (
                    SELECT 1 FROM json_each(b.definition_json, '$.attached.nodes') p
                    WHERE p.key = b.target_cursor
                      AND json_extract(p.value, '$.automatic') = 1
                )
                OR EXISTS (
                    SELECT 1 FROM json_each(b.definition_json, '$.nodes') n
                    WHERE json_extract(n.value, '$.id') = b.target_cursor
                      AND json_extract(n.value, '$.body.kind') = 'end'
                )
            ) THEN 'ready'
            ELSE 'needs_you'
        END,
        'detail', NULL,
        'held', json('false'),
        'personStarted', json('false'),
        'agent', NULL,
        'askedAboutClose', json('false'),
        'switchTo', NULL,
        'steps', json_array(),
        'startedAt', b.started_at,
        'finishedAt', NULL
    )
FROM backfill_pr_runs b
WHERE b.has_flow = 0 OR b.target_cursor IS NOT NULL;

-- 4. Delete all legacy person_started and pr_condition one-step workflows.
CREATE TEMP TABLE legacy_one_step AS
SELECT id FROM workflows
WHERE json_extract(definition_json, '$.attached') IS NULL
  AND EXISTS (
      SELECT 1 FROM json_each(definition_json, '$.nodes') n
      WHERE json_extract(n.value, '$.body.kind') = 'trigger'
        AND json_extract(n.value, '$.body.source.kind') IN ('person_started', 'pr_condition')
  );

DELETE FROM workflow_run_session_steps
WHERE run_id IN (
    SELECT id FROM workflow_runs WHERE workflow_id IN (SELECT id FROM legacy_one_step)
);
DELETE FROM workflow_memory
WHERE workflow_id IN (SELECT id FROM legacy_one_step)
   OR run_id IN (
       SELECT id FROM workflow_runs WHERE workflow_id IN (SELECT id FROM legacy_one_step)
   );
DELETE FROM workflow_runs WHERE workflow_id IN (SELECT id FROM legacy_one_step);
DELETE FROM workflow_conditions WHERE workflow_id IN (SELECT id FROM legacy_one_step);
DELETE FROM workflow_defaults WHERE workflow_id IN (SELECT id FROM legacy_one_step);
DELETE FROM workflow_approvals WHERE workflow_id IN (SELECT id FROM legacy_one_step);
DELETE FROM workflows WHERE id IN (SELECT id FROM legacy_one_step);

DROP TABLE legacy_one_step;
DROP TABLE backfill_pr_runs;
DROP TABLE state_action_nodes;
DROP TABLE resolved_shared;
DROP TABLE state_action_shared;
