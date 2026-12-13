-- The model and reasoning effort a session is running with, as Codex reports
-- them (thread start/resume, settings updates) or as the person chose them.
ALTER TABLE sessions ADD COLUMN model TEXT;
ALTER TABLE sessions ADD COLUMN reasoning_effort TEXT;
