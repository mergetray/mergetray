CREATE TABLE repositories_new (
    id TEXT PRIMARY KEY NOT NULL,
    github_owner TEXT,
    github_name TEXT,
    clone_path TEXT NOT NULL UNIQUE,
    default_branch TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    launch_command TEXT NOT NULL DEFAULT '',
    checks_command TEXT NOT NULL DEFAULT '',
    excluded_files TEXT NOT NULL DEFAULT '[]',
    CHECK ((github_owner IS NULL) = (github_name IS NULL))
) STRICT;
INSERT INTO repositories_new SELECT * FROM repositories;
DROP TABLE repositories;
ALTER TABLE repositories_new RENAME TO repositories;
CREATE UNIQUE INDEX repositories_repo ON repositories (lower(github_owner), lower(github_name));
