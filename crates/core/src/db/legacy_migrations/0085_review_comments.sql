-- Comments on lines of a stream's diff, before any pull request. A comment
-- anchors by its line's text, so it follows the code as it moves.
CREATE TABLE review_comments (
    id                TEXT PRIMARY KEY,
    stream_id         TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    path              TEXT NOT NULL,
    side              TEXT NOT NULL CHECK (side IN ('old', 'new')),
    line              INTEGER NOT NULL CHECK (line > 0),
    line_text         TEXT NOT NULL,
    -- NULL for a person; the session for an agent.
    author_session_id TEXT,
    body              TEXT NOT NULL,
    edited            INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1)),
    status            TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'wont_fix')),
    -- 'person', or the session that resolved it; NULL while open.
    resolved_by       TEXT,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;
CREATE INDEX review_comments_stream ON review_comments (stream_id, created_at);

CREATE TABLE review_comment_replies (
    id                TEXT PRIMARY KEY,
    comment_id        TEXT NOT NULL REFERENCES review_comments (id) ON DELETE CASCADE,
    author_session_id TEXT,
    body              TEXT NOT NULL,
    edited            INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1)),
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;
CREATE INDEX review_comment_replies_comment ON review_comment_replies (comment_id, created_at);
