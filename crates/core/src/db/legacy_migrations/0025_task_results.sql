-- The immutable task revision/schema remains on sessions.task.
CREATE TABLE task_results (
    session_id TEXT PRIMARY KEY REFERENCES sessions(id),
    turn_id TEXT,
    status TEXT NOT NULL,
    output TEXT,
    value_json TEXT,
    error TEXT
);
