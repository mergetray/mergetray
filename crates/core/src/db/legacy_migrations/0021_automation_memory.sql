CREATE TABLE automation_memory (
    run_id TEXT PRIMARY KEY REFERENCES automation_runs (id) ON DELETE CASCADE,
    automation_id TEXT NOT NULL REFERENCES automations (id),
    recorded_at INTEGER NOT NULL,
    did TEXT NOT NULL,
    takeaway TEXT NOT NULL,
    learned TEXT NOT NULL,
    next_step TEXT
) STRICT;
CREATE INDEX automation_memory_recent ON automation_memory (automation_id, recorded_at DESC);
