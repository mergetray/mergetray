---
title: Connect workflow steps
description: Connect step outputs, route decisions, and bound repeated work.
sidebar:
  order: 5
---

In **Graph**, drag from a labeled output on one node to the input on the next. Read the connections as a sequence: the trigger **Fired**, the agent task **Finished**, and the run reached **End**. Selecting a node opens its settings. **Tidy up** arranges the drawing.

## Choose what happens next

- **Agent task** starts or continues a session. Its **Finished** path advances when the task succeeds. Connect **Failed** if you want a recovery path. Without one, a task failure fails the run.
- **Direct action** asks MergeTray to perform a specific operation, such as requesting a PR review. It has **Done** and optional **Failed** outputs. The stream and inputs must support the action. For example, requesting review requires an open PR and a `reviewers` list.
- **Branch** tests run variables in the order shown. The first matching condition wins. Connect **Otherwise** for the case where none match.
- **Wait** pauses for a duration, a PR condition on the run’s stream, or a matching webhook delivery received after the step begins. A parked wait survives a restart.
- **Human review** asks a question and pauses. Each choice has its own output. For example, “Accept the report?” can lead to **Finish** or **Revise**. Connect each choice to its intended next step.
- **End** records **Succeeded**, **Needs attention**, or **Failed**. **Mark the stream done** also asks MergeTray to close the stream, which stops the stream's other sessions and can be blocked by open required sub-streams. On a routine’s **End** step, **Hand off to stream workflow** can instead attach the repository’s default workflow or an approved stream workflow available to the routine’s repositories (this disables **Mark the stream done**). When handing off to a specific stream workflow, **Start at step** can leave entry automatic (from the stream’s stage) or drop straight onto a chosen non-check, non-end step such as **Agent review**.

## Keep a revision loop bounded

Connect **Revise** from a human review back to the agent task and **Finish** to an end. Set the task’s **Iteration limit** to `3` if you want at most three attempts, including the first. Before starting a fourth, MergeTray stops the run for attention. A loop must pass through an agent task, wait, or human review.

After changing a choice or removing a node, follow each path from the trigger again. Open the editor’s validation problems to locate missing connections. Save once every required output leads where you expect.

In a workflow attached to a stream, select the connection leaving a **Check** to limit review rounds or choose where to go if a round makes no progress. [Build your own workflow](/docs/workflows/run-a-workflow-in-a-stream/#build-your-own-workflow)
