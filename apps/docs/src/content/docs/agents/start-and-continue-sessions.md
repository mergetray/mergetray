---
title: Start and continue sessions
description: Give an agent its first task, follow its work, and continue the conversation.
sidebar:
  order: 1
---

Open a stream and choose **Sessions**, then find **Start a session**. Choose an agent and send a prompt. Stay in that session for follow-up questions or corrections. Choose **New session** when you want a fresh conversation about the same stream.

## Start the first turn

1. Open the stream where the work belongs. Check its **Context** tab for the goal and what counts as done.
2. In **Sessions**, use **Start a session**. Under the heading, pick **Issue** (the default) to document an issue or write a plan, or **Delivery** to build a change. This is the stream's **Type**, the same one shown under its title, so changing either changes both. Once the stream has a title, context or a session, the choice folds away and the composer just continues; change **Type** under the title instead. Choose the agent and, if needed, its model, reasoning effort, and **Approval** level.
3. Describe the result you want. For example, “Reproduce the sign-out after an update. Tell me which step loses the session before changing any code.” Use **@** to find a file or **Attach files** to include one. Attached images show as thumbnails: select one to see it full size, or point at it and select **×** to remove it. Press **Return** to start, or **Shift+Return** for a new line.

The agent receives a brief with the stream’s context and working folder. Expand **Session context** in the session to see what it received at startup. The context doc can change later, so put decisions that future sessions need in the [Context tab](/docs/streams/context-docs-and-comments/). Agents keep it current themselves as the scope, decisions, or plan change.

In an **Issue** stream, the first message starts a planning session: the agent writes the plan to the context doc and leaves your files alone. An Issue stream stays in Planning, even if a session edits files; build it in Delivery [sub-streams](/docs/streams/sub-streams/). In a **Delivery** stream, the stream starts in **Planning** and the agent decides from your message whether you want a plan or a change. Ask for a plan or research and it writes the plan to the context doc and leaves your files alone; the stream stays in Planning. Ask for a change and it tells MergeTray it's building before its first edit, so the stream moves to **Build**. If it edits code without saying so, the stream moves to Build anyway.

## Follow the work

A session you start by typing is titled with your prompt's first line, then renamed with a short title from your default agent a moment later. Sessions started by a workflow step keep the step's name, such as “Build”.

Switch conversations with the session menu at the top of **Sessions**: open it to choose any session, including ended ones, or use **‹** and **›** (⌘⇧[ and ⌘⇧]) to step through the open sessions. Drag the **Sessions** tool tab to move the whole panel. Hiding the panel leaves your sessions running. To bring it back, choose **Sessions** from the **View** menu.

The transcript groups work into turns. Read the reply for the outcome, then inspect individual commands, output, and file changes when you need the evidence. Claude Code commands are labeled with the agent's own explanation of why it ran them; expand a command to see exactly what ran and its output. MergeTray actions read as plain sentences, such as "Updated a review comment". Hover over any step to see the tool's raw name. When a Claude Code tool returns a screenshot, it appears above the reply even when the work details are collapsed. A tool that only reports a file path won’t show a preview.

If Codex, Claude Code, or Pi asks a question, choose or type an answer and select **Send answer**. A permission request has its own **Approve** and **Decline** controls.

While the agent works, use **Steer** (for example, **Steer Codex**) on Codex, Claude Code, or Pi to supply a mid-turn correction such as “Use the release build for the reproduction,” or use **Queue** to line up the next follow-up for after the current turn finishes. On Antigravity, submitting while a turn is active queues the message for the next turn automatically. Queued messages appear above the composer and can be removed before they run; if a turn is interrupted or fails, queued messages stay paused. If MergeTray can’t send a queued message, for example because the worktree is missing, it shows the reason and holds the queue. Fix the problem and select **Send again**, or remove the message. Use **Stop session** to interrupt the work. Check the transcript and diff before restarting because an interruption can come after a command or file edit has already finished.

## Continue or start fresh

Choose the existing session from the session menu and send a follow-up to keep its conversation. Sending a follow-up can reopen an ended session. If a turn failed, read the error first. A missing agent and a provider usage limit need different responses.

Choose **New session** for an independent review, a different provider, or work that would benefit from a fresh conversation. The new session has the same stream brief sources and its own transcript. Put any handoff details from the first conversation in Context. For task buttons that should routinely reuse a session, see [Choose agents, models, and permissions](/docs/agents/choose-agents-models-and-permissions/).

To hand off a reply, select **Send to session** beside **Copy**. Choose another session in the same stream that can accept a follow-up, add a short instruction such as “Fix the issue found in this review,” and select **Send**. The receiving session gets your instruction and the reply together.
