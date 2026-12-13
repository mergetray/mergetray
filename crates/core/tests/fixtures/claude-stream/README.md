# Claude Code stream-json fixtures

Real traffic between a host and the Claude Code CLI (2.1.288) in headless
stream-json mode, recorded by `crates/core/tests/record_claude_stream.rs`:

```sh
cargo test -p mergetray-core --test record_claude_stream -- --ignored            # every scenario
cargo test -p mergetray-core --test record_claude_stream -- --ignored steering   # one
```

Each scenario runs `claude` in a throwaway git repository with Haiku and tiny
prompts (about $0.02 a scenario), then rewrites its `transcript.ndjson`. A failed
run is written to `target/tmp/claude-stream-failed/` instead.

Every process is started with:

```text
claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --model haiku
  --setting-sources project --strict-mcp-config
  --permission-prompt-tool stdio --session-id <uuid>     (or --resume <uuid>)
```

`--setting-sources project --strict-mcp-config` keep the recording account's
hooks, permission rules, and MCP servers out of the traffic. Like MergeTray, the
recorder doesn't pass `--permission-prompts`: Claude Code 2.1.241 rejects
it (2.1.331 has it), and `host` is its default there. Fixtures recorded earlier still
show `--permission-prompts host` in their argv.

## Format

One JSON object per line, in the order the recorder saw it:

- `{"from":"host","message":{...}}`: a line written to Claude Code's stdin.
- `{"from":"claude","message":{...}}`: a line from its stdout.
- `{"from":"stderr","line":"..."}`: a line from its stderr.
- `{"from":"recorder","note":{"event":"start","argv":[...]}}` and
  `{"event":"exit","code":N}`: process boundaries. `resume` has two processes.

Object keys are sorted (the recorder parses and re-serializes each line).

Scrubbed: the repository path is `{{REPO}}` (and `{{REPO_SLUG}}` in Claude Code's
project folder names), the home directory is `{{HOME}}`, `/tmp/claude-<uid>`
paths use `{{UID}}`, contiguous `input_json_delta` chunks that split a scrubbed
path are coalesced before replacement, the initialize response's `account` is a
placeholder, `pid`, `messaging_socket_path`, rate limit times and utilization,
and thinking `signature`s are replaced, custom/non-built-in agents, commands,
skills, and plugins are filtered out, Anthropic message/request/tool-use IDs and
session/event UUIDs are mapped to deterministic placeholders, and the remaining
catalog lists keep their first 3 entries. The recorder fails if the home
directory, user name, temp path, UID path, real Anthropic IDs, or a
non-placeholder email remains.

## Scenarios

| Folder | What happens |
| --- | --- |
| `plain-reply` | "Reply with exactly: ok" |
| `bash-command` | `echo hello`, which runs without a prompt |
| `file-edit` | Read (no prompt), then Edit, approved through `can_use_tool` |
| `approval-allowed` | `touch probe.txt` asks; the host allows it |
| `approval-denied` | the same; the host denies it with a message |
| `approval-without-prompt-tool` | the same, without `--permission-prompt-tool stdio` |
| `ask-user-question` | AskUserQuestion with two options; the host answers "Blue" |
| `ask-user-question-multi-select` | a multi-select AskUserQuestion; the host answers "Cheese, Olives" |
| `interrupt-mid-tool` | `interrupt` while `sleep 20; echo finished` runs |
| `steering` | a second user message while `sleep 5` runs |
| `turn-fails` | `set_model` with an unknown model, then a turn on one |
| `control-settings` | `set_model` and `set_permission_mode acceptEdits`, then an edit with no prompt |
| `resume` | a turn, exit, then `--resume` the same id and ask about it |
| `subagent-activity` | foreground Agent subagent reads `notes.txt` and runs `sleep 5` |

## Messages seen

Host to Claude Code:

- `user`: `{"type":"user","message":{"role":"user","content":"..."},"parent_tool_use_id":null,"session_id":""}`.
- `control_request` with `request.subtype` `initialize`, `interrupt`,
  `set_model` (`model`), and `set_permission_mode` (`mode`). The host picks
  `request_id`.
- `control_response` answering a `can_use_tool` (below).

Claude Code to host:

- `control_response`: `{"response":{"subtype":"success"|"error","request_id":...,"response":{...}}}`.
  `initialize` returns `commands`, `agents`, `models` (aliases with resolved
  versions), `account`, `pid`, `current_permission_mode`, output styles, and
  more. `interrupt` returns `{"still_queued":[]}`, `set_permission_mode`
  returns `{"mode":...}`, and `set_model` returns no `response`.
- `system`: `init` (tools, model, `permissionMode`, `cwd`, `session_id`,
  `claude_code_version`), `status` (`"status":"requesting"` before each model
  call; `permissionMode` after a mode change), `thinking_tokens` (estimates),
  `task_started` / `task_notification` around longer Bash commands,
  `permission_denied`.
- `stream_event`: raw Messages API events (`message_start`,
  `content_block_start`/`_delta`/`_stop`, `message_delta`, `message_stop`),
  with `parent_tool_use_id` and `session_id`.
