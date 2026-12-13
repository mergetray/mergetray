-- Remove Oracle tables, settings, and companion actor columns.
-- Historical companion actions (which required human approval) and stream
-- closures attributed to them are preserved as human actions.

UPDATE streams SET closed_by = 'human' WHERE closed_by = 'companion';

CREATE TABLE actions_new (
    id TEXT PRIMARY KEY NOT NULL,
    actor TEXT NOT NULL CHECK (actor IN ('human', 'hook', 'sync', 'automation', 'agent', 'external', 'source')),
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
    actor_trigger_id TEXT,
    actor_source_id TEXT
) STRICT;

INSERT INTO actions_new (
    id, actor, kind, arguments_json, status, outcome_json, error_message,
    stream_id, repository_id, started_at, finished_at, actor_session_id,
    actor_trigger_id, actor_source_id)
SELECT
    id,
    CASE WHEN actor = 'companion' THEN 'human' ELSE actor END,
    kind, arguments_json, status, outcome_json, error_message,
    stream_id, repository_id, started_at, finished_at, actor_session_id,
    actor_trigger_id, actor_source_id
FROM actions;

DROP TABLE actions;
ALTER TABLE actions_new RENAME TO actions;
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);
CREATE INDEX actions_trigger ON actions (actor_trigger_id, started_at)
    WHERE actor_trigger_id IS NOT NULL;
CREATE INDEX actions_source ON actions (actor_source_id, started_at)
    WHERE actor_source_id IS NOT NULL;

DROP TABLE oracle_usage;
DROP TABLE oracle_tool_results;
DROP TABLE oracle_batches;
DROP TABLE oracle_items;
DROP TABLE oracles;

CREATE TABLE settings_new (
    id                    INTEGER PRIMARY KEY CHECK (id = 1),
    theme                 TEXT NOT NULL CHECK (theme IN ('system', 'light', 'dark')),
    notifications_enabled INTEGER NOT NULL CHECK (notifications_enabled IN (0, 1)),
    notification_sound    INTEGER NOT NULL CHECK (notification_sound IN (0, 1)),
    notify_when_focused   INTEGER NOT NULL CHECK (notify_when_focused IN (0, 1)),
    activity_snooze_days  INTEGER NOT NULL DEFAULT 7 CHECK (activity_snooze_days BETWEEN 1 AND 365),
    hidden_models         TEXT NOT NULL DEFAULT '[]',
    snooze_morning_hour   INTEGER NOT NULL DEFAULT 8 CHECK (snooze_morning_hour BETWEEN 4 AND 11),
    session_reuse         TEXT NOT NULL DEFAULT '[]',
    model_selections      TEXT NOT NULL DEFAULT '[]',
    color_vision          TEXT NOT NULL DEFAULT 'standard'
        CHECK (color_vision IN ('standard', 'red_green')),
    alpha_features        TEXT NOT NULL DEFAULT '[]',
    workflow_classifier   TEXT,
    launch_telemetry      TEXT NOT NULL DEFAULT 'enabled'
        CHECK (launch_telemetry IN ('enabled', 'disabled')),
    default_agent         TEXT
        CHECK (default_agent IN ('codex', 'claude_code', 'pi', 'antigravity')),
    automatic_step_limit  INTEGER NOT NULL DEFAULT 2
) STRICT;

INSERT INTO settings_new (
    id, theme, notifications_enabled, notification_sound, notify_when_focused,
    activity_snooze_days, hidden_models, snooze_morning_hour, session_reuse,
    model_selections, color_vision, alpha_features, workflow_classifier,
    launch_telemetry, default_agent, automatic_step_limit)
SELECT
    id, theme, notifications_enabled, notification_sound, notify_when_focused,
    activity_snooze_days, hidden_models, snooze_morning_hour, session_reuse,
    model_selections, color_vision, alpha_features, workflow_classifier,
    launch_telemetry, default_agent, automatic_step_limit
FROM settings;

DROP TABLE settings;
ALTER TABLE settings_new RENAME TO settings;
