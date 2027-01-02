---
title: What agents can do in MergeTray
description: Try prompts for delegating work, catching up across repositories, updating context, reviewing changes, and setting up routines and triggers.
sidebar:
  order: 3
---

Open a stream and [start a session](/docs/agents/start-and-continue-sessions/). Suppose people get signed out after an app update. Here’s how to ask an agent to coordinate the investigation in MergeTray.

## Delegate part of the work

> Create two sub-streams here. Start an agent in the first to reproduce the sign-out after an update. Leave the second, “Check the fix after release”, for me to start later.

Each [sub-stream](/docs/streams/sub-streams/) gets its own brief and sessions, inheriting the parent’s repository by default or targeting any registered repository MergeTray knows about. By default, the agent creates the child without starting work, and can start a session in it later. If the session fails to start, the child still exists. Open **Context → Sub-streams** to find it.

You can specify an agent, model and approval level. The delegating agent can’t explicitly select **Full access**. If it leaves the level unspecified, a child using the same provider inherits the parent session’s approval level, including **Full access**. A different provider uses its own default.

> Check the sub-streams. Which ones need me? Read the reproduction session, inspect its Git status and pull request checks, and summarize what worked. If it’s idle, send a follow-up asking it to add a regression test; if it’s still working, queue that request for the next turn.

An ordinary session can read full stream details (brief, linked sources, workflow progress, environment, sessions, and pull request summary), inspect a stream’s context doc and review comments, check tracked Git/worktree status and pull request facts (checks, review threads, and last-refreshed time), and request a fresh GitHub pull request sync.

When a delegated session is idle, failed, or ended, a coordinating agent can send a follow-up or retry the failed turn. While a delegated session is busy, the coordinator can steer it mid-turn (`steer_session`, where supported), queue or cancel a follow-up message, or interrupt and end the session. Reading a session (`read_session`) surfaces pending session approvals and questions, and calling `list_pending_approvals` also surfaces workflow human review gates (`workflowReviews`) and paused stream runs so the coordinator can report what awaits you without resolving approvals itself.

Coordinating agents can also manage stream titles, notes, labels, types (Issue or Delivery, with `set_stream_kind`; an Issue stream plans and never builds, so its agents create Delivery sub-streams instead; streams agents create are Delivery unless they ask for an Issue), involvement, linked issues, repository placement (before a worktree or PR exists), parent-child organization, unread markers (`mark_stream_read`), and lifecycle states — reopening, snoozing, marking done (with the same completion checks), cancelling/archiving, or discarding empty streams. An agent can't archive a stream while another session in it is still working or waiting for you. When it does archive one, MergeTray ends the stream's idle sessions and stops its previews, workflow runs, and terminals, and leaves the agent's own session to finish its turn. When an agent's change closes an Issue's last open sub-stream and at least one Delivery under it was done, MergeTray archives the Issue too, unless a session in the Issue is still working or waiting (an agent working in the Issue can call `resolve_stream` itself).

## Catch up and coordinate across repositories

> Find the “Refresh expired sessions” stream in our API repository. Read its latest session and compare its findings with the reproduction here. If both tests used an expired login, send a follow-up there or open a new top-level stream to track the server fix.

An agent can inspect stream details, context docs, review history, Git/worktree status, pull request checks and review threads, and session transcripts, including changed files, pending approvals, and queued messages. Long entries can be cut short. Reading a stream or session leaves your unread markers alone.

In **Settings → Agents → Agent MCP access**, four independent toggles control what ordinary sessions can reach:

