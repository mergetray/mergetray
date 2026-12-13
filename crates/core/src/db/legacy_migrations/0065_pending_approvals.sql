-- Readiness and session settlement only need approvals still waiting for a person.
CREATE INDEX approvals_pending ON approvals (session_id) WHERE status = 'pending';
