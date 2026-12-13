-- Reserved before dispatch inserts the action; intentionally not a foreign key.
ALTER TABLE automation_runs ADD COLUMN completion_action_id TEXT;
CREATE UNIQUE INDEX automation_runs_completion_action ON automation_runs(completion_action_id);