- **Allow cross-stream reads** (on by default) lets an ordinary session list, search (`search_history`), and read streams, context docs, review history, Git/PR facts, sessions, child streams, workflow runs, and events across repositories in MergeTray, and refresh tracked pull requests. When off, stream-bound lists, searches, reads, and pull request refreshes stay within the current stream and its descendants; standalone routine runs (which create their own streams) remain visible whenever workflow inspection is enabled. Ordinary sessions can never search or read Dingus's own past chats or memory.
- **Allow cross-stream orchestration** (on by default) lets an ordinary session create top-level or cross-tree child streams, manage sessions, stream metadata, context docs/comments, and reviews, and start, retry, or stop stream workflows outside the current stream tree (including standalone routine runs started elsewhere once they own an out-of-tree stream). Direct review comment writes stay scoped to the agent’s own stream.
- **Allow running workflows** (on by default) lets an ordinary session start enabled routines and stream workflows on demand, inspect run progress and pending human review gates, and retry or cancel runs. Turning it off disables starting, retrying, and cancelling runs; read-only workflow and run inspection remains available while **Allow workflow and trigger configuration** is on. Human review decisions and **Full access** workflows stay human-only.
- **Allow workflow and trigger configuration** (on by default) lets an ordinary session inspect workflows, shared nodes, runs, and webhook trigger deliveries. It can draft, edit, pause, and archive workflows and triggers. It can also create and edit shared nodes and archive nodes used only by archived workflows or by no workflows. MergeTray asks before enabling a workflow, editing an enabled workflow, editing any workflow that uses Full access (before or after the change), or editing a shared node used by an enabled or Full-access workflow.

**Dingus the Oracle** is a workspace-wide agent that floats over the app. Press **⌘D** to hide him or bring him back. Use **Dock** beside him to keep his chat open at the left or right edge of the window. Choose his agent, model, and approval level in **Settings → Dingus**. His sessions always have cross-stream reads, cross-stream orchestration, workflow runs, and workflow configuration, whatever these toggles say. Regular coding agents keep their own permissions.

### His persona and how he talks to you

Dingus is calm, direct, and a little dry. He checks before he says something is done, recommends one option instead of listing them all, and pushes back once when a request looks risky. He never approves anything for you, and he asks before anything that can't be undone or that other people will see.

**Settings → Dingus** shows his prompt and lets you tune it:

- **Persona** is who he is and how he uses judgment. Choose **Edit** to write your own, or **Reset to default** to go back. If MergeTray's default changes after you customize it, the pane says so, and **View changes** shows the new default. Nothing is merged for you.
- **How he talks to you** is what he has learned about your tone: pace, how short you like answers, how casual you are, whether you swear. He mirrors your tone, never your opinions. He keeps these lines in the **How they talk** section of his **Memory** tab, and you can edit or delete them there. Lines he adds show up in **Memory** as unreviewed edits you can accept or undo, and **History** lets you inspect and restore earlier versions.
- **What Dingus is told** shows the full prompt a new conversation gets, part by part, with each part marked as default, customized, built in, learned, or live—including a short list of his most recent conversations so new chats keep continuity.

His hard limits and operating rules are built in and can't be edited. Changes apply to his next conversation, not the one already open. Dingus can also search his past conversations and workspace history (stream context docs and session transcripts) on demand with `search_history`, and **Past chats** in his panel lets you search and browse all past conversations. Provider-native auto-memory (such as Claude Code's `autoMemoryEnabled`) is turned off for Dingus so MergeTray stays the single source of truth when you switch providers.

**Asking Dingus about a stream.** Choose **Ask Dingus** from a stream's sidebar menu (right-click or **⋮**). His chat opens with the stream as a chip in the message box, so he knows exactly which stream you mean. Type your question after it, or press Backspace at the start of the text to remove the chip. To show him files or screenshots, drop them anywhere on his chat.

Dingus can also take the window where you ask. Say “open the checkout stream’s pull request” or “show me Settings → Agents”, and he opens a stream (at a tool such as **Pull Request**, **Design**, or **Sessions**, or at one of its sessions), the Overview and its lists, **Metrics**, **Automations**, a workflow, or a Settings pane. This only changes what the window shows. Regular coding agents can't move the window.

When Dingus names a stream in his chat, it shows as a small card with the stream's title, its next step, and its pull request number. Cards stay current as the stream changes. Click one to open the stream. An archived stream's card says **Archived**. A deleted stream's card is crossed out and doesn't open. Any agent that writes a `mergetray://stream/<stream id>` link in its reply gets the same card.

