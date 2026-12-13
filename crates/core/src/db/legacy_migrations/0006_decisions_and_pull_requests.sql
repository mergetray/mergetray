-- Decisions: choices that block or shape a stream's work. Open until a person
-- resolves them; an open decision is input the stream needs.
CREATE TABLE decisions (
    id           TEXT PRIMARY KEY NOT NULL,
    stream_id    TEXT NOT NULL REFERENCES streams (id),
    question     TEXT NOT NULL CHECK (length(trim(question)) > 0),
    context      TEXT NOT NULL,
    options_json TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('open', 'resolved')),
    resolution   TEXT,
    raised_by    TEXT NOT NULL CHECK (raised_by IN ('human', 'companion', 'hook', 'sync')),
    created_at   INTEGER NOT NULL,
    resolved_at  INTEGER,
    CHECK ((status = 'resolved') = (resolution IS NOT NULL))
) STRICT;
CREATE INDEX decisions_stream ON decisions (stream_id, created_at);

-- Pull requests: each belongs to exactly one stream. The snapshot holds the
-- latest facts fetched from GitHub; changes between snapshots become events.
CREATE TABLE pull_requests (
    id            TEXT PRIMARY KEY NOT NULL,
    stream_id     TEXT NOT NULL REFERENCES streams (id),
    repo_owner    TEXT NOT NULL,
    repo_name     TEXT NOT NULL,
    number        INTEGER NOT NULL CHECK (number > 0),
    state         TEXT NOT NULL CHECK (state IN ('open', 'merged', 'closed')),
    snapshot_json TEXT NOT NULL,
    fetched_at    INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX pull_requests_repo_number ON pull_requests (lower(repo_owner), lower(repo_name), number);
CREATE INDEX pull_requests_stream ON pull_requests (stream_id);

-- When a stream was snoozed, so new activity after that can wake it.
ALTER TABLE streams ADD COLUMN snoozed_at INTEGER;
