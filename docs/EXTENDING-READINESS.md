# Adding events, readiness rules, and action buttons

Read [STATE-AND-EVENTS.md](STATE-AND-EVENTS.md) for ownership and transaction boundaries before changing behavior. Current records are authoritative. Events record meaningful changes; readiness is computed from facts, not replayed from events.

## Follow the three paths

| Question | Code path |
| --- | --- |
| What changed? | `events::EventPayload`, written with the corresponding state update by an action or observation handler |
| What needs attention now? | `queries::ReadinessInputs` assembles `readiness::Facts`; `readiness::candidates` produces one candidate list with suppressed items marked; `readiness::winner` picks the stream's recommendation and `status::project` derives inbox group and pending actions from the same list; `queries::apply_rollup` counts active descendants separately |
| What does its button do? | Attached workflow Flow steps and matching `StateActionRule`s project into `AttachedWorkflowView.actions` (`workflows/attached_view.rs`); `lead_with_next_step` puts the button for the winning needs-you rule first; `StreamHeaderActions.tsx` shows the top 1–2 plus overflow and `AttachedWorkflow.tsx` shows the workflow's own; ambient Git/GitHub controls live in `StreamGitMenu.tsx` and Code/PR tabs |

A recommendation has a category, stable rule ID, next-action label, target, and buttons. Several conditions can match at once. Preserve category urgency, rule precedence, attention overrides, and suppression of legacy PR needs-you recommendations while an agent works. Independent status retains those pending actions and associates handling only with a matching task. Starting/working execution takes group precedence over Needs you; do not duplicate this classification in the interface. Parent recommendations can target a descendant; do not retarget their actions to the parent.

## Add an event

1. Extend `EventPayload` and its `kind()` mapping in `crates/core/src/events.rs`. Keep serialized tags stable and field names camelCase. Retain compatibility with stored history.
2. Record it in the same SQLite transaction as the meaningful state change. Requested changes belong in actions; external observations belong in their core runtime/store paths. Link the action ID only when an action caused the event.
3. Decide which consumers need it. Check `snooze::LAST_WAKE` for activity-based snooze wake-up, `metrics.rs` for metrics, and `workflows/runs.rs` and `workflows/runner.rs` for event admission and delivery. A new event does not automatically become a trigger or wake a snoozed stream. To make it a trigger, follow `PullRequestMerged` and `MergeQueueRejected`: add a `WorkflowTriggerSource` variant in `workflows/mod.rs`, match its events in the `MATCHING_TRIGGER` SQL in `workflows/runs.rs` (shared by `observe_events`, `due` and `pending_events`), and supply its run variables through `event_variables`, which `admit` in `workflows/runs.rs` calls, with the matching list in `source_variables` in `workflows/actions.rs`. The compiler then points to the remaining exhaustive matches, such as validation in `workflows/validate.rs`.
4. Verify the state write and event together, including failure behavior when relevant. Do not emit events for every token or terminal byte.

PR observations use `PullRequestChange` and `pulls::diff` to describe changes between snapshots. Add a typed change there when the distinction matters to consumers rather than inferring it from display text.

Durable events are returned in stream detail. The stream Activity tab renders action records, issue comments, and durable events. Events linked to a displayed successful action share its row (PR changes retain their summary); events from failed or unfetched actions remain visible. Action history describes requests, including failures; observed changes can have no action record. If a new event should be visible to the person, explicitly choose and implement its presentation.

## Extend the unified readiness and status engine

`StreamSummary.readiness` and `StreamSummary.status` derive from the same `readiness::candidates` list. Add new rules in `readiness::candidates` (marking items suppressed while an agent or workflow step is working, except approvals, agent questions, workflow questions, and broken worktrees). A rule in the Waiting category also chooses what it waits on in `RuleId::waiting_on` (an exhaustive match; a debug assertion in `regroup` fails any test where a Waiting rule maps to `None`), which becomes `status.waitingOn` and the Inbox's Waiting sub-heading. Snoozed and Archived streams win over everything in the header, and archived streams stay out of the inbox. No rule reads unread state: a candidate must be a next step that clears when the person acts or its condition resolves (`RuleId::UnreadUpdates` is retired and never emitted). `status::project` retains suppressed candidates in `pending_actions` so automatic workflow rules see them, and derives `status.group` from the unified winner's category. Notifications (`notifications.rs`) fire only when a stream has a new reason to be in the inbox's Needs you group.

