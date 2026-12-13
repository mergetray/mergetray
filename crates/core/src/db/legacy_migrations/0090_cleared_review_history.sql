-- Keep round evidence and pinned snapshots while resetting local review readiness.
ALTER TABLE code_reviews ADD COLUMN comments_cleared_at INTEGER;
