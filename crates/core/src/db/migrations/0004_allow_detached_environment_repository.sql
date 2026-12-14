-- Allow non-standalone environments to outlive a removed repository while
-- keeping standalone environments without a repository.
CREATE TABLE environments_new (
    id            TEXT PRIMARY KEY NOT NULL,
    stream_id     TEXT NOT NULL UNIQUE REFERENCES streams (id),
    repository_id TEXT REFERENCES repositories (id),
    kind          TEXT NOT NULL DEFAULT 'worktree'
                  CHECK (kind IN ('worktree', 'local_checkout', 'existing_worktree', 'standalone')),
    path          TEXT NOT NULL,
    branch        TEXT NOT NULL,
    base_ref      TEXT NOT NULL,
    base_commit   TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('active', 'retired')),
    created_at    INTEGER NOT NULL,
    retired_at    INTEGER,
    CHECK ((state = 'retired') = (retired_at IS NOT NULL)),
    CHECK (kind != 'standalone' OR repository_id IS NULL),
    CHECK (kind != 'standalone' OR (branch = '' AND base_ref = '' AND base_commit = ''))
) STRICT;

INSERT INTO environments_new (
    id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at
)
SELECT
    id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at, retired_at
FROM environments;

DROP TABLE environments;
ALTER TABLE environments_new RENAME TO environments;
CREATE UNIQUE INDEX environments_active_path ON environments (path) WHERE state = 'active';
