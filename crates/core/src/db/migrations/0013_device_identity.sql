-- Persistent local device identity and stream/action device provenance.

CREATE TABLE device_identity (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    device_id  TEXT NOT NULL,
    name       TEXT NOT NULL CHECK (length(trim(name)) > 0),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

ALTER TABLE streams ADD COLUMN device_id TEXT;
ALTER TABLE actions ADD COLUMN actor_device_id TEXT;
