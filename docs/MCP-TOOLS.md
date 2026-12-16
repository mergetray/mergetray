# MergeTray MCP tools

Generated from the runtime catalog. See [MCP](MCP.md) for scopes, authorization and regeneration. A trailing `?` marks an optional argument. Each group links to its full input schemas.

## [Session](../crates/core/src/external_actions/session.json)

### `save_preview_command`

**PreviewSetup** · `(command?, teardownCommand?, unavailableReason?)`

Preview setup sessions only. Propose the repository's local web preview command for explicit human approval without running it (a response with status approval_required means it has not been saved yet), or unavailableReason if it can't be served as a web page.

### `resolve_stream`

**Session** · `()`

Mark this session's stream Done when nothing remains needing attention. Requires ordinary permissions; pending input, other active sessions, or open required sub-streams still block completion. Does not stop the session or end its workflow; save workflow memory first when applicable.

### `rename_stream`

**Session** · `(streamId?, title)`

Change a stream's title (defaults to this session's stream). Leaves intent, branch, and working folder unchanged. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `attach_issue`

**Session** · open world · `(reference, streamId?)`

Attach a GitHub issue to a stream (defaults to this session's stream). Accepts a URL, owner/repo#number, or #number in a repository stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `create_child_stream`

**Session** · `(approvalLevel?, effort?, intent, model?, parentStreamId?, provider?, repositoryId?, startWork?, title)`

Create a child stream under this session's stream tree (or under any stream when cross-stream MCP access is enabled in Settings → Agents). Omit repositoryId to inherit the parent stream's repository, or pass a repository ID from list_repositories. Set startWork to true to start a session for the child's intent (defaults to false; provider/model/effort/approvalLevel apply only when startWork is true). If starting fails, the child is still created and startError explains why.

### `list_child_streams`

**Session** · read-only · `(parentStreamId?)`

List direct child streams with their status and readiness. Parent defaults to this session's stream. Scoped to this session's stream tree by default (any stream when cross-stream MCP access is enabled in Settings → Agents).

### `save_workflow_memory`

**WorkflowMemory** · `(did, learned, nextStep?, takeaway)`

Save a short note for later runs of this workflow (repeated calls update this run's note). Available in a running workflow task or an active follow-up.

## [Orchestration](../crates/core/src/external_actions/orchestration.json)

### `start_session`

**Ordinary** · `(approvalLevel?, effort?, model?, prompt?, provider?, streamId)`

Start a new agent session in an existing stream (cannot target this session's own stream). Provide prompt to start with a specific message, or omit prompt to start work on the stream's intent. Scoped to descendant streams by default (expands to any other stream when cross-stream MCP access is enabled in Settings → Agents). Explicit Full access is refused.

### `send_follow_up`

**Ordinary** · `(approvalLevel?, effort?, model?, sessionId, text)`

Send a follow-up message to an idle, interrupted, failed, or ended session (reopening it if ended; cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents). Explicit Full access is refused.

### `queue_session_message`

**Ordinary** · `(sessionId, text)`

Queue a follow-up message to run automatically once a busy session finishes its current turn (cannot target this session itself). Returns messageId so it can be cancelled before it runs. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `cancel_queued_message`

**Ordinary** · `(messageId, sessionId)`

Remove a queued message from a session before it runs (cannot target this session itself). Get messageId from queue_session_message or read_session. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `retry_session`

**Ordinary** · `(approvalLevel?, effort?, model?, sessionId)`

Retry a session after a failed or interrupted turn by continuing where it left off (cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents). Explicit Full access is refused.

### `interrupt_session`

**Ordinary** · `(sessionId)`

Stop an active session's current turn, expiring any pending approvals on that turn (cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `end_session`

**Ordinary** · `(sessionId)`

End an inactive session, revoking its MCP access while keeping its transcript and stream open (interrupt it first if still working; cannot target this session itself). Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `list_repositories`

**Ordinary** · read-only · `()`

List registered repositories with their IDs, GitHub owner/name (if any), clone path, default branch, and clone health. Use repository IDs when creating or moving streams.

### `create_stream`

**CrossStreamAndAutomation** · `(approvalLevel?, effort?, intent, model?, provider?, repositoryId?, startWork?, title)`

Create a new top-level stream in a registered repository or without a repository for cross-repo work. Requires cross-stream MCP access in Settings → Agents. Set startWork to true to start a session for the stream's intent (defaults to false; provider/model/effort/approvalLevel apply only when startWork is true). If starting fails, the stream is still created and startError explains why.

### `set_stream_note`

**Ordinary** · `(streamId?, text)`

Write or clear (empty string) a stream's reminder note. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `set_stream_work_type`

**Ordinary** · `(streamId?, workType)`

Set or clear (empty string) a stream's one-line work type label, such as Epic or Issue. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `set_stream_involvement`

**Ordinary** · `(involvement, streamId?)`

Set a stream's involvement override (yours or team) or pass null to clear the override. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `unlink_issue`

**Ordinary** · `(linkId, streamId?)`

Remove an external issue link from a stream. streamId defaults to this session's stream. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `move_stream`

**Ordinary** · `(repositoryId, streamId)`

Move a stream to another registered repository, or to no repository (null). Refused if the stream already has a worktree, a pull request, or is preparing its working folder. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `set_stream_parent`

**Ordinary** · `(parentStreamId, streamIds)`

Reparent one or more streams under parentStreamId, or promote them to top-level when parentStreamId is null. Refused if a stream would move inside itself or one of its own descendants. Scoped to moves within this session's stream tree by default (promoting to top-level or touching other streams requires cross-stream MCP access in Settings → Agents).

### `set_stream_attention`

**Ordinary** · `(scope?, state, streamId?, until?)`

Change a stream's lifecycle state (streamId defaults to this session's stream): active (reopen or wake), snoozed (defer until a future timestamp in epoch milliseconds or until new activity), done (mark resolved with existing completion checks), or cancelled (archive dropped work with existing completion checks). Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

### `discard_stream`

**Ordinary** · destructive · `(streamId)`

Permanently delete an empty stream that has no intent, note, linked issue, worktree, session, terminal, pull request, or sub-stream (cannot discard this session's own stream). Streams with work must be cancelled/archived with set_stream_attention instead. Scoped to this session's stream tree by default (expands to any stream when cross-stream MCP access is enabled in Settings → Agents).

## [Streams](../crates/core/src/external_actions/streams.json)

### `get_stream`

**Ordinary** · read-only · `(streamId?)`

Read a stream's full details: brief, metadata, status and readiness, linked sources, workflow progress, recent sessions, environment, ancestors/descendants, and pull request summary. Scoped to this session's stream tree by default (any stream when cross-stream MCP access is enabled in Settings → Agents); defaults to this session's stream.

### `get_stream_git_status`

**Ordinary** · read-only · `(streamId?)`

Read MergeTray's tracked Git and worktree status for a stream: environment health, checked-out and recorded branch, HEAD SHA, uncommitted staged/unstaged/untracked/conflicted files, commits ahead of base, unpushed commits, merge/rebase state, local review state, and inspection timestamp. Scoped to this session's stream tree by default (any stream when cross-stream MCP access is enabled in Settings → Agents); defaults to this session's stream.

### `get_pull_request`

**Ordinary** · read-only · `(includeResolvedThreads?, includeTimeline?, streamId?)`

Read MergeTray's tracked GitHub pull request facts for a stream: metadata, head/base branches and SHA, review decision and reviewers, CI checks and runs, review threads, changed files, deployments, mergeability, and last-refreshed timestamp (fetchedAt). Scoped to this session's stream tree by default (any stream when cross-stream MCP access is enabled in Settings → Agents); defaults to this session's stream. Use refresh_pull_request to sync fresh facts from GitHub.

### `refresh_pull_request`

**Ordinary** · open world · `(streamId?)`

Request a fresh GitHub pull request sync for a stream and return the refreshed pull request facts, detected changes, and updated fetchedAt timestamp. Scoped to this session's stream tree by default (any stream when cross-stream MCP access is enabled in Settings → Agents); defaults to this session's stream.

## [Configuration](../crates/core/src/external_actions/configuration.json)

### `list_stream_workflows`

**CrossStreamAndAutomation** · read-only · `()`

List stream workflows (shown in Automate → Workflows, e.g. Manual and Semi-automatic) that guide steps in an existing stream, with their revisions, approved revisions, active stream counts, stops, repository defaults, and full definitions. Use list_workflows for routines and one-step triggered workflows.

### `list_workflows`

**CrossStreamAndAutomation** · read-only · `()`

List routines (triggered workflows that create a new stream) and legacy one-step triggered workflows, including archived ones. Does NOT include stream workflows like Manual or Semi-automatic — use list_stream_workflows for those. Use get_workflow for recent runs.

### `get_workflow`

**CrossStreamAndAutomation** · read-only · `(workflowId)`

Get any workflow (stream workflow, routine, or one-step workflow) by ID: its full definition, revision, lifecycle, validation problems and its latest 100 runs, newest first. Read before editing.

### `create_workflow`

**CrossStreamAndAutomation** · `(repositoryId?, timeZone)`

Save a starter routine draft (a triggered workflow with a trigger and an end; does not create a stream workflow). Edit its full definition, then enable separately when ready.

### `edit_workflow`

**CrossStreamAndAutomation** · `(definition, expectedRevision)`

Replace the full definition of any workflow (stream workflow or routine). Pass its current revision as expectedRevision; stale edits are refused. Draft and paused workflows may be incomplete. Editing an enabled workflow requests human approval in an agent session. Changing provider, model, effort, or approval level on a step linked to a shared node automatically records per-workflow overrides.

### `enable_workflow`

**CrossStreamAndAutomation** · `(workflowId)`

Turn on a valid workflow, or resume a paused one. In an agent session, requests human approval. A response with status approval_required means it has not been applied.

### `pause_workflow`

**CrossStreamAndAutomation** · `(workflowId)`

Pause an enabled routine or one-step workflow through the existing core lifecycle (stream workflows can't be paused).

### `archive_workflow`

**CrossStreamAndAutomation** · `(workflowId)`

Archive a workflow permanently, keeping its definition and run history. In an agent session, archiving a stream workflow requests human approval.

### `list_workflow_targets`

**CrossStreamAndAutomation** · read-only · `()`

List registered repositories and streams with stable IDs for workflow targets and GitHub sources.

### `list_triggers`

**CrossStreamAndAutomation** · read-only · `()`

List triggers, conditions, bindings, source IDs/auth configuration, poll status and current local webhook URLs. Stored secrets are never returned.

### `get_trigger`

**CrossStreamAndAutomation** · read-only · `(triggerId)`

Inspect a trigger and its sources, variables and current local webhook URLs. A null URL means no active HTTP listener. External account and tunnel setup is separate.

### `list_trigger_deliveries`

**CrossStreamAndAutomation** · read-only · `(limit?, triggerId)`

Read delivery status, rejection details, recorded payloads, bound values. Headers and source secrets are never returned.

### `create_trigger`

**CrossStreamAndAutomation** · `(definition, source)`

Create a trigger with its first source. All conditions must match; collection additions require current and previous arrays. Create HTTP and link sources in the app to set their secrets.

### `edit_trigger`

**CrossStreamAndAutomation** · `(definition, triggerId)`

Replace the trigger definition (name, conditions and bindings). Refuses changes that remove variables used by active definitions.

### `delete_trigger`

**CrossStreamAndAutomation** · destructive · `(triggerId)`

Delete an unused trigger and its sources; delivery history stays. Refused while an unarchived workflow uses it.

### `save_trigger_source`

**CrossStreamAndAutomation** · `(source, sourceId?, triggerId)`

Add a source (omit sourceId) or replace its configuration. Source kind cannot change. Edits keep the existing secret. Add HTTP and link sources in the app.

### `enable_trigger_source`

**CrossStreamAndAutomation** · `(sourceId)`

Resume delivery/polling; GitHub polling starts from now.

### `pause_trigger_source`

**CrossStreamAndAutomation** · `(sourceId)`

Stop delivery/polling. Incoming deliveries are rejected.

### `delete_trigger_source`

**CrossStreamAndAutomation** · destructive · `(sourceId)`

Delete a source; history stays. Refuses removing variables used by a workflow.

## [History](../crates/core/src/external_actions/history.json)

### `list_stream_sessions`

**Ordinary** · read-only · `(limit?, streamId?)`

List a stream's agent sessions, newest first, with state, model, turn and command counts, changed files and the last agent message. Scoped to this session's stream tree by default (any stream when cross-stream MCP access is enabled in Settings → Agents); defaults to this session's stream. Use read_session for a transcript.

### `read_session`

**Ordinary** · read-only · `(limit?, offset?, sessionId)`

Read a session's transcript: its brief, turns, task result, transcript items (oldest first), pending and recent approvals (so coordinators can report what awaits a person without resolving approvals themselves), and queued messages. Pages items with offset and limit; nextOffset is null on the last page. Strings over 4000 characters are cut (command output keeps its end) and the item is marked clipped. Reading never marks output as read.

## [Reviews](../crates/core/src/external_actions/reviews.json)

### `read_review_diff`

**ActiveReview** · read-only · `(comparison?, path?)`

Read changes in this session's active review snapshot, including untracked files. Omit path to list changed files, then pass a repository-relative path for its unified patch. Compare with the branch base for Code tab line numbers or with the previous pinned review to see what changed since then.

### `list_review_comments`

**Session** · read-only · `(streamId?)`

Read all local comments on a stream, including authors, severity, status, replies, and resolution history. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream MCP access is enabled). Read before reviewing to avoid duplicate findings.

### `list_reviews`

**Session** · read-only · `(streamId?)`

Inspect review rounds on a stream: local code review rounds (with status, pinned Git tree snapshots, head SHAs, previousReviewId chains, reviewed files, finding counts, and verified comments), posted GitHub agent reviews, pull request review sessions, and open/resolved comment counts. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream MCP access is enabled).

### `start_local_review`

**Ordinary** · `(approvalLevel?, effort?, model?, provider?, streamId?)`

Start a local code review (or re-review if an earlier non-cleared review exists) on a stream in this session's stream tree. Pins a Git tree snapshot and preserves earlier findings, pinned snapshots, and resolution history; re-reviews automatically link previousReviewId and ask the reviewer to verify earlier findings. Explicit Full access requests are refused.

### `re_review_pull_request`

**Ordinary** · open world · `(sessionId)`

Initiate a pull request re-review on an existing idle pull request review session in this session's stream tree. Refreshes the pull request from GitHub, pulls the latest branch commits into its worktree, verifies HEAD matches the pull request, and sends a re-review turn preserving earlier findings and conversation history.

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

Read a stream's current context doc: its Markdown, docs and section headings, revision, and unreviewed edits. Not a repository file; read before editing. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream MCP access is enabled).

### `edit_context`

**Session** · `(baseRevision, doc?, newText?, oldText?, reason, replace?, section?)`

Edit this stream's context doc (never write it to a repository file). Name a section heading to replace its body with `replace` (missing sections are appended), or replace an exact unique `oldText` with `newText`. Pass `baseRevision` from read_context; if stale, nothing changes and the latest text is returned. To embed images, use add_context_image first.

### `add_context_image`

**Session** · `(path)`

Add an image (PNG, JPEG, GIF or WebP, max 20 MB, not a symlink) to this stream's context and return a Markdown line to paste via edit_context. Images inside the stream's own worktree copy directly; images outside require human approval (returns status approval_required).

### `context_history`

**Session** · read-only · `(limit?, streamId?)`

Recent versions of a stream's context doc, newest first: who wrote each, why, and the sections it changed. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream MCP access is enabled).

### `list_context_comments`

**Session** · read-only · `(includeResolved?, streamId?)`

List comment threads on a stream's context doc, oldest first (with parentId for threaded replies and author markers). Resolved threads are omitted unless includeResolved is true. Defaults to this session's stream; ordinary sessions can pass streamId for streams in their stream tree (or any stream when cross-stream MCP access is enabled).

### `add_context_comment`

**Session** · `(body, quote?, replyTo?, section?)`

Post a comment or reply on this stream's context doc. Pass replyTo to answer a specific comment (reopens resolved threads); otherwise starts a new thread, optionally anchored to a section heading and quote. Use edit_context to change the doc itself.

### `edit_context_comment`

**Session** · `(base, body, commentId)`

Edit the full body of one of your own context comments (author "you" in list_context_comments). Pass its current body as base to avoid overwriting concurrent edits.

### `react_to_context_comment`

**Session** · `(commentId, emoji, remove?)`

React to a comment on the context doc with one of 👍 👎 👀 ✅ 🎉: for example 👀 when you've seen a request and are on it, ✅ when it's done. Set remove to take your reaction back.

### `resolve_context_thread`

**Session** · `(reopen?, threadId)`

Resolve a comment thread on the context doc once its question is answered or its request is done; it folds away in the Context tab. Set reopen to open it again.
