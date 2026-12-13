CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    theme TEXT NOT NULL CHECK (theme IN ('system', 'light', 'dark')),
    notifications_enabled INTEGER NOT NULL CHECK (notifications_enabled IN (0, 1)),
    notification_sound INTEGER NOT NULL CHECK (notification_sound IN (0, 1)),
    notify_when_focused INTEGER NOT NULL CHECK (notify_when_focused IN (0, 1))
) STRICT;

INSERT INTO settings VALUES (1, 'system', 1, 1, 0);
