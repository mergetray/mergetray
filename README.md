# MergeTray

MergeTray is a macOS harness orchestrator for running coding agents. It helps
you parallelize large quantities of work by keeping your attention on what
needs it, while enabling you to automate everything (or nothing, if you prefer).

You work in **streams** rather than isolated coding sessions - each stream owns
its own worktree, agent sessions, artifacts, context, PR, automations, etc. Once you start
working in Streams, you'll never want to go back.

[Download for macOS](https://mergetray.com/updates/) ·
[Read the docs](https://mergetray.com/docs/) ·
[GitHub](https://github.com/mergetray/mergetray) ·
[Contributing](CONTRIBUTING.md)

![A MergeTray stream with Claude Code addressing review findings, code changes with review comments, the workflow graph, and the context doc](docs/screenshots/mergetray-action-shot.png)

*Building with MergeTray.*

## Platform support

MergeTray currently supports **macOS 14 (Sonoma) or later only**. Signed and
notarized release builds target Apple Silicon (`aarch64-apple-darwin`); Intel
Macs can build from source. Linux and Windows are not supported.

## What you can do

- **Run work in parallel.** Use [Codex](https://developers.openai.com/codex/cli/),
  [Claude Code](https://code.claude.com/docs/en/quickstart),
  [Pi](https://pi.dev), or
  [Google Antigravity](https://antigravity.google/docs/cli/acp/) with your own
  sign-in. Give each stream its own
  [Git worktree](https://mergetray.com/docs/code/repositories-and-worktrees/) so
  agents can work on different changes in the same repository.
- **See what needs you.** Pick up agent approvals, inspect diffs, and follow
  [pull requests](https://mergetray.com/docs/code/open-review-and-merge-pull-requests/)
  as checks and reviews come in.
- **Automate repeat work.** Test a
  [workflow](https://mergetray.com/docs/workflows/create-a-workflow/) by hand,
  then run it on a schedule or in response to an event. For example, start a
  check after a pull request merges.

## Install

MergeTray is in early development. Signed and notarized builds require an Apple
Silicon Mac running macOS 14 or later.

1. Open the [download page](https://mergetray.com/updates/) and choose
   **Download MergeTray for Apple Silicon**.
2. Extract `MergeTray.app` if your browser hasn’t already, drag it into
   **Applications**, and open it.

See the [installation guide](https://mergetray.com/docs/installation/) for
updates and where MergeTray stores its data.

## Quick start

1. **Connect an agent.** In the welcome screen, select an installed agent or
   choose **Install via terminal**, then sign in to the agent.
2. **Add a repository.** Choose an existing local Git repository. To work with
   GitHub issues and pull requests, install the
   [GitHub CLI](https://cli.github.com/) and run `gh auth login`.
3. **Create a stream.** Choose **Capture an idea** in the welcome screen, or
   press **⌘N**. Give the stream a title and write the outcome you want in
   **Context**.
4. **Start a session.** Choose an agent in **Sessions**, give it a task, and
   follow its progress. Open **Code** to inspect the changes.

[Getting started](https://mergetray.com/docs/) ·
[Why streams?](https://mergetray.com/docs/streams/why-streams/) ·
[Start and continue sessions](https://mergetray.com/docs/agents/start-and-continue-sessions/) ·
[Troubleshooting](https://mergetray.com/docs/reference/troubleshooting/)

## Architecture and security model

MergeTray is local-first: your database lives in
`~/Library/Application Support/com.mergetray.app/mergetray.sqlite` and stream
worktrees live under `~/.mergetray/worktrees`. MergeTray does not bundle agents
or store provider credentials; it runs your installed `git`, `gh`, `codex`,
`claude`, `pi`, and `agy` binaries using your own sign-in.

- **Thin shell, privileged core.** The React interface runs inside Tauri 2 and
  calls thin command handlers that forward to `crates/core`. Requested mutations
  go through `Core::dispatch` with typed actors (`Human`, `Agent`, `Automation`,
  `External`, `Source`), a single actor/action policy, and an append-only action
  log. See [docs/STATE-AND-EVENTS.md](docs/STATE-AND-EVENTS.md).
- **Restricted webview capabilities.** The main webview runs under a strict CSP
  and its Tauri capability is scoped to `webviews: ["main"]` with no direct
  filesystem, process, network, or credential access—only folder/file dialogs
  and opening `http://`/`https://` links. Revealing paths in Finder goes through
  a scoped Rust command limited to tracked repositories, active environments,
  MergeTray worktree/chat folders, and registered git worktrees without
  following symlinks. Markdown links outside a session never reveal host paths
  in Finder; inside a session, file links and inline screenshots
  (`session_image`) are validated by the Rust core for symlink-free worktree
  containment, and agent messages cannot authorize out-of-worktree image reads.
- **Isolated preview webview.** Design pages run in a separate child
  webview with its own persistent `WKWebsiteDataStore` on macOS 14+ (falling
  back to a non-persistent ephemeral store rather than the default store if ever
  built and run on an older macOS), no Tauri IPC capabilities,
  `http://`/`https://`-only navigation, and browser permissions and popup
  windows denied.
- **Loopback-only local services and private storage.** The HTTP trigger
  listener binds strictly to loopback (`127.0.0.1`), and local control/MCP Unix
  sockets, `mergetray.sqlite`, and ephemeral MCP control token files live in
  owner-only (`0700`/`0600`) application directories outside `$TMPDIR`. Webhook
  secrets never cross to the UI or MCP read tools.
- **Repository config trust.** Before running Codex, Claude Code, Pi, or Google
  Antigravity in a repository, MergeTray asks whether to trust repository-local
  agent configuration or skip it.
- **Single-UID threat model, agent defaults, and automatic-step limits.** Agent
  CLIs and terminals run under your own macOS user account (same UID), so
  owner-only file permissions isolate MergeTray's data from other local user
  accounts, not from unsandboxed processes running as your own user. By default
  in **Settings → Agents**, ordinary-session MCP capabilities are controlled by
  four independent toggles: **Allow cross-stream reads**
  (`allow_cross_stream_reads_mcp`, on by default), **Allow cross-stream
  orchestration** (`allow_cross_stream_orchestration_mcp`, on by default),
  **Allow running workflows** (`allow_workflow_runs_mcp`, on by default; human
  review gates and Full-access workflows stay human-only), and **Allow workflow
  and trigger configuration** (`allow_workflow_configuration_mcp`, on by
  default). Automatic and observation sessions never gain those capabilities.
  Separately, **Allow Full access in automatic steps**
  (`allow_automatic_full_access`) is enabled so automatic Google Antigravity
  steps without a per-step approval level run `agy acp --dangerously-skip-permissions`
  in trusted repositories
  (turning it off runs those steps in ACP `auto` mode instead). In automatic
  (`WorktreeOnly`) steps, Claude Code and Pi gate all read, search, and write
  tools to symlink-free worktree paths via tool hooks (not an OS sandbox), and
  run commands under MergeTray's `sandbox-exec` profile (worktree writes only,
  no network, reads limited to the project, system, and toolchains);
  Codex confines writes and network access with its `workspace-write` sandbox
  while still permitting same-UID host reads; and Google Antigravity has no
  MergeTray-enforced worktree sandbox. See [SECURITY.md](SECURITY.md) for the
  full threat model and provider confinement details.

## Telemetry

Official release builds send an anonymous ping on launch (and once every 24
hours while open) to MergeTray's ping receiver (`workers/ping/` on Cloudflare
Workers + D1) containing a randomly generated installation ID (UUIDv4 stored in
`mergetray.sqlite`) and your app version, so we can measure active installs
(DAU/WAU/MAU) and version adoption. No account details, IP addresses, hardware
identifiers, cookies, or workspace data are collected or stored.

- **Local builds send nothing:** `MERGETRAY_TELEMETRY_URL` is unset in local
  `pnpm dev`, `pnpm build:app`, and `pnpm install:app` builds, and telemetry is
  also disabled in debug builds and when `MERGETRAY_DATA_DIR` is set.
- **Environment opt-outs:** telemetry is also disabled when
  `DO_NOT_TRACK=1` (or `true`/`yes`), `MERGETRAY_TELEMETRY=0` (or
  `false`/`off`/`no`), or a CI environment variable (`CI`, `GITHUB_ACTIONS`,
  etc.) is set.
- **Opt out anytime:** turn off **Share anonymous usage pings** in
  **Settings → General → Privacy** (which clears your stored installation ID
  immediately), where you can also inspect the exact JSON payload MergeTray
  sends. Turning off telemetry does not disable automatic app update checks.

## Build from source and develop locally

### Prerequisites (macOS 14+)

- Xcode Command Line Tools (`xcode-select --install`)
- [Rust via rustup](https://rustup.rs/) (toolchain pinned in
  [`rust-toolchain.toml`](rust-toolchain.toml))
- **Node.js 24+** (see `engines` in [`package.json`](package.json))
- **pnpm 11** — on Node.js 24, `corepack enable` picks up the pinned
  `packageManager`; on Node.js 25+ (where Corepack is no longer bundled),
  install pnpm directly (`npm install -g pnpm` or `brew install pnpm`), or
  install Corepack first (`npm install -g corepack && corepack enable`)

### Run in development

```sh
pnpm install
pnpm dev
```

Debug builds store data separately from release builds in `mergetray-dev.sqlite`
and `~/.mergetray/dev/worktrees` (set `MERGETRAY_DATA_DIR` to use a throwaway
folder).

- `pnpm dev:web` — run the UI in a browser against mock data (no Rust backend)
- `pnpm dev:docs` — run the public docs site (`apps/docs`) locally
- `./scripts/check.sh` — run the full Rust + TypeScript + desktop Vite build +
  website/docs quality gate (budgets 75% of CPU cores locally across a
  multi-slot lock pool—2 slots on 16+ cores, 3 on 24+ cores—scaling Rust test
  threads down when concurrent; override with `CHECK_CPU_PERCENT=100`,
  `CHECK_MAX_CONCURRENT=<N>`, or `CHECK_NO_LOCK=1`)

### Build an unsigned local `.app`

No Apple Developer certificate or signing secrets are required to build and run
locally:

```sh
pnpm install
pnpm build:app
```

This produces an unsigned release bundle at
`target/release/bundle/macos/MergeTray.app`. To build and install it into
`/Applications/MergeTray.app` with a clean environment (without inheriting shell
or sandbox variables), run:

```sh
pnpm install:app
```

Local builds use version `0.1.0`, do not include an auto-update feed, and use
the release database at
`~/Library/Application Support/com.mergetray.app/mergetray.sqlite`.
`pnpm install:app` refuses to replace an installed `/Applications/MergeTray.app`
with a different version (such as a signed release build from
`mergetray.com/updates/`); use `pnpm dev` for isolated development, or update
signed builds in-app.

## Contributing

Contributions are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) and
[AGENTS.md](AGENTS.md) before opening a pull request.

## License

MergeTray is licensed under the [Apache License 2.0](LICENSE). See
[NOTICE](NOTICE) and [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt) for
third-party attributions and notices (all three are bundled inside
`MergeTray.app/Contents/Resources/`).

[Repository guide](AGENTS.md) ·
[Contributing](CONTRIBUTING.md) ·
[Security](SECURITY.md)