Keep own status separate from descendant aggregation. Descendant counts count source streams once per signal; unread, actionable, working and waiting can overlap. Add behavior coverage at the owning boundary before implementation, regenerate bindings, and update the browser approximation. Read acknowledgements and lifecycle writes belong to their actions, not this read-only projection. `status.completion` reports the same blockers the closing action enforces (`status::completion_blockers`); add a new completion condition there so both agree. The legacy `pr_merged` suggestion stays quiet while required sub-streams are open.

## Add a readiness decision

1. Identify the authoritative current records. Extend `ReadinessInputs`, `Facts`, or `SessionFact` only for information the new rule needs. Queries may read observations and compute effective attention or environment health; they must not write state or call a model to decide readiness.
2. Add a stable `RuleId` and a rule in `readiness.rs`, with a plain next-action label and typed target. Define its precedence against competing rules. Keep the existing evaluator as the source of truth; do not duplicate conditions in React or infer readiness from event names.
3. For agent work, attach the rule to a stream workflow (`StateActionRule` or Flow step in an attached workflow, or a standalone workflow with `PersonStarted { rule }` and `TriggerStream` as its target). Put the agent step's instructions inline on the node (optionally linked to a shared node in `shared_nodes`) and choose its agent and session continuation; do not create new `task_definitions` entries. Seed shipped defaults through an append-only migration. Keep non-agent buttons in `calls_to_action` or its target-specific helper. A rule that needs the person always has a header button: when the workflow has no action for it, `readiness::step_buttons` uses readiness's own, and otherwise the place `where_to_do_it` names. That match lists every rule, so a new one doesn't compile until you choose its place; if readiness offers the step itself, build it in `rule_steps`: the primary step counts as doing it, and any other that does sets `does_step`. Add the rule to the button tests. Every state-changing button carries one dispatchable `Action`.
4. Test the rule's meaningful boundaries and one competing condition that establishes precedence. Check working-session suppression, snoozed/done streams, and descendant targeting when applicable. Avoid duplicating every combination.

## Define what a click does

`CallToAction::RunAction` carries the core operation. `NextMove.tsx` dispatches it as the human, with presentation choices such as provider. Navigation variants open a session, automation, GitHub page, or review picker. Keep domain decisions in the core.

Agent instructions belong directly to their workflow node. Editing a node affects later runs while admitted runs retain their snapshots. Agent selection and session reuse are visible on the canvas. A null agent uses the person's remembered choice, captured by `StartWorkflowInStream` in the admitted run; an explicit agent overrides it.

`WorkflowTriggerSource::PersonStarted { rule }` means a person starts the workflow when a readiness rule holds. It never admits automatic work. `StartWorkflowInStream` checks the workflow state, repository scope, and current rule, then queues a manual run with the selected stream. The ordinary workflow runner executes the admitted graph in that stream. A person-started step with a missing or null `continueSession` follows the repository's **Task sessions** preference for its Handles purpose. `false` forces a fresh session; `true` opts into compatible reuse. Reuse searches the stream's sessions for the chosen provider, execution policy, environment, and task compatibility, skipping terminal and ended sessions, then starts fresh if none match. Automatic `true` continuation still requires the latest session and retains its existing rules, except local re-review, which targets its earlier reviewer. PR review tasks retain their worktree/head validation.

The initial schema ([0001_initial.sql](../crates/core/src/db/migrations/0001_initial.sql)) seeds the default attached stream workflows (`Manual`, `Semi-automatic`, and `Teammate PR`), their approved revisions in `workflow_approvals`, and their shared nodes in `shared_nodes` (with inline instructions and `taskDefinitionId: null`), while keeping legacy `task_definitions` rows for compatibility with older workflows.

Person-started runs serialize within their stream and can run concurrently in different streams, subject to the shared runner capacity. Their failures do not auto-pause the workflow. Automatic runs retain per-workflow serialization and their configured failure policy.

Seeded stream workflows default to keeping enabled on failure, disabling shared workflow memory, and following the launcher-agent default (`provider: null`). Other workflows keep memory enabled by default. Disabling memory omits the footer and saved notes from prompts and rejects new notes; saved notes remain available if memory is enabled later.

Workflows → the workflow canvas is where a person edits a workflow's nodes, state actions, or readiness rule, or archives it. Stream buttons link to that canvas. Pausing or archiving removes the workflow's buttons without changing readiness or non-agent controls. A person can create another workflow with the same `PersonStarted` rule; each enabled workflow gets its own button.

Supplemental rules cover local review before a PR exists, review of an open PR, re-review after a local PR review, and updates of an open PR without merge conflicts. Their availability comes from current records in core queries, shared by projection and admission. Keep these checks out of React. Non-agent actions such as opening GitHub, requesting review, or opening a session continue through their existing path.

