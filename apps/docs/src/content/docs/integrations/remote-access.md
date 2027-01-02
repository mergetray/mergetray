---
title: Remote access
description: Open and work in streams that live on another Mac over Tailscale or a direct address.
sidebar:
  order: 5
---

Remote access lets you open a stream that lives on another Mac and work in it from your own Mac. Code, worktrees, agent sessions, terminals, and state stay on the host Mac. Your Mac is a live view, not a copy.

## What you need

- MergeTray running on both computers with the same app version — either the desktop app or `mergetray-headless` on the host. If the versions differ, the connection is refused until both match.
- [Tailscale](https://tailscale.com) installed and signed in on the host (required so the host listener can bind to its Tailscale IP). Installing Tailscale on the client Mac enables automatic peer discovery and encrypted transport; clients without Tailscale can still pair by `host:port` over an SSH tunnel or another VPN.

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

## Run an always-on headless host

On a Mac Mini, Mac Studio, or headless box, you can run `mergetray-headless` in the background instead of keeping the desktop app open.

Build `mergetray-headless` from the source checkout that matches your client Mac’s MergeTray version (see [Run the headless engine](/docs/integrations/run-the-headless-engine/)). A default source build reports version `0.1.0` (matching a locally built desktop app). To pair with a released desktop client (such as `0.3.42`), check out that release tag and set `MERGETRAY_APP_VERSION` at build time so the advertised versions match:

```sh
git checkout v0.3.42
MERGETRAY_APP_VERSION=0.3.42 cargo build --release -p mergetray-core --features headless --bin mergetray-headless --locked
target/release/mergetray-headless --version
```

1. Enable remote access for a short data directory path (Unix sockets on macOS have a 103-byte path limit):

   ```sh
   mergetray-headless --data-dir "$HOME/.mergetray-host" remote enable
   ```

   Pass `--port <port>` if you need a port other than `47323`.

2. Start the engine in `serve` mode (ignores stdin EOF and runs until `SIGINT` or `SIGTERM`):

   ```sh
   mergetray-headless --data-dir "$HOME/.mergetray-host" serve
   ```

   Startup logs go to standard error and report the Tailscale bind address or any listener error. If Tailscale isn’t ready yet at boot, the engine logs the error and retries in the background until Tailscale comes up.

3. Confirm the listener is up and generate a one-time pairing code:

   ```sh
   mergetray-headless --data-dir "$HOME/.mergetray-host" remote status
   mergetray-headless --data-dir "$HOME/.mergetray-host" remote pair
   ```

   Enter that code on your client Mac under **Settings → Remote access**.

Use the remaining `remote` commands from any terminal on the host to manage access while the service runs (or while stopped):

```sh
mergetray-headless --data-dir "$HOME/.mergetray-host" remote devices
mergetray-headless --data-dir "$HOME/.mergetray-host" remote revoke <device-id>
mergetray-headless --data-dir "$HOME/.mergetray-host" remote pair --cancel
mergetray-headless --data-dir "$HOME/.mergetray-host" remote disable
```

### Run on macOS with `launchd`

Create `~/Library/LaunchAgents/com.mergetray.headless.plist` (replace `/Users/you` with your home path and point `ProgramArguments` at your built `mergetray-headless` binary):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN"
  "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>com.mergetray.headless</string>
  <key>ProgramArguments</key>
  <array>
    <string>/Users/you/.local/bin/mergetray-headless</string>
    <string>--data-dir</string>
    <string>/Users/you/.mergetray-host</string>
    <string>serve</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>StandardOutPath</key>
  <string>/Users/you/Library/Logs/mergetray-headless.out.log</string>
  <key>StandardErrorPath</key>
  <string>/Users/you/Library/Logs/mergetray-headless.err.log</string>
</dict>
</plist>
```

Load, check, and stop the LaunchAgent with `launchctl`:

```sh
launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/com.mergetray.headless.plist
mergetray-headless --data-dir "$HOME/.mergetray-host" remote status
launchctl bootout "gui/$(id -u)" ~/Library/LaunchAgents/com.mergetray.headless.plist
```

Check `~/Library/Logs/mergetray-headless.err.log` for startup logs, Tailscale bind addresses, and listener errors. On an always-on Mac, keep Tailscale signed in and prevent automatic system sleep in **System Settings → Energy** so remote sessions stay reachable.

## Work in remote streams

- **Woven sidebar and inbox:** Streams from connected Macs appear alongside your local streams. The same GitHub repository (`owner/repo`) registered on two Macs weaves into one group, and streams on another Mac show a device label.
- **Create a stream on another Mac:** When another Mac is connected, open the menu beside **New stream** to create a blank stream directly on **This Mac** or any connected Mac, or open **Quick stream** (**⌘⇧N**) and pick **New stream on**. On a fresh top-level stream before work starts, you can also change **Computer** under the title to move it to another connected Mac. Sub-streams stay locked to their parent’s machine. [Create and organize streams](/docs/streams/create-and-organize-streams/)
- **Host setup applies:** Agent sessions, workflows, and model lists for a remote stream run on the Mac where that stream lives. New sessions use the approval level remembered on this Mac when one is set, falling back to the host Mac’s configured default when none is sent. The action log on the host Mac records which device requested each remote action.
- **Terminals:** Terminals are takeover. If you open a terminal that’s already open on another Mac, the other view shows **Open on `<device>`** with **Take it back** to reclaim it. [Terminals](/docs/code/terminals/)
- **Offline hosts:** If the host Mac sleeps, quits MergeTray, or loses network, MergeTray briefly tries to reconnect. Once offline, its last known streams stay visible dimmed with an offline notice; actions on them report the offline error until the host comes back.

## What stays on this Mac

Only streams cross machines. Settings, workflows, triggers, search, metrics, worktrees, the action log, and Dingus the Oracle belong strictly to this Mac. Agents and automations act only on their own Mac’s streams.

## Current limitations

- **Local-only path actions:** **Open in Finder** and clickable local file links in session output are hidden on remote streams because those files live on the host Mac. Copying a worktree’s path still works.
- **Design previews:** Web previews (`localhost`) and iOS Simulator previews run on the host Mac and aren’t available on remote streams yet. [Design](/docs/code/build-previews/)
- **Host engine must be running:** Keep either the MergeTray desktop app open or `mergetray-headless serve` running on the host computer while you work remotely.
