ALTER TABLE workflows ADD COLUMN next_due_at INTEGER;
ALTER TABLE workflows ADD COLUMN anchor_at INTEGER;
ALTER TABLE workflows ADD COLUMN event_cursor INTEGER NOT NULL DEFAULT 0;
CREATE TABLE workflow_runs (
    id TEXT PRIMARY KEY NOT NULL,
    workflow_id TEXT NOT NULL REFERENCES workflows(id),
    status TEXT NOT NULL,
    queued_at INTEGER NOT NULL,
    session_id TEXT REFERENCES sessions(id),
    stream_id TEXT REFERENCES streams(id),
    action_id TEXT REFERENCES actions(id),
    run_json TEXT NOT NULL
) STRICT;
CREATE INDEX workflow_runs_queue ON workflow_runs(status, queued_at);
CREATE INDEX workflow_runs_workflow ON workflow_runs(workflow_id, queued_at);
CREATE UNIQUE INDEX workflow_runs_session ON workflow_runs(session_id) WHERE session_id IS NOT NULL;
CREATE INDEX workflow_runs_stream ON workflow_runs(stream_id);
