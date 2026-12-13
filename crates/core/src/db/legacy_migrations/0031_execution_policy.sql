ALTER TABLE sessions ADD COLUMN execution_policy TEXT NOT NULL DEFAULT '{"kind":"ordinary"}';
ALTER TABLE automation_runs ADD COLUMN execution_policy TEXT NOT NULL DEFAULT '{"kind":"ordinary"}';
