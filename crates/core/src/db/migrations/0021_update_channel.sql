-- Which builds the app offers: releases, or previews of main.
ALTER TABLE settings ADD COLUMN update_channel TEXT NOT NULL DEFAULT 'stable'
    CHECK (update_channel IN ('stable', 'preview'));
