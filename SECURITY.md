# Security Policy

## Supported versions

MergeTray is in early development and currently supports macOS 14 (Sonoma) or
later. Security fixes are applied to the latest release and the `main` branch.

## Reporting a vulnerability

Please **do not** report security vulnerabilities through public GitHub issues
or pull requests.

Instead, report them privately using
[GitHub Security Advisories](https://github.com/mergetray/mergetray/security/advisories/new).

Please include as much detail as you can:

- A description of the vulnerability and its potential impact
- Steps to reproduce or a minimal proof of concept
- The MergeTray version (or commit SHA) and macOS version you tested on

We will acknowledge receipt and work with you on a fix and coordinated
disclosure.

## Security boundaries

MergeTray is designed as a local-first macOS application:

- **UI isolation:** The desktop interface runs in Tauri 2 with a strict CSP and
  capabilities scoped to `webviews: ["main"]`. The UI has no direct filesystem,
  process, network, or credential access; `capabilities/default.json` grants
  only folder/file dialogs and opening `http://`/`https://` links. Revealing
  paths in Finder goes through a scoped Rust command (`reveal_path`) limited to
  tracked repositories, active environments, MergeTray worktree/chat folders,
  and registered git worktrees without following symlinks. Markdown links
  rendered outside a session never reveal host paths in Finder; inside a
  session, file links and inline session images (`session_image`) are validated
  by the Rust core for symlink-free worktree containment, and agent messages
  cannot authorize out-of-worktree image reads.
- **Preview webview isolation:** Embedded Design pages run in a
  separate child webview with its own persistent `WKWebsiteDataStore` on
  macOS 14+ (falling back to a non-persistent ephemeral store rather than the
  default data store if ever built and run on an earlier macOS), no Tauri IPC
  access, `http://`/`https://`-only navigation, and browser permissions and
  popups denied. The script that lets Design inspect and change a page acts only
  when MergeTray's own canvas is what frames it.
- **Local listeners and private storage:** HTTP webhook listeners bind to
  loopback (`127.0.0.1`), and local control/MCP Unix sockets, `mergetray.sqlite`
  (with WAL/SHM/lock sidecars), and ephemeral MCP control token files live in
  owner-only (`0700`/`0600`) application directories outside `$TMPDIR`.
- **Agent execution, MCP defaults, and repository trust:** MergeTray delegates
  to your installed agent CLIs using your own sign-in and prompts before
  trusting repository-local agent configuration. In **Settings → Agents**,
  ordinary-session MCP capabilities are controlled by four independent toggles:
  **Allow cross-stream reads** (`allow_cross_stream_reads_mcp`, on by default),
  **Allow cross-stream orchestration** (`allow_cross_stream_orchestration_mcp`,
  on by default), **Allow running workflows** (`allow_workflow_runs_mcp`, on
  by default; human review decisions and Full-access workflows stay human-only),
  and **Allow workflow and trigger configuration**
  (`allow_workflow_configuration_mcp`, on by default). Automatic and
  observation sessions never gain these capabilities. Separately, **Allow Full
  access in automatic steps** (`allow_automatic_full_access`, on by default)
  runs automatic Google Antigravity steps without a per-step approval level
  with `agy acp --dangerously-skip-permissions` in trusted repositories.

## Threat model and provider confinement limits

### Single-UID local threat model

MergeTray runs your installed agent CLIs (`codex`, `claude`, `pi`, `agy`) and
integrated terminals under your own macOS user account (same UID). Owner-only
filesystem permissions (`0700`/`0600`) on `mergetray.sqlite`, control sockets,
and active MCP control token files protect MergeTray's state from *other user
accounts* on the same Mac, not from unsandboxed processes or interactive agent
sessions running as your own user.

Any unsandboxed process running as your UID can read files your account can
read (including `mergetray.sqlite`, active control token files, and provider
credentials) and connect to user-owned Unix sockets. MergeTray's boundaries are
therefore focused on:

1. Preventing untrusted UI content (pull request bodies/comments, Markdown
   links, preview pages, agent output) from escalating into host filesystem
   access or Tauri IPC.
2. Enforcing per-actor and per-session scope inside MergeTray's own `Core`
   policy and local MCP server.
3. Requiring explicit repository trust before loading project-local agent
   configuration.
4. Applying provider-specific confinement on automatic (`WorktreeOnly`) and
   `Observation` steps within each CLI's capabilities.

### Automatic (`WorktreeOnly`) provider confinement limits

Automatic workflow steps (`WorktreeOnly`) disable non-MergeTray MCP servers and
decline escalation prompts, but OS-level confinement varies by provider:

- **Codex:** Runs under Codex's `workspace-write` sandbox with
  `networkAccess: false`, `writableRoots: []`, `approvalPolicy: "never"`, and
  unsandboxed features disabled. This confines filesystem writes and network
  access, but Codex's macOS Seatbelt `workspace-write` sandbox still permits
  reading host files accessible to your user account outside the worktree (and
  writing temporary files in `$TMPDIR`/`/tmp` for build tools).
- **Claude Code:** Runs with `--tools Read,Glob,Grep,Edit,Write,Bash`,
  `--strict-mcp-config`, `--setting-sources ""`, hooks/slash commands/auto-memory
  disabled, and all read, search (including `Glob` patterns and `Grep` `glob`
  filters), and write tools gated by MergeTray's symlink-free worktree
  containment checks (blocking outside paths, `..`, symlinks, hardlinks, and
  `.git`). Every `Bash` call also asks MergeTray, which rewrites it to run in
  the foreground under MergeTray's command sandbox (below). File-tool
  confinement relies on Claude Code enforcing `--tools` and its
  `can_use_tool` permission hook rather than an OS sandbox.
- **Pi:** Runs with `--offline`, `--no-extensions`, `--no-skills`,
  `--no-prompt-templates`, `--no-approve`, an isolated `PI_CODING_AGENT_DIR`
  inside MergeTray's private launch directory (outside `$TMPDIR`), and
  `--tools read,grep,find,ls,edit,write,mergetray_run,mcp__mergetray__*`, with
  MergeTray's extension gating all read, search (including `find.pattern` and
  `grep.glob`), and write tools to symlink-free paths inside the worktree. Pi's
  own `bash` stays off; the extension's `mergetray_run` tool runs commands
  under MergeTray's command sandbox (below). File-tool confinement relies on
  Pi enforcing `--tools` and its extension `tool_call` hook rather than an OS
  sandbox.
