-- Compact summary projection for closed/merged pull requests so list_streams
-- (`all_summaries`) avoids reading and deserializing historical bodies,
-- review threads, timelines, file lists, deployments, and avatars.

CREATE TABLE IF NOT EXISTS pull_request_summaries (
    pull_request_id TEXT PRIMARY KEY REFERENCES pull_requests (id) ON DELETE CASCADE,
    stream_id       TEXT NOT NULL,
    repo_owner      TEXT NOT NULL,
    repo_name       TEXT NOT NULL,
    summary_json    TEXT NOT NULL,
    fetched_at      INTEGER NOT NULL,
    created_at      INTEGER NOT NULL
) STRICT;

CREATE TRIGGER IF NOT EXISTS pull_requests_summary_insert
AFTER INSERT ON pull_requests
WHEN new.state != 'open'
BEGIN
    INSERT OR REPLACE INTO pull_request_summaries (
        pull_request_id, stream_id, repo_owner, repo_name,
        summary_json, fetched_at, created_at
    )
    VALUES (
        new.id, new.stream_id, new.repo_owner, new.repo_name,
        json_remove(
            new.snapshot_json,
            '$.body', '$.reviewThreads', '$.timeline',
            '$.files', '$.deployments', '$.avatars'
        ),
        new.fetched_at, new.created_at
    );
END;

CREATE TRIGGER IF NOT EXISTS pull_requests_summary_update_closed
AFTER UPDATE ON pull_requests
WHEN new.state != 'open'
BEGIN
    INSERT OR REPLACE INTO pull_request_summaries (
        pull_request_id, stream_id, repo_owner, repo_name,
        summary_json, fetched_at, created_at
    )
    VALUES (
        new.id, new.stream_id, new.repo_owner, new.repo_name,
        json_remove(
            new.snapshot_json,
            '$.body', '$.reviewThreads', '$.timeline',
            '$.files', '$.deployments', '$.avatars'
        ),
        new.fetched_at, new.created_at
    );
END;

CREATE TRIGGER IF NOT EXISTS pull_requests_summary_update_open
AFTER UPDATE OF state ON pull_requests
WHEN old.state != 'open' AND new.state = 'open'
BEGIN
    DELETE FROM pull_request_summaries WHERE pull_request_id = new.id;
END;

CREATE TRIGGER IF NOT EXISTS pull_requests_summary_delete
AFTER DELETE ON pull_requests
BEGIN
    DELETE FROM pull_request_summaries WHERE pull_request_id = old.id;
END;

INSERT OR REPLACE INTO pull_request_summaries (
    pull_request_id, stream_id, repo_owner, repo_name,
    summary_json, fetched_at, created_at
)
SELECT
    id, stream_id, repo_owner, repo_name,
    json_remove(
        snapshot_json,
        '$.body', '$.reviewThreads', '$.timeline',
        '$.files', '$.deployments', '$.avatars'
    ),
    fetched_at, created_at
FROM pull_requests
WHERE state != 'open';
