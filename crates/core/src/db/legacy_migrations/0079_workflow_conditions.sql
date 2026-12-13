CREATE TABLE workflow_conditions (
    workflow_id TEXT NOT NULL REFERENCES workflows(id),
    stream_id TEXT NOT NULL REFERENCES streams(id),
    fingerprint TEXT,
    PRIMARY KEY (workflow_id, stream_id)
) STRICT;
