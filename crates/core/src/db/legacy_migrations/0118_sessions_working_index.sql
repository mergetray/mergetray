-- Stream summaries count working sessions without walking idle session history.
CREATE INDEX sessions_working ON sessions (stream_id)
WHERE state IN ('starting', 'working', 'waiting_for_approval', 'waiting_for_input');
