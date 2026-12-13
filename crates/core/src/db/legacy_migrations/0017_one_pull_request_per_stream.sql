-- A stream has at most one pull request. Work that needs more becomes child
-- streams, one pull request each. Streams that already hold several keep the
-- one from their worktree's branch (a stack's bottom, which the worktree checks
-- out), else the open one, else the newest; the rest are dropped rather than
-- migrated.
DELETE FROM pull_requests
WHERE id NOT IN (
    SELECT id FROM (
        SELECT pr.id, ROW_NUMBER() OVER (
            PARTITION BY pr.stream_id
            ORDER BY coalesce(e.branch = json_extract(pr.snapshot_json, '$.headBranch'), 0) DESC,
                     pr.state = 'open' DESC, pr.created_at DESC, pr.id
        ) AS position
        FROM pull_requests pr
        LEFT JOIN environments e ON e.stream_id = pr.stream_id
    )
    WHERE position = 1
);

-- Their events would point at pull requests that no longer exist.
DELETE FROM events
WHERE kind IN ('pull_request_attached', 'pull_request_changed')
  AND json_extract(payload_json, '$.pullRequestId') NOT IN (SELECT id FROM pull_requests);

DROP INDEX pull_requests_stream;
CREATE UNIQUE INDEX pull_requests_stream ON pull_requests (stream_id);
