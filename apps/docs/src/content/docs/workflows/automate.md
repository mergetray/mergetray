---
title: Choose what to automate
description: Decide whether to guide one stream, create streams on demand, or reuse a task across workflows.
sidebar:
  order: 0
---

Start with the work you want MergeTray to do. For example, reviewing a fix already in progress and opening a fresh stream for a nightly test report have different starting points.

| What you want | Where to start |
| --- | --- |
| Build, review, and respond to PR states in one stream | Open the stream’s workflow picker and choose **Manual**, **Semi-automatic**, or **Teammate PR**, or customize a workflow’s **Flow** and **State actions** under **Automate → Workflows**. [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/) |
| Create a stream for each scheduled report or incoming issue | Open **Automate → Routines → New routine**. Choose a repository, a trigger and the work to run. [Build your first routine](/docs/workflows/create-a-workflow/) |
| Change instructions used by several workflows | Open **Automate → Nodes** and select the shared agent node. Check which workflows use it before editing. This is also where you configure reusable webhook triggers. [Configure tasks and results](/docs/workflows/configure-tasks-and-results/) |

To follow a routine, open **Runs** on its row. To see what an attached workflow is waiting for, open **Workflow** inside its stream. A repository default chooses the workflow for future streams. A schedule or incoming event starts a routine.
