-- Read markers do not count as activity. Keep latest-activity lookups independent
-- of how many read markers have accumulated since the last meaningful event.
CREATE INDEX events_stream_activity ON events (stream_id, occurred_at)
    WHERE kind != 'sources_read_changed';