- **MergeTray's command sandbox (Claude Code and Pi):** Each command runs
  under macOS `sandbox-exec` with a deny-by-default profile MergeTray writes
  per session (`crates/core/src/sessions/sandbox.rs`). It can write only inside
  the worktree (not `.git`) and a private per-session `TMPDIR`. Cargo gets a
  per-session `CARGO_HOME` beside that `TMPDIR`, which links to the real one's
  contents except its lock and usage-tracking files, so commands never write
  the files the person's own Cargo trusts. Commands can write only those
  files there, so they can't move that folder or its links into the worktree.
  It has no
  network access (including loopback and local sockets) and no lookups of other
  apps' services, so `open` and Apple events can't run work outside the
  sandbox. Reads are denied unless listed: the system and software installed
  for everyone (`/System`, `/usr`, `/opt`, `/Applications`, parts of
  `/Library`), the worktree, the repository's Git folder, and toolchains
  (Cargo, rustup, Node version managers, Corepack's downloads, `PATH` folders,
  and folders named by variables such as `RUSTUP_HOME`). The rest of the home
  folder, other drives, logs, caches, shared temporary folders, and Homebrew's
  and MacPorts' `var` data stay unreadable, and so do saved logins inside a
  toolchain (`~/.cargo/credentials.toml`, `~/.config/git/credentials`), also
  under the name of the file they link to. File names and sizes can still be
  looked up by exact path.
  Environment variables that look like secrets (names such as `*_TOKEN`,
  `*_KEY`, `*SECRET*`, or `*PASSWORD*`, and URLs holding a password) are dropped
  before the sandbox starts. This goes by name: a secret under an ordinary
  name, or in a file inside the worktree such as `.env`, is still readable.
  Known gap: macOS lets any process read the starting environment of your
  other processes, the agent's included, through the `kern.procargs2` sysctl,
  and sandbox profiles can't deny it. A command that goes looking can find
  secrets there, though it has no network to send them over.
  Commands can't create symlinks or hard links, copy them in, or rename
  existing ones (`file-write-create` of a symlink and `file-link` are denied
  after every write rule; Cargo copies where it can't hard-link), nor clone a
  folder or a link (`file-clone` of either is denied, since `clonefile` copies
  a folder's links with it; files still clone, as `fs::copy` does). File-tool
  path checks happen before the agent, outside the sandbox, opens the file, so
  this is what stops a command running at the same time, or left running, from
  swapping a checked folder for a link in between. When a command ends or
  times out, its shell kills every process in its sandbox (which the sandbox
  limits to its own processes, however they detached), and it refuses to run
  if it can signal its parent, outside the sandbox. That cleanup is skipped if
  the shell is `SIGKILL`ed (a command or session stopped, or the command
  killing it); what's left keeps the sandbox's limits until it exits. Known
  gap: a command can still rename a whole directory, so if the worktree
  already holds a symlink to somewhere outside it (one committed to the
  repository, or made outside the sandbox), a racing command could move the
  directory containing that link onto a path a file tool just checked.
  Commands can't make such a link or bring one in themselves.
  Where `sandbox-exec` isn't available (Linux), these sessions get no command
  tool, and the session says so up front.
- **Google Antigravity:** Requires an explicitly trusted repository. When
  **Allow Full access in automatic steps** (`allow_automatic_full_access`) is
  enabled in **Settings → Agents** (the default) or Full access is configured on
  the step, it runs `agy acp --dangerously-skip-permissions`; otherwise it runs
  in ACP `auto` mode, allowing MergeTray's own MCP tools and declining other
  permission prompts. MergeTray currently cannot independently enforce a
  worktree filesystem or command sandbox on Antigravity.

For details on anonymous launch counts and how to opt out, see the
[Telemetry section in README.md](README.md#telemetry).
