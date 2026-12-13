-- A stream's working environment: exactly one git worktree, created lazily.
-- One row per stream; retiring keeps the row (and the branch) so the
-- environment can be recreated later.
CREATE TABLE environments (
    id          TEXT PRIMARY KEY NOT NULL,
    stream_id   TEXT NOT NULL UNIQUE REFERENCES streams (id),
    project_id  TEXT NOT NULL REFERENCES projects (id),
    path        TEXT NOT NULL UNIQUE,
    branch      TEXT NOT NULL,
    base_ref    TEXT NOT NULL,
    base_commit TEXT NOT NULL,
    state       TEXT NOT NULL CHECK (state IN ('active', 'retired')),
    created_at  INTEGER NOT NULL,
    retired_at  INTEGER,
    CHECK ((state = 'retired') = (retired_at IS NOT NULL))
) STRICT;

-- Terminal sessions. Shells belong to the app process; scrollback is kept so
-- the overview can show what happened last, even after the app quits.
CREATE TABLE terminals (
    id             TEXT PRIMARY KEY NOT NULL,
    stream_id      TEXT NOT NULL REFERENCES streams (id),
    environment_id TEXT NOT NULL REFERENCES environments (id),
    cwd            TEXT NOT NULL,
    shell          TEXT NOT NULL,
    started_at     INTEGER NOT NULL,
    ended_at       INTEGER,
    exit_code      INTEGER,
    end_reason     TEXT CHECK (end_reason IN ('exited', 'closed', 'app_quit')),
    scrollback     BLOB NOT NULL DEFAULT x'',
    CHECK ((ended_at IS NULL) = (end_reason IS NULL))
) STRICT;
CREATE INDEX terminals_stream ON terminals (stream_id, started_at);
