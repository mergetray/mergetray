-- The exact version of an attached workflow a person turned on. Later edits
-- are drafts until a person turns on that revision too.
CREATE TABLE workflow_approvals (
    workflow_id TEXT PRIMARY KEY NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    definition_json TEXT NOT NULL,
    approved_at INTEGER NOT NULL
) STRICT;

-- A stream's lasting run of its attached workflow. Replaced runs are history.
CREATE TABLE stream_runs (
    id TEXT PRIMARY KEY NOT NULL,
    stream_id TEXT NOT NULL REFERENCES streams(id) ON DELETE CASCADE,
    workflow_id TEXT NOT NULL REFERENCES workflows(id),
    active INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    -- The session doing the step that's running now.
    session_id TEXT REFERENCES sessions(id),
    -- The action that claimed the latest step, to link the session it starts.
    action_id TEXT REFERENCES actions(id),
    run_json TEXT NOT NULL
) STRICT;
CREATE UNIQUE INDEX stream_runs_active ON stream_runs(stream_id) WHERE active = 1;
CREATE UNIQUE INDEX stream_runs_session ON stream_runs(session_id) WHERE session_id IS NOT NULL;
CREATE INDEX stream_runs_stream ON stream_runs(stream_id, started_at);
