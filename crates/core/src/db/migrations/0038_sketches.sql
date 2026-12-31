-- Sketches: free design boards of a repository's. Their drafts live in
-- MergeTray's data folder (sketches/<repository>/<sketch>/) and are copied
-- into the one stream that has each open. `key` is the folder name in that
-- stream's worktree (.mergetray/drafts/<key>/), fixed when it's made.
CREATE TABLE sketches (
    id                TEXT PRIMARY KEY NOT NULL,
    repository_id     TEXT NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    key               TEXT NOT NULL,
    name              TEXT NOT NULL,
    position          INTEGER NOT NULL,
    made_in_stream_id TEXT REFERENCES streams (id) ON DELETE SET NULL,
    open_in_stream_id TEXT REFERENCES streams (id) ON DELETE SET NULL,
    shared            INTEGER NOT NULL DEFAULT 0,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    UNIQUE (repository_id, key)
);
CREATE INDEX sketches_open_in ON sketches (open_in_stream_id);
