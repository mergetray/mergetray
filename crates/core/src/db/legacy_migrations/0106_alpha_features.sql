-- Alpha features a person turned on, as a JSON list. Each is opt-in.
ALTER TABLE settings ADD COLUMN alpha_features TEXT NOT NULL DEFAULT '[]';
