-- Sessions Plan started, so they're known without an attached run.
CREATE TABLE planning_sessions (
    session_id TEXT PRIMARY KEY NOT NULL REFERENCES sessions (id)
) STRICT;
