-- Sources that feed webhook listeners, and the source actor.
-- The definition is what a person edits; the cursor and poll status are
-- observations the core keeps apart from it.
CREATE TABLE listener_sources (
    id              TEXT PRIMARY KEY NOT NULL,
    listener_id     TEXT NOT NULL REFERENCES listeners (id),
    definition_json TEXT NOT NULL,
    enabled         INTEGER NOT NULL,
    cursor          INTEGER,
    last_polled_at  INTEGER,
    last_delivered  INTEGER NOT NULL DEFAULT 0,
    last_error      TEXT,
    failures        INTEGER NOT NULL DEFAULT 0,
    next_poll_at    INTEGER NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

CREATE INDEX listener_sources_listener ON listener_sources (listener_id, created_at);

-- The action log gains the source actor, with the source that polled.
-- No foreign key: deliveries outlive a deleted source.
CREATE TABLE actions_new (
    id TEXT PRIMARY KEY NOT NULL,
    actor TEXT NOT NULL CHECK (actor IN ('human', 'companion', 'hook', 'sync', 'automation', 'agent', 'external', 'source')),
    kind TEXT NOT NULL,
    arguments_json TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed')),
    outcome_json TEXT,
    error_message TEXT,
    stream_id TEXT,
    repository_id TEXT,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    actor_session_id TEXT REFERENCES sessions (id),
    actor_oracle_id TEXT REFERENCES oracles (id),
    oracle_batch_id TEXT REFERENCES oracle_batches (id),
    actor_listener_id TEXT,
    actor_source_id TEXT
) STRICT;

INSERT INTO actions_new (id, actor, kind, arguments_json, status, outcome_json, error_message,
                         stream_id, repository_id, started_at, finished_at, actor_session_id,
                         actor_oracle_id, oracle_batch_id, actor_listener_id)
SELECT id, actor, kind, arguments_json, status, outcome_json, error_message,
       stream_id, repository_id, started_at, finished_at, actor_session_id,
       actor_oracle_id, oracle_batch_id, actor_listener_id
FROM actions;

DROP TABLE actions;
ALTER TABLE actions_new RENAME TO actions;
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);
CREATE INDEX actions_listener ON actions (actor_listener_id, started_at)
    WHERE actor_listener_id IS NOT NULL;
