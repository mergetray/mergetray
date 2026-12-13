-- Squashed initial schema for MergeTray.

CREATE TABLE stream_links (
    id          TEXT PRIMARY KEY NOT NULL,
    stream_id   TEXT NOT NULL REFERENCES streams (id),
    role        TEXT NOT NULL CHECK (role IN ('origin', 'related')),
    kind        TEXT NOT NULL,
    external_id TEXT NOT NULL,
    url         TEXT NOT NULL,
    source_json TEXT NOT NULL,
    fetched_at  INTEGER NOT NULL,
    created_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE events (
    id                TEXT PRIMARY KEY NOT NULL,
    stream_id         TEXT REFERENCES streams (id),
    repository_id     TEXT REFERENCES repositories (id),
    action_id         TEXT REFERENCES actions (id),
    kind              TEXT NOT NULL,
    payload_json      TEXT NOT NULL,
    occurred_at       INTEGER NOT NULL,
    recorded_sequence INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE terminals (
    id             TEXT PRIMARY KEY NOT NULL,
    stream_id      TEXT NOT NULL REFERENCES streams (id),
    environment_id TEXT NOT NULL REFERENCES environments (id),
    cwd            TEXT NOT NULL,
    shell          TEXT NOT NULL,
    started_at     INTEGER NOT NULL,
    ended_at       INTEGER,
    exit_code      INTEGER,
    end_reason     TEXT CHECK (end_reason IN ('exited', 'closed', 'app_quit')),
    scrollback     BLOB NOT NULL DEFAULT x'',
    session_id     TEXT REFERENCES sessions (id),
    CHECK ((ended_at IS NULL) = (end_reason IS NULL))
) STRICT;

CREATE TABLE session_turns (
    session_id   TEXT NOT NULL REFERENCES sessions (id),
    turn_id      TEXT NOT NULL,
    status       TEXT NOT NULL CHECK (status IN ('in_progress', 'completed', 'interrupted', 'failed')),
    error        TEXT,
    started_at   INTEGER NOT NULL,
    completed_at INTEGER,
    PRIMARY KEY (session_id, turn_id)
) STRICT;

CREATE TABLE session_items (
    session_id   TEXT NOT NULL REFERENCES sessions (id),
    item_id      TEXT NOT NULL,
    turn_id      TEXT NOT NULL,
    seq          INTEGER NOT NULL,
    item_json    TEXT NOT NULL,
    completed_at INTEGER NOT NULL,
    PRIMARY KEY (session_id, item_id)
) STRICT;

CREATE TABLE pull_requests (
    id            TEXT PRIMARY KEY NOT NULL,
    stream_id     TEXT NOT NULL REFERENCES streams (id),
    repo_owner    TEXT NOT NULL,
    repo_name     TEXT NOT NULL,
    number        INTEGER NOT NULL CHECK (number > 0),
    state         TEXT NOT NULL CHECK (state IN ('open', 'merged', 'closed')),
    snapshot_json TEXT NOT NULL,
    fetched_at    INTEGER NOT NULL,
    created_at    INTEGER NOT NULL
) STRICT;

CREATE TABLE session_usage (
    session_id          TEXT NOT NULL REFERENCES sessions (id),
    -- The provider conversation the counts belong to (a Codex thread, or a
    -- Claude Code conversation; `/clear` starts another).
    conversation_id     TEXT NOT NULL,
    turn_id             TEXT NOT NULL,
    model               TEXT NOT NULL,
    input_tokens        INTEGER NOT NULL CHECK (input_tokens >= 0),
    cached_input_tokens INTEGER NOT NULL CHECK (cached_input_tokens >= 0),
    output_tokens       INTEGER NOT NULL CHECK (output_tokens >= 0),
    reasoning_tokens    INTEGER NOT NULL CHECK (reasoning_tokens >= 0),
    recorded_at         INTEGER NOT NULL,
    reasoning_effort    TEXT,
    PRIMARY KEY (session_id, conversation_id, turn_id, model)
) STRICT;

CREATE TABLE streams (
    id                   TEXT PRIMARY KEY NOT NULL,
    repository_id        TEXT REFERENCES repositories (id),
    parent_id            TEXT REFERENCES streams (id),
    title                TEXT NOT NULL CHECK (length(trim(title)) > 0),
    intent               TEXT NOT NULL,
    origin               TEXT NOT NULL CHECK (origin IN ('user', 'issue', 'pull_request_sync', 'automation')),
    attention            TEXT NOT NULL CHECK (attention IN ('active', 'snoozed', 'done')),
    snoozed_until        INTEGER,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    snoozed_at           INTEGER,
    note                 TEXT,
    noted_at             INTEGER,
    parent_relation      TEXT NOT NULL DEFAULT 'work'
                         CHECK (parent_relation IN ('work', 'stack')),
    closure_reason       TEXT CHECK (closure_reason IN ('resolved', 'cancelled')),
    closed_at            INTEGER,
    closed_by            TEXT,
    snooze_scope         TEXT CHECK (snooze_scope IN ('stream', 'branch')),
    woken_at             INTEGER,
    involvement_override TEXT CHECK (involvement_override IN ('yours', 'team')),
    involvement_engaged  INTEGER NOT NULL DEFAULT 0 CHECK (involvement_engaged IN (0, 1)),
    context_revision     INTEGER NOT NULL DEFAULT 0,
    work_type            TEXT,
    CHECK (attention = 'snoozed' OR snoozed_until IS NULL)
) STRICT;

CREATE TABLE task_definitions (
    id              TEXT PRIMARY KEY NOT NULL,
    built_in        TEXT UNIQUE,
    definition_json TEXT NOT NULL
) STRICT;

CREATE TABLE task_results (
    session_id TEXT PRIMARY KEY NOT NULL REFERENCES sessions (id),
    turn_id    TEXT,
    status     TEXT NOT NULL,
    output     TEXT,
    value_json TEXT,
    error      TEXT
) STRICT;

CREATE TABLE comment_states (
    link_id       TEXT NOT NULL REFERENCES stream_links (id),
    comment_id    TEXT NOT NULL,
    viewed_at     INTEGER,
    snoozed       INTEGER NOT NULL DEFAULT 0 CHECK (snoozed IN (0, 1)),
    snoozed_until INTEGER,
    done_at       INTEGER,
    updated_at    INTEGER NOT NULL,
    snoozed_at    INTEGER,
    PRIMARY KEY (link_id, comment_id),
    CHECK (snoozed = 1 OR snoozed_until IS NULL)
) STRICT;

CREATE TABLE triggers (
    id              TEXT PRIMARY KEY NOT NULL,
    definition_json TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

CREATE TABLE trigger_sources (
    id              TEXT PRIMARY KEY NOT NULL,
    trigger_id      TEXT NOT NULL REFERENCES triggers (id),
    definition_json TEXT NOT NULL,
    secret          TEXT,
    enabled         INTEGER NOT NULL,
    cursor          INTEGER,
    last_polled_at  INTEGER,
    last_delivered  INTEGER NOT NULL DEFAULT 0,
    last_error      TEXT,
    failures        INTEGER NOT NULL DEFAULT 0,
    next_poll_at    INTEGER,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
) STRICT;

CREATE TABLE environments (
    id            TEXT PRIMARY KEY NOT NULL,
    stream_id     TEXT NOT NULL UNIQUE REFERENCES streams (id),
    repository_id TEXT REFERENCES repositories (id),
    kind          TEXT NOT NULL DEFAULT 'worktree'
                  CHECK (kind IN ('worktree', 'local_checkout', 'existing_worktree', 'standalone')),
    path          TEXT NOT NULL,
    branch        TEXT NOT NULL,
    base_ref      TEXT NOT NULL,
    base_commit   TEXT NOT NULL,
    state         TEXT NOT NULL CHECK (state IN ('active', 'retired')),
    created_at    INTEGER NOT NULL,
    retired_at    INTEGER,
    CHECK ((state = 'retired') = (retired_at IS NOT NULL)),
    CHECK ((kind = 'standalone') = (repository_id IS NULL)),
    CHECK (kind != 'standalone' OR (branch = '' AND base_ref = '' AND base_commit = ''))
) STRICT;

CREATE TABLE repositories (
    id                       TEXT PRIMARY KEY NOT NULL,
    github_owner             TEXT,
    github_name              TEXT,
    clone_path               TEXT NOT NULL UNIQUE,
    default_branch           TEXT NOT NULL,
    created_at               INTEGER NOT NULL,
    launch_command           TEXT NOT NULL DEFAULT '',
    checks_command           TEXT NOT NULL DEFAULT '',
    excluded_files           TEXT NOT NULL DEFAULT '[]',
    merge_method             TEXT,
    preview_command          TEXT NOT NULL DEFAULT '',
    preview_unavailable      TEXT NOT NULL DEFAULT '',
    preview_teardown_command TEXT NOT NULL DEFAULT '',
    preview_url              TEXT NOT NULL DEFAULT '',
    agent_config_trusted     INTEGER CHECK (agent_config_trusted IN (0, 1)),
    CHECK ((github_owner IS NULL) = (github_name IS NULL))
) STRICT;

CREATE TABLE session_refill_resumes (
    session_id TEXT PRIMARY KEY REFERENCES sessions(id),
    turn_id TEXT NOT NULL,
    resume_at INTEGER NOT NULL,
    attempted INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE read_marks (
    stream_id TEXT NOT NULL REFERENCES streams(id),
    source TEXT NOT NULL,
    PRIMARY KEY (stream_id, source)
) STRICT;

CREATE TABLE session_usage_totals (
    session_id      TEXT NOT NULL REFERENCES sessions (id),
    conversation_id TEXT NOT NULL,
    turn_id         TEXT NOT NULL,
    total_json      TEXT NOT NULL,
    PRIMARY KEY (session_id, conversation_id)
) STRICT;

CREATE TABLE workflows (
    id              TEXT PRIMARY KEY NOT NULL,
    definition_json TEXT NOT NULL,
    revision        INTEGER NOT NULL,
    state           TEXT NOT NULL CHECK (state IN ('draft', 'enabled', 'paused', 'archived')),
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    next_due_at     INTEGER,
    anchor_at       INTEGER,
    event_cursor    INTEGER NOT NULL DEFAULT 0,
    state_reason    TEXT,
    enabled_at      INTEGER,
    started_at      INTEGER
) STRICT;

CREATE TABLE workflow_runs (
    id          TEXT PRIMARY KEY NOT NULL,
    workflow_id TEXT NOT NULL REFERENCES workflows (id),
    status      TEXT NOT NULL,
    queued_at   INTEGER NOT NULL,
    session_id  TEXT REFERENCES sessions (id),
    stream_id   TEXT REFERENCES streams (id),
    action_id   TEXT REFERENCES actions (id),
    run_json    TEXT NOT NULL,
    request_id  TEXT
) STRICT;

CREATE TABLE workflow_memory (
    run_id      TEXT PRIMARY KEY NOT NULL REFERENCES workflow_runs (id),
    workflow_id TEXT NOT NULL REFERENCES workflows (id),
    recorded_at INTEGER NOT NULL,
    note_json   TEXT NOT NULL
) STRICT;

CREATE TABLE workflow_conditions (
    workflow_id TEXT NOT NULL REFERENCES workflows (id),
    stream_id   TEXT NOT NULL REFERENCES streams (id),
    fingerprint TEXT,
    PRIMARY KEY (workflow_id, stream_id)
) STRICT;

CREATE TABLE review_comments (
    id                TEXT PRIMARY KEY NOT NULL,
    stream_id         TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    path              TEXT NOT NULL,
    side              TEXT NOT NULL CHECK (side IN ('old', 'new')),
    line              INTEGER NOT NULL CHECK (line > 0),
    line_text         TEXT NOT NULL,
    -- NULL for a person; the session for an agent.
    author_session_id TEXT,
    body              TEXT NOT NULL,
    edited            INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1)),
    status            TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'resolved', 'wont_fix')),
    -- 'person', or the session that resolved it; NULL while open.
    resolved_by       TEXT,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL,
    severity          TEXT CHECK (severity IN ('blocking', 'suggestion', 'nit')),
    review_id         TEXT REFERENCES code_reviews (id),
    fixing_session_id TEXT
) STRICT;

