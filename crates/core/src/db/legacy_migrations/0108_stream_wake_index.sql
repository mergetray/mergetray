-- Match LAST_WAKE in snooze.rs so newer, unrelated events can be skipped.
CREATE INDEX events_stream_wake ON events (stream_id, occurred_at)
WHERE kind IN ('pull_request_attached', 'pull_request_changed', 'session_turn_finished',
    'approval_requested', 'session_needs_you', 'session_failed');
