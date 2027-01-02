# MergeTray MCP for contributors

The [tool catalog](MCP-TOOLS.md) lists every MergeTray tool, its visibility
scope, top-level arguments and enabled annotation hints. Follow a group heading
to the JSON for types, nested definitions, limits and defaults. The signatures
summarize named arguments. Clients send a JSON object.

## From provider launch to tool result

1. [Runtime](../crates/core/src/runtime.rs) starts a Unix control socket beside
   the database and shuts it down with the engine. The listener checks that
   the peer runs as the same OS user. The socket also handles
   separate CLI link requests. MCP uses the session-authenticated path.
2. On provider setup, [Core::control_server](../crates/core/src/external_actions.rs)
   replaces any prior token for that session. It skips observation sessions and
   hosts without `AgentSignals`. The in-memory entry binds the token to the
   session, provider, process generation and launch scope.
3. [AgentSignals](../crates/core/src/signals.rs) supplies the forwarder with the
   `mcp` argument, `MERGETRAY_CONTROL_SOCKET` and `MERGETRAY_CONTROL_TOKEN_FILE`.
   The temporary file is private (0600) in a per-socket directory (0700).
   Codex receives thread config, Claude Code receives MCP config, Pi loads it
   through its extension and Antigravity receives an ACP server entry.
