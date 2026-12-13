-- The reasoning effort the agent used for the counted tokens, when known.
-- Recorded for later; metrics group by model only for now.
ALTER TABLE session_usage ADD COLUMN reasoning_effort TEXT;
