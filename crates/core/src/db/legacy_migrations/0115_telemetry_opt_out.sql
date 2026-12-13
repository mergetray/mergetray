ALTER TABLE settings ADD COLUMN launch_telemetry TEXT NOT NULL DEFAULT 'enabled'
    CHECK (launch_telemetry IN ('enabled', 'disabled'));
