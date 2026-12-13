-- The implicit rowid orders each conversation's usage by insertion, so token
-- reports can read its latest total without sorting all its turns.
CREATE INDEX oracle_usage_latest ON oracle_usage (oracle_id);
