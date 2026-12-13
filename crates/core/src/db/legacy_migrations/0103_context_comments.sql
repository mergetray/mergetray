-- Threaded comments on a stream's context doc, from people and agents. A
-- thread is its first comment; replies name it in `thread_id`, one level deep.
CREATE TABLE context_comments (
    id                  TEXT PRIMARY KEY,
    stream_id           TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    -- The thread's first comment; its own id for that comment.
    thread_id           TEXT NOT NULL,
    -- Who wrote it: an actor kind, and the session for an agent.
    actor               TEXT NOT NULL,
    session_id          TEXT,
    -- The heading the thread is about, on its first comment; NULL for the whole doc.
    section             TEXT,
    -- On a thread's first comment: the doc's text it's about, as the doc shows
    -- it, for an inline comment; NULL for a comment on the section or doc.
    quote               TEXT,
    -- The doc's revision when it was written.
    revision            INTEGER NOT NULL,
    body                TEXT NOT NULL,
    created_at          INTEGER NOT NULL,
    edited_at           INTEGER,
    -- A deleted comment keeps its place in the thread, without its text.
    deleted_at          INTEGER,
    -- On a thread's first comment: when and by whom it was resolved.
    resolved_at         INTEGER,
    resolved_actor      TEXT,
    resolved_session_id TEXT
) STRICT;

CREATE INDEX context_comments_stream ON context_comments (stream_id, created_at);

CREATE TABLE context_comment_reactions (
    comment_id TEXT NOT NULL REFERENCES context_comments (id) ON DELETE CASCADE,
    emoji      TEXT NOT NULL,
    -- One reaction per author and emoji: 'human', or the agent's session id.
    author     TEXT NOT NULL,
    actor      TEXT NOT NULL,
    session_id TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (comment_id, emoji, author)
) STRICT;