4. `forward_mcp_from_env` reads the token once and handles newline-delimited
   JSON-RPC over stdio. It answers `initialize` (2025-06-18) and `ping` locally,
   ignores notifications and forwards `tools/list` and `tools/call` to the core.
   The socket accepts up to 32 concurrent general requests. Tool requests
   including the envelope are limited to 64 KiB, with a 60-second I/O timeout.
   Long-poll `wait_for_events` calls release their general socket permit before
   blocking and use a separate bounded wait pool (up to 16 concurrent waits, 2
   per session, max 30 seconds per call) woken by SQLite commit hooks on
   `events` and on shutdown so they never busy-poll or starve normal requests.
   `watch_events` holds nothing open: it saves a watch and the runner later
   queues one message that wakes the idle session (see
   [event watches](STATE-AND-EVENTS.md#event-watches-wake-idle-sessions)).
   It's the normal way to coordinate: chat and planning briefs and Dingus's
   operating rules say to use it instead of chaining waits. Build steps, reviews
   and other tasks aren't told to, since a workflow step can't watch.
5. Listing uses live scope when a session row exists. Codex can list during
   startup before that row exists, so listing falls back to launch scope.
   Calls always require a recorded, unended session. `control_call` derives the
   stream and current scope from the session, validates the tool and arguments,
   then routes by group. Omitted or null arguments become `{}`.
6. A successful call returns JSON serialized into a text content item.
   Call failures set `isError` with a message. Listing failures use JSON-RPC
   error `-32000`. A timeout alone cannot tell you whether a write committed.
7. Session revocation removes its token and child counters. Process cleanup
   revokes tokens by provider and generation. Dropping the token entry removes
   its file. A bridge holding an old token must be replaced.

## Visibility and authorization

[Catalog::list and validate](../crates/core/src/external_actions/catalog.rs)
use the same scope predicate. A direct call outside scope returns “Unknown
MergeTray tool.” Capabilities can overlap, so a preview setup session can
also have ordinary tools.

| Catalog scope | When it applies |
| --- | --- |
| Session | Every session with the bridge, including worktree-only sessions. Read-only context and review tools (`read_context`, `context_history`, `list_context_comments`, `list_review_comments`, `list_reviews`) accept an optional `streamId`: worktree-only sessions can read only their own stream, while ordinary sessions can read their stream tree (or any stream when `allow_cross_stream_reads_mcp` is on). |
| Ordinary | Ordinary execution policy. Covers stream discovery and inspection, pending approval inspection, Git/worktree and pull request facts, pull request sync (`list_streams`, `get_stream`, `get_stream_git_status`, `get_pull_request`, `refresh_pull_request`, `list_pending_approvals`), session history and full-text history search (`list_stream_sessions`, `read_session`, `search_history`), event feed and waits (`list_events`, `wait_for_events`), its own one-shot event watch (`watch_events`, `list_event_watches`, `cancel_event_watch`), session/stream orchestration (including `steer_session` and `mark_stream_read`), and initiating local/PR reviews (`start_local_review`, `re_review_pull_request`). Reads, `list_pending_approvals`, and `refresh_pull_request` cover the caller's stream tree by default (expanding to any stream when `allow_cross_stream_reads_mcp` is on or from the Oracle); session/stream orchestration, cross-stream context writes, and review initiation cover the caller's stream tree by default (expanding to any stream when `allow_cross_stream_orchestration_mcp` is on or from the Oracle). |
| CrossStreamOrchestration | Ordinary policy plus cross-stream orchestration MCP access (`allow_cross_stream_orchestration_mcp`) in Settings → Agents. Gates top-level stream creation (`create_stream`). |
| WorkflowInspect | Ordinary policy plus either running workflows (`allow_workflow_runs_mcp`) or workflow configuration (`allow_workflow_configuration_mcp`) in Settings → Agents. Covers read-only workflow, shared node, and run inspection (`list_workflows`, `list_stream_workflows`, `get_workflow`, `list_shared_nodes`, `get_shared_node`, `list_workflow_runs`, `get_workflow_run`). |
| WorkflowRuns | Ordinary policy plus running workflows (`allow_workflow_runs_mcp`) in Settings → Agents. Covers starting enabled routines and stream workflows (`run_workflow`, `start_stream_workflow`), retrying runs (`retry_workflow_run`), and cancelling or stopping runs (`cancel_workflow_run`). |
| WorkflowConfiguration | Ordinary policy plus workflow and trigger configuration (`allow_workflow_configuration_mcp`) in Settings → Agents. Covers `list_workflow_targets`, workflow authoring/lifecycle edits, shared node management (`create_shared_node`, `edit_shared_node`, `archive_shared_node`, `link_workflow_step_to_shared_node`), and all trigger tools. |
| PreviewSetup | The session registered for repository preview setup. |
| ActiveReview | The session carries a `LocalReview` task. Listing and updating existing comments and listing review rounds remain session tools. |
| WorkflowMemory | An ordinary session associated with a memory-enabled run or eligible follow-up. Saving requires a running task or active follow-up in the same session. |
| WindowNavigation | Oracle sessions only (`McpPermissions.window_navigation`, never a setting). Covers `open_stream` and `open_view`, which show a place in the person's window through `Core::open_target`, the opener `mergetray://` links use. They validate the target (a missing stream, session or workflow, a session from another stream, or the Oracle's own stream is an error), never dispatch, and fail when no window is attached. |

Read handlers enforce their own target boundaries. For example,
[history](../crates/core/src/external_actions/history.rs) checks the transcript's
stream before reading, surfaces pending/recent approvals and queued messages
so coordinators can report what awaits a person, and leaves read markers alone;
`search_history` queries SQLite FTS5 across non-Oracle stream context docs and
session transcripts within the caller's stream tree (or all non-Oracle streams
when `allow_cross_stream_reads_mcp` is on), and includes past Oracle chats only
for Oracle callers (refusing `scope: "chats"` and Oracle `streamId` targets for
ordinary sessions);
`resolve_read_stream` gates stream details, Git/PR facts, context reads, and
review reads; `list_streams` and `list_workflow_targets` filter streams to the
caller's stream tree unless `allow_cross_stream_reads_mcp` is on; [events](../crates/core/src/external_actions/events.rs)
enforces stream-tree scoping (honoring explicit `scope: "tree"` even with target
filters) and hides `external_event_received` payloads unless workflow
configuration access is on; and `get_workflow` strips webhook `triggeringEvent`
payloads unless workflow configuration access is on. Cross-stream reads
(`allow_cross_stream_reads_mcp`) expand history, stream discovery and inspection,
event reads, workflow run details (including mutation responses), and
`refresh_pull_request`, without widening write targets; standalone `NewStream`
routine runs remain visible whenever workflow inspection is enabled (either
`allow_workflow_runs_mcp` or `allow_workflow_configuration_mcp`).
Cross-stream orchestration (`allow_cross_stream_orchestration_mcp`) expands
session orchestration, stream management, top-level stream creation, context doc
and comment writes (`edit_context`, `add_context_comment`,
`edit_context_comment`, `react_to_context_comment`, `resolve_context_thread`),
review initiation (`start_local_review` and `re_review_pull_request`), and
workflow run control targets outside the caller's stream tree (including
`NewStream` runs started elsewhere once they own an out-of-tree stream), while
direct review comment writes stay on the caller's own stream. Sessions belonging
to the hidden singleton Oracle system stream (`StreamOrigin::Oracle`) receive
full cross-stream reads, cross-stream orchestration, workflow runs, workflow
configuration, and window navigation scopes automatically without loosening global toggles for regular
coding sessions; the Oracle stream itself cannot be targeted by other agents.

Writes go through `Core::dispatch` as `Actor::Agent { session_id }`.
[Action policy](../crates/core/src/policy.rs) checks execution policy, actor
and target. The action log records dispatched requests, including denials.
Schema and scope failures before dispatch never reach that log. The read-only,
destructive and open-world hints describe tools to clients and grant no rights.

- Worktree-only sessions can submit review changes, edit context, add images
  and add or edit context comments. Dispatch refuses other writes, including
  reactions, thread resolution and `resolve_stream`, even when listed.
