---
title: GitHub
description: Connect a local clone to GitHub, refresh a pull request, or start a workflow from GitHub activity.
sidebar:
  order: 1
---

Run `gh auth status` in a terminal and check which GitHub account is active. MergeTray uses the installed GitHub CLI and that account’s access to read issues, refresh pull requests, and publish changes. If you haven’t signed in yet, run `gh auth login`.

## Connect a repository

In **Settings → Repositories → Add repository**, choose your local Git clone. Check that the dialog shows the expected GitHub owner and repository before adding it. If it shows **(non-GitHub remote)** or **(no origin remote)** instead, check the clone’s `origin` remote with `git remote -v`. MergeTray only links repositories whose `origin` remote points to `github.com`.

Select that repository when creating a stream. Open **Context** to link an issue or **Pull Request** to link a PR by number. If a linked PR looks out of date, choose **Refresh**. If GitHub reports an access error, check that the active account can open the repository and retry. [Link issues and pull requests](/docs/code/link-issues-and-pull-requests/)

## Start a workflow from GitHub activity

Choose **Automate → Nodes → New node → Trigger**, give it a name, select **GitHub**, and choose **Next**. Select the repository and what to watch. For example, choose **An issue gets a label** and enter the label your team uses to request work.

Leave **Include existing** off, choose **Create trigger**, and enable the workflow that uses it. The source starts polling as soon as you create it. A newly enabled workflow picks up subsequent deliveries.

To process existing matches too, edit the source **after enabling the workflow**, turn on **Include existing**, and choose **Save source**. MergeTray reads the items GitHub lists now. It skips previously recorded deliveries, including any that arrived before the workflow was enabled. It continues polling about once a minute while it runs. You don’t need to expose a webhook URL for this source. [Choose triggers and conditions](/docs/workflows/choose-triggers-and-conditions/)
