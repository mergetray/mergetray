-- How many automatic steps can run at once, across every kind of workflow.
ALTER TABLE settings ADD COLUMN automatic_step_limit INTEGER NOT NULL DEFAULT 2;
