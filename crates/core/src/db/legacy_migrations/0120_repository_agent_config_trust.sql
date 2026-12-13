ALTER TABLE repositories ADD COLUMN agent_config_trusted INTEGER CHECK (agent_config_trusted IN (0, 1));
