---
title: Inspect changes and commit
description: Read a diff and commit selected files or exactly what you staged.
sidebar:
  order: 3
---

Open **Code** in the stream and choose **Uncommitted** to inspect edits that haven’t been committed. Open a file in the diff and expand the surrounding lines when you need more context.

## Choose what to compare

**Last Turn** shows the most recent agent turn with a recorded change across this stream’s sessions. After a read-only turn, you’ll still see the earlier turn’s edits. Choose **Branch** to see the whole change against the base, including local edits. **Committed** shows the committed changes. Select a commit in **History** to inspect just that commit.

After the stream merges, **Code** still shows what it merged, against the base it had just before the merge, so changes you brought in from the base branch stay out. The header says where it went, for example **Merged into main as 2b7a440**.

## Commit whole files

From **Uncommitted**, choose **Commit**. In **Commit changes**, select the files that belong together, review the suggested title, and edit the optional description. Confirm the commit. This records the full working copy of each selected file, including any edits made after staging. Files you leave out stay available for a later commit.

## Commit only what you staged

In **Unstaged**, stage a file, or choose **Stage all**. Switch to **Staged** and inspect the diff. Unstage a file if you want to leave it out. Choose **Commit** from this view to commit the staged versions. For example, if you staged a fix and then added a debug print in the same file, the print stays uncommitted.

Check **History** for the new commit. It’s on the stream’s local branch. To share it on GitHub, [open or update a pull request](/docs/code/open-review-and-merge-pull-requests/).
