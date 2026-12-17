-- Support the singleton Oracle system stream and persist Oracle agent/voice settings.

CREATE TABLE streams_new (
    id                   TEXT PRIMARY KEY NOT NULL,
    repository_id        TEXT REFERENCES repositories (id),
    parent_id            TEXT REFERENCES streams_new (id),
    title                TEXT NOT NULL CHECK (length(trim(title)) > 0),
    intent               TEXT NOT NULL,
    origin               TEXT NOT NULL CHECK (origin IN ('user', 'issue', 'pull_request_sync', 'automation', 'oracle')),
    attention            TEXT NOT NULL CHECK (attention IN ('active', 'snoozed', 'done')),
    snoozed_until        INTEGER,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    snoozed_at           INTEGER,
    note                 TEXT,
    noted_at             INTEGER,
    parent_relation      TEXT NOT NULL DEFAULT 'work'
                         CHECK (parent_relation IN ('work', 'stack')),
    closure_reason       TEXT CHECK (closure_reason IN ('resolved', 'cancelled')),
    closed_at            INTEGER,
    closed_by            TEXT,
    snooze_scope         TEXT CHECK (snooze_scope IN ('stream', 'branch')),
    woken_at             INTEGER,
    involvement_override TEXT CHECK (involvement_override IN ('yours', 'team')),
    involvement_engaged  INTEGER NOT NULL DEFAULT 0 CHECK (involvement_engaged IN (0, 1)),
    context_revision     INTEGER NOT NULL DEFAULT 0,
    work_type            TEXT,
    CHECK (attention = 'snoozed' OR snoozed_until IS NULL),
    CHECK (origin != 'oracle' OR (repository_id IS NULL AND parent_id IS NULL))
) STRICT;

INSERT INTO streams_new (
    id, repository_id, parent_id, title, intent, origin, attention,
    snoozed_until, created_at, updated_at, snoozed_at, note, noted_at,
    parent_relation, closure_reason, closed_at, closed_by, snooze_scope,
    woken_at, involvement_override, involvement_engaged, context_revision, work_type
)
SELECT
    id, repository_id, parent_id, title, intent, origin, attention,
    snoozed_until, created_at, updated_at, snoozed_at, note, noted_at,
    parent_relation, closure_reason, closed_at, closed_by, snooze_scope,
    woken_at, involvement_override, involvement_engaged, context_revision, work_type
FROM streams;

DROP TABLE streams;
ALTER TABLE streams_new RENAME TO streams;

CREATE INDEX streams_parent ON streams (parent_id);
CREATE INDEX streams_repository ON streams (repository_id);
CREATE UNIQUE INDEX streams_oracle_singleton ON streams (origin) WHERE origin = 'oracle';

ALTER TABLE settings ADD COLUMN oracle TEXT;
