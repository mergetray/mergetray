# Local updater test harness

Settings → General → App updates offers **Check for updates**, version and notes,
download progress, errors, and a separate **Update and restart** confirmation.
Local builds have no update feed/key configured and show that explicitly.
CI builds use the [production update feed](APP-UPDATES.md).

The [official Tauri updater](https://v2.tauri.app/plugin/updater/) runs in Rust,
behind human-only core actions. Tauri verifies the update's cryptographic
signature before replacement. This signature is separate from macOS code signing.
The harness uses ad-hoc macOS signing, not Developer ID or notarization.
The interface has no updater, HTTP, filesystem, process or credential permissions.

## Reproduce on macOS

Prerequisites are the normal Node/pnpm, Rust and Xcode tools used by this repo.
From the worktree root:

```sh
pnpm install --frozen-lockfile
python3 scripts/local-updater.py
```

The script builds versions `0.1.0` and `0.1.1` with a fresh test signing key,
creates a signed `.app.tar.gz` and static manifest, serves the feed on an ephemeral
`127.0.0.1` port, and launches copies of the test app. It verifies:

1. A signature for different bytes fails and leaves `0.1.0` installed.
2. A missing artifact returns HTTP 404 and leaves `0.1.0` installed.
3. The signed `0.1.1` package replaces `0.1.0` and restarts through Tauri's real
   macOS restart path. The new process opens the same database, preserves a
   sentinel stream and action history, and reports that it is up to date.

`codesign --verify --deep --strict` checks both initial packages and each test
copy after the scenario. Every scenario writes `evidence.json` with the installed
version, core status, stream data and persisted action outcomes.

Keys, generated configs, packages, feed and evidence live in the ignored
`target/local-updater/run-*` folder printed by the script. The folder is mode
`0700`, and the private key is mode `0600`; signer output is discarded. Do not
commit or reuse these test keys for real releases. Data lives in short
`/private/tmp/mtupd-*` directories to fit macOS's Unix-socket path limit. Each
scenario's `data-path.txt` records its path. These disposable folders can be
removed after the test apps exit.

The test bundle is named `MergeTray Updater Test.app`, has identifier
`com.mergetray.app.updater-test`, uses its own deep-link scheme and window
state, and uses an ephemeral webhook port. The script never installs an app or
opens the user's installed MergeTray. It never uses the real database, sessions,
repositories or worktrees. Apple credential variables are removed from builds.

To rerun against existing packages:

```sh
python3 scripts/local-updater.py --verify /absolute/path/to/target/local-updater/run-EXAMPLE
```

## Walk through Settings in a test package

Build without launching, then serve the resulting feed:

```sh
python3 scripts/local-updater.py --prepare-only
python3 scripts/local-updater.py --serve /absolute/path/to/target/local-updater/run-EXAMPLE
```

In another terminal, substitute that printed path and launch a disposable copy:

```sh
test_root=/absolute/path/to/target/local-updater/run-EXAMPLE
test_dir=$(mktemp -d /private/tmp/mtupd-manual.XXXXXX)
cp -R "$test_root/0.1.0/MergeTray Updater Test.app" "$test_dir/"
MERGETRAY_DATA_DIR="$test_dir/data" \
  "$test_dir/MergeTray Updater Test.app/Contents/MacOS/mergetray" \
  --local-update-data-dir="$test_dir/data"
```

Use Settings → General → App updates to check and confirm. The explicit data-path
argument survives Tauri's LaunchServices restart, where shell environment
variables do not. This command launches only the disposable test app.

## Admission and transport boundaries

Before confirmation, the update dialog reports running terminals and streams so
the user can decide when to update. Confirming replacement takes an exclusive
core action lease (blocking if another action is in flight and pausing new
actions, session starts, and automation admission throughout download,
installation, and restart). Once the verified package is installed, MergeTray
shuts down active agent sessions and terminals and restarts. Checks use ordinary
read leases, so checking does not block agents' actions. Read-only status
queries remain available. A failure releases admission and preserves the checked
candidate for retry. Success records its action outcome before shutdown and
restart. Workflow definitions are not changed; enabled workflows can resume
after restart. Progress is polled while the UI request runs, without sending
per-chunk events. Update status is process state; the durable history is the
action log.

Only the `local-updater-test` Cargo feature plus the generated test configuration
allows HTTP. Startup requires the separate test identity, explicit absolute test
data path and a `127.0.0.1` feed. Artifact URLs must also point at `127.0.0.1`.
Normal builds reject insecure updater configuration and use an HTTPS-only HTTP
client for feed requests, artifact downloads and redirects. TLS certificate and
hostname verification cannot be disabled. No shared download token is embedded.

## Verification and limits

Core integration tests use real temporary repositories and fake agent processes
to cover action logs, explicit checking, actor restrictions, interrupting active
sessions and terminals on restart, admission during download, failure recovery,
and retry. The packaged smoke driver (`scripts/local-updater.py`) is compiled
only with `local-updater-test`; it invokes the same core actions as Settings and
does not exercise native mouse/keyboard interaction.

Browser checks with `pnpm dev:web` cover presentation, release notes,
confirmation, Cancel, and ⌘↩ submission. The mock cannot verify native
networking, cryptographic verification, bundle replacement, or restart.

No binary rollback is offered. This harness preserves an existing database
across two builds of the same schema; it does not prove rollback or recovery
across a future migration.
