-- Cursors use recording order, not external occurrence times. Opt-in and
-- resume reset to the current high-water mark; there is no historical backfill.
ALTER TABLE automations ADD COLUMN event_cursor INTEGER NOT NULL DEFAULT 0;
ALTER TABLE events ADD COLUMN recorded_sequence INTEGER NOT NULL DEFAULT 0;
UPDATE events SET recorded_sequence = rowid;
CREATE UNIQUE INDEX events_recorded_sequence ON events (recorded_sequence);
CREATE INDEX events_kind_recorded ON events (kind, recorded_sequence);

CREATE TABLE automation_runs_new (
    id              TEXT PRIMARY KEY NOT NULL,
    automation_id   TEXT NOT NULL REFERENCES automations (id),
    revision        INTEGER NOT NULL,
    run_trigger     TEXT NOT NULL CHECK (run_trigger IN ('scheduled', 'manual', 'retry', 'event')),
    scheduled_for   INTEGER,
    event_id        TEXT REFERENCES events (id),
    event_json      TEXT,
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
    CHECK ((run_trigger IN ('scheduled', 'event')) = (request_id IS NULL)),
    CHECK (run_trigger != 'event' OR (event_id IS NOT NULL AND event_json IS NOT NULL))
) STRICT;

INSERT INTO automation_runs_new (id, automation_id, revision, run_trigger, scheduled_for, request_id, definition_json, permissions, status, detail, stop_requested, stream_id, session_id, turn_id, retry_of, start_action_id, queued_at, started_at, finished_at, reviewed_at) SELECT id, automation_id, revision, run_trigger, scheduled_for, request_id, definition_json, permissions, status, detail, stop_requested, stream_id, session_id, turn_id, retry_of, start_action_id, queued_at, started_at, finished_at, reviewed_at FROM automation_runs;
DROP TABLE automation_runs;
ALTER TABLE automation_runs_new RENAME TO automation_runs;
CREATE UNIQUE INDEX automation_runs_occurrence ON automation_runs (automation_id, scheduled_for)
    WHERE scheduled_for IS NOT NULL;
CREATE UNIQUE INDEX automation_runs_request ON automation_runs (automation_id, request_id)
    WHERE request_id IS NOT NULL;
CREATE INDEX automation_runs_automation ON automation_runs (automation_id, queued_at);
CREATE INDEX automation_runs_session ON automation_runs (session_id);
CREATE INDEX automation_runs_status ON automation_runs (status);

CREATE UNIQUE INDEX automation_runs_event ON automation_runs (automation_id, event_id) WHERE run_trigger = 'event';
