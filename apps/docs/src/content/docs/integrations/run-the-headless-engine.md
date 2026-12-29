---
title: Run the headless engine
description: Start an isolated engine on macOS or Linux and send requests over standard input.
sidebar:
  order: 4
---

From a MergeTray source checkout on macOS or Linux, build the headless executable and start it in a terminal. Use a fresh, short directory path for your first run. The engine keeps its database and working folders there.

```sh
cargo build -p mergetray-core --features headless --bin mergetray-headless --locked
target/debug/mergetray-headless --data-dir "$(mktemp -d /tmp/mt.XXXXXX)"
```

Wait for the `ready` event. Its `database` path shows where the engine saved this run. Keep the parent directory path if you want to return to it later. The engine uses your installed tools and credentials and runs PR sync, workflows, and trigger listeners while the process is open.

## Send a first request

Paste this line into the running process and press Return.

```json
{"id":1,"method":"list_streams"}
```

The reply has the same `id` and a `result`. An empty list is expected in a fresh directory. Send one JSON object per line and give each request its own numeric ID. To inspect recent actions, send `{"id":2,"method":"action_log","limit":10}`. A request error includes an `error` field. Correct the request and send another line.

For a client script, keep reading standard output between requests. Events can arrive between replies. A `changed` event means you should query the state again. Use `attach_session` for live session events and `session_detail` for the saved transcript. Startup and diagnostic messages go to standard error.

## Stop and resume

Press **Ctrl+C** or close standard input to stop the engine, including its agents, terminals, and listeners. To resume, run the executable again with `--data-dir` and the same directory path. If startup reports that another runtime owns the directory, stop that instance or choose a different directory.

After an interruption, check `action_log` before resending a state-changing request. Its effects may have been saved even if your client missed the reply.

## Run as a background service (`serve`)

To run the engine without a stdio JSON client — for example, as an always-on remote host under `launchd` on macOS or `systemd` on Linux — pass `serve`:

```sh
cargo build --release -p mergetray-core --features headless --bin mergetray-headless --locked
target/release/mergetray-headless --data-dir "$HOME/.mergetray-host" serve
```

In `serve` mode, `mergetray-headless` ignores standard input EOF (so services with `/dev/null` stdin stay running), writes no JSON events to standard output, and stops cleanly on `SIGINT` or `SIGTERM`. Startup logs on standard error report the database path, device name, and Tailscale bind address or listener error.

Note that debug and release builds use separate database filenames (`mergetray-dev.sqlite` vs `mergetray.sqlite`) inside `--data-dir`, so use the same build flavor for `serve` and CLI subcommands against that directory. When pairing with a released desktop app (`0.3.N`), build from that matching release tag with `MERGETRAY_APP_VERSION=0.3.N` set in the build environment (check the embedded version with `mergetray-headless --version`).

## Manage remote access from the CLI

Use the `remote` subcommands against a data directory to configure and inspect remote hosting:

```sh
mergetray-headless --data-dir "$HOME/.mergetray-host" remote status
mergetray-headless --data-dir "$HOME/.mergetray-host" remote enable [--port 47323]
mergetray-headless --data-dir "$HOME/.mergetray-host" remote pair
mergetray-headless --data-dir "$HOME/.mergetray-host" remote pair --cancel
mergetray-headless --data-dir "$HOME/.mergetray-host" remote devices
mergetray-headless --data-dir "$HOME/.mergetray-host" remote revoke <device-id>
mergetray-headless --data-dir "$HOME/.mergetray-host" remote disable
```

- When the engine is running in `DIR`, these commands talk to it directly over a private `0600` admin socket so `enable`, `disable`, and `revoke` take effect immediately and `status` shows the live listener address or error alongside Tailscale status.
- When the engine is stopped, `status`, `enable`, `disable`, `devices`, `revoke`, and `pair --cancel` still work offline against `DIR`; `remote pair` requires a running engine so clients can redeem the code.

See [Remote access](/docs/integrations/remote-access/) for the macOS `launchd` LaunchAgent setup and how to pair from another Mac.
