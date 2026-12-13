-- Summary refresh needs only the latest posted review for each stream.
CREATE INDEX events_latest_agent_review
ON events (stream_id, occurred_at DESC, recorded_sequence DESC)
WHERE kind = 'agent_review_posted';
