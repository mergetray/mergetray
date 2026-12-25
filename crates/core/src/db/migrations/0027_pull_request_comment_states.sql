-- Comments on a stream's pull request that the person dismissed without
-- answering. Viewing never dismisses one.
CREATE TABLE pull_request_comment_states (
    stream_id    TEXT NOT NULL REFERENCES streams (id),
    number       INTEGER NOT NULL CHECK (number > 0),
    comment_id   TEXT NOT NULL,
    dismissed_at INTEGER,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (stream_id, number, comment_id)
) STRICT;
