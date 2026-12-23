---
title: Readiness, attention, and snoozing
description: Read the next action, work through your inbox, and choose when a stream returns.
sidebar:
  order: 4
---

Use the **Attention** grouping in the sidebar to decide where to spend time. Your snoozed streams wait in a **Snoozed** group (in each section when **Split attention by phase** is on under **Settings → General → Alpha**); open it to see them. Open a stream to see its next action, or press **⌘J** to move through streams that need you. If the work can wait, use **Snooze** to choose when it comes back. You can also right-click its sidebar row and choose a time under **Snooze**.

New streams start in Planning. Choose **Build it** to start implementation, or **Plan** to have an agent work out the plan and write it into the stream's context doc without changing any files. After a plan, **Build it** is still the main button, and you can choose **Plan** again to redo it. To drop a stream, mark it **Done**; for "not now", **Snooze** it. A new stream says **Start planning** until you write context or start a session, then **Continue planning or build it**.

An **Issue** stream stays in Planning: it never builds. Its next action is **Plan**, beside **New delivery stream**, which adds an untitled Delivery sub-stream to build part of the plan. Agents in an Issue stream write to the context doc and leave your files alone.

## Read the status

| Group | What it tells you |
| --- | --- |
| Needs you | There’s an action for you or something unread to look at. Open the stream to see which. |
| Working | Work is running. You can check progress or move on to another stream. |
| Waiting | The next step belongs elsewhere, such as running checks or a requested review. A bold title means an agent’s reply is unread. |
| Idle | There’s no current action or running work driving the stream. You can still start another session. |

A Done stream leaves the inbox, even when something in it is still unread. It comes back to **Needs you** only if something new happens after you mark it Done, or after a workflow archives it.

MergeTray derives readiness from facts such as session state, approvals, pull request reviews, and checks. For example, the same stream might be working while an agent investigates, need you when it asks for approval, and wait for a reviewer after the fix is submitted. **⌘J** returns to Overview when you reach the end of the queue.

## Choose a wake condition

- **For 1 hour**, **For 3 hours**, **Until tomorrow morning**, or **Until next week** sets a time to revisit the stream. Next week means Monday morning.
- **Until new activity** is useful when you’re waiting for an event. A changed pull request, a finished session turn, or an approval request can wake it. Another pull request merging into its base branch doesn’t count. If nothing happens, MergeTray brings it back after the interval in **Settings → General → Snoozed streams**. You can also set the morning hour there.
- **Snooze with a note…** lets you leave a reminder such as “Check whether the reviewer could reproduce the sign-out.” Snoozing changes when the work needs your attention. An agent that’s already running can continue.

## Snooze related work

In a stream view, any stream with open sub-streams offers both **Snooze** (just that stream) and **Snooze with sub-streams** (or **Snooze stack** for stacked PRs). In the sidebar, a stream with open sub-streams has a **Snooze sub-streams** checkbox at the bottom of its snooze menu, checked by default; uncheck it to snooze only that stream. When snoozing from Overview without choosing a scope, a stream without a pull request snoozes its branch by default, while a stream with a pull request snoozes on its own so the rest of a PR stack stays visible. For a branch snoozed until activity, qualifying activity anywhere in that branch can wake it.

To return early, open the snoozed stream and use **Wake now**. If it inherited a parent’s snooze, choose **Wake this stream** to work on just that child, or wake the named parent to lift its branch snooze. A child with its own separate snooze keeps that schedule.
