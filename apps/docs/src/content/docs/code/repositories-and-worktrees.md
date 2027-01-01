---
title: Repositories and worktrees
description: Choose a local repository and decide where a stream edits its files.
sidebar:
  order: 1
---

Open **Settings → Repositories → Add repository**. Use **Choose…** to select an existing Git repository, or enter its folder path and select **Check**. Confirm the folder and default branch, then choose **Add repository**. Any local Git repository works, with no remote or a non-GitHub remote. Linking and opening pull requests needs a GitHub repository. Without one, streams have no **Pull Request** tab, and they use the same workflows as any other repository. The next step asks you to commit your reviewed changes with **Commit**, then **Merge into main** (named for your default branch). While uncommitted changes wait for review, the stream offers **Agent review** first, then **Commit**, and **Commit and merge into main**, which commits every change and merges in one go. Commit and merge checks the main checkout before committing, so a main checkout on another branch or with uncommitted changes refuses without committing anything. A conflict only shows once the work is committed: the commit stays, and nothing is merged. The merge happens in the repository's own folder: a fast-forward when it can be, otherwise a merge commit. It's refused, changing nothing, while the stream has uncommitted changes, the folder isn't on the default branch or has uncommitted changes, the merge would conflict or overwrite untracked files there, or an agent is working in that folder. Only you can merge, and MergeTray can't undo it. Once merged, the stream shows **Merged into main: archive the stream**. If you change the stream again after merging, it asks you to commit and merge again.

Each repository card has a **Default workflow** menu for new streams, an **Agent project config** setting controlling whether Codex, Claude Code, Pi, and Antigravity can load repository settings, hooks, extensions, and MCP servers across its worktrees (repositories already trusted in `~/.codex/config.toml` are trusted automatically for Codex until overridden here), and for GitHub repositories a **Post local agent reviews to GitHub** toggle (off by default) controlling whether completed local agent reviews and their open findings are posted to pull requests. See [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/#switch-workflows-or-change-the-repository-default), [Choose agents, models, and permissions](/docs/agents/choose-agents-models-and-permissions/), and [Agent reviews and findings](/docs/agents/agent-reviews-and-findings/).

## Choose where to work

In a new stream, select **Repository** under the title before starting work. The footer shows **New worktree**. Leave that selected to give the stream its own folder and branch based on the repository’s default branch. Opening a terminal or starting a coding session creates the folder when you need it.

Choose **Local checkout** in the footer if you want the stream to edit the files in the folder you registered. Your editor, terminal, and agent then share the same files, including uncommitted edits. For a stream created by pull request sync, **Check out** opens the pull request’s branch, using its existing worktree when available.

## Return to a worktree

**Clean up worktree** removes a MergeTray-created folder and keeps its branch. Commit work you want to keep and close running terminals before cleanup. Choose **Recreate worktree** to return to the branch and its commits. If the registered repository itself is missing, restore it at the path MergeTray shows first.

For a local checkout or an existing worktree that the stream stopped using, choose **Use local checkout again** or **Use worktree again** to reconnect to its folder.

## Remove a repository

Open **Settings → Repositories**, open the **…** menu on the repository's row, and choose **Remove repository…**. MergeTray checks that no open streams, routines, or repository-scoped workflows still use it, then asks you to type the repository's name to confirm. Removing a repository stops tracking it in MergeTray and deletes all of its worktrees in MergeTray's worktrees folder, including any uncommitted changes in them. This can't be undone. Your local Git clone, its branches, and any worktrees you made outside MergeTray's folder stay on disk. Archived streams stay in MergeTray without a repository by default; check **Also remove all archived streams** to delete them and their history too.
