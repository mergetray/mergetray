-- Unread tracking reads one stream's pull request updates in recording order.
CREATE INDEX events_stream_kind_recorded ON events (stream_id, kind, recorded_sequence);
