-- Defaults are ordinary workflows. Keep pristine graphs for provenance and restoration.
CREATE TABLE workflow_defaults (
    workflow_id TEXT PRIMARY KEY NOT NULL REFERENCES workflows(id),
    definition_json TEXT NOT NULL
) STRICT;
INSERT INTO task_definitions (id, definition_json) VALUES ('00000000-0000-7000-8000-000000000008', '{"id": "00000000-0000-7000-8000-000000000008", "name": "Agent review", "revision": 1, "template": "/code-review medium {{pr_number}} --comment", "parameters": ["pr_number"]}');
INSERT INTO task_definitions (id, definition_json) VALUES ('00000000-0000-7000-8000-000000000009', '{"id": "00000000-0000-7000-8000-000000000009", "name": "Re-review pull request", "revision": 1, "template": "Re-review #{{pr_number}}. Refresh this pull request and bring its worktree up to date without discarding local changes. Check whether each finding from your previous review was fixed, then look for any new issues. Report remaining and new findings clearly. Do not change, commit, or push code, or post to GitHub.\n\nThe pull request: {{pr_url}}", "parameters": ["pr_number", "pr_url"]}');
WITH defaults(id, rule, name, task_id, continue_session, provider, purpose) AS (VALUES
    ('00000000-0000-7001-8000-000000000001', 'pr_conflicts', 'Resolve conflicts', '00000000-0000-7000-8000-000000000002', 1, 'codex', 'resolve_merge_conflicts'),
    ('00000000-0000-7001-8000-000000000002', 'pr_changes_requested', 'Address review', '00000000-0000-7000-8000-000000000003', 1, 'codex', 'address_review'),
    ('00000000-0000-7001-8000-000000000003', 'pr_checks_failing', 'Fix failing checks', '00000000-0000-7000-8000-000000000004', 1, 'codex', 'fix_failing_checks'),
    ('00000000-0000-7001-8000-000000000004', 'pr_review_requested_from_you', 'Review locally', '00000000-0000-7000-8000-000000000001', 0, 'codex', 'review_pull_request'),
    ('00000000-0000-7001-8000-000000000005', 'pr_changed_since_your_review', 'Review locally', '00000000-0000-7000-8000-000000000001', 0, 'codex', 'review_pull_request'),
    ('00000000-0000-7001-8000-000000000006', 'pr_review_comments_open', 'Address review', '00000000-0000-7000-8000-000000000003', 1, 'codex', 'address_review'),
    ('00000000-0000-7001-8000-000000000007', 'agent_review_finished', 'Address comments', '00000000-0000-7000-8000-000000000003', 1, 'codex', 'address_review'),
    ('00000000-0000-7001-8000-000000000008', 'pr_review_not_requested', 'Agent review', '00000000-0000-7000-8000-000000000008', 0, 'claude_code', NULL),
    ('00000000-0000-7001-8000-000000000009', 'pr_awaiting_review', 'Agent review', '00000000-0000-7000-8000-000000000008', 0, 'claude_code', NULL),
    ('00000000-0000-7001-8000-000000000010', 'agent_review_failed', 'Agent review', '00000000-0000-7000-8000-000000000008', 0, 'claude_code', NULL),
    ('00000000-0000-7001-8000-000000000011', 'local_review_available', 'Review locally', '00000000-0000-7000-8000-000000000005', 0, 'codex', 'local_review'),
    ('00000000-0000-7001-8000-000000000012', 'pr_branch_update_available', 'Merge base branch', '00000000-0000-7000-8000-000000000006', 1, 'codex', 'merge_base_branch'),
    ('00000000-0000-7001-8000-000000000013', 'pr_branch_update_available', 'Rebase branch', '00000000-0000-7000-8000-000000000007', 1, 'codex', 'rebase_branch'),
    ('00000000-0000-7001-8000-000000000014', 'pr_review_available', 'Start review', '00000000-0000-7000-8000-000000000001', 0, 'codex', 'review_pull_request'),
    ('00000000-0000-7001-8000-000000000015', 'pr_re_review_available', 'Re-review in same session', '00000000-0000-7000-8000-000000000009', 1, 'codex', 'review_pull_request')
)
INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
SELECT id, json_object('id', id, 'name', name, 'repositoryId', NULL,
    'target', json_object('kind', 'trigger_stream'),
    'nodes', json_array(
        json_object('id', 'trigger', 'label', 'Start', 'body', json_object('kind', 'trigger',
            'source', json_object('kind', 'person_started', 'rule', rule), 'bindings', json('[]'))),
        json_object('id', 'task', 'label', name, 'body', json_object('kind', 'agent_task',
            'taskDefinitionId', task_id, 'instructions', '', 'continueSession', json(CASE WHEN continue_session THEN 'true' ELSE 'false' END),
            'provider', provider, 'purpose', purpose, 'executionPolicy', json_object('kind', 'ordinary'),
            'model', NULL, 'effort', NULL, 'resultSchema', NULL, 'outputs', json('[]'))),
        json_object('id', 'end', 'label', 'End', 'body', json_object('kind', 'end',
            'outcome', 'succeeded', 'resolveStream', json('false')))),
    'edges', json('[{"id":"start-task","from":"trigger","port":"next","to":"task"},{"id":"task-end","from":"task","port":"next","to":"end"}]')),
    1, 'enabled', 0, 0
FROM defaults;
INSERT INTO workflow_defaults SELECT id, definition_json FROM workflows
WHERE id LIKE '00000000-0000-7001-8000-%';

-- Copy saved task choices, including disabled buttons, before retiring the old mapping.
UPDATE workflows SET definition_json = json_set(definition_json,
    '$.nodes[1].body.taskDefinitionId', (SELECT definition_id FROM task_mappings WHERE rule = json_extract(workflows.definition_json, '$.nodes[0].body.source.rule'))),
    state = CASE WHEN (SELECT definition_id FROM task_mappings WHERE rule = json_extract(workflows.definition_json, '$.nodes[0].body.source.rule')) IS NULL THEN 'archived' ELSE 'enabled' END
WHERE id IN (SELECT workflow_id FROM workflow_defaults)
    AND json_extract(definition_json, '$.nodes[0].body.source.rule') IN (SELECT rule FROM task_mappings);
DROP TABLE task_mappings;
