-- Opt-in security defaults for agent MCP access and automatic step Full access.
ALTER TABLE settings ADD COLUMN allow_cross_stream_and_automation_mcp INTEGER NOT NULL DEFAULT 0 CHECK (allow_cross_stream_and_automation_mcp IN (0, 1));
ALTER TABLE settings ADD COLUMN allow_automatic_full_access INTEGER NOT NULL DEFAULT 0 CHECK (allow_automatic_full_access IN (0, 1));
