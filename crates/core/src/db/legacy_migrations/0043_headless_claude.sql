-- Claude Code sessions can run inside MergeTray (headless, stream-json) as
-- well as in a terminal. Every Claude Code session before this ran in one.
ALTER TABLE sessions ADD COLUMN runs_in_terminal INTEGER NOT NULL DEFAULT 0;
UPDATE sessions SET runs_in_terminal = 1 WHERE provider = 'claude_code';
