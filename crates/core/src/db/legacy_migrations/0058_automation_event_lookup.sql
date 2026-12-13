-- Delivery history looks up every automation run for an event, including retries.
CREATE INDEX automation_runs_event_lookup ON automation_runs (event_id, queued_at, id)
    WHERE event_id IS NOT NULL;
