-- A stream can work in the project's local checkout instead of a worktree of
-- its own. Paths are no longer unique across history: a local checkout is
-- used by one stream at a time, and by others once it's released. They stay
-- unique among environments in use.
CREATE TABLE environments_new (
    id          TEXT PRIMARY KEY NOT NULL,
    stream_id   TEXT NOT NULL UNIQUE REFERENCES streams (id),
    project_id  TEXT NOT NULL REFERENCES projects (id),
    kind        TEXT NOT NULL DEFAULT 'worktree' CHECK (kind IN ('worktree', 'local_checkout')),
    path        TEXT NOT NULL,
    branch      TEXT NOT NULL,
    base_ref    TEXT NOT NULL,
    base_commit TEXT NOT NULL,
    state       TEXT NOT NULL CHECK (state IN ('active', 'retired')),
    created_at  INTEGER NOT NULL,
    retired_at  INTEGER,
    CHECK ((state = 'retired') = (retired_at IS NOT NULL))
) STRICT;

INSERT INTO environments_new (id, stream_id, project_id, path, branch, base_ref, base_commit, state, created_at, retired_at)
SELECT id, stream_id, project_id, path, branch, base_ref, base_commit, state, created_at, retired_at
FROM environments;

DROP TABLE environments;
ALTER TABLE environments_new RENAME TO environments;

CREATE UNIQUE INDEX environments_active_path ON environments (path) WHERE state = 'active';
