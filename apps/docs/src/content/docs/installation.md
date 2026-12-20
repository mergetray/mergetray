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

## App launch counts

Launch counting is on by default in releases that support it. MergeTray sends
one launch event with the app version to Plausible Analytics so we can count
opens by version. The event contains no account details, installation ID,
or workspace data.

Plausible uses your IP address to estimate your location and calculate a daily
visitor identifier. It does not store the raw IP address or use cookies or
persistent identifiers. See [Plausible’s data policy](https://plausible.io/data-policy).

To stop sharing, go to **Settings → General → Privacy** and turn off
**Share anonymous app launch counts** (you can also inspect the exact JSON
payload there), or set `DO_NOT_TRACK=1` or `MERGETRAY_TELEMETRY=0` in your
environment. Launch counting is also disabled automatically in CI environments
(`CI`, `GITHUB_ACTIONS`, etc.). Changes apply the next time you open MergeTray.
Turning off launch counts does not disable update checks.

## Website analytics

We use Plausible Analytics to count page views and download clicks on
mergetray.com, including the docs and updates pages. See
[Plausible’s data policy](https://plausible.io/data-policy).

## Where MergeTray keeps things

| What      | Where                                                      |
| --------- | ---------------------------------------------------------- |
| App data  | `~/Library/Application Support/com.mergetray.app/` |
| Worktrees | `~/.mergetray/worktrees/`                                  |

Updating or replacing the app leaves both in place. Upgrading from an earlier build that used `~/Library/Application Support/com.harvitronix.mergetray/` copies and migrates your database automatically on launch, leaving the old folder untouched as a backup.

:::tip
Back up the app data folder before you update. An update can change the database, and an older build can't open a newer database.
:::
