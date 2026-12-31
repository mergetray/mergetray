---
title: Installation
description: Download, install, and update MergeTray on macOS.
---

MergeTray runs on Apple Silicon Macs with macOS 14 or later. There is no Intel build.

## Download and install

1. Open [mergetray.com/updates](/updates/) and choose **Download MergeTray for Apple Silicon**. This downloads `MergeTray.app.tar.gz`.
2. Double-click the archive in Finder to extract `MergeTray.app`. If your browser already extracted it, skip this step.
3. Drag `MergeTray.app` into your Applications folder.
4. Open MergeTray.

:::caution[Development builds]
These are development builds. They are signed with a Developer ID and notarized by Apple, so macOS should open them normally. If macOS blocks the app, don't override it. Report the exact message instead.
:::

Once it's open, the welcome screen takes you through the rest. See [Getting started](/docs/).

MergeTray uses absolute directories from your login shell's `PATH` to find Git, GitHub CLI, and agent tools. If a tool is missing, check that its installation directory is listed with a full path.

## Update

MergeTray checks for a new build when it starts and every 30 minutes after that.

1. When a build is ready, **Update available…** appears at the bottom left.
2. Choose it to read the release notes.
3. Choose **Update and restart**.

To check yourself, open Settings → General.

Before it updates, MergeTray shows how many terminals and streams are running. Updating interrupts running agents and terminals, and new actions and automatic steps wait while the app is replaced. Finish or stop any work you want to keep first.

### Try preview builds

Previews are builds of MergeTray's main branch, made before they are promoted to Stable. They get fixes and features sooner, and break more often.

To get them, open Settings → General and set **Channel** to **Preview**. You still choose when to update, and a **Preview** tag appears next to the version at the bottom of the sidebar while you're on the Preview channel.

You keep the same streams, settings, and worktrees. If you switch back to **Stable**, you stay on your current preview until a newer release is promoted to Stable.

## Anonymous usage pings

Usage pings are on by default in releases that support them. MergeTray sends a
ping on launch (and once every 24 hours while open) with a randomly generated
installation ID and your app version so we can count active installs
(DAU/WAU/MAU) and version adoption. No account details, IP addresses, hardware
identifiers, or workspace data are collected or stored.

To stop sharing, go to **Settings → General → Privacy** and turn off
**Share anonymous usage pings** (which clears your stored installation ID
immediately; you can also inspect the exact JSON payload there), or set
`DO_NOT_TRACK=1` or `MERGETRAY_TELEMETRY=0` in your environment. Pings are also
disabled automatically in CI environments (`CI`, `GITHUB_ACTIONS`, etc.).
Turning off telemetry does not disable update checks.

## Website analytics

We use Plausible Analytics to count page views, download clicks, and clicks on
links to other sites from mergetray.com, including the docs and updates pages. See
[Plausible’s data policy](https://plausible.io/data-policy).

## Where MergeTray keeps things

| What      | Where                                                      |
| --------- | ---------------------------------------------------------- |
| App data  | `~/Library/Application Support/com.mergetray.app/` |
| Worktrees | `~/.mergetray/worktrees/`                                  |

Updating or replacing the app leaves both in place. Upgrading from an earlier build that used `~/Library/Application Support/com.harvitronix.mergetray/` copies and migrates your database automatically on launch, leaving the old folder untouched as a backup.

:::tip
An update can change the database, and an older build can't open a newer one. MergeTray copies the database to `backups` in the app data folder before it does this, and keeps the last two copies.
:::
