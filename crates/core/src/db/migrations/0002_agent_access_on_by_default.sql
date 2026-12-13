-- Agent workflow configuration and automatic-step Full access start on.
UPDATE settings SET allow_cross_stream_and_automation_mcp = 1, allow_automatic_full_access = 1 WHERE id = 1;
