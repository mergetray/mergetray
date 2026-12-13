-- Scheduler and admission checks need current runs without scanning finished history.
CREATE INDEX automation_runs_automation_status ON automation_runs (automation_id, status);
