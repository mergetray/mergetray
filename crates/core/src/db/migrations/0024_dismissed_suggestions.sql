-- Automation suggestions a person doesn't want to see again.
CREATE TABLE dismissed_suggestions (
    id           TEXT PRIMARY KEY NOT NULL,
    dismissed_at INTEGER NOT NULL
) STRICT;
