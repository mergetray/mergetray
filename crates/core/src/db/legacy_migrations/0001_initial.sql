-- Projects: one row per registered repository.
CREATE TABLE projects (
    id             TEXT PRIMARY KEY NOT NULL,
    github_owner   TEXT NOT NULL,
    github_name    TEXT NOT NULL,
    clone_path     TEXT NOT NULL UNIQUE,
    default_branch TEXT NOT NULL,
    created_at     INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX projects_repo ON projects (lower(github_owner), lower(github_name));

-- Streams: the organizing unit. Containment is a tree via parent_id.
CREATE TABLE streams (
    id            TEXT PRIMARY KEY NOT NULL,
    project_id    TEXT REFERENCES projects (id),
    parent_id     TEXT REFERENCES streams (id),
    title         TEXT NOT NULL CHECK (length(trim(title)) > 0),
    intent        TEXT NOT NULL,
    origin        TEXT NOT NULL CHECK (origin IN ('user', 'issue', 'pull_request_sync')),
    attention     TEXT NOT NULL CHECK (attention IN ('active', 'snoozed', 'done')),
    snoozed_until INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    CHECK (attention = 'snoozed' OR snoozed_until IS NULL)
) STRICT;
CREATE INDEX streams_parent ON streams (parent_id);
CREATE INDEX streams_project ON streams (project_id);

-- Links from streams to external sources. An external item links to one stream.
CREATE TABLE stream_links (
    id          TEXT PRIMARY KEY NOT NULL,
    stream_id   TEXT NOT NULL REFERENCES streams (id),
    role        TEXT NOT NULL CHECK (role IN ('origin', 'related')),
    kind        TEXT NOT NULL,
    external_id TEXT NOT NULL,
    url         TEXT NOT NULL,
    source_json TEXT NOT NULL,
    fetched_at  INTEGER NOT NULL,
    created_at  INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX stream_links_external ON stream_links (kind, external_id);
CREATE INDEX stream_links_stream ON stream_links (stream_id);

-- The action log. stream_id and project_id have no foreign keys because a
-- failed action may reference something that was never created.
CREATE TABLE actions (
    id             TEXT PRIMARY KEY NOT NULL,
    actor          TEXT NOT NULL CHECK (actor IN ('human', 'companion', 'hook', 'sync')),
    kind           TEXT NOT NULL,
    arguments_json TEXT NOT NULL,
    status         TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed')),
    outcome_json   TEXT,
    error_message  TEXT,
    stream_id      TEXT,
    project_id     TEXT,
    started_at     INTEGER NOT NULL,
    finished_at    INTEGER
) STRICT;
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);

-- Events: append-only record of what happened; the input to readiness rules.
CREATE TABLE events (
    id           TEXT PRIMARY KEY NOT NULL,
    stream_id    TEXT REFERENCES streams (id),
    project_id   TEXT REFERENCES projects (id),
    action_id    TEXT REFERENCES actions (id),
    kind         TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    occurred_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX events_stream ON events (stream_id, occurred_at);
