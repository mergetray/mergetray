---
title: Choose agents, models, and permissions
description: Choose a provider and model, handle approvals, and configure observation-only tasks.
sidebar:
  order: 2
---

Open **Settings → Agents** to see which coding agents MergeTray finds on your Mac and choose the default for new sessions and workflows that leave the agent unspecified. MergeTray also uses this agent to suggest stream and session titles and prepare pull requests. When Antigravity is the default, it handles pull request preparation directly in a worktree session, while the first installed of Codex, Claude Code, and Pi handles background title suggestions. When starting a session, use the **Agent** and model controls to choose what runs that conversation.

If your default agent is missing, Settings still shows it as the default. Reinstall it or select **Make default** for another installed agent.

## Choose a provider and model

MergeTray works with **Codex**, **Claude Code**, **Pi**, and **Antigravity** through the tools installed on your Mac. Each uses its own sign-in or configured model provider. If one is missing, use its **Install guide**, finish installation and sign-in, then choose **Check again**. The [Getting started guide](/docs/) covers first-time setup.

For Antigravity, install a CLI release that supports `agy acp`, then sign in with `agy` or run `agy acp --login`. MergeTray reuses that sign-in and shows the models and thinking levels available to your account. [Google’s Antigravity ACP guide](https://antigravity.google/docs/cli/acp/)

The model picker shows choices for the selected provider. Leave the provider default selected if you have no preference. Choose a specific model and supported effort level when you want to reproduce a result with the same settings. In Settings, **Models in menus** lets you shorten the list. The provider’s default stays available. MergeTray rechecks the list as you work, so new models appear after your agent’s tool updates, without a restart.

When you first start Codex, Claude Code, or Pi in a repository, MergeTray asks whether to trust its agent config. For Codex, if your Codex user config (`~/.codex/config.toml`) already marks that repository as trusted, MergeTray treats it as trusted automatically without prompting. **Trust repository** allows project settings, hooks, extensions, and MCP servers across that repository’s worktrees. **Skip project config** keeps those settings off (including enforcing untrusted project config and hiding repository skills for Codex, even if Codex’s user config previously trusted the folder). MergeTray remembers your choice in **Settings → Repositories**, where you can change it before starting an agent or workflow.

Antigravity requires **Trust repository** before it can start or continue in a worktree. To change a saved choice, open **Settings → Repositories**. Antigravity sessions can use the MergeTray MCP tools available to the session.

For Codex, Claude Code, and Pi, skill or slash-command discovery and workflow launches use the same trust restrictions. In untrusted mode, Codex enforces untrusted project config and omits repository skills, and Claude Code uses user settings and the MCP servers MergeTray provides (personal Claude MCP servers are also skipped). A change to the trust setting takes effect when the next agent process starts.

If your organization deploys an exclusive `managed-mcp.json`, Claude Code rejects MergeTray’s session MCP configuration at startup. [Claude Code managed MCP configuration](https://code.claude.com/docs/en/managed-mcp#servers-passed-with-mcp-config-or-strict-mcp-config)

## Decide what to approve

Use **Approval** beside the model and effort controls to choose how the provider handles tool permissions. You can also set a default **Approval** level per installed agent in **Settings → Agents** for new sessions and person-started workflow steps that leave approval set to **Agent default**. Automatic workflow steps and routines never silently inherit Full access from an interactive default. MergeTray remembers the choice on the session and uses your last selection for new sessions with that provider. In an existing session, choose a level and send a follow-up. Codex applies the change on that turn. Claude Code, Pi, and Antigravity restart their agent processes and continue the same conversation.

- **Claude Code** offers Manual, Accept edits, Auto, and Plan. Manual and Accept edits still respect the permission rules you’ve configured in Claude Code.
- **Codex** offers Read only, Ask for changes, Auto in workspace, and Full access. Ask for changes sends requests to you when Codex needs to go beyond its workspace sandbox. Auto in workspace sends those requests to Codex’s automatic reviewer. Full access runs without a filesystem sandbox. Read only applies to Codex’s filesystem sandbox. For a workflow with restricted tools as well, use **Observation only**.
- **Pi** asks before edits outside the working folder. Choose **Ask before commands** to also require approval before shell commands.
- **Antigravity** offers Default, Accept edits, Auto (the default), Full access, and Plan. Default keeps Antigravity’s own mode. Accept edits lets it edit files in the workspace and still asks before shell commands unless your permission rules allow them. Auto allows workspace edits and sandboxed commands such as `ls` and `rg`. Antigravity can still ask before running commands outside the sandbox. Auto requires Antigravity CLI 1.5.4 or later and an account that offers it. Full access starts `agy acp` with `--dangerously-skip-permissions` so Antigravity auto-approves tool permission requests without prompting, while keeping MergeTray’s automatic-step MCP guard. Automatic Antigravity steps that don't choose an approval level run with Full access while **Allow Full access in automatic steps** in **Settings → Agents** is on (the default). Turn it off to run them in Auto unless the step explicitly sets Full access. If Antigravity reports that a mode is unavailable, choose Default. [Antigravity execution modes](https://antigravity.google/docs/cli/modes/)

When the provider requests approval, the session shows the operation and, when available, its command, reason, working directory, or requested permissions. Check the target before deciding. **Approve** (or **Approve once** when session approval is offered) allows that request. **Decline** refuses it. When offered, **Approve for session** also covers similar requests in that session.

For example, if you asked the agent to diagnose a failure and it requests permission to modify an unrelated folder, you can decline and explain what evidence you want it to collect.

## Configure a task that only observes

For a Codex workflow task that should inspect information, choose **Observation only (Codex)** in its permissions. Files are read-only. Shell execution, browser access, and MergeTray writes are disabled. If the task needs an external service, review the offered HTTP read tools and select the ones you trust. A monitor that reads deployment status can use that reader without gaining an ordinary coding session’s permissions.

## Control agent MCP access

In **Settings → Agents → Agent MCP access**, four independent toggles control what ordinary agent sessions can reach through MergeTray’s MCP server:

- **Allow cross-stream reads** (on by default): read streams, context docs, reviews, Git/PR facts, sessions, child streams, workflow runs, and events outside the current stream tree, and refresh tracked pull requests. When off, those reads and pull request refreshes stay within the current stream and its descendants.
- **Allow cross-stream orchestration** (on by default): create top-level or cross-tree child streams, orchestrate sessions and stream metadata, and start, retry, or stop stream workflows outside the current stream tree (review launches, context edits, explicit Full-access escalation, and resolving human approvals remain restricted).
- **Allow running workflows** (on by default): start enabled routines and stream workflows, inspect run progress and pending human review gates, and retry or cancel runs. Human review decisions and **Full access** workflows remain human-only.
- **Allow workflow and trigger configuration** (on by default): inspect, draft, edit, pause, and archive workflows and triggers. Enabling or editing active workflows still asks you first.

Automatic (`WorktreeOnly`) and observation sessions never receive these capabilities, even when the toggles are on.

## Choose how task buttons start sessions

In **Settings → Agents → Task sessions**, select a repository or **Streams without a repository**. For each listed task, choose **New session** or **Continue session**. Continuing uses the newest compatible session in the stream. Provider and permissions must match, and a busy session must finish first. Reviews continue earlier reviews. Tasks that require a structured result start a new session.

Automatic agent steps in an attached workflow can use Codex, Claude Code, Pi, or Antigravity with restricted MergeTray tools and no interactive approval prompts. A build or PR response that you start yourself uses your chosen agent and its usual permissions. [Run a workflow in a stream](/docs/workflows/run-a-workflow-in-a-stream/)