Read-result navigation opens the conversation; it does not dispatch the legacy implicit-latest review action. Read controls use `SetSourcesRead` with exact `ReadSource` identities from core queries. Preserve this captured-set contract when adding list controls. Reading is separate from automation acceptance and must not resolve unrelated requests.

## Finish the change

Regenerate and commit bindings exactly as emitted when Rust boundary types change. Update the browser mock when the preview needs the new behavior; Rust tests remain authoritative. Walk user-facing changes with `pnpm dev:web` and browser automation. Mocks verify presentation; Rust tests with disposable data and fake providers verify core behavior. Report any unverified native-only behavior. Run the tests relevant to your change before committing; CI runs `./scripts/check.sh` on the PR.

For automatic PR conditions, extend `readiness::PR_CONDITIONS` and the shared PR rules, condition versioning/admission in `workflows/conditions.rs` and `workflows/actions.rs`, and the editor labels together. Conditions must preserve ownership, review-target, attention, busy-stream and environment guards. Define which new facts rearm work; fetch times and unrelated activity must not generate fresh runs. Test admission/revalidation and durable no-repeat behavior at the core action boundary. Templates have no execution path of their own.

Targeted review re-requests use the typed `ViewerReviewRequested` PR change, so requests for other reviewers cannot rearm the viewer’s automation. Outstanding review submission times come from GitHub’s latest reviews and distinguish new reviews on the same head. Preserve both when changing PR normalization.

Stream detail renders every `status.pendingActions` item using the existing `NextMove` call-to-action controls. The core-selected readiness card remains visible even when pending or unread items coexist. Each pending item carries its core category, target, responsible party, and `handledBy` session. A handling-session link supplements its controls. The detail query omits a manual PR-review operation when a pending item already carries the same typed review task. Descendant navigation carries its source stream and session rather than acting on the parent. Exact unread output and PR-update navigation uses `ReadSource`, independently of pending actions. `readiness.explanation` remains available under Why this status.

`status.involvement` is the core's Yours/Team dimension. Inbox groups and human
attention counts apply only to Yours. Keep Team unread sources for reference
rows, but exclude them from attention aggregation, including through a parent.
PR delivery and stack rollups still include Team. New involvement signals
belong in `status::involvement`, with durable engagement facts saved by the
observer or action that records them. `SetInvolvement` stores an explicit
override; `None` restores automatic classification. Direct mentions are a
`ViewerMentioned` PR change and a meaningful unread source. GitHub team review
requests are displayed but do not count as requests from the viewer.

Prompts, rendering settings, permissions, and schemas live inline on workflow nodes. New saves do not create separate task-library entries; the desktop edits instructions in place and has no task library.

The `local_comments_open` rule counts open local threads from humans and agents,
including outdated findings. Its saved workflows are also available in the Code
tab's comment selection dialog. `StartWorkflowInStream.commentIds` captures an
exact selection; omitted or empty means all currently open comments. Admission
and launch reject comments that are closed, missing or belong to another stream.
The `address_comments` purpose adds current thread context to the saved prompt,
retains a review-history attempt and uses normal compatible coding-session reuse.
A later `local_review` run appends the previous review's pinned tree, outcome and
existing threads to the saved instructions. It records `previousReviewId` even
when session compatibility or an explicit fresh-session choice requires a new
conversation. With continuation enabled (the default on seeded task nodes), it targets that earlier reviewer, never a newer coding session.

Re-review uses `update_review_comment` with an explanation to verify each earlier
thread: resolved, open for a remaining issue, or won't fix. The round retains
reported verification IDs, new findings, inspected files and session/turn
attribution. `report_review_coverage` refuses completion until all surviving earlier
threads have reported verification. Completion still requires the turn to
succeed. Exact duplicate findings are refused; suggestions and nits must target
lines changed between the earlier and current starting snapshots. Blocking
findings can identify missed bugs on unchanged code. Old-side line coordinates
come from the Code tab's branch base. These checks read only the finding's file
and never alter the person's index.

PR creation checks current Git state only for the stream being viewed, outside
of the database lock. `local_change_rules` supplies both legacy readiness and
independent pending actions. The latest local review must have completed and
its pinned tree must match the current code, uncommitted files included, to
recommend Create PR. A
newer failed or incomplete review supersedes an earlier success. Open comments
still take precedence. Lists remain subprocess-free and make no claim that a
stored review covers current local code. Desktop `stream_detail` refreshes also
stay subprocess-free by projecting the core's cached local-git observations
against live database state; `inspect_environment` refreshes those observations
on focus, every 15 seconds while focused, after actions, and when active agent
work settles, notifying only the affected stream when local git facts change.
Create PR remains an explicit human choice
in the Pull Request tab; its action validates the checkout again before pushing.

