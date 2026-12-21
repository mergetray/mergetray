---
title: Run a workflow in a stream
description: Choose Manual or Semi-automatic, handle review stops, and move a stream to a new workflow version.
sidebar:
  order: 1
---

Open a repository stream and choose its workflow beside the title. New streams you open use the repository’s **Default workflow** (initially **Manual**), and teammate pull requests use its **Teammate PR workflow** (initially **Teammate PR**). You can use the picker to switch workflows on any open stream.

For streams started by a routine, **Workflow** shows the routine’s steps and any planned handoff while the routine runs. After a handoff, the tab shows the attached workflow and the workflow picker becomes available. If the routine stops without reaching a handoff — or if no workflow is loaded for a stream — the tab shows a minimal **Fallback workflow** (Work → Pull request → Done) with a notice explaining why it loaded, alongside open items and recent activity.

## Take a change from planning to a pull request

1. Use **Planning** to investigate or refine the change. Choose **Plan** to have an agent write the plan into the context doc (the workflow stays at Planning), or **Build it** to start implementation. If you chat in a session without changing code, the stream stays in Planning. When a session other than a Plan session decides to build what you asked for, or changes code, MergeTray moves the workflow into **Build**, records that session as the build session for later steps, and waits until you choose **Ready for review** to advance.
2. In **Manual**, start each agent step yourself. In **Semi-automatic**, after the build, the step’s agent (or your default agent) reviews the changes, fixes findings and reviews again. **Address comments** reuses the **Build** session for both local and pull request fixes. If that session is unavailable, the step starts a new one. Reviews run in separate sessions. Open **Workflow** to see the current step and where it next needs you, and expand **Steps so far** to inspect completed steps and open their sessions.
3. Choose **Create PR** when you’re ready, or ask an agent to open a pull request from the stream’s branch. In **Semi-automatic**, the workflow waits for you to open the pull request after the agent review, though interactive agent sessions can still open, push to, and edit pull requests when asked. If the build left no changes (no commits past the base branch and nothing uncommitted), a clean review goes back to **Build** instead of asking for a pull request. You can open or update a pull request without first completing a local review when the workflow offers that action.
4. Once a pull request is open, the workflow’s **State actions** take over for PR conditions such as merge conflicts, failing checks, requested changes, open review comments, and branch updates. Multiple actions can match the same state (such as **Merge base branch** and **Rebase branch**) so you can pick the one you want. **Agent review** stays available on your pull request until an agent has reviewed it, even while checks run, comments are open, a review is requested or it's a draft, so a pull request that skipped the local review can still get one. It isn't offered once the pull request is set to merge automatically or is in the merge queue. It runs only when you choose it, and it leads only when nothing else comes first. A workflow of your own that sets **Agent review** to **Automatic** starts it only when it's the next step: not on a draft, while checks run, or with comments open. The finished review is posted to the pull request. **Create PR** leaves the stream header as soon as the pull request opens. If GitHub could already merge the pull request but another step comes first, such as an agent review, the header shows **Merge** beside that step, and you can click it. Until GitHub could merge it, **Merge** is disabled, with a spinner while checks run or an agent is working. Hover it to see why it's waiting. With **Merge** in the header, pending or ready, the header shows up to one active workflow action. When the pull request is ready to merge, the header shows **Merge** or **Merge when ready**. Otherwise, it shows up to two active workflow actions. Open **More** for additional actions and branch updates, or **Workflow** for the full list. Ambient Git and GitHub operations (**Commit**, **Create PR**, **Update PR**, **Ready for review**, **Request review**, **Merge**, **Open on GitHub**) live in the **Git / PR** menu beside **Snooze / Archive** and in the **Code** and **Pull Request** tabs. MergeTray finishes the run when it observes the merge. **Semi-automatic** also archives the stream then, stopping any of its own steps that are still running; if you have the stream open, MergeTray returns you to the overview. It leaves the stream open if another session is still working or waiting for you; **Manual** leaves archiving to you. To change this in your own workflow, open its **Merged** end step and set **Mark the stream done**. A closed, unmerged PR needs your attention. While an agent is working, workflow actions wait for it to finish.

## Choose a different step

When the workflow is waiting for you, select another step on the graph. Choose **Start** to run an agent step, or **Move here** to make the selected step current and see its actions.

If you build in a manual session instead of clicking **Build it**, enable **Workflow suggestions** in **Settings → Agents**. When a completed turn and local changes indicate the build is ready, MergeTray automatically advances the workflow to **Agent review** (starting it immediately when **Agent review** is automatic, or waiting for you to start it in **Manual**). If you stopped the workflow, MergeTray leaves it paused and offers **Move to Agent Review** instead.

