---
title: Create a workflow
description: Build and test a first workflow from a trigger, an agent task, and an end step.
sidebar:
  order: 2
---

A workflow is a set of steps MergeTray can run again. To create a fresh stream for each run, open **Automate → Routines → New routine** and choose what starts the routine. A routine always creates a new stream for each run. Workflows that run in a stream you already have are under **Automate → Workflows**. Each run has its own history and belongs to one stream.

## Build a first workflow

Suppose you want an agent to tell a new contributor how to run the tests in a repository. Choose **New routine** so each report has its own stream.

1. Name the draft **Find the test instructions**. Under **What starts this routine?**, choose **A person starts it** so you can inspect the first answer before putting it on a schedule.
2. Open **Routine** settings and select a registered repository under **Repositories**.
3. Under **Add a node**, click or drag **Agent task** onto the canvas. Choose **Custom task** and an installed agent. In **Instructions**, enter “Read the repository’s contributor docs. List the documented test commands and the file where you found each one. Leave the files unchanged.” Choose **Start a fresh session**.
4. Connect **Fired** on the trigger to the agent task. Connect **Finished** on the task to the **End** node. Select **End** and choose **Succeeded**. Leave **Mark the stream done** off if you want to follow up on the report, or choose **Hand off to stream workflow** to attach the repository’s default workflow or an approved stream workflow available to the routine’s repositories (choosing a handoff disables **Mark the stream done**). When you pick a specific stream workflow, you can also set **Start at step** to jump directly to a step such as **Agent review** instead of starting from the stream’s stage.
5. Choose **Save**. If the editor shows **to fix**, open the list and correct the indicated steps. Once the saved draft shows **Ready**, choose **Run now**.

## Check what happened

Open **Runs** and inspect the run, its stream, and the agent’s answer. A draft run starts real work. Check that it used the intended repository and that the answer points to files you recognize.

You can leave the workflow as a draft while you refine it. To activate a schedule or event trigger, save the valid graph and select **Routine actions → Enable** (**Workflow actions → Enable** in a workflow). MergeTray must be running to receive events and execute the steps. Enabling a manual workflow still leaves the start decision to you. [Choose triggers and conditions](/docs/workflows/choose-triggers-and-conditions/)

## Use a workflow in multiple repositories

In **Routine** or **Workflow** settings, select each repository under **Repositories**. A schedule, a matched webhook, or a manual start from the workflow queues one separate run per selected repository. PR triggers run in the repository where the PR changed. A workflow that always uses the same existing stream needs a single repository.

For a person-started rule, clear the selection to make the workflow available in any repository where the rule applies.

Workflow memory keeps up to ten notes per repository. A run sees the notes from its own repository.

While **Allow workflow and trigger configuration** is on in **Settings → Agents** (the default), an ordinary agent session can prepare a routine draft, edit an existing stream workflow draft, or pause or archive a routine (stream workflows can’t be paused). If an agent asks to turn on or resume a routine, edit a workflow that is on, change what starts it, or archive a stream workflow, review the request in the agent session. Choose **Approve** to apply that change or **Decline** to dismiss it. While **Allow running workflows** is on, an ordinary agent session can also start enabled non-Full-access routines and stream workflows, inspect run progress and pending review gates, and retry or cancel runs, while human review decisions stay human-only.

## Share a workflow

To share a stream workflow or routine with teammates, export it as YAML from **Automate → Workflows** (**Export**), **Automate → Routines** (**More actions → Export YAML**), or the editor’s **More actions → Export YAML** menu. You can copy the YAML or save it as a `.yaml` file. Shared steps are embedded directly in the export with their current settings and overrides, and machine-local references (repositories, webhook triggers, specific streams, and specific workflow handoffs) are omitted.

To import a workflow, choose **Import** in **Automate → Workflows** or **Automate → Routines**, then pick a `.yaml` file or paste the YAML. Imported workflows open as drafts so you can review them, choose local repositories or triggers if needed, and turn them on.

To guide a change from Planning through a pull request, choose a preset in the stream. [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/)
