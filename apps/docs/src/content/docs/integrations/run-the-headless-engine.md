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