**Talking to Dingus.** The mic is in his chat. Voice uses OpenAI for hearing and speaking, so it needs an OpenAI API key: add one under **Settings → Dingus → Voice**. If you click the mic before adding a key, a short dialog says so, and **OK** opens that field. Your Keychain stores the key, and MergeTray uses it only for his voice. Choose a voice and adjust **Speaking speed** from 0.75× to 1.5× (default 1×). Use **Voice volume** to adjust speech without changing chimes, notifications or system volume. The default is 50%. Set it to 0% to mute speech or raise it above 50% for louder replies. Play a sample to hear your settings. Choose **Pause before sending** (**Quick**, **Balanced** by default, or **Patient**) to control how long Dingus waits after a finished sentence or a mid-thought pause before sending your turn; continuous speech isn't cut off mid-thought. Voice and speed changes apply the next time Dingus speaks; pause changes apply immediately.

Click the mic in his chat to start a hands-free conversation; a chime plays as the mic comes on, and again as it goes off. Talk and pause: a soft double tick says he heard you and is thinking, then he answers out loud in a sentence or two while his full reply appears in the chat, ending with a brief cue when details are left on screen. Talk over him to stop or redirect him (on Antigravity, what you say waits for his next turn, which he still answers out loud). Click the mic in the voice bar to mute and unmute. While the voice bar has focus (it takes it when voice starts, and again when you click his chat), **Space** does the same, and the bar shows the usual focus ring. Click or type anywhere else and Space types as usual there, with his voice still on; click his chat to get it back. While muted, nothing is recorded or sent, and the mic shows red. Press **End** or **Esc** to turn the mic off; it also turns off after two minutes without speech, not counting while he works or talks. Approvals still need a click. To show him an image or a document, drop it anywhere on his chat, paste it, or click **+** beside **End**. It waits above the voice bar and goes with the next thing you say ("what's wrong with this?"). Remove it with **×**, or click the arrow to send it now without speaking, which also works while muted. While the mic is on, an orange glow shows behind his button. What you say (as audio, only while you're talking) and what he says aloud (as text) go to OpenAI to be transcribed and spoken; MergeTray keeps no audio, only your words as your message.

## Wait for updates and run workflows

> Start our enabled “Release check” routine, wait for it to finish or reach a review gate, and summarize its findings here.

Coordinating agents can launch approved routines and stream workflows, check run status and pending human review gates, retry failed or stopped steps, and cancel runs without bypassing human review decisions or **Full access** restrictions. They can also follow MergeTray's event feed (`list_events`).

An agent that hands out work doesn't sit and wait for it. It names the sessions, streams, or workflow runs it cares about (`watch_events`) and ends its turn, and MergeTray wakes it when something happens there, such as a finished turn, a failure, an approval request, a workflow that stops, or a merged pull request. Dingus works this way too.

- **While it waits**, the session says what it's waiting for, such as “Waiting for 2 streams”, and the stream shows **Waiting for other work** under **Waiting**, unless something there needs you.
- **When there's news**, the session shows **MergeTray woke this session** and the agent carries on. **Show details** lists what happened. Each wait wakes the agent once, so it waits again if work is left.
- **To stop it waiting**, choose **Cancel** in the session. The work it was waiting for keeps going. Stopping or ending the session, or closing its stream, also cancels the wait.
- **While the stream is snoozed**, the agent isn't woken until the snooze ends.
- **After 10 wakeups in a row** without a message from you, MergeTray stops waking the agent and says so in the session. Send it a message to continue.

Waking an agent never answers an approval or question for you. An agent running a workflow step can't wait this way, because the step finishes when its turn ends. It can wait up to 30 seconds at a time instead (`wait_for_events`).

## Keep the brief current

> Read this stream’s context and open comments. Add the confirmed reproduction steps under “Approach”. Reply to the question about expired logins with the evidence and leave it open if we’re still unsure.

Agents can check [context history](/docs/streams/context-docs-and-comments/), edit sections and resolve or reopen threads. Edits save immediately in **Context**. Use **History** to restore earlier wording. An agent can attach a screenshot from its worktree directly. For an image outside it, MergeTray shows you the path and waits for approval. If the file isn’t there, the agent is told right away and you aren’t asked. If the copy fails after you choose **Approve**, you see the error, the request closes, and the agent is told.

## Review the fix locally

Before opening a pull request, choose **Agent review** when the stream offers it, or ask a coordinating agent to start a local review or re-review on a stream in its stream tree. During an active review, the agent can inspect a snapshot of the changes and post findings on specific lines in **Code**.

> Inspect the review rounds on the login sub-stream, start a local re-review after the fix, and check whether earlier findings were resolved.

An agent can inspect past review rounds, pinned snapshots, and local review threads, start a local review or re-review, or trigger a pull request re-review on an existing idle pull request review session (scoped to its stream tree by default, or any stream when **Allow cross-stream orchestration** is on). Earlier findings, pinned snapshots, and resolution history are preserved across rounds.

> Read the local review threads. Check whether the fix now preserves a valid login. Reply with the test evidence and resolve only the findings it addresses.

An agent can follow up on existing threads outside a review. Local replies stay in MergeTray. In a later [review round](/docs/agents/agent-reviews-and-findings/), the reviewer can compare snapshots and revisit earlier findings.

## Check an iOS app's screens

> Open the settings screen in the app and check that the new toggle is there and turns on. Fix it if it doesn't.

When the stream's [iOS app is running in Design](/docs/code/build-previews/#preview-an-ios-app), an agent can take a screenshot of the simulator and tap, swipe, and type on it, as you do. It can only use its own stream's simulator. Tapping needs AXe installed.

An agent can also restart its own stream's Design servers and hear their new addresses, for example after adding pages a running dev server didn't pick up. It can't restart another stream's.

## Set up repeat checks

> Draft a routine for the app repository. Every Monday at 9 am Pacific, check recent changes to sign-in and summarize any gaps in test coverage. Leave it off so I can review it.

A [routine](/docs/workflows/create-a-workflow/) creates a stream for each run. An agent can create its draft and inspect recent runs. To guide work in an existing stream, create a stream workflow under **Automate → Workflows → New workflow**. The agent can edit that workflow once you’ve saved it.

> Check the last deliveries for our release trigger. Why didn’t the latest delivery start a run? Update the conditions to match stable releases only, and pass the version to the task.

Agents can inspect recorded payloads and rejection reasons, configure [trigger conditions](/docs/workflows/choose-triggers-and-conditions/) and set up GitHub polling. Add HTTP and link sources yourself in the app to set their secrets. Agents can’t retrieve stored secrets through MergeTray. [Webhook setup](/docs/integrations/webhook-sources/) also covers connecting the sender.

## Know when MergeTray will ask

- An agent can save draft edits, pause a routine or permanently archive a routine without a separate approval. To activate a stream workflow, review its steps and choose **Turn on** yourself. Stream workflows can’t be paused.
- MergeTray asks before an agent enables or resumes a routine, edits an enabled workflow, edits any workflow that uses **Full access** (before or after the change), edits a shared node used by an enabled or **Full access** workflow, changes a trigger used by an enabled workflow or archives a stream workflow. Review the proposed change in the session. Choose **Approve** to apply it or **Decline** to keep the current settings.
- The agent MergeTray starts to work out a repository’s [Design servers](/docs/code/build-previews/) proposes them, and you approve them before they’re saved. Saving starts nothing. Other agents can’t change a repository’s servers.
- Only a person can start, retry, or cancel a workflow that uses **Full access**, or answer a workflow human review gate.

[Automatic steps in a stream](/docs/workflows/run-a-workflow-in-a-stream/) can work on files, run sandboxed commands in the worktree, and use local reviews and context. They decline requests for more access. They can’t delegate work, read session history or configure automation, even with the setting on. [Observation-only tasks](/docs/agents/choose-agents-models-and-permissions/) also lack those tools and can’t change MergeTray data.
