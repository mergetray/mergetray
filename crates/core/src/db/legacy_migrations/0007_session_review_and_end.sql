-- A person's acknowledgements on a session: the latest turn they reviewed, and
-- whether they ended the session (nothing more to do in it). Ended sessions
-- keep their transcript; a follow-up reopens them.
ALTER TABLE sessions ADD COLUMN reviewed_turn_id TEXT;
ALTER TABLE sessions ADD COLUMN ended_at INTEGER;
