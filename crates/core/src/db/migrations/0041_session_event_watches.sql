-- What an agent session waits for while it's idle. A session has one watch: a
-- new one replaces it, and it fires once. `cursor` is the event sequence it
-- looks after, `message_id` the queued message that woke the session, and
-- `wakeups` how many it has had since a person last sent it a message.
CREATE TABLE IF NOT EXISTS session_event_watches (
    session_id  TEXT PRIMARY KEY NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    filter_json TEXT NOT NULL,
    cursor      INTEGER NOT NULL,
    status      TEXT NOT NULL,
    reason      TEXT,
    message_id  TEXT,
    wakeups     INTEGER NOT NULL DEFAULT 0
) STRICT;
