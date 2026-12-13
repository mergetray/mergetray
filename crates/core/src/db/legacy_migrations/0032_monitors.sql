-- A monitor owns an existing automation and its stored observation task.
CREATE TABLE monitors (
    automation_id TEXT PRIMARY KEY NOT NULL REFERENCES automations(id),
    stream_id TEXT NOT NULL REFERENCES streams(id),
    state TEXT NOT NULL CHECK(state IN ('active','paused','issue','succeeded','incomplete','cancelled')),
    record_json TEXT NOT NULL
) STRICT;
CREATE INDEX monitors_stream ON monitors(stream_id);

ALTER TABLE automation_runs ADD COLUMN monitor_evaluated_at INTEGER;
