CREATE TABLE actions_new (
    id TEXT PRIMARY KEY NOT NULL,
    actor TEXT NOT NULL CHECK (actor IN ('human', 'companion', 'hook', 'sync', 'automation', 'agent')),
    kind TEXT NOT NULL,
    arguments_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed')),
    outcome_json TEXT,
    error_message TEXT,
    stream_id TEXT,
    project_id TEXT,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    actor_session_id TEXT REFERENCES sessions (id)
) STRICT;

INSERT INTO actions_new (id, actor, kind, arguments_json, status, outcome_json, error_message,
                         stream_id, project_id, started_at, finished_at)
SELECT id, actor, kind, arguments_json, status, outcome_json, error_message,
       stream_id, project_id, started_at, finished_at
FROM actions;

DROP TABLE actions;
ALTER TABLE actions_new RENAME TO actions;
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);
