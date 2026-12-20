---
title: Getting started
description: What MergeTray is, what you need, and how to set up your first stream.
---

MergeTray is a macOS app for running coding agents across many pieces of work at once.

Each piece of work is a **stream**. A stream keeps its intent, agent sessions, terminal, and pull request together. Pick any stream and you can see where it stands and what to do next.

:::note
MergeTray is in early development. Builds are development builds, and things change often.
:::

## What you need

- An Apple Silicon Mac running macOS 14 or later.
- Git, and a Git repository on your Mac.
- The [GitHub CLI](https://cli.github.com), signed in, to work with pull requests. Run `gh auth login` if you haven't.
- A coding agent: Codex, Claude Code, Pi, or Antigravity. MergeTray can help you install one during setup.

MergeTray uses the tools already installed on your Mac. It doesn't bundle Git, the GitHub CLI, or an agent, and each agent runs with your own sign-in.

## Install

Download the latest build and move it to your Applications folder. See [Installation](/docs/installation/).

## Set up

The first time you open MergeTray, the welcome screen walks you through three steps.

### 1. Connect a coding agent

The welcome screen checks which agents are installed and whether they're signed in.

| Agent       | What it uses                             |
| ----------- | ---------------------------------------- |
| Codex       | Your ChatGPT subscription                |
| Claude Code | Your Claude subscription                 |
| Pi          | The model providers you set up for it    |
| Antigravity | Your Google sign-in from Antigravity CLI |

- To add an agent, choose **Install via terminal** and press Return to run its official installer. Once it's installed, choose **Sign in via terminal** to open a fresh shell with the updated `PATH`.
- If an agent is already installed but not signed in, choose **Sign in via terminal** and press Return to sign in.

If you have more than one ready agent, pick which is the default for new sessions.

### 2. Add a repository

If Git isn't installed or the GitHub CLI isn't installed or signed in, the welcome screen surfaces setup cards here so you can install or sign in via terminal before choosing a repository. The GitHub CLI is optional, and is needed for GitHub issues, pull requests, GitHub triggers, and GitHub repositories whose `origin/HEAD` isn't set locally.

Choose **Choose a folder** and pick an existing Git repository on your Mac. A remote is optional.

A stream that needs files gets its own Git worktree, created from the repository's default branch.

### 3. Create your first stream

Choose **New stream**. MergeTray opens a new stream where you can name the work, write context, or link a GitHub issue.

Later, **New stream** (⌘N) does the same from anywhere in the app.

## Next

- [Installation](/docs/installation/): download, update, and where MergeTray keeps its data.
- [What agents can do in MergeTray](/docs/agents/what-agents-can-do-in-mergetray/) has prompts to try in your first session.
- [Choose what to automate](/docs/workflows/automate/) to guide a change through review, start a routine or share instructions across workflows.