- `simulator_screenshot` and `simulator_input` act on the caller's own stream's
  iOS Simulator: the server given by `serverId`, or else the first whose output
  named one (`MERGETRAY_PREVIEW_SIMULATOR=<udid>`). The screenshot is a read: a
  tool result's `mcpImage` (`data`, `mimeType`) becomes MCP image content in the
  [bridge](../crates/core/src/external_actions.rs), followed by the rest as text,
  including the screen size in points. Input dispatches `Action::SimulatorInput`
  (agents may target only their own stream), which runs AXe; the action log keeps
  typed text as its length only.
- `restart_preview` dispatches `Action::RestartPreview` on the caller's own
  stream (agents may target only their own stream; automation may too), which
  stops and starts again the servers it runs, or the one given by `serverId`.
  It then waits for each to print its address and returns `servers`
  (`serverId`, `name`, `state`, `url` or `simulator`), `restarted`, and
  `pending`. The wait ends about 45 seconds after the call, inside the bridge's
  60-second socket timeout and agents' own tool-call limits, with `pending:
  true` while a server still starts. A call while a targeted server is still
  starting (from a terminal started in the last ten minutes) doesn't dispatch
  another restart; it only waits (`restarted: false`), so a retry doesn't
  restart again. Each server restarts on its own: one whose teardown fails
  keeps needing cleanup while the rest start again, and the first failure is
  returned. A server removed from the repository can't start again: naming it
  is refused before anything stops, and restarting every server leaves it
  running. Agents writing a
  design system use it to check new routes instead of starting their own dev
  server; the workflow runner also restarts the stream's servers once such a
  session stops working.
- `resolve_stream` requests Done on the caller's stream. The caller's own
  pending input and required open children can block it. Closing stops the
  stream's other sessions, workflow runs, previews and terminals
  (`Core::stop_stream_processes`), but leaves the caller's session, and a
  workflow run whose current step is the one closing the stream, running. `set_stream_attention` exposes active/reopen,
  snooze, done, and cancel/archive on any stream in scope with the same
  completion checks. Any close that finishes an Issue (no open work left, at
  least one Delivery under it resolved, no session in it working or waiting)
  is followed by an `Actor::Automation` Done on the Issue
  (`lifecycle::auto_close_issue_parent`); the caller's own working session in
  the Issue blocks that.
- Stream creation (`create_child_stream`, `create_stream`) is capped at 25 per
  turn across both child and top-level streams. Child creation can select any
  registered repository from `list_repositories` (inheriting the parent's
  repository when omitted) and is limited to the caller's subtree unless
  `allow_cross_stream_orchestration_mcp` is enabled. Top-level stream creation
  requires `allow_cross_stream_orchestration_mcp`. Starting work is a second
  action; an explicit Full access request is refused, and callers should check
  `startError` before retrying because the stream can already exist.
- Session orchestration (`start_session`, `send_follow_up`,
  `queue_session_message`, `steer_session`, `cancel_queued_message`,
  `retry_session`, `interrupt_session`, `end_session`) is scoped to the caller's
  stream tree by default (expanding to any stream when
  `allow_cross_stream_orchestration_mcp` is enabled or from the Oracle). A
  session cannot target itself, start a second session in its own stream,
  control observation sessions, resolve approvals or answer questions, or
  request Full access explicitly.
- Stream metadata and organization (`rename_stream`, `set_stream_note`,
  `set_stream_work_type`, `set_stream_kind`, `set_stream_involvement`, `attach_issue`,
  `unlink_issue`, `move_stream`, `set_stream_parent`, `set_stream_attention`,
  `mark_stream_read`, `discard_stream`) route through core actions with the same
  subtree-by-default scoping. Reparenting to top-level requires
  `allow_cross_stream_orchestration_mcp`, a session cannot discard its own
  stream, and `Action::EditStream { intent: Some(_) }` remains human-only so
  context edits stay on `edit_context`. `set_stream_kind` refuses Delivery →
  Issue once the stream has commits ahead of its base, uncommitted changes
  or a pull request, or while a workflow step or non-Plan session is working;
  `get_stream` and `list_streams` report `kind` beside the free-text
  `workType` label. An Issue stream never builds: `start_building` (and
  `StartStreamWork`/`StartIssueWork` from any actor) is refused with "Issue
  streams plan; create a Delivery sub-stream to build", and a chat or Plan session's
  brief tells it to plan and use `create_child_stream` instead. A new stream
  is an Issue unless it comes from a linked GitHub issue or sits under an
  Issue; `create_stream`/`create_child_stream` create a Delivery stream unless
  given `kind: "issue"`, so `start_session` can build it later, and refuse
  `startWork` with `kind: "issue"`. Linking an issue (`attach_issue`) or
  attaching a pull request turns an Issue stream into a Delivery.
- Workflow runs via MCP require `allow_workflow_runs_mcp`. Agents can start
  only enabled/approved routines and stream workflows, cannot start, retry, or
  cancel workflows that use Full access, and cannot answer human review gates
  (`Action::AnswerWorkflowReview` stays human-only). Targeting an existing
  stream outside the caller's stream tree also requires
  `allow_cross_stream_orchestration_mcp`.
- `start_local_review` and `re_review_pull_request` are limited to ordinary
  sessions and scoped to the caller's stream tree by default (expanding to any
  stream when `allow_cross_stream_orchestration_mcp` is enabled).
  `start_local_review` refuses explicit Full access requests and links
  re-reviews to the previous non-cleared review so pinned snapshots, earlier
  findings, and resolution history are preserved. `refresh_pull_request` is
  limited to ordinary sessions and follows the stream-tree or cross-stream read
  boundary (`allow_cross_stream_reads_mcp`).

## Human decisions

A result with `status: "approval_required"` and an `approvalId` means the
change is pending. A person resolves the individual request in MergeTray.
Provider permission to invoke a tool cannot approve the proposed change.

- [Workflow changes](../crates/core/src/workflows/person.rs) require approval
  to enable or resume a workflow, edit an enabled workflow, edit any workflow
  that uses Full access (before or after the change), edit a shared node used
  by an enabled or Full-access workflow, archive a stream workflow, or change
  what starts an enabled workflow. That last case covers
  editing its trigger and adding, editing or resuming a trigger source.
  Saving preview setup (a list of named servers, a single command, or an
  unavailable reason) uses the same path; the card shows the servers before
  and after. The handler turns `WorkflowApprovalRequired` into a
  proposal during an active turn, including a plain-language summary of what
  changes and whether Full access applies. Acceptance checks the saved prior
  state (including whether Full access applied when the request was created)
  and applies the action as a human. If stale, decline and request a fresh
  proposal. Saving setup does not start any server.
- [Context images](../crates/core/src/context_images.rs) inside the session's
  own worktree can copy directly (including into another stream in scope via
  `streamId`, preserving per-stream image storage). An outside image is opened
  before asking, so a missing file, symlink or file over 20 MB is refused with
  no approval. A path that differs from a file only in look-alike spaces
  (U+202F, U+00A0, U+2007, as in macOS screenshot names) resolves to that file.
  After approval call `add_context_image` again with the same path (and
  `streamId`, when targeting another stream) to collect the Markdown link, and
  insert it with `edit_context`. While the request is pending, the call returns
  the same `approvalId`. If the copy failed on Approve, the request is resolved
  and the next call returns that error once; a decline returns
  `status: "declined"` once. After that, calling again asks again. The Oracle's
  image requests are listed by `list_pending_approvals` under the target
  stream; its other approvals stay hidden.
- Some operations are refused outright. Agents cannot change workflow kind,
  or start, retry, or cancel a workflow that uses Full access. Create HTTP and
  link source secrets in the app. MCP reads omit stored secrets.

## Add or change a tool

1. Start with a failing test in [core tests](../crates/core/tests/core/).
   Use `external_actions.rs` for startup listing, live scope changes, direct
   calls and action history. See `automation_configuration.rs` for approval
   decisions and `default_workflow_review.rs` for task-specific tools.
   Exercise a valid call, invalid arguments and a caller outside the intended
   boundary. Check that a pending change stays unapplied until acceptance.
2. Add the descriptor to the matching [group JSON](../crates/core/src/external_actions/).
   Include all three annotation flags and a closed object input schema.
   `Catalog::load` attaches reachable local `$defs` and compiles validators.
   Check `session_tool_scope` explicitly. Outside configuration and history,
   unmatched names default to Session.
3. Extend the group's tagged request enum and handler. Session tools live in
   `external_actions.rs`. Keep snake_case names and camelCase arguments in
   sync with Serde. Scope reads to the authenticated caller. For writes,
   follow [state ownership](STATE-AND-EVENTS.md), including action, outcome,
   policy and any human decision. Check provider filters if exposure changes.
4. Regenerate the catalog and review its diff. The normal unit test
   `catalog_is_current` checks the rendered output without writing files.

From the repository root, run the generator and focused checks before
committing. CI runs the full gate (`./scripts/check.sh`) on the pull request.

```sh
cargo test -p mergetray-core --lib regenerate_mcp_catalog -- --ignored
cargo test -p mergetray-core --lib external_actions
cargo test -p mergetray-core --test core -- external_actions:: automation_configuration:: session_mcp setting_up_the_preview \
  workflow_memory_uses_the_session_bridge workflow_review_preserves_findings
```
