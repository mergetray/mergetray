-- One pending attempt for the specific turn stopped by a provider quota.
CREATE TABLE session_refill_resumes (
    session_id TEXT PRIMARY KEY REFERENCES sessions(id),
    turn_id TEXT NOT NULL,
    resume_at INTEGER NOT NULL,
    attempted INTEGER NOT NULL DEFAULT 0
) STRICT;
