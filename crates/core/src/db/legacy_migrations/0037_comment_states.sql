-- What the person has done about each comment on a linked issue: viewed it,
-- snoozed it, or marked it done. Replies are read from GitHub, not stored.
CREATE TABLE comment_states (
    link_id       TEXT NOT NULL REFERENCES stream_links (id),
    comment_id    TEXT NOT NULL,
    viewed_at     INTEGER,
    snoozed       INTEGER NOT NULL DEFAULT 0 CHECK (snoozed IN (0, 1)),
    snoozed_until INTEGER,
    done_at       INTEGER,
    updated_at    INTEGER NOT NULL,
    PRIMARY KEY (link_id, comment_id),
    CHECK (snoozed = 1 OR snoozed_until IS NULL)
) STRICT;
