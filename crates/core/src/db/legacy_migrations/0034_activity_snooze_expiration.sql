ALTER TABLE settings ADD COLUMN activity_snooze_days INTEGER NOT NULL DEFAULT 7 CHECK (activity_snooze_days BETWEEN 1 AND 365);
