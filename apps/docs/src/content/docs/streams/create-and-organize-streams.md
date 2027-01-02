---
title: Create and organize streams
description: Start a piece of work, choose its repository, and find it again.
sidebar:
  order: 1
---

Press **⌘N** to create a stream. Give it a title you’ll recognize in the sidebar, then use **Context** to describe the outcome you want. You can come back to it later or start an agent session when you’re ready.

## Capture an idea

1. Choose **New stream** or press **⌘N**. The new stream opens on its Context tab with the title ready to edit.
2. Name the work. “Keep people signed in after an update” gives you something to look for when you have several streams open.
3. Check **Repository** under the title. Choose the repo that owns the work, or **No repository** for a standalone stream. You can change this choice before work starts, here or from the repository name in the first session's heading (“What should we build in …?”), where you can search your repositories, add one, or work without one. Once the repository is locked, its name appears as plain text.
4. Check **Type**. **Issue** (the default) documents an issue or writes a plan; build it in Delivery [sub-streams](/docs/streams/sub-streams/). **Delivery** builds and ships a change. A sub-stream of an Issue, a stream from a GitHub issue, and a stream you start work on right away are Delivery. Linking an issue or a pull request to an Issue stream makes it Delivery. A stream with commits, uncommitted changes or a pull request stays Delivery, and so does one that's building right now. **Label** is separate: your own name for the work, such as Epic or Project, and it changes nothing about how the stream works.
5. Write down what you know. A reproduction step, a link to an issue, or a sentence about what success looks like is enough to pick up the thread later. If you leave a newly created stream completely empty, with no title either, MergeTray discards it.

## Start with an agent

Use **Quick stream** (**⌘⇧N**) when you already know what to ask. Enter the request, choose a repository, and select **Start**. MergeTray creates a stream and sends your request as its first session prompt. If the session fails to start after the stream was created, choose **Retry start** or **Open stream** to keep working in it.

When another Mac is connected through [Remote access](/docs/integrations/remote-access/), a menu beside **New stream** lets you create a stream directly on **This Mac** or any connected Mac (or open **Quick stream**). On a fresh top-level stream before work starts, you can also change **Computer** under the title to move it to another connected Mac, and **Quick stream** (**⌘⇧N**) includes a **New stream on** picker. Sub-streams stay locked to their parent’s machine.

## Find the work again

Group the sidebar by **Repository** to browse related work or by **Attention** to see what needs a response. Press **/** outside a text field to search stream titles and intents. Press **Return** to open the first match. Inside a stream, **⌘F** finds visible text in that view.

To keep a long-running stream anchored at the top while other work comes and goes, choose **Pin** from its sidebar menu (right-click or **⋮**) or click the pin button in the stream header. In **Attention**, open unsnoozed pinned streams appear in a **Pinned** group at the top (one per section when **Split attention by phase** is on), while still keeping their live status and counting in Overview and **⌘J**. In **Repository**, pinned streams stay at the top of their repository group (and pinned sub-streams stay at the top of their siblings) with a pin marker. Choose **Unpin** to return a stream to its usual order.

To split sidebar streams into **Planning** and **Delivery** sections, turn on **Split attention by phase** under **Settings → General → Alpha**. With it on, a new stream starts in Planning and moves to Delivery when you choose **Build it**, an agent starts building what you asked for, or you attach a pull request. Hover a section's icon to see a chevron, and click the section to expand or collapse it. Both sections are always highlighted, and **New stream** (+) sits on the Planning row. A sub-stream whose parent is in the other section shows at the top level of its own section.

A new session in the same stream can continue toward the same outcome. If part of the work needs its own goal and progress, give it a [sub-stream](/docs/streams/sub-streams/).

New repository streams use that repository’s default workflow. The initial default is **Manual**. If you change the repository before work starts, the stream switches to the new repository’s default. If the new workflow lacks the current stage, the stream stays in its original repository. A workflow you picked yourself stays if it also works in the new repository. MergeTray also keeps compatible workflows from older versions that didn’t record who chose them. Moving to **No repository** removes a workflow that came with the old repository. If you stopped the workflow, it stays stopped. Open **Workflow** to see the current step and where it next needs you. [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/)
