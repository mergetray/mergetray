-- The agent task (Address review, Fix failing checks, ...) that started a
-- session, as JSON, so views can show what the session is working on.
ALTER TABLE sessions ADD COLUMN task TEXT;
