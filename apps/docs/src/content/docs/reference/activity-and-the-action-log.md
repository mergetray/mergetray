---
title: Activity and the action log
description: Trace what changed in one stream or inspect the arguments and outcome of a recorded action.
sidebar:
  order: 3
---

Open **Activity** in a stream to see what happened most recently. For example, if a pull request suddenly needs attention, look for the check that failed or the reviewer who requested changes. Choose **Refresh** in **Pull Request** for the latest PR checks and reviews. Activity also shows comments from linked GitHub issues. For the latest issue discussion, go to **Context** and choose **Open** beside the linked issue.

## Find a specific action

Open **Settings → Action log** to inspect recent actions across streams, including successful requests that produced no visible change. Look for the action name and time. The actor tells you who requested it, such as a person, an agent session, or an automation run.

Select the row to expand its arguments and outcome. For example, if a request targeted an unexpected stream, check the stream ID in its arguments. A failed row also shows the error.

## Decide whether to retry

Read the error, then check the current state of the stream or pull request. A request can finish one step before a later step fails. If a branch was pushed before creating a pull request failed, check GitHub for that branch and any open pull request before trying again.
