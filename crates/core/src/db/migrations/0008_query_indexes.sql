-- Indexes for hot stream summary, pull request sync, workflow, and terminal queries.

CREATE INDEX pull_requests_open
    ON pull_requests (created_at, id)
    WHERE state = 'open';

CREATE INDEX stream_links_origin
    ON stream_links (stream_id)
    WHERE role = 'origin';

CREATE INDEX sessions_stream_updated
    ON sessions (stream_id, updated_at);

CREATE INDEX stream_runs_workflow_active
    ON stream_runs (workflow_id, stream_id)
    WHERE active = 1;

CREATE INDEX stream_runs_action
    ON stream_runs (action_id)
    WHERE action_id IS NOT NULL;

CREATE INDEX context_comments_thread
    ON context_comments (thread_id)
    WHERE deleted_at IS NULL;

CREATE INDEX terminals_running_shell
    ON terminals (started_at DESC, id DESC)
    WHERE ended_at IS NULL AND session_id IS NULL;

CREATE INDEX review_comments_closed_agent
    ON review_comments (stream_id, id)
    WHERE status != 'open' AND author_session_id IS NOT NULL;

CREATE INDEX review_comments_open_here
    ON review_comments (stream_id)
    WHERE status = 'open' AND (author_github_login IS NULL OR github_resolved);

CREATE INDEX review_comments_github_resolution_pending
    ON review_comments (stream_id, id)
    WHERE github_resolved = 0 AND status != 'open' AND github_defer_resolution = 0;
