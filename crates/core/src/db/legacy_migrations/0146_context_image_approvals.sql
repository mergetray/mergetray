-- Allow context_image approvals when agents request images outside their worktree.
CREATE TABLE approvals_new (
    id TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions (id),
    turn_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('command', 'file_change', 'permissions', 'question', 'workflow_change', 'context_image')),
    rpc_request_id TEXT NOT NULL,
    connection_generation INTEGER NOT NULL,
    request_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'accepted', 'declined', 'expired')),
    decision TEXT,
    created_at INTEGER NOT NULL,
    resolved_at INTEGER
) STRICT;
INSERT INTO approvals_new SELECT * FROM approvals;
DROP TABLE approvals;
ALTER TABLE approvals_new RENAME TO approvals;
CREATE INDEX approvals_session ON approvals (session_id, created_at);
CREATE INDEX approvals_pending ON approvals (session_id) WHERE status = 'pending';
