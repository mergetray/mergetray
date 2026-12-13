-- Webhook listeners, deliveries as events, and the external actor.
-- The secret is kept apart from the definition, which the interface sees.
CREATE TABLE listeners (
    id              TEXT PRIMARY KEY NOT NULL,
    definition_json TEXT NOT NULL,
    secret          TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

-- One recorded event per delivery identity per listener.
CREATE UNIQUE INDEX events_external_delivery
    ON events (json_extract(payload_json, '$.listenerId'), json_extract(payload_json, '$.externalId'))
    WHERE kind = 'external_event_received';

-- The action log gains the external actor, with the listener it delivered to.
-- No foreign key: deliveries outlive a deleted listener.
CREATE TABLE actions_new (
    id TEXT PRIMARY KEY NOT NULL,
    actor TEXT NOT NULL CHECK (actor IN ('human', 'companion', 'hook', 'sync', 'automation', 'agent', 'external')),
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
    actor_listener_id TEXT
) STRICT;

INSERT INTO actions_new (id, actor, kind, arguments_json, status, outcome_json, error_message,
                         stream_id, repository_id, started_at, finished_at, actor_session_id,
                         actor_oracle_id, oracle_batch_id)
SELECT id, actor, kind, arguments_json, status, outcome_json, error_message,
       stream_id, repository_id, started_at, finished_at, actor_session_id,
       actor_oracle_id, oracle_batch_id
FROM actions;

DROP TABLE actions;
ALTER TABLE actions_new RENAME TO actions;
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);
CREATE INDEX actions_listener ON actions (actor_listener_id, started_at)
    WHERE actor_listener_id IS NOT NULL;
