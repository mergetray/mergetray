---
title: Readiness, attention, and snoozing
description: Read the next action, work through your inbox, and choose when a stream returns.
sidebar:
  order: 4
---

Use the **Attention** grouping in the sidebar to decide where to spend time. Streams you **Pin** stay in a **Pinned** group at the top with their live status, moving to **Snoozed** while snoozed and staying counted in Overview and **⌘J**. Your snoozed streams wait in a **Snoozed** group (in each section when **Split attention by phase** is on under **Settings → General → Alpha**); open it to see them. Open a stream to see its next action, or press **⌘J** to move through streams that need you. If the work can wait, use **Snooze** to choose when it comes back. You can also right-click its sidebar row and choose a time under **Snooze**.

New streams start in Planning. Until a stream has a title, context or a session, the session composer asks whether it's an **Issue** or a **Delivery** stream, and the header has nothing to do yet. Once it has one, the choice folds away and the stream reads **Continue planning or build it**: keep planning from the session composer, where an agent writes the plan into the context doc without changing files, or choose **Build it**. Clear the title and context of a new stream and it's back where it started. To drop a stream, mark it **Done**; for "not now", **Snooze** it.

An **Issue** stream stays in Planning: it never builds itself. Once it has a title, context or a session, it **Needs you**: **Continue planning or build**. Keep planning in its sessions, or choose **Build it now**, the main button. **Build it now** adds a Delivery sub-stream titled "BUILD: " plus the Issue's title, with its plan, starts building it there, and opens it; the Issue keeps planning. While that sub-stream is open, the Issue is **Waiting**: **Waiting on its build sub-stream**, and the button is **Open build**, which takes you to it instead of starting another. The same goes for any other open sub-stream under it, at any depth, such as a child Issue or its build: the Issue reads **Waiting on its sub-streams**, and **Open sub-stream** opens the newest build under way, or else the nearest open sub-stream. Snoozed and archived sub-streams don't count, its own build included, and neither does anything under them. Anything that needs you on the Issue itself, like an unanswered issue comment or a question from its planning session, still puts it in **Needs you**. Mark the build **Done** and the Issue offers **Build it now** again. Agents in an Issue stream write to the context doc and leave your files alone.

## Read the status

| Group     | What it tells you                                                                                                                        |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| Needs you | There’s a next step for you, such as an agent’s answer to review, a comment to answer, or a failing check. Open the stream to see which. |
| Working   | Work is running. You can check progress or move on to another stream.                                                                    |
| Waiting   | The next step belongs elsewhere, such as running checks or a requested review.                                                           |
| Idle      | There’s no current action or running work driving the stream. You can still start another session.                                       |

A working stream says which workflow step it's on and what its agent is doing right now, such as **Address comments · running the core tests**, in the sidebar, the stream header, and Overview's **Next move** column. It updates as the agent works, and says only which agent is working until the agent has done something.

The Inbox and the sidebar's **Attention** grouping split **Waiting** into folders by what each stream waits on: **Waiting for review** (reviewers you asked, people or bots), **CI running**, **Merging** (the merge queue or auto-merge), **Waiting on the PR below** (a stacked pull request's base hasn't merged), **Being built** (an Issue whose BUILD stream is open), **Waiting for other work** (an idle agent that [asked to be woken](/docs/agents/what-agents-can-do-in-mergetray/#wait-for-updates-and-run-workflows) when other work has news), **Waiting on the author** (someone else's pull request you reviewed), and **Blocked on GitHub** (GitHub hasn't caught up with a push or decided whether it can merge). Click a folder's heading to fold it.

A bold title means something in the stream is unread. Opening the stream marks it read, but reading never moves a stream out of **Needs you**. It leaves when you act or the reason goes away:

- **An agent’s answer:** send a follow-up, create or update the pull request, choose **Mark reviewed**, or end the session.
- **A comment on your pull request:** reply on GitHub, start a session after it, or choose **Dismiss**.
- **Requested changes:** push a fix or reply to the reviewer.
- **Checks, approvals, and questions:** the checks pass, or you approve or answer.

If only an agent’s answer needs your attention, the stream shows **Waiting** while the pull request waits for checks, reviewers, or a merge. Once the pull request merges or closes, the stream shows the outcome. The answer stays available for review.

Snoozing or marking a stream Done also takes it out. A Done stream stays out of the inbox, even when new output arrives; it stays bold until you read it.

MergeTray derives readiness from facts such as session state, approvals, pull request reviews, and checks. For example, the same stream might be working while an agent investigates, need you when it asks for approval, and wait for a reviewer after the fix is submitted. **⌘J** returns to Overview when you reach the end of the queue.

## See it happening

**Happening now**, at the top of Overview's Inbox, draws the same groups as orbits around you: **Needs you** closest, then **Working**, then **Waiting**, with idle streams as faint dots at the edge. A stream glides in or out when its readiness changes. A running agent turns inside its stream; when two or more run at once, each one splits off and orbits it. An Issue is a hollow ring with its Delivery sub-streams beside it. A sub-stream that's more urgent than its Issue, such as one that needs you, moves to its own closer orbit. A ring around a stream fills as its pull request's checks pass, and agent reviews travel around that ring.

Point at a stream to see its next action and mark its row in the list. Click it to open it. Use the arrow to collapse the graph to a line of counts, or **Expand** (or double-click empty space) to fill the window. **Esc** goes back. Snoozed, Done and Team streams aren't on the graph.

## Choose a wake condition

- **For 1 hour**, **For 3 hours**, **Until tomorrow morning**, or **Until next week** sets a time to revisit the stream. Next week means Monday morning.
- **Custom…**, in the sidebar's stream menu, snoozes until a date and hour you pick in your computer's local time. It starts at 9 AM tomorrow.
- **Until new activity** is useful when you’re waiting for an event. A changed pull request, a finished session turn, or an approval request can wake it. Another pull request merging into its base branch doesn’t count. If nothing happens, MergeTray brings it back after the interval in **Settings → General → Snoozed streams**. You can also set the morning hour there.
- **Snooze with a note…** lets you leave a reminder such as “Check whether the reviewer could reproduce the sign-out.” Snoozing changes when the work needs your attention. An agent that’s already running can continue.

## Snooze related work

In a stream view, any stream with open sub-streams offers both **Snooze** (just that stream) and **Snooze with sub-streams** (or **Snooze stack** for stacked PRs). In the sidebar, a stream with open sub-streams has a **Snooze sub-streams** checkbox at the bottom of its snooze menu, checked by default; uncheck it to snooze only that stream. When snoozing from Overview without choosing a scope, a stream without a pull request snoozes its branch by default, while a stream with a pull request snoozes on its own so the rest of a PR stack stays visible. For a branch snoozed until activity, qualifying activity anywhere in that branch can wake it.

To return early, open the snoozed stream and use **Wake now**. If it inherited a parent’s snooze, choose **Wake this stream** to work on just that child, or wake the named parent to lift its branch snooze. A child with its own separate snooze keeps that schedule.
