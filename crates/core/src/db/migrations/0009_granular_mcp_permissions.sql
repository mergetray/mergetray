-- Split allow_cross_stream_and_automation_mcp into four independent MCP capability settings.
ALTER TABLE settings ADD COLUMN allow_cross_stream_reads_mcp INTEGER NOT NULL DEFAULT 0
    CHECK (allow_cross_stream_reads_mcp IN (0, 1));
ALTER TABLE settings ADD COLUMN allow_cross_stream_orchestration_mcp INTEGER NOT NULL DEFAULT 0
    CHECK (allow_cross_stream_orchestration_mcp IN (0, 1));
ALTER TABLE settings ADD COLUMN allow_workflow_runs_mcp INTEGER NOT NULL DEFAULT 0
    CHECK (allow_workflow_runs_mcp IN (0, 1));
ALTER TABLE settings ADD COLUMN allow_workflow_configuration_mcp INTEGER NOT NULL DEFAULT 0
    CHECK (allow_workflow_configuration_mcp IN (0, 1));

UPDATE settings
SET allow_cross_stream_reads_mcp = allow_cross_stream_and_automation_mcp,
    allow_cross_stream_orchestration_mcp = allow_cross_stream_and_automation_mcp,
    allow_workflow_runs_mcp = allow_cross_stream_and_automation_mcp,
    allow_workflow_configuration_mcp = allow_cross_stream_and_automation_mcp
WHERE id = 1;

ALTER TABLE settings DROP COLUMN allow_cross_stream_and_automation_mcp;
