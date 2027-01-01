---
title: Agent reviews and findings
description: Read a local review, inspect findings in the diff, and follow a fix through another round.
sidebar:
  order: 4
---

A local agent review records findings on the stream, and inline review threads from the stream’s GitHub pull request appear alongside them in **Code**. Open a finding or pull request thread to jump straight to its line in the diff, read the surrounding code, and decide whether it needs a fix. Local review comments stay in MergeTray by default; if you want completed local agent reviews and their open findings posted to GitHub pull requests, turn on **Post local agent reviews to GitHub** for that repository under **Settings → Repositories**. Changes you or an agent make on GitHub pull request threads stay in MergeTray until **Update PR** posts them to GitHub. Requesting a reviewer on GitHub is a separate action.

## Run a review and read the result

Choose **Agent review** when the stream offers it, before opening a pull request or on your own pull request. When someone requests your review on their pull request, the stream offers **Review PR** instead. The available actions depend on the state of the work and the workflows enabled for it. If you edit the **Agent review** or **Address comments** shared node instructions, MergeTray still supplies the required review tool contract automatically.

Open the review session. Its **Agent review** card shows findings, their locations, and counts of open and blocking comments when present. Check the session’s final message for what the agent inspected and any limits it reported. If the review failed or stopped early, read the reason before interpreting an empty list as a clean review.

## Work through a finding

1. Select the finding to open its thread in **Code**. Read the affected lines and replies. For example, a reviewer may flag a token refresh that happens after the old session is discarded. Check the actual order in the diff.
2. Reply with evidence, ask a question, or have an agent address the comment. A **Fixing** label links to the session working on it.
3. When the change addresses the finding, use **Resolve**. If you decide to keep the behavior, record why and choose **Won’t fix**. Use a reply for an open question that still needs an answer.
4. For threads that came from a GitHub pull request, local replies, resolutions, and **Won’t fix** notes stay marked **Not posted to GitHub** until you choose **Update PR**. Its dialog lists what will be posted from your GitHub account, with **Won’t fix** replies first, and posts them once the push succeeds. If posting fails, your push still counts and the dialog offers to post them again. With nothing to push, post them from the thread, the **Code** header, or the stream header, for example **Post 3 replies to GitHub**. While your fixes aren’t pushed, MergeTray won’t post a reply that marks a thread fixed, so the pull request never says "Fixed" before it has the fix. **Update PR** pushes, then posts it. **Won’t fix** notes and plain replies can go before the push. Posting a **Won’t fix** thread adds your explanatory comment and resolves the thread on GitHub; without a comment, it isn’t posted. Posting first reads the thread on GitHub: if someone replied after you resolved it here, MergeTray reopens it and posts your replies without resolving it, so you see the new reply.

## Revisit findings after the code changes

Use the **Comments** lens in Code to find threads across files. A moved or changed line can leave a thread marked **Outdated**. Inspect the current code before deciding whether the concern still applies. Threads outside the selected view can also appear under **Comments outside this lens**.

When your pull request changes after an agent reviewed it, choose **Re-review** in the stream header. A later review is a separate round. Compare its findings with the earlier round to see whether a fix introduced a new issue. **Clear comments…** deletes local threads and replies (leaving GitHub pull request threads intact) and requires a fresh review. Use it only when you intend to discard the discussion. Resolving a finding preserves its thread.

If a Semi-automatic workflow stops after a review or fix, open **Workflow** for the reason. It can ask for a fresh review, a decision on a blocking finding, or help with a repeated finding. After automatic Claude Code or Pi fixes that MergeTray didn't see passing checks, it also reminds you to run your repository checks. [When an automatic review stops](/docs/workflows/run-a-workflow-in-a-stream/#when-an-automatic-review-stops)
