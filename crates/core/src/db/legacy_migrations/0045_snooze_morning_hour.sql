ALTER TABLE settings ADD COLUMN snooze_morning_hour INTEGER NOT NULL DEFAULT 8 CHECK (snooze_morning_hour BETWEEN 4 AND 11);
