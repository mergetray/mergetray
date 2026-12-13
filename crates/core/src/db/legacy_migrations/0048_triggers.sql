-- Webhook listeners become triggers, and every way events reach one becomes
-- a source: GitHub (polled), HTTP (the loopback endpoint), and a link or
-- command. Listeners were never used, so nothing is carried over.

DROP TABLE listener_sources;
DROP TABLE listeners;
DROP INDEX events_external_delivery;

CREATE TABLE triggers (
    id              TEXT PRIMARY KEY NOT NULL,
    definition_json TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

-- The definition is what a person edits. The secret never leaves the core.
-- The cursor and poll status, for a polled source only, are observations;
-- `next_poll_at` is null for a source MergeTray doesn't poll.
CREATE TABLE trigger_sources (
    id              TEXT PRIMARY KEY NOT NULL,
    trigger_id      TEXT NOT NULL REFERENCES triggers (id),
    definition_json TEXT NOT NULL,
    secret          TEXT,
    enabled         INTEGER NOT NULL,
    cursor          INTEGER,
    last_polled_at  INTEGER,
    last_delivered  INTEGER NOT NULL DEFAULT 0,
    last_error      TEXT,
    failures        INTEGER NOT NULL DEFAULT 0,
    next_poll_at    INTEGER,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

CREATE INDEX trigger_sources_trigger ON trigger_sources (trigger_id, created_at);

-- One recorded event per delivery identity per trigger.
CREATE UNIQUE INDEX events_trigger_delivery
    ON events (json_extract(payload_json, '$.triggerId'), json_extract(payload_json, '$.externalId'))
    WHERE kind = 'external_event_received';

DROP INDEX actions_listener;
ALTER TABLE actions RENAME COLUMN actor_listener_id TO actor_trigger_id;
CREATE INDEX actions_trigger ON actions (actor_trigger_id, started_at)
    WHERE actor_trigger_id IS NOT NULL;
