-- A stream can adopt a worktree made outside MergeTray when its branch is
-- already checked out there, instead of failing to check it out twice.
CREATE TABLE environments_new (
    id          TEXT PRIMARY KEY NOT NULL,
    stream_id   TEXT NOT NULL UNIQUE REFERENCES streams (id),
    project_id  TEXT NOT NULL REFERENCES projects (id),
    kind        TEXT NOT NULL DEFAULT 'worktree'
                CHECK (kind IN ('worktree', 'local_checkout', 'existing_worktree')),
    path        TEXT NOT NULL,
    branch      TEXT NOT NULL,
    base_ref    TEXT NOT NULL,
    base_commit TEXT NOT NULL,
    state       TEXT NOT NULL CHECK (state IN ('active', 'retired')),
    created_at  INTEGER NOT NULL,
    retired_at  INTEGER,
    CHECK ((state = 'retired') = (retired_at IS NOT NULL))
) STRICT;

INSERT INTO environments_new (id, stream_id, project_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at)
SELECT id, stream_id, project_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at
FROM environments;

DROP TABLE environments;
ALTER TABLE environments_new RENAME TO environments;

CREATE UNIQUE INDEX environments_active_path ON environments (path) WHERE state = 'active';
