# MergeTray MCP tools

Generated from the runtime catalog. See [MCP](MCP.md) for scopes, authorization and regeneration. A trailing `?` marks an optional argument. Each group links to its full input schemas.

## [Session](../crates/core/src/external_actions/session.json)

### `save_preview_command`

**PreviewSetup** · `(command?, servers?, teardownCommand?, unavailableReason?)`

Preview setup sessions only. Propose the repository's servers (every independently runnable web page, such as a web app and its docs, or an iOS app run in a simulator) for explicit human approval without running them (a response with status approval_required means nothing is saved yet). Give servers, or command for a single server, or unavailableReason if it can't be served as a web page or run in a simulator.

### `simulator_screenshot`

**Session** · read-only · `(serverId?)`

Screenshot the iOS Simulator one of this stream's servers runs in (a server that printed MERGETRAY_PREVIEW_SIMULATOR=<udid>), to check native UI. Returns the screen as a JPEG and the screen's size in points, the units simulator_input uses.

### `simulator_input`

**Session** · `(input, serverId?)`

Tap, swipe, long-press, type, press a key, or press a hardware button in this stream's iOS Simulator, through AXe, as a person does in Design. Positions are in points from the screen's top left (see simulator_screenshot). Needs AXe installed (brew install cameroncooke/axe/axe).

### `restart_preview`

**Session** · `(serverId?)`

Restart this stream's preview servers (the dev servers MergeTray runs for Design), or one of them, then wait until each prints its address. Use it after adding files a running dev server may not pick up, such as new routes, instead of starting a dev server of your own or copying the worktree. Returns each server's state and address, whether it restarted them, and pending: true when one is still starting after about 45 seconds. Then call it again: while a server is still starting from a restart, it waits for that one instead of restarting it again.

### `resolve_stream`

**Session** · `()`

Mark this session's stream Done when nothing remains needing attention. Requires ordinary permissions; your own pending input or open required sub-streams still block completion. Stops everything else running in the stream, including its other sessions, but not this session or its workflow; save workflow memory first when applicable.

### `start_building`

**StartBuilding** · `()`

Call before your first edit to repository files when the person wants a change built, not a plan. Moves this session's stream from Planning to Build; does nothing once it has left Planning. Not for Plan's own session. Refused in an Issue stream, which plans; Delivery sub-streams build it.

### `rename_stream`

**Session** · `(streamId?, title)`

Change a stream's title (defaults to this session's stream). Leaves intent, branch, and working folder unchanged. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `attach_issue`

**Session** · open world · `(reference, streamId?)`