CREATE TABLE review_comment_replies (
    id                TEXT PRIMARY KEY NOT NULL,
    comment_id        TEXT NOT NULL REFERENCES review_comments (id) ON DELETE CASCADE,
    author_session_id TEXT,
    body              TEXT NOT NULL,
    edited            INTEGER NOT NULL DEFAULT 0 CHECK (edited IN (0, 1)),
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
) STRICT;

CREATE TABLE code_reviews (
    id                   TEXT PRIMARY KEY NOT NULL,
    stream_id            TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    session_id           TEXT NOT NULL,
    turn_id              TEXT,
    snapshot             TEXT,
    head                 TEXT,
    status               TEXT NOT NULL CHECK (status IN ('running', 'completed', 'incomplete', 'failed')),
    completion_reported  INTEGER NOT NULL DEFAULT 0,
    finding_count        INTEGER NOT NULL DEFAULT 0,
    reviewed_files       TEXT NOT NULL DEFAULT '[]',
    detail               TEXT,
    created_at           INTEGER NOT NULL,
    finished_at          INTEGER,
    kind                 TEXT NOT NULL DEFAULT 'review' CHECK (kind IN ('review', 'address')),
    comment_ids          TEXT NOT NULL DEFAULT '[]',
    previous_review_id   TEXT REFERENCES code_reviews (id),
    verified_comment_ids TEXT NOT NULL DEFAULT '[]',
    comments_cleared_at  INTEGER
) STRICT;

