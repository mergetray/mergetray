---
title: Monitor runs and troubleshoot failures
description: Inspect a workflow run, respond to a review, and decide whether to retry.
sidebar:
  order: 6
---

For a routine or triggered workflow, open **Automate → Routines** or **Automate → Workflows**, find its row and open **Runs**. For an attached workflow, open the stream’s **Workflow** tab to see its current step, history and controls. [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/)

In **Runs**, select the run you care about and expand **Steps**. Start with the last step reached. Its status, times, and detail tell you whether the run is doing work, waiting for something, or finished.

## View or delete saved memory

Click **Runs** on the workflow’s row or open the workflow and select **Runs**. When the workflow has saved notes, expand **Memory** above the run list. To remove a note, choose **Delete memory** on that note.

## Diagnose the run

| What you see | What to check |
| --- | --- |
| No run appeared | Check that the workflow is enabled for automatic starts, MergeTray is running, and the trigger matches. For a schedule, check the time zone and next due time. For a webhook, inspect the source and delivery under **Automate → Nodes**. |
| An automatic start stays queued | Check **Settings → Agents → Automatic steps at once**. The default is two. Automatic agent steps across streams, workflows and routines share the limit. Steps you start yourself can run as soon as the stream is available. |
| An attached workflow is waiting at a PR check | If the step just made a commit, push it and refresh the pull request. A check for failing CI waits while checks on the current commit are pending. |
| The run reached an agent task | Open its stream and session. Look for a provider error, an approval request, or a question that needs an answer. |
| The run is waiting | Read the Wait node. A PR wait checks the run’s stream. A webhook wait needs a matching delivery recorded after the wait began. |
| A review question is open | Choose one of the configured answers to continue along that path. **Dismiss review** cancels the run. |
| A finished result needs review | Read the result and step details. **Dismiss result** acknowledges it. This differs from answering a question in a running workflow. |

## Recover an attached workflow after a restart

Open **Workflow** in the affected stream. A step that was ready to start can resume automatically. An agent task or direct action interrupted while running waits for your decision. Check its session and any changes it made before choosing **Run again**. Other streams using the same workflow can continue.

## Cancel, retry, or edit a triggered run

Use **Cancel run** to stop active work. The run shows **Stopping…** while MergeTray waits for the interruption. Inspect any files, PR comments, or other changes already made.

**Retry** starts the original graph and task snapshots again in the same stream. It is available for failed, interrupted, or cancelled runs while the workflow is unarchived. Earlier effects remain, so check whether repeating a step would post a second comment or repeat another action. If you corrected the workflow definition, start a new run to exercise the edit.

## When automatic starts stop

The default failure policy pauses a triggered workflow or routine after three consecutive unsuccessful outcomes. Open the latest runs and check the recorded reason before enabling it again. In **Routine** or **Workflow** settings, open **Advanced** to change **After unsuccessful runs** or set an **Overall duration**. The overall deadline includes time spent waiting or paused. A draft test run does not start that clock.

If you need a person to read every completed result, turn on **Require review of finished runs**. To ask someone to decide what the workflow should do next, put a **Human review** step at that decision instead.
