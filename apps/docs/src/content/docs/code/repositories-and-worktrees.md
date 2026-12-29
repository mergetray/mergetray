---
title: Repositories and worktrees
description: Choose a local repository and decide where a stream edits its files.
sidebar:
  order: 1
---

Open **Settings → Repositories → Add repository**. Use **Choose…** to select an existing Git repository, or enter its folder path and select **Check**. Confirm the folder and default branch, then choose **Add repository**. Any local Git repository works, with no remote or a non-GitHub remote. Linking and opening pull requests needs a GitHub repository. Without one, streams have no **Pull Request** tab or pull request workflow steps, and the next step asks you to commit your reviewed changes with **Commit**, then merge them into the default branch yourself.

Each repository card has a **Default workflow** menu for new streams and an **Agent project config** setting controlling whether Codex, Claude Code, Pi, and Antigravity can load repository settings, hooks, extensions, and MCP servers across its worktrees (repositories already trusted in `~/.codex/config.toml` are trusted automatically for Codex until overridden here). See [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/#switch-workflows-or-change-the-repository-default) and [Choose agents, models, and permissions](/docs/agents/choose-agents-models-and-permissions/).

## Choose where to work

In a new stream, select **Repository** under the title before starting work. The footer shows **New worktree**. Leave that selected to give the stream its own folder and branch based on the repository’s default branch. Opening a terminal or starting a coding session creates the folder when you need it.

Choose **Local checkout** in the footer if you want the stream to edit the files in the folder you registered. Your editor, terminal, and agent then share the same files, including uncommitted edits. For a stream created by pull request sync, **Check out** opens the pull request’s branch, using its existing worktree when available.

## Return to a worktree

**Clean up worktree** removes a MergeTray-created folder and keeps its branch. Commit work you want to keep and close running terminals before cleanup. Choose **Recreate worktree** to return to the branch and its commits. If the registered repository itself is missing, restore it at the path MergeTray shows first.

For a local checkout or an existing worktree that the stream stopped using, choose **Use local checkout again** or **Use worktree again** to reconnect to its folder.

## Remove a repository

Open **Settings → Repositories**, open the **…** menu on the repository's row, and choose **Remove repository…**. MergeTray checks that no open streams, routines, or repository-scoped workflows still use it, then asks you to type the repository's name to confirm. Removing a repository stops tracking it in MergeTray and deletes all of its worktrees in MergeTray's worktrees folder, including any uncommitted changes in them. This can't be undone. Your local Git clone, its branches, and any worktrees you made outside MergeTray's folder stay on disk. Archived streams stay in MergeTray without a repository by default; check **Also remove all archived streams** to delete them and their history too.
