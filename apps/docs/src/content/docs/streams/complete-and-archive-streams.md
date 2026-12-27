---
title: Complete and archive streams
description: Close finished work, handle an archive blocker, and reopen a stream later.
sidebar:
  order: 5
---

When the stream’s outcome is settled, choose **Archive** in the stream view or right-click its sidebar row and choose **Archive**. To archive several at once, select their sidebar rows with **⌘-click** or **Shift-click**, right-click, and choose **Archive**; MergeTray asks you to confirm. It leaves the active sidebar and remains available in **Overview → Archived**. If you already know when you want to revisit it, [snooze the stream](/docs/streams/readiness-attention-and-snoozing/) instead.

## Check what you’re closing

Read the acceptance criteria in **Context**. For a sign-in fix, merging the PR may be one milestone. If the goal also includes checking failures after release, keep the stream open until you have that result. Archiving records the state of the work in MergeTray. Merging a pull request is a separate action.

Check **Sub-streams** before archiving a parent. If open descendants exist, MergeTray warns you and lists them before **Archive** closes them, starting with the deepest, and then the parent. If a child still has work you want to keep active, use the pencil beside its **Parent** to move it before archiving.

An **Issue** stream archives itself when its last sub-stream is archived, as long as at least one of its builds was done rather than cancelled. Reactivating a build reopens the Issue.

## If archiving stops

A starting or working session can block closure. Let it finish, or stop it if you no longer need the work. If a session is waiting for an answer or approval, answer it or stop the session. Then try **Archive** again.

When archiving a branch, a blocker in one child can interrupt the operation after other children have already been archived. Check which children remain open, address the blocker, and retry.

## Reopen the work

Right after archiving, you can choose **Undo** on the confirmation toast to restore the stream (and any sub-streams archived with it) immediately. Later, in **Overview → Archived**, filter by repository or history range and choose the stream by title to read its context and session history, or choose **Reactivate** on the row (or inside the stream) to bring it back into active work. For example, reopen the original sign-in investigation if a user reports the same symptom and the earlier evidence is still relevant.

## What happens to the files?

When you archive a stream, MergeTray checks whether it can remove its managed worktree. It keeps the Git branch. Uncommitted changes or a running terminal can keep the folder in place. Look in **Settings → Worktrees** to see why it was retained. Choosing **Clean up all** removes clean worktrees first, then warns and asks for confirmation before closing running terminals and discarding uncommitted changes on the rest.

If you reactivate a stream whose managed worktree was removed, use **Recreate worktree** to work on the branch again. For a local checkout or an existing worktree you supplied, the stream instead offers to use that folder again.
