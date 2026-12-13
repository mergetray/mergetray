-- Reverse traversal also supplies rowid DESC for equal completion timestamps.
CREATE INDEX session_turns_review ON session_turns (session_id, status = 'completed', completed_at)
    WHERE status != 'in_progress';
