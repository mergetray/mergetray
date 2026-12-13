-- Automations: named, scheduled tasks a person defines, and the runs they
-- produce. Streams can now come from an automation run, and the automation
-- runner is an actor in the action log. Both are CHECK constraints, so their
-- tables are rebuilt.

CREATE TABLE streams_new (
    id            TEXT PRIMARY KEY NOT NULL,
    project_id    TEXT REFERENCES projects (id),
    parent_id     TEXT REFERENCES streams (id),
    title         TEXT NOT NULL CHECK (length(trim(title)) > 0),
    intent        TEXT NOT NULL,
    origin        TEXT NOT NULL CHECK (origin IN ('user', 'issue', 'pull_request_sync', 'automation')),
    attention     TEXT NOT NULL CHECK (attention IN ('active', 'snoozed', 'done')),
    snoozed_until INTEGER,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    snoozed_at    INTEGER,
    note          TEXT,
    noted_at      INTEGER,
    CHECK (attention = 'snoozed' OR snoozed_until IS NULL)
) STRICT;

INSERT INTO streams_new (id, project_id, parent_id, title, intent, origin, attention, snoozed_until,
                         created_at, updated_at, snoozed_at, note, noted_at)
SELECT id, project_id, parent_id, title, intent, origin, attention, snoozed_until,
       created_at, updated_at, snoozed_at, note, noted_at
FROM streams;

DROP TABLE streams;
ALTER TABLE streams_new RENAME TO streams;
CREATE INDEX streams_parent ON streams (parent_id);
CREATE INDEX streams_project ON streams (project_id);

CREATE TABLE actions_new (
    id             TEXT PRIMARY KEY NOT NULL,
    actor          TEXT NOT NULL CHECK (actor IN ('human', 'companion', 'hook', 'sync', 'automation')),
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

INSERT INTO actions_new (id, actor, kind, arguments_json, status, outcome_json, error_message,
                         stream_id, project_id, started_at, finished_at)
SELECT id, actor, kind, arguments_json, status, outcome_json, error_message,
       stream_id, project_id, started_at, finished_at
FROM actions;

DROP TABLE actions;
ALTER TABLE actions_new RENAME TO actions;
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);

-- The editable definition is versioned: `revision` counts saves, and each run
-- keeps a copy of the definition it ran. `project_id` is the definition's
-- project, kept for filtering. `anchor_at` is where interval schedules count
-- from; `next_due_at` is the scheduler's cursor.
CREATE TABLE automations (
    id              TEXT PRIMARY KEY NOT NULL,
    name            TEXT NOT NULL CHECK (length(trim(name)) > 0),
    definition_json TEXT NOT NULL,
    project_id      TEXT,
    revision        INTEGER NOT NULL,
    state           TEXT NOT NULL CHECK (state IN ('draft', 'enabled', 'paused', 'archived')),
    state_reason    TEXT,
    anchor_at       INTEGER NOT NULL,
    next_due_at     INTEGER,
    enabled_at      INTEGER,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;
CREATE INDEX automations_due ON automations (next_due_at) WHERE state = 'enabled';

-- One row per occurrence or request. A scheduled occurrence is unique per
-- automation, and so is a manual request id, so repeated ticks and retried
-- submissions can't admit the same work twice.
CREATE TABLE automation_runs (
    id              TEXT PRIMARY KEY NOT NULL,
    automation_id   TEXT NOT NULL REFERENCES automations (id),
    revision        INTEGER NOT NULL,
    run_trigger     TEXT NOT NULL CHECK (run_trigger IN ('scheduled', 'manual', 'retry')),
    scheduled_for   INTEGER,
    request_id      TEXT,
    definition_json TEXT NOT NULL,
    permissions     TEXT NOT NULL,
    status          TEXT NOT NULL CHECK (status IN ('queued', 'preparing', 'running', 'completed',
                                                    'failed', 'interrupted', 'cancelled', 'skipped')),
    detail          TEXT,
    stop_requested  TEXT CHECK (stop_requested IN ('cancel', 'deadline')),
    stream_id       TEXT REFERENCES streams (id),
    session_id      TEXT REFERENCES sessions (id),
    turn_id         TEXT,
    retry_of        TEXT REFERENCES automation_runs (id),
    start_action_id TEXT REFERENCES actions (id),
    queued_at       INTEGER NOT NULL,
    started_at      INTEGER,
    finished_at     INTEGER,
    -- When a person marked the finished run's result reviewed.
    reviewed_at     INTEGER,
    CHECK ((run_trigger = 'scheduled') = (scheduled_for IS NOT NULL)),
    CHECK ((run_trigger = 'scheduled') = (request_id IS NULL))
) STRICT;
CREATE UNIQUE INDEX automation_runs_occurrence ON automation_runs (automation_id, scheduled_for)
    WHERE scheduled_for IS NOT NULL;
CREATE UNIQUE INDEX automation_runs_request ON automation_runs (automation_id, request_id)
    WHERE request_id IS NOT NULL;
CREATE INDEX automation_runs_automation ON automation_runs (automation_id, queued_at);
CREATE INDEX automation_runs_session ON automation_runs (session_id);
CREATE INDEX automation_runs_status ON automation_runs (status);
