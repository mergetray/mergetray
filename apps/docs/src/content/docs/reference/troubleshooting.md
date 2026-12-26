---
title: Troubleshooting
description: Find the failed step and recover from common worktree, GitHub, preview, and workflow problems.
sidebar:
  order: 5
---

Open **Activity** in the affected stream and find the error nearest the failed action. For an app-wide action, open **Settings → Action log** and expand its row. The arguments identify what MergeTray tried to change. Check what succeeded before retrying. [Activity and the action log](/docs/reference/activity-and-the-action-log/)

## The stream’s folder is missing

Check which path the error names. If the registered repository is missing, restore the clone at that path. If the stream’s own worktree was removed and its branch still exists, choose **Recreate worktree** to return to its commits. If the stream stopped using a local checkout, choose **Use local checkout again**. [Repositories and worktrees](/docs/code/repositories-and-worktrees/)

## An agent says to run `/login`, or isn’t signed in

`/login` only works in an agent’s own terminal app, not in a MergeTray session. Open a terminal on the computer running the stream and sign in there:

- **Claude Code:** run `claude auth login`.
- **Codex:** run `codex login`.
- **Pi:** run `pi`, then use `/login`.
- **Antigravity:** run `agy acp --login`.

Then send your message again. If Pi wasn’t signed in when the session started, start a new session instead.

## A pull request won’t refresh

Run `gh auth status` and check that the active account can access the stream’s GitHub repository. If you’re signed out, run `gh auth login`, then choose **Refresh** in **Pull Request**. Check the owner, repository, and PR number if GitHub still can’t find it. [GitHub setup](/docs/integrations/github/)

## A preview starts but never shows a page

In **Design**, choose **Show output**. If the server printed an address, enter it in **Address**. If startup failed, read the command’s error and check the server’s command under **Settings → Repositories → Servers** before starting again. [Design](/docs/code/build-previews/)

## A webhook didn’t start a workflow

Find the trigger in **Automate → Nodes** and check **Deliveries** for the event. If it’s missing, inspect the sender’s response and check the URL and authentication settings. If it arrived, compare its values with the trigger conditions and check that the workflow was enabled at delivery time. If a run started and stopped, open the run to find the failing step. [Monitor runs and troubleshoot failures](/docs/workflows/monitor-runs-and-troubleshoot-failures/)

## A remote computer won’t connect

Open **Settings → Remote access** on both Macs. Confirm **Allow remote access to this computer** is on and **Host listener** shows **Listening** on the host Mac, and check that both Macs are running the same version of MergeTray (version mismatches are refused). If the host shows **Revoked** or **Authentication failed**, generate a new pairing code on the host and choose **Re-pair**. [Remote access](/docs/integrations/remote-access/)
