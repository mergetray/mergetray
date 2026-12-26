---
title: Remote access
description: Open and work in streams that live on another Mac over Tailscale or a direct address.
sidebar:
  order: 5
---

Remote access lets you open a stream that lives on another Mac and work in it from your own Mac. Code, worktrees, agent sessions, terminals, and state stay on the host Mac. Your Mac is a live view, not a copy.

## What you need

- MergeTray running on both Macs with the same app version. If the versions differ, the connection is refused until both Macs match.
- [Tailscale](https://tailscale.com) installed and signed in on the host Mac (required so the host listener can bind to its Tailscale IP). Installing Tailscale on the client Mac enables automatic peer discovery and encrypted transport; clients without Tailscale can still pair by `host:port` over an SSH tunnel or another VPN.

MergeTray uses your installed `tailscale` CLI and never bundles it.

## Turn on hosting on the host Mac

1. Open **Settings → Remote access**.
2. Under **This computer**, check **Device name**. Edit it and choose **Save** if you want a recognizable name (such as `Mac Studio`).
3. Under **Host remote access**, turn on **Allow remote access to this computer**. MergeTray binds only to this Mac’s Tailscale IP (default port `47323`), never `0.0.0.0`.
4. Confirm **Host listener** shows **Listening** and its address. If Tailscale isn’t running, MergeTray reports the error here.
5. Under **Pairing code**, choose **Generate pairing code**. MergeTray creates an 8-character single-use code with a countdown. Codes are only shown once when generated; choose **New code** or **Cancel code** if needed.

## Pair from your other Mac

1. Open **Settings → Remote access** on the Mac you want to work from.
2. Under **Pair a computer → Tailscale peers**, find the host Mac and choose **Pair** (choose **Refresh** if it just came online). Enter the pairing code and choose **Pair**. Leave **Port** blank for the default (`47323`).
3. To connect over an SSH tunnel or another VPN instead of Tailscale discovery, choose **Pair by address**, enter the host’s `host:port` (for example, `100.64.0.1:47323` or `127.0.0.1:47323`) and the pairing code, and choose **Pair**.

Once paired, the host appears under **Connected computers** with its live status (**Connected**, **Reconnecting**, **Offline**, **Disconnected**, or an error). Use **Connect**, **Disconnect**, **Re-pair**, or **Remove** there to manage the connection.

On the host Mac, paired clients appear under **Paired computers**. Choose **Revoke** to disconnect a computer immediately and delete its token. You’ll need a new pairing code to connect it again.

## Work in remote streams

- **Woven sidebar and inbox:** Streams from connected Macs appear alongside your local streams. The same GitHub repository (`owner/repo`) registered on two Macs weaves into one group, and streams on another Mac show a device label.
- **Create a stream on another Mac:** In **New stream** or **Quick stream** (**⌘⇧N**), use **New stream on** to pick **This Mac** or any connected Mac that has the selected repository. Sub-streams stay locked to their parent’s machine. [Create and organize streams](/docs/streams/create-and-organize-streams/)
- **Host setup applies:** Agent sessions, workflows, and model lists for a remote stream run on the Mac where that stream lives. New sessions use the approval level remembered on this Mac when one is set, falling back to the host Mac’s configured default when none is sent. The action log on the host Mac records which device requested each remote action.
- **Terminals:** Terminals are takeover. If you open a terminal that’s already open on another Mac, the other view shows **Open on `<device>`** with **Take it back** to reclaim it. [Terminals](/docs/code/terminals/)
- **Offline hosts:** If the host Mac sleeps, quits MergeTray, or loses network, MergeTray briefly tries to reconnect. Once offline, its last known streams stay visible dimmed with an offline notice; actions on them report the offline error until the host comes back.

## What stays on this Mac

Only streams cross machines. Settings, workflows, triggers, search, metrics, worktrees, the action log, and Dingus the Oracle belong strictly to this Mac. Agents and automations act only on their own Mac’s streams.

## Current limitations

- **Local-only path actions:** **Open in Finder** and clickable local file links in session output are hidden on remote streams because those files live on the host Mac. Copying a worktree’s path still works.
- **Design previews:** Web previews (`localhost`) and iOS Simulator previews run on the host Mac and aren’t available on remote streams yet. [Design](/docs/code/build-previews/)
- **Host must be open:** MergeTray must be open on the host Mac while you work remotely.
