---
title: Sub-streams
description: Divide a larger goal into pieces you can run and track independently.
sidebar:
  order: 2
---

A sub-stream is a stream with a parent. It has its own context, sessions, and next action. To add one, open the parent’s **Context** tab, find **Sub-streams**, enter a title, and choose **Add**. Select the new row to open it.

## Decide what belongs in a child

Suppose the parent is “Keep people signed in after an update.” Investigating the cause and reviewing the fix can happen in sessions on that stream. A separate piece such as “Check sign-in failures after release” makes a good child if it has its own owner, timing, or definition of done. Put the overall outcome in the parent and the specific question and evidence in the child.

In an **Issue** stream, **Build it now** adds a Delivery child titled "BUILD: " plus the Issue's title, with its plan, and starts building it. While that child is open, the Issue waits on it under **Waiting** and offers **Open build**. Any other open sub-stream, such as a child Issue, keeps it waiting too, with **Open sub-stream**. Issue streams plan; their Delivery children build. Once every child is archived and at least one was archived as done (not cancelled), the Issue archives itself. If a session in the Issue is still working or waiting, it stays open for you to archive.

A child created under **Sub-streams** starts with the parent’s repository and an empty intent. Add its instructions in its own Context tab. A new agent session gets a brief identifying its ancestors and direct children, so it can locate related work.

## Organize existing streams

Use **Parent** under a stream’s title to choose a parent. Once it has one, click the parent’s title to open it, or the pencil beside it to choose another parent or **Move to the top level**. You can also select several sidebar rows with **⌘-click** or a range with **Shift-click**. Control-click the selection to make them sub-streams of another stream, or to snooze, unsnooze, or archive them together.

## Read progress from the parent

The **Sub-streams** list shows each direct child’s next action and its pull request number when available. The summary tracks finished work and merged pull requests separately. Open a child to see what is holding it up.

Before archiving a parent, check which children still need attention. Archiving from the parent’s stream view also archives its open descendants. Move work that should continue independently to the top level or another parent first. [Complete and archive streams](/docs/streams/complete-and-archive-streams/)
