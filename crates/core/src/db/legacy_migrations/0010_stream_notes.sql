-- A stream's note: one short reminder from the person to themselves, such as
-- why they snoozed it. Cleared when it's no longer needed.
ALTER TABLE streams ADD COLUMN note TEXT;
ALTER TABLE streams ADD COLUMN noted_at INTEGER;
