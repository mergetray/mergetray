-- Find the newest stack base across streams, including closed pull requests.
CREATE INDEX pull_requests_stack_base ON pull_requests
    (repo_owner, repo_name, json_extract(snapshot_json, '$.headBranch'), created_at DESC, id DESC);
