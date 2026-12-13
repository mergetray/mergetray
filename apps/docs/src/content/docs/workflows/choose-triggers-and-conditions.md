---
title: Choose triggers and conditions
description: Decide what starts a run and which incoming events qualify.
sidebar:
  order: 3
---

Select the **Trigger** node and choose what starts a new run. In a routine, look for **What starts this routine?** For a workflow already underway that needs to pause for a later event, add a **Wait** step.

| Choose | When to use it |
| --- | --- |
| A person starts it | You decide when to run the routine. A manual first run is a good way to check a new task. |
| On a schedule | Repeat at an interval, on chosen weekdays, or once. Check the time zone before enabling. |
| A pull request is merged | Start follow-up work when MergeTray records a merge. |
| The merge queue rejects a pull request | Follow up when MergeTray sees a new GitHub-reported queue failure for an open pull request. This includes failures that happen between refreshes, even if the pull request has already rejoined the queue. Use `{{merge_queue_reason}}` in a task to include GitHub’s reason. |
| A webhook trigger fires | Use a trigger from **Automate → Nodes** to start from a matching delivery. |

## Match the stream to the trigger

Routines create a new stream for each run. The new stream starts without its own attached PR. To react to states on an existing stream (such as failing PR checks, merge conflicts, review comments, or teammate review requests), add **State actions** to a stream workflow under **Automate → Workflows**.

Enabling starts a fresh schedule or event cursor. To test a webhook workflow, send a matching delivery through its configured source. The editor’s **Run now** button is unavailable for webhook starts and workflows that need a triggering stream.

## Filter a delivery and name its inputs

In **Automate → Nodes**, edit its conditions. All conditions must match. **Value equals** compares a field at a path such as `action`. **Value added to collection** compares the current and previous arrays in the delivery. Use it to detect a newly added label even if other labels were already present.

Bindings give payload fields names for later steps. For example, if your sender supplies the issue URL at `data.url`, bind that path to `issue_url`. Select the saved trigger in your workflow and reference `{{issue_url}}` in a task. If a test delivery arrives without starting a run, inspect the recorded delivery and its values before changing the workflow.
