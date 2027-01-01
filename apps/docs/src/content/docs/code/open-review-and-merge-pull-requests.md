---
title: Open, review, and merge pull requests
description: Publish a branch, review the changes on GitHub, and merge the reviewed commit.
sidebar:
  order: 6
---

Open the stream’s **Pull Request** tab and choose **Create PR**. MergeTray starts an agent session in the worktree that reads the changes against the base branch (including uncommitted ones) and drafts a title and description using the repository’s pull request template when one is present, or a standard summary otherwise. It only drafts: it doesn’t run checks, edit files, or commit, so run any checks you need first or leave them to CI. In the **Semi-automatic** workflow, that preparation runs automatically after local review passes so the draft is ready when the dialog opens. Use **View session** to watch the agent or answer tool approvals, **Prepare again** to re-run preparation after new edits, or **Write it myself** to edit from the template right away. Read the proposed title and description and edit them for the reviewer. The description opens in **Preview**, formatted as it will look on GitHub, and you can edit it there; the **Markdown** tab shows and edits the same text as Markdown. An edit in Preview may tidy the Markdown’s formatting, such as bullet markers or table spacing, without changing how it looks. If it would change how parts you didn’t touch look on GitHub, such as lines wrapped within a paragraph, Preview is read-only and you edit in **Markdown** instead.

## Choose what to publish

A pull request needs a commit. When files have uncommitted edits, **Commit the … uncommitted files first** is checked each time the dialog opens. Clear it to publish only the commits already on your branch. To include some edits, cancel and [commit the files you want](/docs/code/inspect-changes-and-commit/). Reopen **Create PR** and clear the checkbox before creating the pull request so the remaining files stay local.

Select **Open as a draft** if you want to share the branch before it’s ready for review. **Create PR** or **Create draft PR** pushes the branch and opens the pull request on GitHub. When a draft is ready for reviewers, choose **Ready for review**.

## Review the current changes

Read the conversation in **Pull Request**. Check the head and base branches and inspect the diff in **Code**. For someone else’s pull request, choose **Check out** if prompted. To inspect findings in the diff, follow the [local agent review guide](/docs/agents/agent-reviews-and-findings/). To leave a message on GitHub, write in **Add a comment** and choose **Comment**.

Checklists in the description, comments and reviews tick the same way they do on GitHub. Bots and pull request templates often use them as controls, such as a review bot's **Autofix** box. MergeTray edits the text on GitHub, and the bot sees the change as if you'd ticked it there. You can tick a box wherever GitHub lets you edit that text. Otherwise the box is read-only and its tooltip says why, such as a locked conversation. If the checklist changed on GitHub since it loaded (bots often rewrite their comments), the box isn't changed. MergeTray shows the latest version so you can try again. In your own description, a box you tick is saved right away. If you've already changed other text, the tick waits and is saved with the rest when you choose **Save to GitHub**.

Read the review and check results before merging. Checks are grouped by result. Choose **…** beside a check, then **View details**, to see its output. After fixing a problem, commit the changes and choose **Push to #…** to update the pull request. Choose **Refresh** to fetch the latest GitHub status.

## Merge

Merge from the merge box at the bottom of the **Pull Request** tab or from the stream header. Use the merge button for the method you want. Its menu lists other methods the repository allows. **Squash and merge** combines the pull request’s commits into one commit on the base branch. A **when ready** option asks GitHub to merge once its requirements pass. If auto-merge is unavailable, wait for checks and refresh. When the base branch has a merge queue enabled, the button reads **Merge when ready** without a method menu because GitHub’s merge queue controls how it merges.

When GitHub adds your pull request to its merge queue, MergeTray shows it as waiting while GitHub handles the merge. Review feedback and failed checks still show up under **Needs you**. If GitHub removes it from the merge queue, the stream returns to **Needs you** and says why until you push a new commit or re-queue it.

Merging uses the head commit on GitHub. If MergeTray warns about local edits or unpushed commits, update the pull request first to include them. Right after an update, merging waits until GitHub shows the new commit. If the head changed since your review, refresh and inspect the new changes before trying again.
