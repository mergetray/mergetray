CREATE TABLE code_reviews (
    id TEXT PRIMARY KEY,
    stream_id TEXT NOT NULL REFERENCES streams(id) ON DELETE CASCADE,
    session_id TEXT NOT NULL,
    turn_id TEXT,
    snapshot TEXT,
    head TEXT,
    status TEXT NOT NULL CHECK (status IN ('running', 'completed', 'incomplete', 'failed')),
    completion_reported INTEGER NOT NULL DEFAULT 0,
    finding_count INTEGER NOT NULL DEFAULT 0,
    reviewed_files TEXT NOT NULL DEFAULT '[]',
    detail TEXT,
    created_at INTEGER NOT NULL,
    finished_at INTEGER
) STRICT;
CREATE INDEX code_reviews_stream ON code_reviews(stream_id, created_at);
CREATE INDEX code_reviews_session ON code_reviews(session_id, status);
ALTER TABLE review_comments ADD COLUMN severity TEXT CHECK (severity IN ('blocking', 'suggestion', 'nit'));
ALTER TABLE review_comments ADD COLUMN review_id TEXT REFERENCES code_reviews(id);

-- Change only fields still equal to their saved default. Preserve prompt edits,
-- custom providers, continuation, graph changes and workflow lifecycle.
CREATE TEMP TABLE local_review_defaults AS
SELECT 'saved' AS kind, w.id AS workflow_id, w.definition_json, d.definition_json AS original_json
FROM workflows w JOIN workflow_defaults d ON d.workflow_id = w.id
WHERE w.id IN ('00000000-0000-7001-8000-000000000008', '00000000-0000-7001-8000-000000000009', '00000000-0000-7001-8000-000000000010', '00000000-0000-7001-8000-000000000011')
UNION ALL
SELECT 'default', workflow_id, definition_json, definition_json FROM workflow_defaults
WHERE workflow_id IN ('00000000-0000-7001-8000-000000000008', '00000000-0000-7001-8000-000000000009', '00000000-0000-7001-8000-000000000010', '00000000-0000-7001-8000-000000000011');
UPDATE local_review_defaults SET definition_json = json_set(definition_json, '$.nodes', json((
    SELECT json_group_array(json(CASE WHEN json_extract(node.value, '$.id') = 'task'
        AND json_extract(node.value, '$.body.kind') = 'agent_task' THEN json_set(node.value,
        '$.body.purpose', CASE WHEN json_extract(node.value, '$.body.purpose') IS json_extract(original_json, '$.nodes[1].body.purpose') THEN 'local_review' ELSE json_extract(node.value, '$.body.purpose') END,
        '$.body.provider', CASE WHEN json_extract(node.value, '$.body.provider') IS json_extract(original_json, '$.nodes[1].body.provider') THEN NULL ELSE json_extract(node.value, '$.body.provider') END,
        '$.body.instructions', CASE WHEN json_extract(node.value, '$.body.instructions') IS json_extract(original_json, '$.nodes[1].body.instructions') THEN
            'Review the current worktree against the stream''s base branch, including uncommitted changes. Read the repository instructions and look for bugs, broken behavior and missing tests. Do not change, commit or push code or post to GitHub.

Use MergeTray list_review_comments first, including replies and resolved threads, to avoid repeating existing findings. Post each new finding with add_review_comment, its exact repository-relative path, diff side, line number, lineText and severity: blocking for broken behavior, suggestion for an improvement, nit for a minor issue. Explain the problem and a concrete fix. Use mark_reviewed to report the files you actually inspected. Call complete_review only after finishing the review, even if there are no findings. If blocked, explain what remains and do not report completion.'
            ELSE json_extract(node.value, '$.body.instructions') END,
        '$.body.prompt', CASE WHEN json_extract(node.value, '$.body.prompt') IS json_extract(original_json, '$.nodes[1].body.prompt') AND json_extract(node.value, '$.body.instructions') IS json_extract(original_json, '$.nodes[1].body.instructions') THEN json('{"plainText":false,"parameters":[],"resultSchema":null}') ELSE json_extract(node.value, '$.body.prompt') END)
        ELSE node.value END)) FROM json_each(definition_json, '$.nodes') node)));
UPDATE workflows SET definition_json = (SELECT definition_json FROM local_review_defaults p WHERE p.workflow_id = workflows.id AND p.kind = 'saved')
WHERE id IN (SELECT workflow_id FROM local_review_defaults);
UPDATE workflow_defaults SET definition_json = (SELECT definition_json FROM local_review_defaults p WHERE p.workflow_id = workflow_defaults.workflow_id AND p.kind = 'default')
WHERE workflow_id IN (SELECT workflow_id FROM local_review_defaults);
DROP TABLE local_review_defaults;