Next Up is the stream header's view of the winning rule. `readiness::next_steps`
turns it into `NextStep`s: a call to action, whether it is the one primary step, and
why it is unavailable when it is shown disabled. `PendingAction.actions` keep the
plain per-rule buttons from `calls_to_action`. Before a pull request: Build it
(disabled until the stream has context), then the agent review loop (Agent review,
Address comments (n), Re-review) beside Commit and Create PR, then Create PR. With
your pull request open: Ready for review on a draft; otherwise the rule's agent
button, Request review, and Merge, which stays visible and says why GitHub won't
merge yet. While a person or team is still asked to review, it waits on them
(`review_requested_from_a_person`): earlier approvals, the agent's approval and
GitHub's eligibility don't make Merge primary, put the stream in Needs you, or
mark it Ready to merge.
The first agent review waits for checks and is not primary; a re-review
of pushed fixes is. After a push MergeTray made, if the replaced head had checks,
`waiting_for_checks` holds the first review (as `pr_checks_pending`, "Waiting for
checks to start") until GitHub reports the new head's checks or
`CHECKS_START_LIMIT_MILLIS` passes. Pull request waits, `pr_merged`, and `pr_closed` suppress
`session_finished` in the header and inbox. The answer stays in `pending_actions`
for workflows. A finished local pull-request review (`agent_review_finished`)
keeps its own priority only while that review session is the stream's most
recently active session, the reviewed pull request is still open, and the pull
request hasn't moved past review (human review in progress—unless a teammate's
PR still requests or needs your re-review—or auto-merge / merge queue on your
own PR).
Agent buttons still come from workflows: the seeded attached
workflows define `StateActionRule`s (such as `pr_agent_review_needed`,
`pr_agent_re_review_needed` and
teammate PR review/re-review rules) and Flow review/fix loops, and standalone
`PersonStarted` workflows can also attach to readiness rules including
`local_re_review_available` and `pr_agent_re_review_needed`. Workflow admission
for
the re-review rules reads stored reviews, since it runs without Git. Sync posts
an agent review when the pull request's head has the code it reviewed, and a
posted review's retries keep to the head it was posted at.

A new stream starts in Planning. Changing code or talking to agents doesn't end
Planning. Building does, whether someone chooses Build it or builds it themselves,
and so does a pull request. During Planning, Build it appears beside whatever else
is next, unless an agent is working or the worktree is broken. "Continue planning
or build" (`RuleId::Planning`) shows even before a stream has context or a session.
It doesn't show when a session's outcome already suggests opening a pull request or
continuing an interrupted session, when an agent is working, or when something more
urgent is next. Either way, the stream stays in Needs you (`status::Underway`) unless
an agent is working. Streams that are only being planned come last there, and creating
one doesn't send a notification unless an automation made it. `StartStreamWork` always builds, and ends Planning once its
agent starts. `StartPlanning` helps with the plan and doesn't end Planning.
An Issue stream never leaves Planning. Once its planning has started (a title, context
or a session), a finished session doesn't take over with "Review the result": Planning
stays next ("Continue planning or build"), offering only **Build it now**
(`StartDelivery`, which creates a Delivery sub-stream titled "BUILD: " plus the Issue's title, from its
repository and plan and starts building it) as the primary button. While the
newest Delivery sub-stream it started isn't done (`Facts::open_delivery`), the
Issue waits on that build instead: `RuleId::IssueBuilding` ("Waiting on its
build", Waiting) offers **Open build** (`CallToAction::OpenStream`) as the primary
button, and the Issue leaves Needs you. It sits where Planning does, so anything
that needs the person still wins: an approval, a question, an unanswered issue
comment, or a failed session. An agent working in the Issue itself shows Working.
Once the build is done or archived, Planning and **Build it now** come back.
Planning continues in the Issue's sessions. A Delivery stream works the same way: a finished turn leaves Planning
next, and only **Build it** is offered. Planning has started once a stream has a
title, context or a session; before that `RuleId::NoIntent` offers nothing and the
session composer asks for the stream's type. There's no Plan button: the composer
starts planning.

While a stream's latest session is idle with an armed event watch, the stream waits
on that other work: `RuleId::SessionWatching` ("Waiting for other work", Waiting)
replaces "Review the result", Planning and the steps for local changes. An approval, a question or a failed
session still wins.