- `assistant`: one per content block, not one per message (see below).
- `user`: tool results (`message.content[].type == "tool_result"`) with a
  structured `tool_use_result`, and synthetic interruption notes.
- `rate_limit_event`: once per turn.
- `control_request` with `request.subtype` `can_use_tool`.
- `result`: once per turn, with `subtype`, `is_error`, `result` (final text),
  `terminal_reason`, `num_turns`, `usage`, `modelUsage`, `total_cost_usd`,
  `permission_denials`.

## Surprises

- **Host prompts need the prompt tool.** Without
  `--permission-prompt-tool stdio`, a command that needs approval is denied at
  once: a `system` `permission_denied`, an error `tool_result`, and the turn
  goes on (`approval-without-prompt-tool`). AskUserQuestion isn't even in
  `init.tools` then. With the flag, prompts arrive as `can_use_tool`.
- **`system/init` comes after the first user message**, not after
  `initialize`. In `control-settings`, `set_model` and `set_permission_mode`
  are answered before any `init`. The initialize response comes first and has
  the account and model list.
- **The host's user messages are never echoed.** Every `user` line from Claude
  Code is a tool result or a synthetic note.
- **One `assistant` line per content block.** A message with thinking and a
  tool call produces two `assistant` lines with the same `message.id`, each
  holding only its own block, sent before that block's `content_block_stop`
  stream event. Haiku's thinking is an empty string plus a signature.
- **`can_use_tool` comes after the `assistant` tool_use line**, with a
  Claude-chosen UUID `request_id`, `tool_name`, `display_name`, `input`,
  `description`, `tool_use_id`, `permission_suggestions` (`addRules` to
  `localSettings`, `addDirectories`, `setMode acceptEdits`), and for Bash file
  writes a `blocked_path`. Read-only commands (`echo`, `sleep`) and Read don't
  ask; `touch` and Edit do.
- **Answers** are `control_response`s with the request's id:
  - allow: `{"behavior":"allow","updatedInput":<the input, possibly edited>}`.
  - deny: `{"behavior":"deny","message":"..."}`. The message becomes the
    `tool_result` text (`is_error: true`), the turn continues, and the
    `result` is still `success` but lists the call in `permission_denials`.
- **AskUserQuestion is a `can_use_tool`** with `requires_user_interaction:
  true` and `input.questions[]` (`question`, `header`, `multiSelect`,
  `options[].label`/`description`). Answer with allow and `updatedInput` set to
  the input plus `"answers": {"<question text>": "<option label>"}`. The tool
  result reads `Your questions have been answered: "Which color do you
  prefer?"="Blue". ...`. Answers are strings: for a multi-select question
  the host joins the labels (`"Cheese, Olives"`), Claude Code passes the
  string through unchanged, and the model reads both choices (Claude Code
  2.1.331).
- **Interrupt mid-tool** stops the command (`task_notification` with
  `"status":"stopped"`), then sends a rejected `tool_result` ("The user doesn't
  want to proceed with this tool use..."), a synthetic user text
  `[Request interrupted by user for tool use]`, and a `result` with
  `subtype: error_during_execution`, `is_error: true`, `terminal_reason:
  aborted_tools`. Before tools start, the note is `[Request interrupted by
  user]`.
- **Claude Code refuses a bare `sleep 30`** ("Blocked: standalone sleep...
  use Monitor"); `sleep 20; echo finished` runs.
- **Steering folds into the running turn.** A user message sent during a tool
  call produces no extra `result`: the model sees it after the tool result and
  answers both in one reply, with one `result`.
- **A failed turn is `subtype: success` with `is_error: true`.** An unknown
  model gives a stderr line `[claude-code:unrecognized_model]`, a synthetic
  `assistant` message (`model: "<synthetic>"`, `error: "model_not_found"`,
  `is_api_error_message: true`), and a `result` with `terminal_reason:
  api_error` and `api_error_status: 404`. `set_model` refuses unknown models
  itself: `subtype: error`, `error_code: catalog_unknown`.
- **Control responses can arrive out of order**: `set_permission_mode` was
  answered before an earlier `set_model`. Match on `request_id`.
- **Exit codes**: 0 when stdin closes after a successful turn, 1 when the
  last `result` was an error (interrupt, failed turn).
- **Resume keeps the session id.** `--resume <id>` reports the same
  `session_id` in `init` and doesn't replay history on stdout; the model still
  knows the earlier turn.
- Asking the model to "remember" something makes it write to Claude Code's
  auto-memory under `~/.claude/projects/`; the recorder deletes that project
  folder after each scenario.

### Startup usage baseline (Claude Code 2.1.289)

A `control_request` with `request.subtype: "get_usage"` and
`skip_behaviors: true` returns the process's current totals at
`response.response.session.model_usage` (camelCase token fields, like
`result.modelUsage`). MergeTray requests this before sending the first prompt.
Subtracting this snapshot and then the preceding result counts each turn even
when resume restores earlier usage. A live forced-stop check on 2026-10-04
confirmed that killing after a completed result can instead resume with zero
usage; stored conversation totals cannot be used as the process baseline.
