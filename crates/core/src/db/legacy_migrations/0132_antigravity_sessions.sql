-- Accept Antigravity as a session provider and as the default agent,
-- preserving existing sessions, settings and indexes.
CREATE TABLE sessions_new (
    id                 TEXT PRIMARY KEY NOT NULL,
    stream_id          TEXT NOT NULL REFERENCES streams (id),
    environment_id     TEXT NOT NULL REFERENCES environments (id),
    provider           TEXT NOT NULL CHECK (provider IN ('codex', 'claude_code', 'pi', 'antigravity')),
    provider_thread_id TEXT NOT NULL UNIQUE,
    title              TEXT NOT NULL,
    brief              TEXT NOT NULL,
    state              TEXT NOT NULL CHECK (state IN (
        'starting', 'working', 'waiting_for_approval', 'waiting_for_input',
        'idle', 'interrupted', 'failed')),
    state_detail       TEXT,
    current_turn_id    TEXT,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    model              TEXT,
    reasoning_effort   TEXT,
    reviewed_turn_id   TEXT,
    ended_at           INTEGER,
    task               TEXT,
    execution_policy   TEXT NOT NULL DEFAULT '{"kind":"ordinary"}',
    runs_in_terminal   INTEGER NOT NULL DEFAULT 0,
    approval_level     TEXT
) STRICT;
INSERT INTO sessions_new (
    id, stream_id, environment_id, provider, provider_thread_id, title, brief, state,
    state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort,
    reviewed_turn_id, ended_at, task, execution_policy, runs_in_terminal, approval_level)
SELECT
    id, stream_id, environment_id, provider, provider_thread_id, title, brief, state,
    state_detail, current_turn_id, created_at, updated_at, model, reasoning_effort,
    reviewed_turn_id, ended_at, task, execution_policy, runs_in_terminal, approval_level
FROM sessions;
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_stream ON sessions (stream_id, created_at);
CREATE INDEX sessions_environment ON sessions (environment_id);
-- Readiness loads unended in-app sessions newest first on each refresh.
CREATE INDEX sessions_readiness ON sessions (created_at DESC, id DESC)
WHERE ended_at IS NULL AND runs_in_terminal = 0;
-- Stream summaries count working sessions without walking idle session history.
CREATE INDEX sessions_working ON sessions (stream_id)
WHERE state IN ('starting', 'working', 'waiting_for_approval', 'waiting_for_input');
CREATE TABLE settings_new (
    id                    INTEGER PRIMARY KEY CHECK (id = 1),
    theme                 TEXT NOT NULL CHECK (theme IN ('system', 'light', 'dark')),
    notifications_enabled INTEGER NOT NULL CHECK (notifications_enabled IN (0, 1)),
    notification_sound    INTEGER NOT NULL CHECK (notification_sound IN (0, 1)),
    notify_when_focused   INTEGER NOT NULL CHECK (notify_when_focused IN (0, 1)),
    oracle_model          TEXT,
    oracle_effort         TEXT,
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
    id, theme, notifications_enabled, notification_sound, notify_when_focused, oracle_model,
    oracle_effort, activity_snooze_days, hidden_models, snooze_morning_hour, session_reuse,
    model_selections, color_vision, alpha_features, workflow_classifier, launch_telemetry,
    default_agent, automatic_step_limit)
SELECT
    id, theme, notifications_enabled, notification_sound, notify_when_focused, oracle_model,
    oracle_effort, activity_snooze_days, hidden_models, snooze_morning_hour, session_reuse,
    model_selections, color_vision, alpha_features, workflow_classifier, launch_telemetry,
    default_agent, automatic_step_limit
FROM settings;
DROP TABLE settings;
ALTER TABLE settings_new RENAME TO settings;
