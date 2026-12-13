CREATE TABLE workflow_memory (
    run_id TEXT PRIMARY KEY NOT NULL REFERENCES workflow_runs(id),
    workflow_id TEXT NOT NULL REFERENCES workflows(id),
    recorded_at INTEGER NOT NULL,
    note_json TEXT NOT NULL
) STRICT;
CREATE INDEX workflow_memory_recent ON workflow_memory(workflow_id, recorded_at DESC);

CREATE INDEX workflow_runs_review ON workflow_runs(workflow_id, stream_id)
    WHERE json_extract(run_json, '$.needsAttention') = 1;
