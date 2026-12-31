-- What a stream's branch was compared against when it merged, so its Code
-- tab still shows the merged work once the base branch contains the branch.
CREATE TABLE stream_merges (
    stream_id    TEXT PRIMARY KEY NOT NULL REFERENCES streams (id),
    -- The branch commit that merged.
    head         TEXT NOT NULL,
    -- The merge base of `head` and the base branch right before it moved.
    base         TEXT NOT NULL,
    -- The base branch's commit once the branch was in it.
    merge_commit TEXT NOT NULL,
    -- The branch it merged into, such as `main`.
    into_branch  TEXT NOT NULL,
    merged_at    INTEGER NOT NULL
) STRICT;