## When an automatic review stops

A clean review covers the current changes and comes from a session that recorded no file changes, with no findings left open. Open nits count too, so they start a fix round like any other finding. The fixing agent can mark a nit or suggestion **Won’t fix**. If it marks a blocking finding **Won’t fix**, resolve or reopen it yourself before continuing.

The preset allows three rounds and stops early if a round fixes nothing or a fixed finding returns. Read the reason in **Workflow**. Continuing starts a fresh count. **Stop** interrupts active work. **Run again** retries a failed or interrupted step when offered. **Take over** switches the stream to Manual.

Automatic Claude Code and Pi fixes can’t run your repository checks, but the review loop doesn’t stop for them. **Open the pull request** and **Update the pull request** remind you to run your checks first, and so does any stop in the loop. The reminder clears once the pull request is opened or updated.

Automatic agent steps in an attached workflow use the step’s chosen agent (Codex, Claude Code, Pi, or Antigravity) or your **Default agent** from **Settings → Agents**.

Automatic steps decline requests for more access. Codex uses its workspace sandbox with network access disabled. Claude Code and Pi use guarded file tools and the MergeTray bridge without shell access. Antigravity requires **Trust repository** and runs with `--dangerously-skip-permissions` when **Full access** is explicitly configured on the step or when **Allow Full access in automatic steps** is on in **Settings → Agents** (the default). With that setting off, it runs in its **Auto** mode unless the step chooses Full access. Automatic steps never inherit Full access from interactive defaults, and MergeTray still limits their MCP tools to worktree reviews and context; its ACP tool and MCP boundaries are not yet independently enforced by MergeTray. Reviews can read the pinned diff and previous review diff through MergeTray. The default time limit is 120 minutes. Steps you start, including **Build it** and manual PR actions, use your chosen agent and session permissions.

Automatic Pi uses a separate profile with your saved login and models from `models.json`. It skips your extensions, MCP servers and background downloads. File search uses `fd` and `rg` already installed on your PATH. For automatic steps, use saved logins, environment variables or literal credentials in Pi’s configuration. Shell-backed credentials require **Agent on click**.

## Switch workflows or change the repository default

Use the picker beside the stream title to switch. If a step is running, it finishes before the switch. The new workflow continues at the current stage with a fresh loop count. The picker explains when a workflow is unavailable.

To set the defaults for future streams, open **Settings → Repositories**, select the repository, and choose a **Default workflow** (for your streams) and a **Teammate PR workflow** (for pull requests opened by teammates). Both menus show workflows that are turned on for that repository. Existing streams keep their workflow.

## Build your own workflow

Open **Automate → Workflows → New workflow** to create a stream workflow, or choose **Make a copy** beside **Manual**, **Semi-automatic**, or **Teammate PR**. A stream workflow can have a **Flow** graph, a **State actions** list, or both:

- **Flow** guides a stream through staged steps from **Planning** through **Build**, **Local review**, and **Pull request** to **End**. Remove flow steps in the settings pane if you only need state-driven actions (like **Teammate PR**).
- **State actions** pair a stream state (such as **Merge conflicts**, **Checks failing**, **Review requested from you**, or **Branch update available**) with an agent task or shared node. Set each rule to **Manual** (shown as a button whenever the state holds) or **Automatic** (runs one at a time in list order while the stream is idle). When your workflow also has a **Flow**, a state action can optionally hand off to a flow step (such as **Agent review**) after it finishes.

On the canvas, select a step to choose its **Stage**, **When it runs**, and **Session**. **Starts this stage** marks the entry point for a stream that reaches that stage. Planning always waits for you. For an agent task, choose whether it starts a fresh session, runs in the same session as another step (such as **Planning** or **Build**), or keeps the same session across rounds in a loop. For an automatic agent task you can set **Time limit in minutes**.

Use a **Check** to route the stream on review findings or pull request conditions such as failing checks, conflicts, open comments or requested changes. If several conditions match, the most urgent takes priority. **Otherwise** handles the case where none match.

Select a connection leaving a check to set **Limit how often this repeats**, the number of **Rounds**, and **When it stops**. Choose **Ask me** or a step to visit when the loop stops. A blocking finding that an agent declines to fix always comes back to you.

Save the draft. Review the steps that will run automatically and choose **Turn on** to make it available to streams. Once turned on, saving edits updates the live workflow directly. Streams already using an older revision keep it; to adopt the revision in one of those streams, open its workflow picker and choose **Update … to the new version**.

To retire a custom workflow, switch any active streams and repository defaults away from it, and change or archive any routine that hands off to it, then choose **Archive** from **Automate → Workflows** or the workflow editor’s **Workflow actions** menu.
