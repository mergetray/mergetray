-- Remote access host configuration, one-time pairing codes, paired client
-- devices (hashed per-device tokens), and client-side saved remote hosts.

CREATE TABLE remote_access_config (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    enabled    INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    port       INTEGER NOT NULL DEFAULT 47323 CHECK (port BETWEEN 1 AND 65535),
    updated_at INTEGER NOT NULL DEFAULT 0
) STRICT;

INSERT INTO remote_access_config (id, enabled, port, updated_at)
VALUES (1, 0, 47323, 0);

CREATE TABLE remote_pairing_codes (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    code_hash       TEXT NOT NULL CHECK (length(code_hash) > 0),
    created_at      INTEGER NOT NULL,
    expires_at      INTEGER NOT NULL CHECK (expires_at > created_at),
    failed_attempts INTEGER NOT NULL DEFAULT 0 CHECK (failed_attempts >= 0)
) STRICT;

CREATE TABLE remote_paired_devices (
    device_id    TEXT PRIMARY KEY NOT NULL,
    name         TEXT NOT NULL CHECK (length(trim(name)) > 0),
    token_hash   TEXT UNIQUE,
    paired_at    INTEGER NOT NULL,
    last_seen_at INTEGER,
    revoked_at   INTEGER,
    CHECK ((revoked_at IS NULL) = (token_hash IS NOT NULL))
) STRICT;

CREATE TABLE remote_hosts (
    device_id         TEXT PRIMARY KEY NOT NULL,
    name              TEXT NOT NULL CHECK (length(trim(name)) > 0),
    address           TEXT,
    tailscale_node_id TEXT,
    token             TEXT NOT NULL CHECK (length(token) > 0),
    paired_at         INTEGER NOT NULL,
    last_connected_at INTEGER,
    updated_at        INTEGER NOT NULL
) STRICT;
