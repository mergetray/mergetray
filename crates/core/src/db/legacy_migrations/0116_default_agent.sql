ALTER TABLE settings ADD COLUMN default_agent TEXT
    CHECK (default_agent IN ('codex', 'claude_code', 'pi'));
