-- A polled source checks its own earlier deliveries for every item on every
-- poll, so its action log entries are indexed by source.
CREATE INDEX actions_source ON actions (actor_source_id, started_at)
    WHERE actor_source_id IS NOT NULL;
