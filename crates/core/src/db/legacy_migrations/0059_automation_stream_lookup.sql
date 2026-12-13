-- Stream details resolve their automation author from the earliest run.
CREATE INDEX automation_runs_stream ON automation_runs (stream_id, queued_at, id)
    WHERE stream_id IS NOT NULL;
