ALTER TABLE code_reviews ADD COLUMN kind TEXT NOT NULL DEFAULT 'review' CHECK (kind IN ('review', 'address'));
ALTER TABLE code_reviews ADD COLUMN comment_ids TEXT NOT NULL DEFAULT '[]';
ALTER TABLE review_comments ADD COLUMN fixing_session_id TEXT;

-- A new default leaves all existing graphs, prompt edits and lifecycle choices intact.
INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
SELECT '00000000-0000-7001-8000-000000000016', json_object(
    'id', '00000000-0000-7001-8000-000000000016', 'name', 'Address local comments',
    'repositoryId', NULL, 'target', json_object('kind', 'trigger_stream'),
    'memoryEnabled', json('false'), 'failurePolicy', 'keep_enabled',
    'nodes', json_array(
        json_object('id', 'trigger', 'label', 'Start', 'body', json_object('kind', 'trigger',
            'source', json_object('kind', 'person_started', 'rule', 'local_comments_open'), 'bindings', json('[]'))),
        json_object('id', 'task', 'label', 'Address local comments', 'body', json_object(
            'kind', 'agent_task', 'purpose', 'address_comments', 'continueSession', json('true'),
            'provider', NULL, 'model', NULL, 'effort', NULL,
            'executionPolicy', json_object('kind', 'ordinary'), 'outputs', json('[]'),
            'instructions', 'Address the selected local review comments on this stream. Read the repository instructions. Assess each finding against the current code and discussion. Call update_review_comment with status fixing when starting a fix. Then use status resolved with a reply explaining the change, or wont_fix with a reply explaining why no change is needed. Answer questions with reply_to_review_comment and leave them open. Run the project checks. Leave changes uncommitted for the person to review. Do not commit, push or post to GitHub. Summarize what you fixed and what remains.',
            'prompt', json('{"plainText":false,"parameters":[],"resultSchema":null}'))),
        json_object('id', 'end', 'label', 'End', 'body', json_object('kind', 'end',
            'outcome', 'succeeded', 'resolveStream', json('false')))),
    'edges', json('[{"id":"start-task","from":"trigger","port":"next","to":"task"},{"id":"task-end","from":"task","port":"next","to":"end"}]')),
    1, 'enabled', 0, 0;
INSERT INTO workflow_defaults SELECT id, definition_json FROM workflows WHERE id = '00000000-0000-7001-8000-000000000016';