Attach a GitHub issue to a stream (defaults to this session's stream). Accepts a URL, owner/repo#number, or #number in a repository stream. An Issue stream becomes a Delivery, since the linked issue is already written. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `create_child_stream`

**Session** · `(approvalLevel?, effort?, intent, kind?, model?, parentStreamId?, provider?, repositoryId?, startWork?, title)`

Create a child stream under this session's stream tree (or under any stream when cross-stream orchestration MCP access is enabled in Settings → Agents). Omit repositoryId to inherit the parent stream's repository, or pass a repository ID from list_repositories. Set startWork to true to start a session for the child's intent (defaults to false; provider/model/effort/approvalLevel apply only when startWork is true). The stream is a Delivery, which builds, unless kind is issue, which only plans. If starting fails, the child is still created and startError explains why.

### `list_child_streams`

**Session** · read-only · `(parentStreamId?)`

List direct child streams with their status and readiness. Parent defaults to this session's stream. Scoped to this session's stream tree by default (any stream when cross-stream reads MCP access is enabled in Settings → Agents).

### `save_workflow_memory`

**WorkflowMemory** · `(did, learned, nextStep?, takeaway)`

Save a short note for later runs of this workflow (repeated calls update this run's note). Available in a running workflow task or an active follow-up.

## [Orchestration](../crates/core/src/external_actions/orchestration.json)

### `start_session`

**Ordinary** · `(approvalLevel?, effort?, model?, prompt?, provider?, streamId)`

Start a new agent session in an existing stream (cannot target this session's own stream). Provide prompt to start with a specific message, or omit prompt to start work on the stream's intent. Scoped to descendant streams by default (expands to any other stream when cross-stream orchestration MCP access is enabled in Settings → Agents). Explicit Full access is refused.

### `send_follow_up`

**Ordinary** · `(approvalLevel?, effort?, model?, sessionId, text)`

Send a follow-up message to an idle, interrupted, failed, or ended session (reopening it if ended; cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents). Explicit Full access is refused.

### `queue_session_message`

**Ordinary** · `(sessionId, text)`

Queue a follow-up message to run automatically once a busy session finishes its current turn (cannot target this session itself). Returns messageId so it can be cancelled before it runs. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `steer_session`

**Ordinary** · `(sessionId, text)`

Steer an active session mid-turn by injecting additional guidance without interrupting its current turn (cannot target this session itself; unsupported on Antigravity where queue_session_message should be used instead). Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `cancel_queued_message`

**Ordinary** · `(messageId, sessionId)`

Remove a queued message from a session before it runs (cannot target this session itself). Get messageId from queue_session_message or read_session. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `retry_session`

**Ordinary** · `(approvalLevel?, effort?, model?, sessionId)`

Retry a session after a failed or interrupted turn by continuing where it left off (cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents). Explicit Full access is refused.

### `interrupt_session`

**Ordinary** · `(sessionId)`

Stop an active session's current turn, expiring any pending approvals on that turn (cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `end_session`

**Ordinary** · `(sessionId)`

End an inactive session, revoking its MCP access while keeping its transcript and stream open (interrupt it first if still working; cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `list_repositories`

**Ordinary** · read-only · `()`

List registered repositories with their IDs, GitHub owner/name (if any), clone path, default branch, and clone health. Use repository IDs when creating or moving streams.

### `create_stream`

**CrossStreamOrchestration** · `(approvalLevel?, effort?, intent, kind?, model?, provider?, repositoryId?, startWork?, title)`

Create a new top-level stream in a registered repository or without a repository for cross-repo work. Requires cross-stream orchestration MCP access in Settings → Agents. Set startWork to true to start a session for the stream's intent (defaults to false; provider/model/effort/approvalLevel apply only when startWork is true). The stream is a Delivery, which builds, unless kind is issue, which only plans. If starting fails, the stream is still created and startError explains why.

### `set_stream_note`

**Ordinary** · `(streamId?, text)`

Write or clear (empty string) a stream's reminder note. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `set_stream_work_type`

**Ordinary** · `(streamId?, workType)`

Set or clear (empty string) a stream's one-line work type label, such as Epic or Project. A label only; see set_stream_kind for the stream's kind. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `set_stream_kind`

**Ordinary** · `(kind, streamId?)`

Make a stream an Issue (plans: documents a problem or writes a plan; Delivery sub-streams build it) or a Delivery (builds and ships a change). Streams agents create are Deliveries unless they ask for an Issue; linking an issue or attaching a pull request makes a stream a Delivery. Delivery to Issue is refused once the stream has commits ahead of its base, uncommitted changes or a pull request, or while it's building. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `set_stream_involvement`

**Ordinary** · `(involvement, streamId?)`

Set a stream's involvement override (yours or team) or pass null to clear the override. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `unlink_issue`

**Ordinary** · `(linkId, streamId?)`

Remove an external issue link from a stream. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `move_stream`

**Ordinary** · `(repositoryId, streamId)`

Move a stream to another registered repository, or to no repository (null). Refused if the stream already has a worktree, a pull request, or is preparing its working folder. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `set_stream_parent`

**Ordinary** · `(parentStreamId, streamIds)`

Reparent one or more streams under parentStreamId, or promote them to top-level when parentStreamId is null. Refused if a stream would move inside itself or one of its own descendants. Scoped to moves within this session's stream tree by default (promoting to top-level or touching other streams requires cross-stream orchestration MCP access in Settings → Agents).

### `set_stream_attention`

**Ordinary** · `(scope?, state, streamId?, until?)`

Change a stream's lifecycle state (streamId defaults to this session's stream): active (reopen or wake), snoozed (defer until a future timestamp in epoch milliseconds or until new activity), done (mark resolved with existing completion checks), or cancelled (archive dropped work with existing completion checks). Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `mark_stream_read`

**Ordinary** · `(read?, streamId?)`

Mark a stream's unread agent output and pull request updates as read (or unread when read is false). Defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `discard_stream`

**Ordinary** · destructive · `(streamId)`

Permanently delete an empty stream that has no intent, note, linked issue, worktree, session, terminal, pull request, or sub-stream (cannot discard this session's own stream). Streams with work must be cancelled/archived with set_stream_attention instead. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

## [Streams](../crates/core/src/external_actions/streams.json)

### `list_streams`

**Ordinary** · read-only · `(attention?, includeClosed?, limit?, parentStreamId?, repositoryId?, topLevelOnly?)`

List streams with their metadata, attention state, readiness, status, and session counts. Scoped to this session's stream tree by default (all streams across repositories when cross-stream reads MCP access is enabled in Settings → Agents). Excludes closed (done) streams unless includeClosed is true or attention is specified.

### `get_stream`

**Ordinary** · read-only · `(streamId?)`

Read a stream's full details: brief, metadata, status and readiness, linked sources, workflow progress, recent sessions, environment, ancestors/descendants, and pull request summary. Scoped to this session's stream tree by default (any stream when cross-stream reads MCP access is enabled in Settings → Agents); defaults to this session's stream.

### `get_stream_git_status`

**Ordinary** · read-only · `(streamId?)`

Read MergeTray's tracked Git and worktree status for a stream: environment health, checked-out and recorded branch, HEAD SHA, uncommitted staged/unstaged/untracked/conflicted files, commits ahead of base, unpushed commits, merge/rebase state, local review state, and inspection timestamp. Scoped to this session's stream tree by default (any stream when cross-stream reads MCP access is enabled in Settings → Agents); defaults to this session's stream.

### `get_pull_request`

**Ordinary** · read-only · `(includeResolvedThreads?, includeTimeline?, streamId?)`

Read MergeTray's tracked GitHub pull request facts for a stream: metadata, head/base branches and SHA, review decision and reviewers, CI checks and runs, review threads, changed files, deployments, mergeability, and last-refreshed timestamp (fetchedAt). Scoped to this session's stream tree by default (any stream when cross-stream reads MCP access is enabled in Settings → Agents); defaults to this session's stream. Use refresh_pull_request to sync fresh facts from GitHub.

### `refresh_pull_request`

**Ordinary** · open world · `(streamId?)`

Request a fresh GitHub pull request sync for a stream and return the refreshed pull request facts, detected changes, and updated fetchedAt timestamp. Scoped to this session's stream tree by default (any stream when cross-stream reads MCP access is enabled in Settings → Agents); defaults to this session's stream.

### `list_pending_approvals`

**Ordinary** · read-only · `(streamId?)`

List all pending human decisions across streams: session command/file/permission/question/workflow-change/context-image approvals (the Oracle's image requests are listed under the stream they copy into), workflow human-review gates, and attached stream runs waiting for a person. Scoped to this session's stream tree by default (all streams when cross-stream reads MCP access is enabled or from the Oracle).

## [Configuration](../crates/core/src/external_actions/configuration.json)

### `list_stream_workflows`

**WorkflowInspect** · read-only · `()`

List stream workflows (shown in Automate → Workflows, e.g. Manual and Semi-automatic) that guide steps in an existing stream, with their revisions, approved revisions, active stream counts, stops, repository defaults, and full definitions. Use list_workflows for routines and one-step triggered workflows.

### `list_workflows`

**WorkflowInspect** · read-only · `()`

List routines (triggered workflows that create a new stream) and legacy one-step triggered workflows, including archived ones. Does NOT include stream workflows like Manual or Semi-automatic — use list_stream_workflows for those. Use get_workflow for recent runs.

### `get_workflow`

**WorkflowInspect** · read-only · `(workflowId)`

Get any workflow (stream workflow, routine, or one-step workflow) by ID: its full definition, revision, lifecycle, validation problems and its latest 100 runs, newest first. Read before editing.

### `create_workflow`

**WorkflowConfiguration** · `(repositoryId?, timeZone)`

Save a starter routine draft (a triggered workflow with a trigger and an end; does not create a stream workflow). Edit its full definition, then enable separately when ready.

### `edit_workflow`

**WorkflowConfiguration** · `(definition, expectedRevision)`

Replace the full definition of any workflow (stream workflow or routine). Pass its current revision as expectedRevision; stale edits are refused. Draft and paused workflows may be incomplete. Editing an enabled workflow or any workflow using Full access requests human approval in an agent session (a response with status approval_required means nothing has been applied until the person approves). Changing provider, model, effort, or approval level on a step linked to a shared node automatically records per-workflow overrides.

### `enable_workflow`

**WorkflowConfiguration** · `(workflowId)`

Turn on a valid workflow, or resume a paused one. In an agent session, requests human approval. A response with status approval_required means it has not been applied.

### `pause_workflow`

**WorkflowConfiguration** · `(workflowId)`

Pause an enabled routine or one-step workflow through the existing core lifecycle (stream workflows can't be paused).

### `archive_workflow`

**WorkflowConfiguration** · `(workflowId)`

Archive a workflow permanently, keeping its definition and run history. In an agent session, archiving a stream workflow requests human approval.

### `list_shared_nodes`

**WorkflowInspect** · read-only · `()`

List all active shared agent nodes with their revisions, settings, instructions, and which workflows and steps reference each node (including per-step overrides).

### `get_shared_node`

**WorkflowInspect** · read-only · `(nodeId)`

Inspect a single shared agent node by ID (including archived ones): its full settings, revision, and every referencing workflow step and override. Read before editing.

### `create_shared_node`

**WorkflowConfiguration** · `(settings)`

Create a new shared agent node that workflows can link to.

### `edit_shared_node`

**WorkflowConfiguration** · `(dryRun?, expectedRevision, nodeId, settings)`

Update a shared agent node and propagate changes to referencing workflows. Pass its current revision as expectedRevision; stale edits are refused. Set dryRun: true to preview the diff, affected workflows, and whether human approval is required without applying changes. Editing a node used by an enabled workflow or a workflow using Full access requests human approval in an agent session.

### `archive_shared_node`

**WorkflowConfiguration** · destructive · `(nodeId)`

Archive an unused shared agent node permanently. Refused while any unarchived workflow references it.

### `link_workflow_step_to_shared_node`

**WorkflowConfiguration** · `(expectedRevision, preserveOverrides?, sharedNodeId, stepId, workflowId)`

Replace a standalone agent step in a workflow with an existing shared node while preserving all workflow connections, step ID, and session continuation settings. Optionally retain existing agent, model, effort, or approval settings as per-workflow overrides. Editing an enabled workflow or any workflow using Full access requests human approval in an agent session.

### `list_workflow_targets`

**WorkflowConfiguration** · read-only · `()`

List registered repositories and streams with stable IDs for workflow targets and GitHub sources. Streams are scoped to this session's stream tree unless cross-stream reads MCP access is enabled in Settings → Agents.

### `list_triggers`

**WorkflowConfiguration** · read-only · `()`

List triggers, conditions, bindings, source IDs/auth configuration, poll status and current local webhook URLs. Stored secrets are never returned.

### `get_trigger`

**WorkflowConfiguration** · read-only · `(triggerId)`

Inspect a trigger and its sources, variables and current local webhook URLs. A null URL means no active HTTP listener. External account and tunnel setup is separate.

### `list_trigger_deliveries`

**WorkflowConfiguration** · read-only · `(limit?, triggerId)`

Read delivery status, rejection details, recorded payloads, bound values. Headers and source secrets are never returned.

### `create_trigger`

**WorkflowConfiguration** · `(definition, source)`

Create a trigger with its first source. All conditions must match; collection additions require current and previous arrays. Create HTTP and link sources in the app to set their secrets.

### `edit_trigger`

**WorkflowConfiguration** · `(definition, triggerId)`

Replace the trigger definition (name, conditions and bindings). Refuses changes that remove variables used by active definitions.

### `delete_trigger`

**WorkflowConfiguration** · destructive · `(triggerId)`

Delete an unused trigger and its sources; delivery history stays. Refused while an unarchived workflow uses it.

### `save_trigger_source`

**WorkflowConfiguration** · `(source, sourceId?, triggerId)`

Add a source (omit sourceId) or replace its configuration. Source kind cannot change. Edits keep the existing secret. Add HTTP and link sources in the app.

### `enable_trigger_source`

**WorkflowConfiguration** · `(sourceId)`

Resume delivery/polling; GitHub polling starts from now.

### `pause_trigger_source`

**WorkflowConfiguration** · `(sourceId)`

Stop delivery/polling. Incoming deliveries are rejected.

### `delete_trigger_source`

**WorkflowConfiguration** · destructive · `(sourceId)`

Delete a source; history stays. Refuses removing variables used by a workflow.

## [WorkflowRuns](../crates/core/src/external_actions/workflow_runs.json)

### `list_workflow_runs`

**WorkflowInspect** · read-only · `(activeOnly?, limit?, streamId?, workflowId?)`

List recent routine/triggered workflow runs and attached stream workflow runs, newest first, with current step status and any pending human review gates. Scoped to this session's stream tree plus standalone routine runs unless cross-stream reads MCP access is enabled.

### `get_workflow_run`

**WorkflowInspect** · read-only · `(runId)`

Inspect a routine/triggered workflow run or attached stream workflow run by ID, including step history, variables, sessions, and any pending human review gate or human-only stop. Human review decisions remain human-only in MergeTray.

### `run_workflow`

**WorkflowRuns** · `(requestId?, workflowId)`

Start an enabled routine (or fixed-stream workflow) on demand. Refuses draft, paused, archived, expired, trigger-stream, and Full-access workflows. Pass requestId to make retries idempotent. Multi-repository routines return all queued runs in runIds and runs.

### `start_stream_workflow`

**WorkflowRuns** · `(commentIds?, provider?, streamId?, workflowId)`

Start an enabled stream workflow on a stream: either attach an approved stream workflow (from list_stream_workflows) or run a manual/readiness-triggered stream workflow. If another stream workflow is already running on the stream, queues the switch and sets queuedSwitch to true. Refuses disabled, unapproved, and Full-access workflows. Scoped to this session's stream tree unless cross-stream orchestration MCP access is enabled.

### `retry_workflow_run`

**WorkflowRuns** · `(requestId?, runId)`

Retry a failed, interrupted, or cancelled routine/triggered run, or retry a failed, interrupted, or stopped Flow agent step on an active stream workflow run (state-action steps are not retried here). Never bypasses human review gates, Planning, YourTurn, or Full-access restrictions.

### `cancel_workflow_run`

**WorkflowRuns** · `(runId)`

Cancel an unfinished routine/triggered workflow run or stop an active stream workflow run. Refuses Full-access workflows.

## [Events](../crates/core/src/external_actions/events.json)

### `list_events`

**Ordinary** · read-only · `(after?, kinds?, limit?, runIds?, scope?, sessionIds?, streamIds?, workflowIds?)`

Read MergeTray's recorded event feed in strictly increasing sequence order (completed turns, failures, approval requests, workflow transitions, PR changes, and more). Pass after from a previous cursor to page forward without gaps; omit after to read recent events and get the current latestCursor. Scoped to this session's stream tree by default unless cross-stream reads MCP access is enabled.

### `wait_for_events`

**Ordinary** · read-only · `(after?, kinds?, limit?, runIds?, scope?, sessionIds?, streamIds?, timeoutSeconds?, workflowIds?)`

Wait for matching MergeTray events after a sequence cursor using bounded event-driven long polling (no busy-polling). Returns immediately if matching events already exist after cursor, wakes as soon as a matching event commits (completed turns, failures, approval requests, workflow transitions, PR changes), or returns timedOut: true with the advanced cursor after timeoutSeconds (max 30s). For anything longer than one call, use watch_events and end your turn instead of calling this repeatedly, unless this session is running a workflow step.

### `watch_events`

**Ordinary** · `(after?, kinds?, runIds?, sessionIds?, streamIds?)`

Have MergeTray wake this session once, with one message, when something happens in the sessions, streams, or workflow runs you name (20 at most in total). End your turn after calling it. Returns each target's current state, so check whether the work already finished, and a cursor to continue from. A session has one watch: a new one replaces it. Being interrupted, ending, or closing the stream cancels it, a snooze holds the wakeup, and after 10 wakeups in a row without a message from a person MergeTray stops waking the session. Not available while running a workflow step.

### `list_event_watches`

**Ordinary** · read-only · `()`

Read this session's event watch: what it waits for, its status, and why it ended if it was cancelled or stopped.

### `cancel_event_watch`

**Ordinary** · `()`

Cancel this session's event watch, including a wakeup that hasn't been sent yet.

## [History](../crates/core/src/external_actions/history.json)

### `list_stream_sessions`

**Ordinary** · read-only · `(limit?, streamId?)`

List a stream's agent sessions, newest first, with state, model, turn and command counts, changed files and the last agent message. Scoped to this session's stream tree by default (any stream when cross-stream reads MCP access is enabled in Settings → Agents); defaults to this session's stream. Use read_session for a transcript.

### `read_session`

**Ordinary** · read-only · `(limit?, offset?, sessionId)`

Read a session's transcript: its brief, turns, task result, transcript items (oldest first), pending and recent approvals (so coordinators can report what awaits a person without resolving approvals themselves), and queued messages. Pages items with offset and limit; nextOffset is null on the last page. Strings over 4000 characters are cut (command output keeps its end) and the item is marked clipped. Reading never marks output as read.

### `search_history`

**Ordinary** · read-only · `(kind?, limit?, query, repositoryId?, scope?, since?, streamId?)`

Full-text search across past conversations, stream context docs, and session transcripts. For the Oracle, covers past Dingus chats plus all streams' context docs and session transcripts. For ordinary sessions, covers the caller's stream tree (or all non-Oracle streams when cross-stream reads MCP access is enabled in Settings → Agents) and never includes Oracle chats. Excludes the caller's own live session. Use read_session or read_context to inspect a hit in full.

## [Reviews](../crates/core/src/external_actions/reviews.json)

### `read_review_diff`

**ActiveReview** · read-only · `(comparison?, path?)`

Read changes in this session's active review snapshot, including untracked files. Omit path to list changed files, then pass a repository-relative path for its unified patch. Compare with the branch base for Code tab line numbers or with the previous pinned review to see what changed since then.

### `list_review_comments`

**Session** · read-only · `(streamId?)`

Read all local comments on a stream, including authors, severity, status, replies, and resolution history. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream reads MCP access is enabled in Settings → Agents). Read before reviewing to avoid duplicate findings.

### `list_reviews`

**Session** · read-only · `(streamId?)`

Inspect review rounds on a stream: local code review rounds (with status, pinned Git tree snapshots, head SHAs, previousReviewId chains, reviewed files, finding counts, and verified comments), posted GitHub agent reviews, pull request review sessions, and open/resolved comment counts. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream reads MCP access is enabled in Settings → Agents).

### `start_local_review`

**Ordinary** · `(approvalLevel?, effort?, model?, provider?, streamId?)`

Start a local code review (or re-review if an earlier non-cleared review exists) on a stream. Pins a Git tree snapshot and preserves earlier findings, pinned snapshots, and resolution history; re-reviews automatically link previousReviewId and ask the reviewer to verify earlier findings. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents). Explicit Full access requests are refused.

### `re_review_pull_request`

**Ordinary** · open world · `(sessionId)`

Initiate a pull request re-review on an existing idle pull request review session. Refreshes the pull request from GitHub, pulls the latest branch commits into its worktree, verifies HEAD matches the pull request, and sends a re-review turn preserving earlier findings and conversation history. Scoped to this session's stream tree by default (expands to any stream when cross-stream orchestration MCP access is enabled in Settings → Agents).

### `add_review_comment`

**ActiveReview** · `(body, line, lineText, path, severity, side?)`

Post a finding into the Code tab during this session's active review. Use a repository-relative path, exact lineText and the line number on its diff side. Severity: blocking for broken behavior, suggestion for an improvement, nit for a minor issue. Changes no files. During re-review, reply to existing findings instead of duplicating them; suggestions and nits require a line changed since the earlier pinned snapshot.

### `report_review_coverage`

**ActiveReview** · `(complete, paths)`

Report the repository-relative paths you inspected in this active review. Set complete to true only after finishing the review, including posting findings and verifying earlier comments in a re-review. Use an empty paths array if there are no additional files to report. Completion also requires the turn to finish successfully.

### `update_review_comment`

**Session** · `(commentId, reply?, status?)`

Reply to a local review comment. To update its status, provide open, resolved, or wont_fix with an explanatory reply. During re-review, an explained status update verifies the earlier finding. Use fixing for selected comments during an addressing turn.

## [Context](../crates/core/src/external_actions/context.json)

### `read_context`

**Session** · read-only · `(streamId?)`

Read a stream's current context doc: its Markdown, docs and section headings, revision, and unreviewed edits. Not a repository file; read before editing. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream reads MCP access is enabled in Settings → Agents).

### `edit_context`

**Session** · `(baseRevision, doc?, newText?, oldText?, reason, replace?, section?, streamId?)`

Edit a stream's context doc (never write it to a repository file). Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream orchestration MCP access is enabled or from the Oracle). Name a section heading to replace its body with `replace` (missing sections are appended), or replace an exact unique `oldText` with `newText`. Pass `baseRevision` from read_context; if stale, nothing changes and the latest text is returned. To embed images, use add_context_image first.

### `add_context_image`

**Session** · `(path, streamId?)`

Add an image (PNG, JPEG, GIF or WebP, max 20 MB, not a symlink) to a stream's context and return a Markdown line to paste via edit_context. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream orchestration MCP access is enabled or from the Oracle). Images inside this session's own worktree copy directly; images outside require human approval (returns status approval_required). A missing file is refused without asking. Call again with the same path to get the link once approved; it returns the same approvalId while pending, and a failed copy or decline once.

### `context_history`

**Session** · read-only · `(limit?, streamId?)`

Recent versions of a stream's context doc, newest first: who wrote each, why, and the sections it changed. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream reads MCP access is enabled in Settings → Agents).

### `list_context_comments`

**Session** · read-only · `(includeResolved?, streamId?)`

List comment threads on a stream's context doc, oldest first (with parentId for threaded replies and author markers). Resolved threads are omitted unless includeResolved is true. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream reads MCP access is enabled in Settings → Agents).

### `add_context_comment`

**Session** · `(body, quote?, replyTo?, section?, streamId?)`

Post a comment or reply on a stream's context doc (defaults to this session's stream; ordinary sessions can pass streamId within scope). Pass replyTo to answer a specific comment (reopens resolved threads); otherwise starts a new thread, optionally anchored to a section heading and quote. Use edit_context to change the doc itself.

### `edit_context_comment`

**Session** · `(base, body, commentId, streamId?)`

Edit the full body of one of your own context comments (author "you" in list_context_comments). Pass its current body as base to avoid overwriting concurrent edits. Defaults to this session's stream; ordinary sessions can pass streamId within scope.

### `react_to_context_comment`

**Session** · `(commentId, emoji, remove?, streamId?)`

React to a comment on a stream's context doc with one of 👍 👎 👀 ✅ 🎉: for example 👀 when you've seen a request and are on it, ✅ when it's done. Set remove to take your reaction back. Defaults to this session's stream; ordinary sessions can pass streamId within scope.

### `resolve_context_thread`

**Session** · `(reopen?, streamId?, threadId)`

Resolve a comment thread on a stream's context doc once its question is answered or its request is done; it folds away in the Context tab. Set reopen to open it again. Defaults to this session's stream; ordinary sessions can pass streamId within scope.

## [Navigation](../crates/core/src/external_actions/navigation.json)

### `open_stream`

**WindowNavigation** · `(sessionId?, streamId, tab?)`

Show a stream in the person's MergeTray window, optionally at one of its tools or at a session in Sessions. Use when the person asks to see or go to a stream. This only changes what the window shows; it changes no stream, session, or read marker. The Oracle's own stream can't be shown.

### `open_view`

**WindowNavigation** · `(destination, workflowId?)`

Show a section of the person's MergeTray window: the Overview (inbox, pull requests, team, snoozed, done), Metrics, Automations (workflows, routines, triggers and shared nodes), a saved workflow, or a Settings pane. Use open_stream for a stream. This only changes what the window shows.
