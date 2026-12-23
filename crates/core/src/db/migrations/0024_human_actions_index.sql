-- Metrics reads everything people did, over all time. This holds the columns it
-- needs, so it skips the rows themselves, which can hold whole context docs.
CREATE INDEX actions_human
    ON actions (started_at, kind, status, stream_id, repository_id)
    WHERE actor = 'human';
