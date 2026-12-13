ALTER TABLE settings ADD COLUMN color_vision TEXT NOT NULL DEFAULT 'standard'
    CHECK (color_vision IN ('standard', 'red_green'));
