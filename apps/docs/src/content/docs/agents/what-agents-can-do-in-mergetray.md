---
title: What agents can do in MergeTray
description: Try prompts for delegating work, catching up across repositories, updating context, reviewing changes, and setting up routines and triggers.
sidebar:
  order: 3
---

Open a stream and [start a session](/docs/agents/start-and-continue-sessions/). Suppose people get signed out after an app update. Here’s how to ask an agent to coordinate the investigation in MergeTray.

## Delegate part of the work

> Create two sub-streams here. Start an agent in the first to reproduce the sign-out after an update. Leave the second, “Check the fix after release”, for me to start later.

Each [sub-stream](/docs/streams/sub-streams/) gets its own brief and sessions, inheriting the parent’s repository by default or targeting any registered repository MergeTray knows about. By default, the agent creates the child without starting work, and can start a session in it later. If the session fails to start, the child still exists. Open **Context → Sub-streams** to find it.

You can specify an agent, model and approval level. The delegating agent can’t explicitly select **Full access**. If it leaves the level unspecified, a child using the same provider inherits the parent session’s approval level, including **Full access**. A different provider uses its own default.

> Check the sub-streams. Which ones need me? Read the reproduction session and summarize what worked. If it’s idle, send a follow-up asking it to add a regression test; if it’s still working, queue that request for the next turn.

When a delegated session is idle, failed, or ended, a coordinating agent can send a follow-up or retry the failed turn. While a delegated session is busy, the coordinator can queue or cancel a follow-up message, or interrupt and end the session. Reading a session surfaces pending approvals, questions, and queued messages so the coordinator can report what awaits you without resolving approvals itself.

Coordinating agents can also manage stream titles, notes, work types, involvement, linked issues, repository placement (before a worktree or PR exists), parent-child organization, and lifecycle states — reopening, snoozing, marking done (with the same completion checks), cancelling/archiving, or discarding empty streams.

## Catch up and coordinate across repositories

> Find the “Refresh expired sessions” stream in our API repository. Read its latest session and compare its findings with the reproduction here. If both tests used an expired login, send a follow-up there or open a new top-level stream to track the server fix.

An agent can see session status, changed files and the last reply, then read the recorded conversation, command output, pending approvals, and queued messages. Long entries can be cut short. Reading a session leaves your unread markers alone.

In **Settings → Agents → Agent MCP access**, **Allow cross-stream reads and workflow configuration** controls how far ordinary sessions can reach.

- **On** (the default) lets an ordinary session read and orchestrate sessions and streams across repositories in MergeTray, create top-level streams, and inspect or configure workflows and triggers. Direct context doc and local review edits still stay scoped to the agent’s own stream.
- **Off** limits session history, session control, and stream management to the current stream and its descendants. Even a sibling stream is outside that scope. Top-level stream creation and workflow/trigger tools are unavailable.

## Keep the brief current

> Read this stream’s context and open comments. Add the confirmed reproduction steps under “Approach”. Reply to the question about expired logins with the evidence and leave it open if we’re still unsure.

Agents can check [context history](/docs/streams/context-docs-and-comments/), edit sections and resolve or reopen threads. Edits save immediately in **Context**. Use **History** to restore earlier wording. An agent can attach a screenshot from its worktree directly. For an image outside it, MergeTray shows you the path and waits for approval.

## Review the fix locally

Before opening a pull request, choose **Agent review** when the stream offers it. During an active review, the agent can inspect a snapshot of the changes and post findings on specific lines in **Code**. Asking for feedback in an ordinary chat won’t start a recorded review.

> Read the local review threads. Check whether the fix now preserves a valid login. Reply with the test evidence and resolve only the findings it addresses.

An agent can follow up on existing threads outside a review. Local replies stay in MergeTray. In a later [review round](/docs/agents/agent-reviews-and-findings/), the reviewer can compare snapshots and revisit earlier findings.

## Set up repeat checks

> Draft a routine for the app repository. Every Monday at 9 am Pacific, check recent changes to sign-in and summarize any gaps in test coverage. Leave it off so I can review it.

A [routine](/docs/workflows/create-a-workflow/) creates a stream for each run. An agent can create its draft and inspect recent runs. To guide work in an existing stream, create a stream workflow under **Automate → Workflows → New workflow**. The agent can edit that workflow once you’ve saved it.

> Check the last deliveries for our release trigger. Why didn’t the latest delivery start a run? Update the conditions to match stable releases only, and pass the version to the task.

Agents can inspect recorded payloads and rejection reasons, configure [trigger conditions](/docs/workflows/choose-triggers-and-conditions/) and set up GitHub polling. Add HTTP and link sources yourself in the app to set their secrets. Agents can’t retrieve stored secrets through MergeTray. [Webhook setup](/docs/integrations/webhook-sources/) also covers connecting the sender.

## Know when MergeTray will ask

- An agent can save draft edits, pause a routine or permanently archive a routine without a separate approval. To activate a stream workflow, review its steps and choose **Turn on** yourself. Stream workflows can’t be paused.
- MergeTray asks before an agent enables or resumes a routine, edits an enabled workflow, changes a trigger used by an enabled workflow or archives a stream workflow. Review the proposed change in the session. Choose **Approve** to apply it or **Decline** to keep the current settings.
- Only a person can edit or enable a workflow that uses **Full access**.

[Automatic steps in a stream](/docs/workflows/run-a-workflow-in-a-stream/) can work on files, local reviews and context. They decline requests for more access. They can’t delegate work, read session history or configure automation, even with the setting on. [Observation-only tasks](/docs/agents/choose-agents-models-and-permissions/) also lack those tools and can’t change MergeTray data.
