-- A message is marked as sending before it goes to the agent, and holds the
-- reason when it couldn't be sent.
ALTER TABLE session_queued_messages ADD COLUMN sending INTEGER NOT NULL DEFAULT 0;
ALTER TABLE session_queued_messages ADD COLUMN send_error TEXT;