CREATE TABLE stream_previews (
    stream_id        TEXT PRIMARY KEY NOT NULL REFERENCES streams (id),
    terminal_id      TEXT NOT NULL,
    cwd              TEXT NOT NULL,
    branch           TEXT NOT NULL,
    teardown_command TEXT NOT NULL,
    cleanup_error    TEXT NOT NULL DEFAULT '',
    url              TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE TABLE context_versions (
    stream_id     TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    revision      INTEGER NOT NULL CHECK (revision > 0),
    markdown      TEXT NOT NULL,
    -- Who wrote the text: an actor kind, and the session for an agent.
    actor         TEXT NOT NULL,
    session_id    TEXT,
    -- The proposal a person accepted to write it, if any.
    proposal_id   TEXT,
    -- NULL for versions recorded before history was kept.
    action_id     TEXT,
    action        TEXT NOT NULL,
    -- JSON array of the headings whose text changed.
    sections      TEXT NOT NULL DEFAULT '[]',
    reason        TEXT NOT NULL DEFAULT '',
    restored_from INTEGER,
    created_at    INTEGER NOT NULL,
    PRIMARY KEY (stream_id, revision)
) STRICT;

CREATE TABLE context_proposals (
    id            TEXT PRIMARY KEY,
    stream_id     TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    session_id    TEXT NOT NULL,
    -- The issue doc (`owner/repo#12`), or NULL for the stream's own.
    doc           TEXT,
    -- The heading it changes, or NULL for the whole doc.
    section       TEXT,
    -- The section's text when proposed; NULL when it adds the section.
    before        TEXT,
    after         TEXT NOT NULL,
    reason        TEXT NOT NULL,
    base_revision INTEGER NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK (status IN ('pending', 'accepted', 'rejected', 'superseded')),
    -- The version accepting it wrote.
    revision      INTEGER,
    created_at    INTEGER NOT NULL,
    decided_at    INTEGER,
    batch         TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE TABLE context_comments (
    id                  TEXT PRIMARY KEY NOT NULL,
    stream_id           TEXT NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    -- The thread's first comment; its own id for that comment.
    thread_id           TEXT NOT NULL,
    -- Who wrote it: an actor kind, and the session for an agent.
    actor               TEXT NOT NULL,
    session_id          TEXT,
    -- The heading the thread is about, on its first comment; NULL for the whole doc.
    section             TEXT,
    -- On a thread's first comment: the doc's text it's about, as the doc shows
    -- it, for an inline comment; NULL for a comment on the section or doc.
    quote               TEXT,
    -- The doc's revision when it was written.
    revision            INTEGER NOT NULL,
    body                TEXT NOT NULL,
    created_at          INTEGER NOT NULL,
    edited_at           INTEGER,
    -- A deleted comment keeps its place in the thread, without its text.
    deleted_at          INTEGER,
    -- On a thread's first comment: when and by whom it was resolved.
    resolved_at         INTEGER,
    resolved_actor      TEXT,
    resolved_session_id TEXT,
    parent_id           TEXT
) STRICT;

CREATE TABLE context_comment_reactions (
    comment_id TEXT NOT NULL REFERENCES context_comments (id) ON DELETE CASCADE,
    emoji      TEXT NOT NULL,
    -- One reaction per author and emoji: 'human', or the agent's session id.
    author     TEXT NOT NULL,
    actor      TEXT NOT NULL,
    session_id TEXT,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (comment_id, emoji, author)
) STRICT;

CREATE TABLE stream_workflows (
    stream_id TEXT PRIMARY KEY NOT NULL REFERENCES streams (id) ON DELETE CASCADE,
    template  TEXT NOT NULL,
    stage     TEXT NOT NULL,
    head      TEXT
) STRICT;

CREATE TABLE workflow_run_session_steps (
    run_id TEXT NOT NULL REFERENCES workflow_runs(id) ON DELETE CASCADE,
    step_index INTEGER NOT NULL,
    stream_id TEXT NOT NULL,
    session_id TEXT NOT NULL,
    turn_id TEXT,
    PRIMARY KEY (run_id, step_index)
) STRICT, WITHOUT ROWID;

CREATE TABLE workflow_approvals (
    workflow_id TEXT PRIMARY KEY NOT NULL REFERENCES workflows(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    definition_json TEXT NOT NULL,
    approved_at INTEGER NOT NULL
) STRICT;

CREATE TABLE stream_runs (
    id TEXT PRIMARY KEY NOT NULL,
    stream_id TEXT NOT NULL REFERENCES streams(id) ON DELETE CASCADE,
    workflow_id TEXT NOT NULL REFERENCES workflows(id),
    active INTEGER NOT NULL,
    started_at INTEGER NOT NULL,
    -- The session doing the step that's running now.
    session_id TEXT REFERENCES sessions(id),
    -- The action that claimed the latest step, to link the session it starts.
    action_id TEXT REFERENCES actions(id),
    run_json TEXT NOT NULL
) STRICT;

CREATE TABLE repository_workflows (
    repository_id TEXT PRIMARY KEY NOT NULL REFERENCES repositories(id) ON DELETE CASCADE,
    workflow_id TEXT NOT NULL REFERENCES workflows(id)
) STRICT;

CREATE TABLE shared_nodes (
    id TEXT PRIMARY KEY NOT NULL,
    revision INTEGER NOT NULL,
    settings_json TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE sessions (
    id                 TEXT PRIMARY KEY NOT NULL,
    stream_id          TEXT NOT NULL REFERENCES streams (id),
    environment_id     TEXT NOT NULL REFERENCES environments (id),
    provider           TEXT NOT NULL CHECK (provider IN ('codex', 'claude_code', 'pi', 'antigravity')),
    provider_thread_id TEXT NOT NULL UNIQUE,
    title              TEXT NOT NULL,
    brief              TEXT NOT NULL,
    state              TEXT NOT NULL CHECK (state IN (
        'starting', 'working', 'waiting_for_approval', 'waiting_for_input',
        'idle', 'interrupted', 'failed')),
    state_detail       TEXT,
    current_turn_id    TEXT,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL,
    model              TEXT,
    reasoning_effort   TEXT,
    reviewed_turn_id   TEXT,
    ended_at           INTEGER,
    task               TEXT,
    execution_policy   TEXT NOT NULL DEFAULT '{"kind":"ordinary"}',
    runs_in_terminal   INTEGER NOT NULL DEFAULT 0,
    approval_level     TEXT
) STRICT;

CREATE TABLE session_queued_messages (
    id         TEXT PRIMARY KEY NOT NULL,
    session_id TEXT NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    text       TEXT NOT NULL,
    files_json TEXT NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE actions (
    id               TEXT PRIMARY KEY NOT NULL,
    actor            TEXT NOT NULL CHECK (actor IN ('human', 'hook', 'sync', 'automation', 'agent', 'external', 'source')),
    kind             TEXT NOT NULL,
    arguments_json   TEXT NOT NULL,
    status           TEXT NOT NULL CHECK (status IN ('running', 'succeeded', 'failed')),
    outcome_json     TEXT,
    error_message    TEXT,
    stream_id        TEXT,
    repository_id    TEXT,
    started_at       INTEGER NOT NULL,
    finished_at      INTEGER,
    actor_session_id TEXT REFERENCES sessions (id),
    actor_trigger_id TEXT,
    actor_source_id  TEXT
) STRICT;

CREATE TABLE settings (
    id                                  INTEGER PRIMARY KEY CHECK (id = 1),
    theme                               TEXT NOT NULL CHECK (theme IN ('system', 'light', 'dark')),
    notifications_enabled               INTEGER NOT NULL CHECK (notifications_enabled IN (0, 1)),
    notification_sound                  INTEGER NOT NULL CHECK (notification_sound IN (0, 1)),
    notify_when_focused                 INTEGER NOT NULL CHECK (notify_when_focused IN (0, 1)),
    activity_snooze_days                INTEGER NOT NULL DEFAULT 7 CHECK (activity_snooze_days BETWEEN 1 AND 365),
    hidden_models                       TEXT NOT NULL DEFAULT '[]',
    snooze_morning_hour                 INTEGER NOT NULL DEFAULT 8 CHECK (snooze_morning_hour BETWEEN 4 AND 11),
    session_reuse                       TEXT NOT NULL DEFAULT '[]',
    model_selections                    TEXT NOT NULL DEFAULT '[]',
    color_vision                        TEXT NOT NULL DEFAULT 'standard'
                                        CHECK (color_vision IN ('standard', 'red_green')),
    alpha_features                      TEXT NOT NULL DEFAULT '[]',
    workflow_classifier                 TEXT,
    launch_telemetry                    TEXT NOT NULL DEFAULT 'enabled'
                                        CHECK (launch_telemetry IN ('enabled', 'disabled')),
    default_agent                       TEXT
                                        CHECK (default_agent IN ('codex', 'claude_code', 'pi', 'antigravity')),
    automatic_step_limit                INTEGER NOT NULL DEFAULT 2,
    approval_levels                     TEXT NOT NULL DEFAULT '[]',
    allow_cross_stream_and_automation_mcp INTEGER NOT NULL DEFAULT 0
                                        CHECK (allow_cross_stream_and_automation_mcp IN (0, 1)),
    allow_automatic_full_access         INTEGER NOT NULL DEFAULT 0
                                        CHECK (allow_automatic_full_access IN (0, 1))
) STRICT;

CREATE TABLE repository_review_workflows (
    repository_id TEXT PRIMARY KEY NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    workflow_id   TEXT NOT NULL REFERENCES workflows (id)
) STRICT;

CREATE TABLE approvals (
    id                    TEXT PRIMARY KEY NOT NULL,
    session_id            TEXT NOT NULL REFERENCES sessions (id),
    turn_id               TEXT NOT NULL,
    kind                  TEXT NOT NULL CHECK (kind IN ('command', 'file_change', 'permissions', 'question', 'workflow_change', 'context_image')),
    rpc_request_id        TEXT NOT NULL,
    connection_generation INTEGER NOT NULL,
    request_json          TEXT NOT NULL,
    status                TEXT NOT NULL CHECK (status IN ('pending', 'accepted', 'declined', 'expired')),
    decision              TEXT,
    created_at            INTEGER NOT NULL,
    resolved_at           INTEGER
) STRICT;

-- Indexes

CREATE INDEX stream_links_stream ON stream_links (stream_id);
CREATE INDEX events_stream ON events (stream_id, occurred_at);
CREATE INDEX stream_links_external ON stream_links (kind, external_id);
CREATE UNIQUE INDEX stream_links_stream_external ON stream_links (stream_id, kind, external_id);
CREATE INDEX terminals_stream ON terminals (stream_id, started_at);
CREATE INDEX session_items_order ON session_items (session_id, seq);
CREATE UNIQUE INDEX pull_requests_repo_number ON pull_requests (lower(repo_owner), lower(repo_name), number);
CREATE INDEX terminals_session ON terminals (session_id, started_at);
CREATE INDEX session_usage_recorded ON session_usage (recorded_at);
CREATE INDEX streams_parent ON streams (parent_id);
CREATE UNIQUE INDEX pull_requests_stream ON pull_requests (stream_id);
CREATE UNIQUE INDEX events_recorded_sequence ON events (recorded_sequence);
CREATE INDEX events_kind_recorded ON events (kind, recorded_sequence);
CREATE INDEX streams_repository ON streams (repository_id);
CREATE INDEX trigger_sources_trigger ON trigger_sources (trigger_id, created_at);
CREATE UNIQUE INDEX events_trigger_delivery
    ON events (json_extract(payload_json, '$.triggerId'), json_extract(payload_json, '$.externalId'))
    WHERE kind = 'external_event_received';
CREATE UNIQUE INDEX environments_active_path ON environments (path) WHERE state = 'active';
CREATE INDEX session_items_type ON session_items (session_id, json_extract(item_json, '$.type'), seq);
CREATE UNIQUE INDEX repositories_repo ON repositories (lower(github_owner), lower(github_name));
CREATE INDEX session_turns_review ON session_turns (session_id, status = 'completed', completed_at)
    WHERE status != 'in_progress';
CREATE INDEX session_items_final_answer ON session_items (session_id, turn_id)
WHERE json_extract(item_json, '$.type') = 'agent_message'
  AND json_extract(item_json, '$.finalAnswer') = 1;
CREATE INDEX events_stream_kind_recorded ON events (stream_id, kind, recorded_sequence);
CREATE INDEX workflow_runs_queue ON workflow_runs(status, queued_at);
CREATE INDEX workflow_runs_workflow ON workflow_runs(workflow_id, queued_at);
CREATE UNIQUE INDEX workflow_runs_session ON workflow_runs(session_id) WHERE session_id IS NOT NULL;
CREATE INDEX workflow_runs_stream ON workflow_runs(stream_id);
CREATE INDEX workflow_memory_recent ON workflow_memory(workflow_id, recorded_at DESC);
CREATE INDEX workflow_runs_review ON workflow_runs(workflow_id, stream_id)
    WHERE json_extract(run_json, '$.needsAttention') = 1;
CREATE UNIQUE INDEX workflow_runs_request ON workflow_runs(workflow_id, request_id) WHERE request_id IS NOT NULL;
CREATE INDEX review_comments_stream ON review_comments (stream_id, created_at);
CREATE INDEX review_comment_replies_comment ON review_comment_replies (comment_id, created_at);
CREATE INDEX code_reviews_stream ON code_reviews(stream_id, created_at);
CREATE INDEX code_reviews_session ON code_reviews(session_id, status);
CREATE INDEX review_comments_open ON review_comments (stream_id) WHERE status = 'open';
CREATE INDEX stream_previews_terminal ON stream_previews(terminal_id);
CREATE INDEX context_proposals_pending ON context_proposals (stream_id) WHERE status = 'pending';
CREATE INDEX events_stream_activity ON events (stream_id, occurred_at)
    WHERE kind != 'sources_read_changed';
CREATE INDEX events_latest_agent_review
ON events (stream_id, occurred_at DESC, recorded_sequence DESC)
WHERE kind = 'agent_review_posted';
CREATE INDEX context_comments_stream ON context_comments (stream_id, created_at);
CREATE INDEX events_stream_wake ON events (stream_id, occurred_at)
WHERE kind IN ('pull_request_attached', 'pull_request_changed', 'session_turn_finished',
    'approval_requested', 'session_needs_you', 'session_failed');
CREATE INDEX workflow_run_session_steps_lookup
ON workflow_run_session_steps(stream_id, session_id, turn_id);
CREATE INDEX workflow_memory_repository_recent ON workflow_memory(
    workflow_id, json_extract(note_json, '$.repositoryId'), recorded_at DESC
);
CREATE UNIQUE INDEX stream_runs_active ON stream_runs(stream_id) WHERE active = 1;
CREATE UNIQUE INDEX stream_runs_session ON stream_runs(session_id) WHERE session_id IS NOT NULL;
CREATE INDEX stream_runs_stream ON stream_runs(stream_id, started_at);
CREATE INDEX sessions_stream ON sessions (stream_id, created_at);
CREATE INDEX sessions_environment ON sessions (environment_id);
CREATE INDEX sessions_working ON sessions (stream_id)
WHERE state IN ('starting', 'working', 'waiting_for_approval', 'waiting_for_input');
CREATE INDEX session_queued_messages_session
    ON session_queued_messages(session_id, created_at, id);
CREATE INDEX sessions_readiness ON sessions (stream_id, created_at DESC, id DESC)
WHERE ended_at IS NULL AND runs_in_terminal = 0;
CREATE INDEX pull_requests_stack_base ON pull_requests
    (repo_owner, repo_name, json_extract(snapshot_json, '$.headBranch'), created_at DESC, id DESC);
CREATE INDEX actions_stream ON actions (stream_id, started_at);
CREATE INDEX actions_started ON actions (started_at);
CREATE INDEX actions_trigger ON actions (actor_trigger_id, started_at)
    WHERE actor_trigger_id IS NOT NULL;
CREATE INDEX actions_source ON actions (actor_source_id, started_at)
    WHERE actor_source_id IS NOT NULL;
CREATE INDEX approvals_session ON approvals (session_id, created_at);
CREATE INDEX approvals_pending ON approvals (session_id) WHERE status = 'pending';

-- Triggers

CREATE TRIGGER workflow_run_session_steps_insert AFTER INSERT ON workflow_runs
WHEN new.stream_id IS NOT NULL
BEGIN
    INSERT INTO workflow_run_session_steps
    SELECT new.id, step.key, new.stream_id,
           json_extract(step.value, '$.sessionId'), json_extract(step.value, '$.turnId')
    FROM json_each(new.run_json, '$.steps') step
    WHERE json_extract(step.value, '$.sessionId') IS NOT NULL;
END;
CREATE TRIGGER workflow_run_session_steps_update AFTER UPDATE OF run_json, stream_id ON workflow_runs
WHEN old.stream_id IS NOT new.stream_id
     OR json_extract(old.run_json, '$.steps') IS NOT json_extract(new.run_json, '$.steps')
BEGIN
    DELETE FROM workflow_run_session_steps WHERE run_id = old.id;
    INSERT INTO workflow_run_session_steps
    SELECT new.id, step.key, new.stream_id,
           json_extract(step.value, '$.sessionId'), json_extract(step.value, '$.turnId')
    FROM json_each(new.run_json, '$.steps') step
    WHERE new.stream_id IS NOT NULL AND json_extract(step.value, '$.sessionId') IS NOT NULL;
END;

-- Seed data

INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000001', 'review_pull_request', '{"id":"00000000-0000-7000-8000-000000000001","name":"Review locally","revision":1,"template":"Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.","parameters":["pr_number","pr_url"]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000002', 'resolve_merge_conflicts', '{"id":"00000000-0000-7000-8000-000000000002","name":"Resolve conflicts","revision":1,"template":"Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.","parameters":["pr_number","pr_url"]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000003', 'address_review', '{"id":"00000000-0000-7000-8000-000000000003","name":"Address review","revision":1,"template":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","parameters":["pr_number","pr_url"]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000004', 'fix_failing_checks', '{"id":"00000000-0000-7000-8000-000000000004","name":"Fix failing checks","revision":1,"template":"Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","parameters":["pr_number","pr_url"]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000005', NULL, '{"id":"00000000-0000-7000-8000-000000000005","name":"Review local work","revision":1,"template":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","parameters":[]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000006', 'merge_base_branch', '{"id":"00000000-0000-7000-8000-000000000006","name":"Merge base branch","revision":1,"template":"Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.","parameters":["pr_number","pr_url"]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000007', 'rebase_branch', '{"id":"00000000-0000-7000-8000-000000000007","name":"Rebase branch","revision":1,"template":"Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).","parameters":["pr_number","pr_url"]}');
INSERT INTO task_definitions (id, built_in, definition_json) VALUES ('00000000-0000-7000-8000-000000000009', NULL, '{"id":"00000000-0000-7000-8000-000000000009","name":"Re-review pull request","revision":1,"template":"Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.","parameters":["pr_number","pr_url"]}');

INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at, next_due_at, anchor_at, event_cursor, state_reason, enabled_at, started_at) VALUES ('00000000-0000-7002-8000-000000000001', '{"id":"00000000-0000-7002-8000-000000000001","name":"Manual","repositoryIds":[],"target":{"kind":"trigger_stream"},"failurePolicy":"keep_enabled","memoryEnabled":false,"requiresReview":false,"attached":{"start":"planning","nodes":{"planning":{"stage":"planning","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"build":{"stage":"build","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"review":{"stage":"local_review","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"check":{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"fix":{"stage":"local_review","startsStage":false,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"open-pr":{"stage":"local_review","startsStage":false,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"respond":{"stage":"pull_request","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"pr-review":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"pr-check":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"pr-fix":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"update-pr":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"merged":{"stage":"done","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}},"loops":{"check:findings":{"maxRounds":3,"stopWithoutProgress":true},"check:otherwise":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:findings":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:otherwise":{"maxRounds":3,"stopWithoutProgress":true}},"stateActions":[{"id":"pr-conflicts","state":"pr_conflicts","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-conflicts","label":"Resolve conflicts","shared":{"nodeId":"00000000-0000-7003-8000-000000000001","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"resolve_merge_conflicts","instructions":"Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-failing-checks","state":"pr_checks_failing","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-failing-checks","label":"Fix failing checks","shared":{"nodeId":"00000000-0000-7003-8000-000000000003","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"fix_failing_checks","instructions":"Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-changes-requested","state":"pr_changes_requested","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-changes-requested","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-review-comments","state":"pr_review_comments_open","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-review-comments","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-merge-base","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-merge-base","label":"Merge base branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000007","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"merge_base_branch","instructions":"Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-rebase-branch","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-rebase-branch","label":"Rebase branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000008","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"rebase_branch","instructions":"Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-agent-review","state":"pr_agent_review_needed","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-agent-review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}}}]},"nodes":[{"id":"planning","label":"Planning","body":{"kind":"planning"}},{"id":"build","label":"Build","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Implement the stream''s intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]},"shared":{"nodeId":"00000000-0000-7004-8000-000000000003","revision":2,"overrides":[]}},{"id":"review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"check","label":"Is the review clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"fix","label":"Address findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":"build"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"open-pr","label":"Open the pull request","body":{"kind":"your_turn","task":"open_pull_request"}},{"id":"respond","label":"Comments, checks and merging","body":{"kind":"your_turn","task":"respond_to_pull_request"}},{"id":"pr-review","label":"Review the fixes","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"pr-review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"pr-check","label":"Are the fixes clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"pr-fix","label":"Address new findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":null},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"update-pr","label":"Update the pull request","body":{"kind":"your_turn","task":"update_pull_request"}},{"id":"merged","label":"Merged","body":{"kind":"end","outcome":"succeeded","resolveStream":false}}],"edges":[{"id":"planning:build","from":"planning","port":"build","to":"build"},{"id":"build:next","from":"build","port":"next","to":"review"},{"id":"review:next","from":"review","port":"next","to":"check"},{"id":"check:clean","from":"check","port":"clean","to":"open-pr"},{"id":"check:findings","from":"check","port":"findings","to":"fix"},{"id":"check:otherwise","from":"check","port":"otherwise","to":"review"},{"id":"fix:next","from":"fix","port":"next","to":"review"},{"id":"open-pr:next","from":"open-pr","port":"next","to":"respond"},{"id":"respond:merged","from":"respond","port":"merged","to":"merged"},{"id":"pr-review:next","from":"pr-review","port":"next","to":"pr-check"},{"id":"pr-check:clean","from":"pr-check","port":"clean","to":"update-pr"},{"id":"pr-check:findings","from":"pr-check","port":"findings","to":"pr-fix"},{"id":"pr-check:otherwise","from":"pr-check","port":"otherwise","to":"pr-review"},{"id":"pr-fix:next","from":"pr-fix","port":"next","to":"pr-review"},{"id":"update-pr:next","from":"update-pr","port":"next","to":"respond"}]}', 1, 'enabled', 0, 0, NULL, NULL, 0, NULL, NULL, NULL);
INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at, next_due_at, anchor_at, event_cursor, state_reason, enabled_at, started_at) VALUES ('00000000-0000-7002-8000-000000000002', '{"id":"00000000-0000-7002-8000-000000000002","name":"Semi-automatic","repositoryIds":[],"target":{"kind":"trigger_stream"},"failurePolicy":"keep_enabled","memoryEnabled":false,"requiresReview":false,"attached":{"start":"planning","nodes":{"planning":{"stage":"planning","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"build":{"stage":"build","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"review":{"stage":"local_review","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"check":{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"fix":{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"open-pr":{"stage":"local_review","startsStage":false,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"respond":{"stage":"pull_request","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"pr-review":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"pr-check":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"pr-fix":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"update-pr":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"merged":{"stage":"done","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}},"loops":{"check:findings":{"maxRounds":3,"stopWithoutProgress":true},"check:otherwise":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:findings":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:otherwise":{"maxRounds":3,"stopWithoutProgress":true}},"stateActions":[{"id":"pr-conflicts","state":"pr_conflicts","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-conflicts","label":"Resolve conflicts","shared":{"nodeId":"00000000-0000-7003-8000-000000000001","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"resolve_merge_conflicts","instructions":"Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-failing-checks","state":"pr_checks_failing","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-failing-checks","label":"Fix failing checks","shared":{"nodeId":"00000000-0000-7003-8000-000000000003","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"fix_failing_checks","instructions":"Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-changes-requested","state":"pr_changes_requested","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-changes-requested","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-review-comments","state":"pr_review_comments_open","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-review-comments","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-merge-base","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-merge-base","label":"Merge base branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000007","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"merge_base_branch","instructions":"Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-rebase-branch","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-rebase-branch","label":"Rebase branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000008","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"rebase_branch","instructions":"Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-agent-review","state":"pr_agent_review_needed","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-agent-review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}}}]},"nodes":[{"id":"planning","label":"Planning","body":{"kind":"planning"}},{"id":"build","label":"Build","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Implement the stream''s intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]},"shared":{"nodeId":"00000000-0000-7004-8000-000000000003","revision":2,"overrides":[]}},{"id":"review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"check","label":"Is the review clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"fix","label":"Address findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":"fix"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"open-pr","label":"Open the pull request","body":{"kind":"your_turn","task":"open_pull_request"}},{"id":"respond","label":"Comments, checks and merging","body":{"kind":"your_turn","task":"respond_to_pull_request"}},{"id":"pr-review","label":"Review the fixes","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"pr-review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"pr-check","label":"Are the fixes clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"pr-fix","label":"Address new findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":"pr-fix"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"update-pr","label":"Update the pull request","body":{"kind":"your_turn","task":"update_pull_request"}},{"id":"merged","label":"Merged","body":{"kind":"end","outcome":"succeeded","resolveStream":false}}],"edges":[{"id":"planning:build","from":"planning","port":"build","to":"build"},{"id":"build:next","from":"build","port":"next","to":"review"},{"id":"review:next","from":"review","port":"next","to":"check"},{"id":"check:clean","from":"check","port":"clean","to":"open-pr"},{"id":"check:findings","from":"check","port":"findings","to":"fix"},{"id":"check:otherwise","from":"check","port":"otherwise","to":"review"},{"id":"fix:next","from":"fix","port":"next","to":"review"},{"id":"open-pr:next","from":"open-pr","port":"next","to":"respond"},{"id":"respond:merged","from":"respond","port":"merged","to":"merged"},{"id":"pr-review:next","from":"pr-review","port":"next","to":"pr-check"},{"id":"pr-check:clean","from":"pr-check","port":"clean","to":"update-pr"},{"id":"pr-check:findings","from":"pr-check","port":"findings","to":"pr-fix"},{"id":"pr-check:otherwise","from":"pr-check","port":"otherwise","to":"pr-review"},{"id":"pr-fix:next","from":"pr-fix","port":"next","to":"pr-review"},{"id":"update-pr:next","from":"update-pr","port":"next","to":"respond"}]}', 1, 'enabled', 0, 0, NULL, NULL, 0, NULL, NULL, NULL);
INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at, next_due_at, anchor_at, event_cursor, state_reason, enabled_at, started_at) VALUES ('00000000-0000-7002-8000-000000000003', '{"id":"00000000-0000-7002-8000-000000000003","name":"Teammate PR","repositoryIds":[],"target":{"kind":"trigger_stream"},"failurePolicy":"keep_enabled","memoryEnabled":false,"requiresReview":false,"attached":{"start":null,"nodes":{},"loops":{},"stateActions":[{"id":"review-requested","state":"pr_review_requested_from_you","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"review-requested","label":"Review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000015","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"changed-since-review","state":"pr_changed_since_your_review","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"changed-since-review","label":"Re-review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000016","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"review-available","state":"pr_review_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"review-available","label":"Review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000015","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"rereview-available","state":"pr_re_review_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"rereview-available","label":"Re-review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000016","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}}]},"nodes":[],"edges":[]}', 1, 'enabled', 0, 0, NULL, NULL, 0, NULL, NULL, NULL);

INSERT INTO workflow_approvals (workflow_id, revision, definition_json, approved_at) VALUES ('00000000-0000-7002-8000-000000000001', 1, '{"id":"00000000-0000-7002-8000-000000000001","name":"Manual","repositoryIds":[],"target":{"kind":"trigger_stream"},"failurePolicy":"keep_enabled","memoryEnabled":false,"requiresReview":false,"attached":{"start":"planning","nodes":{"planning":{"stage":"planning","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"build":{"stage":"build","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"review":{"stage":"local_review","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"check":{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"fix":{"stage":"local_review","startsStage":false,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"open-pr":{"stage":"local_review","startsStage":false,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"respond":{"stage":"pull_request","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"pr-review":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"pr-check":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"pr-fix":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"update-pr":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"merged":{"stage":"done","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}},"loops":{"check:findings":{"maxRounds":3,"stopWithoutProgress":true},"check:otherwise":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:findings":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:otherwise":{"maxRounds":3,"stopWithoutProgress":true}},"stateActions":[{"id":"pr-conflicts","state":"pr_conflicts","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-conflicts","label":"Resolve conflicts","shared":{"nodeId":"00000000-0000-7003-8000-000000000001","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"resolve_merge_conflicts","instructions":"Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-failing-checks","state":"pr_checks_failing","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-failing-checks","label":"Fix failing checks","shared":{"nodeId":"00000000-0000-7003-8000-000000000003","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"fix_failing_checks","instructions":"Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-changes-requested","state":"pr_changes_requested","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-changes-requested","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-review-comments","state":"pr_review_comments_open","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-review-comments","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-merge-base","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-merge-base","label":"Merge base branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000007","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"merge_base_branch","instructions":"Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-rebase-branch","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-rebase-branch","label":"Rebase branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000008","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"rebase_branch","instructions":"Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-agent-review","state":"pr_agent_review_needed","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-agent-review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}}}]},"nodes":[{"id":"planning","label":"Planning","body":{"kind":"planning"}},{"id":"build","label":"Build","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Implement the stream''s intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]},"shared":{"nodeId":"00000000-0000-7004-8000-000000000003","revision":2,"overrides":[]}},{"id":"review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"check","label":"Is the review clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"fix","label":"Address findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":"build"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"open-pr","label":"Open the pull request","body":{"kind":"your_turn","task":"open_pull_request"}},{"id":"respond","label":"Comments, checks and merging","body":{"kind":"your_turn","task":"respond_to_pull_request"}},{"id":"pr-review","label":"Review the fixes","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"pr-review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"pr-check","label":"Are the fixes clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"pr-fix","label":"Address new findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":null},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"update-pr","label":"Update the pull request","body":{"kind":"your_turn","task":"update_pull_request"}},{"id":"merged","label":"Merged","body":{"kind":"end","outcome":"succeeded","resolveStream":false}}],"edges":[{"id":"planning:build","from":"planning","port":"build","to":"build"},{"id":"build:next","from":"build","port":"next","to":"review"},{"id":"review:next","from":"review","port":"next","to":"check"},{"id":"check:clean","from":"check","port":"clean","to":"open-pr"},{"id":"check:findings","from":"check","port":"findings","to":"fix"},{"id":"check:otherwise","from":"check","port":"otherwise","to":"review"},{"id":"fix:next","from":"fix","port":"next","to":"review"},{"id":"open-pr:next","from":"open-pr","port":"next","to":"respond"},{"id":"respond:merged","from":"respond","port":"merged","to":"merged"},{"id":"pr-review:next","from":"pr-review","port":"next","to":"pr-check"},{"id":"pr-check:clean","from":"pr-check","port":"clean","to":"update-pr"},{"id":"pr-check:findings","from":"pr-check","port":"findings","to":"pr-fix"},{"id":"pr-check:otherwise","from":"pr-check","port":"otherwise","to":"pr-review"},{"id":"pr-fix:next","from":"pr-fix","port":"next","to":"pr-review"},{"id":"update-pr:next","from":"update-pr","port":"next","to":"respond"}]}', 0);
INSERT INTO workflow_approvals (workflow_id, revision, definition_json, approved_at) VALUES ('00000000-0000-7002-8000-000000000002', 1, '{"id":"00000000-0000-7002-8000-000000000002","name":"Semi-automatic","repositoryIds":[],"target":{"kind":"trigger_stream"},"failurePolicy":"keep_enabled","memoryEnabled":false,"requiresReview":false,"attached":{"start":"planning","nodes":{"planning":{"stage":"planning","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"build":{"stage":"build","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"review":{"stage":"local_review","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"check":{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"fix":{"stage":"local_review","startsStage":false,"automatic":true,"whileChanged":false,"timeLimitMinutes":null},"open-pr":{"stage":"local_review","startsStage":false,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"respond":{"stage":"pull_request","startsStage":true,"automatic":false,"whileChanged":false,"timeLimitMinutes":null},"pr-review":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"pr-check":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"pr-fix":{"stage":"pull_request","startsStage":false,"automatic":true,"whileChanged":true,"timeLimitMinutes":null},"update-pr":{"stage":"pull_request","startsStage":false,"automatic":false,"whileChanged":true,"timeLimitMinutes":null},"merged":{"stage":"done","startsStage":true,"automatic":true,"whileChanged":false,"timeLimitMinutes":null}},"loops":{"check:findings":{"maxRounds":3,"stopWithoutProgress":true},"check:otherwise":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:findings":{"maxRounds":3,"stopWithoutProgress":true},"pr-check:otherwise":{"maxRounds":3,"stopWithoutProgress":true}},"stateActions":[{"id":"pr-conflicts","state":"pr_conflicts","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-conflicts","label":"Resolve conflicts","shared":{"nodeId":"00000000-0000-7003-8000-000000000001","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"resolve_merge_conflicts","instructions":"Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-failing-checks","state":"pr_checks_failing","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-failing-checks","label":"Fix failing checks","shared":{"nodeId":"00000000-0000-7003-8000-000000000003","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"fix_failing_checks","instructions":"Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-changes-requested","state":"pr_changes_requested","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-changes-requested","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-review-comments","state":"pr_review_comments_open","automatic":false,"thenNode":"pr-review","timeLimitMinutes":null,"node":{"id":"pr-review-comments","label":"Address review","shared":{"nodeId":"00000000-0000-7003-8000-000000000002","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"address_review","instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-merge-base","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-merge-base","label":"Merge base branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000007","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"merge_base_branch","instructions":"Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-rebase-branch","state":"pr_branch_update_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-rebase-branch","label":"Rebase branch","shared":{"nodeId":"00000000-0000-7003-8000-000000000008","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"rebase_branch","instructions":"Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"pr-agent-review","state":"pr_agent_review_needed","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"pr-agent-review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}}}]},"nodes":[{"id":"planning","label":"Planning","body":{"kind":"planning"}},{"id":"build","label":"Build","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Implement the stream''s intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]},"shared":{"nodeId":"00000000-0000-7004-8000-000000000003","revision":2,"overrides":[]}},{"id":"review","label":"Agent review","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"check","label":"Is the review clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"fix","label":"Address findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":"fix"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"open-pr","label":"Open the pull request","body":{"kind":"your_turn","task":"open_pull_request"}},{"id":"respond","label":"Comments, checks and merging","body":{"kind":"your_turn","task":"respond_to_pull_request"}},{"id":"pr-review","label":"Review the fixes","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"local_review","sessionFrom":"pr-review"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000006","revision":2,"overrides":[]}},{"id":"pr-check","label":"Are the fixes clean?","body":{"kind":"check","checks":[{"id":"clean","label":"Clean","fact":"review_clean"},{"id":"findings","label":"Address findings","fact":"findings_open"}]}},{"id":"pr-fix","label":"Address new findings","body":{"kind":"agent_task","taskDefinitionId":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[],"purpose":"address_comments","sessionFrom":"pr-fix"},"shared":{"nodeId":"00000000-0000-7003-8000-000000000011","revision":2,"overrides":[]}},{"id":"update-pr","label":"Update the pull request","body":{"kind":"your_turn","task":"update_pull_request"}},{"id":"merged","label":"Merged","body":{"kind":"end","outcome":"succeeded","resolveStream":false}}],"edges":[{"id":"planning:build","from":"planning","port":"build","to":"build"},{"id":"build:next","from":"build","port":"next","to":"review"},{"id":"review:next","from":"review","port":"next","to":"check"},{"id":"check:clean","from":"check","port":"clean","to":"open-pr"},{"id":"check:findings","from":"check","port":"findings","to":"fix"},{"id":"check:otherwise","from":"check","port":"otherwise","to":"review"},{"id":"fix:next","from":"fix","port":"next","to":"review"},{"id":"open-pr:next","from":"open-pr","port":"next","to":"respond"},{"id":"respond:merged","from":"respond","port":"merged","to":"merged"},{"id":"pr-review:next","from":"pr-review","port":"next","to":"pr-check"},{"id":"pr-check:clean","from":"pr-check","port":"clean","to":"update-pr"},{"id":"pr-check:findings","from":"pr-check","port":"findings","to":"pr-fix"},{"id":"pr-check:otherwise","from":"pr-check","port":"otherwise","to":"pr-review"},{"id":"pr-fix:next","from":"pr-fix","port":"next","to":"pr-review"},{"id":"update-pr:next","from":"update-pr","port":"next","to":"respond"}]}', 0);
INSERT INTO workflow_approvals (workflow_id, revision, definition_json, approved_at) VALUES ('00000000-0000-7002-8000-000000000003', 1, '{"id":"00000000-0000-7002-8000-000000000003","name":"Teammate PR","repositoryIds":[],"target":{"kind":"trigger_stream"},"failurePolicy":"keep_enabled","memoryEnabled":false,"requiresReview":false,"attached":{"start":null,"nodes":{},"loops":{},"stateActions":[{"id":"review-requested","state":"pr_review_requested_from_you","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"review-requested","label":"Review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000015","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"changed-since-review","state":"pr_changed_since_your_review","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"changed-since-review","label":"Re-review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000016","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"review-available","state":"pr_review_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"review-available","label":"Review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000015","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}},{"id":"rereview-available","state":"pr_re_review_available","automatic":false,"thenNode":null,"timeLimitMinutes":null,"node":{"id":"rereview-available","label":"Re-review PR","shared":{"nodeId":"00000000-0000-7004-8000-000000000016","revision":2,"overrides":[]},"body":{"kind":"agent_task","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"purpose":"review_pull_request","instructions":"Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.","provider":null,"continueSession":false,"executionPolicy":{"kind":"ordinary"},"model":null,"effort":null,"resultSchema":null,"outputs":[]}}}]},"nodes":[],"edges":[]}', 0);

INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000001', 2, '{"name":"Resolve conflicts","purpose":"resolve_merge_conflicts","provider":null,"model":null,"effort":null,"instructions":"Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR''s base branch into this branch without rebasing, preserving intended behavior from both sides. Run checks, commit the merge, and push without force-pushing.","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000002', 2, '{"name":"Address review","purpose":"address_review","provider":null,"model":null,"effort":null,"instructions":"Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against the current code, fix what''s valid, and explain why you skipped any others. Run the project''s checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000003', 2, '{"name":"Fix failing checks","purpose":"fix_failing_checks","provider":null,"model":null,"effort":null,"instructions":"Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it locally, and fix the underlying cause rather than weakening the check. If a failure is unrelated (flaky test or broken base), say so instead of working around it. Run checks and leave changes uncommitted for review. Don''t commit, push, or post to GitHub.","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000006', 2, '{"name":"Agent review","purpose":"local_review","provider":null,"model":null,"effort":null,"instructions":"Review the worktree changes against the base branch, including uncommitted changes. Follow the repository instructions and look for bugs, edge cases, and missing tests. Don''t edit files, commit, push, or post to GitHub.","prompt":{"plainText":false,"parameters":[],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000007', 2, '{"name":"Merge base branch","purpose":"merge_base_branch","provider":null,"model":null,"effort":null,"instructions":"Merge #{{pr_number}}''s base branch into this branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and merge the base branch without rebasing — abort and report if there are conflicts. Run checks and push without force-pushing.","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000008', 2, '{"name":"Rebase branch","purpose":"rebase_branch","provider":null,"model":null,"effort":null,"instructions":"Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn''t clean or isn''t on the PR branch. Fetch the remote and rebase onto the base branch — abort and report if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7003-8000-000000000011', 2, '{"name":"Address comments","purpose":"address_comments","provider":null,"model":null,"effort":null,"instructions":"Address the selected local review comments, following the repository instructions. Assess each comment against the current code, fix what''s valid, and run the project''s checks. Leave changes uncommitted; don''t commit, push, or post to GitHub.","prompt":{"plainText":false,"parameters":[],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7004-8000-000000000003', 2, '{"name":"Build","purpose":null,"provider":null,"model":null,"effort":null,"instructions":"Implement the stream''s intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.","prompt":null,"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7004-8000-000000000015', 2, '{"name":"Review PR","purpose":"review_pull_request","provider":null,"model":null,"effort":null,"instructions":"Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description and diff against its base, and run checks where practical. Report bugs, edge cases, security issues, and missing tests (most severe first, with file/line and suggested fix), or say if it looks good. Don''t edit files, commit, push, or post to GitHub.","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);
INSERT INTO shared_nodes (id, revision, settings_json, created_at, updated_at) VALUES ('00000000-0000-7004-8000-000000000016', 2, '{"name":"Re-review PR","purpose":"review_pull_request","provider":null,"model":null,"effort":null,"instructions":"Re-review #{{pr_number}} ({{pr_url}}). Pull the latest changes, check whether earlier findings were fixed, and report any remaining or new issues. Don''t edit files, commit, push, or post to GitHub.","prompt":{"plainText":false,"parameters":["pr_number","pr_url"],"resultSchema":null},"taskDefinitionId":null,"executionPolicy":{"kind":"ordinary"},"resultSchema":null,"outputs":[]}', 0, 0);

INSERT INTO settings (id, theme, notifications_enabled, notification_sound, notify_when_focused, activity_snooze_days, hidden_models, snooze_morning_hour, session_reuse, model_selections, color_vision, alpha_features, workflow_classifier, launch_telemetry, default_agent, automatic_step_limit, approval_levels, allow_cross_stream_and_automation_mcp, allow_automatic_full_access) VALUES (1, 'system', 1, 1, 0, 7, '[]', 8, '[]', '[]', 'standard', '[]', NULL, 'enabled', NULL, 2, '[]', 0, 0);
