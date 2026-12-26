-- A message said aloud to Dingus while he couldn't take it (Antigravity can't
-- be steered) waits in the queue, and is answered aloud when it's sent if
-- someone is still listening to him.
ALTER TABLE session_queued_messages ADD COLUMN spoken INTEGER NOT NULL DEFAULT 0;
