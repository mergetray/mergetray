---
title: What agents can do in MergeTray
description: Try prompts for delegating work, catching up across repositories, updating context, reviewing changes, and setting up routines and triggers.
sidebar:
  order: 3
---

Open a stream and [start a session](/docs/agents/start-and-continue-sessions/). Suppose people get signed out after an app update. Here’s how to ask an agent to coordinate the investigation in MergeTray.

## Delegate part of the work

> Create two sub-streams here. Start an agent in the first to reproduce the sign-out after an update. Leave the second, “Check the fix after release”, for me to start later.

Each [sub-stream](/docs/streams/sub-streams/) gets its own brief and sessions in the parent’s repository. By default, the agent creates the child without starting work. If the session fails to start, the child still exists. Open **Context → Sub-streams** to find it.

You can specify an agent, model and approval level. The delegating agent can’t explicitly select **Full access**. If it leaves the level unspecified, a child using the same provider inherits the parent session’s approval level, including **Full access**. A different provider uses its own default.

> Check the sub-streams. Which ones need me? Read the reproduction session, inspect its Git status and pull request checks, and summarize what worked.

An ordinary session can read full stream details (brief, linked sources, workflow progress, environment, sessions, and pull request summary), inspect a stream’s context doc and review comments, check tracked Git/worktree status and pull request facts (checks, review threads, and last-refreshed time), and request a fresh GitHub pull request sync.

## Catch up across repositories

> Find the “Refresh expired sessions” stream in our API repository. Read its latest session, context doc, and pull request status, and compare its findings with the reproduction here. Did both tests use an expired login?

An agent can inspect stream details, context docs, review history, Git/worktree status, pull request checks and review threads, and session transcripts. Long transcript entries can be cut short. Reading a stream or session leaves your unread markers alone. This access lets the agent read the API stream and refresh its pull request snapshot. It can’t send a follow-up to that session, start reviews there, or edit the API stream’s context.

In **Settings → Agents → Agent MCP access**, **Allow cross-stream reads and workflow configuration** controls two things together.

- **On** (the default) lets an ordinary session read streams, context docs, review history, Git/PR facts, and sessions across repositories in MergeTray, refresh tracked pull requests, and inspect or configure workflows and triggers.
- **Off** limits those reads and pull request refreshes to the current stream and its descendants. Even a sibling stream is outside that scope. Workflow and trigger tools are unavailable.

## Keep the brief current

> Read this stream’s context and open comments. Add the confirmed reproduction steps under “Approach”. Reply to the question about expired logins with the evidence and leave it open if we’re still unsure.

Agents can check [context history](/docs/streams/context-docs-and-comments/), edit sections and resolve or reopen threads. Edits save immediately in **Context**. Use **History** to restore earlier wording. An agent can attach a screenshot from its worktree directly. For an image outside it, MergeTray shows you the path and waits for approval.

## Review the fix locally

Before opening a pull request, choose **Agent review** when the stream offers it, or ask a coordinating agent to start a local review or re-review on a stream in its stream tree. During an active review, the agent can inspect a snapshot of the changes and post findings on specific lines in **Code**.

> Inspect the review rounds on the login sub-stream, start a local re-review after the fix, and check whether earlier findings were resolved.

An agent can inspect past review rounds, pinned snapshots, and local review threads, start a local review or re-review in its stream tree, or trigger a pull request re-review on an existing idle pull request review session in its stream tree. Earlier findings, pinned snapshots, and resolution history are preserved across rounds.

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
