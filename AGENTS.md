# AGENTS.md

## What this is

MergeTray is a coding agent harness orchestrator. The unit of work is a **stream**; pull requests, sessions, and terminals are artifacts of a stream. It is a human-in-the-loop code factory: most actions are human-initiated, pull request sync and automations (scheduled tasks a person defined and enabled) invoke the same actions, and over time agents and hooks will too.

- State ownership and execution boundaries: [docs/STATE-AND-EVENTS.md](docs/STATE-AND-EVENTS.md).
- Adding events, readiness rules, and action buttons: [docs/EXTENDING-READINESS.md](docs/EXTENDING-READINESS.md).

## Commands

```sh
pnpm install          # once
pnpm dev              # run the native app (Rust rebuilds on change, UI hot-reloads)
pnpm dev:web          # UI only in a browser against an in-memory mock (no Rust)
pnpm dev:docs         # the public docs (apps/docs) at http://127.0.0.1:4321/docs/
pnpm build:app        # build MergeTray.app (release; uses the real database)
pnpm install:app      # install a local build; refuses to replace a different installed version
pnpm bindings         # regenerate TypeScript types after changing Rust types
./scripts/check.sh --changed   # optional: every check your changes need, chosen like pull request CI
./scripts/check.sh    # every check (CI runs it as --lane rust-core/rust-desktop/desktop/website/licenses)
cargo test -p mergetray-core --test live_github -- --ignored   # live gh checks
cargo test -p mergetray-core --test live_codex -- --ignored    # one real Codex turn
cargo test -p mergetray-core --test live_claude -- --ignored   # real Claude Code, interactively
cargo test -p mergetray-core --test live_pi -- --ignored       # real Pi (MERGETRAY_LIVE_PI_MODEL=provider/id)
cargo test -p mergetray-core --test live_antigravity -- --ignored   # real `agy acp` (signed in)
cargo test -p mergetray-core --test record_claude_stream -- --ignored   # re-record stream-json fixtures
```

Debug builds store data in `mergetray-dev.sqlite` under `~/Library/Application Support/com.mergetray.app/` and worktrees under `~/.mergetray/dev/worktrees`; release builds use `mergetray.sqlite` and `~/.mergetray/worktrees`. Set `MERGETRAY_DATA_DIR` to put both in a throwaway directory. Note that `pnpm dev` rebuilds on Rust changes, so a running dev app picks up (and migrates to) work in progress. Use CI builds and in-app updates for the installed release app; local builds have no update feed. `pnpm install:app` refuses to replace a different installed version. Don't touch `mergetray.sqlite` or `~/.mergetray/worktrees`, and install a new build only when asked. Never launch the installed app directly from your shell (`open`, or the binary): it would inherit your sandbox's proxy and session variables. `install:app` opens it with a clean environment.

## Architecture rules

1. **Requested changes go through actions.** Add a variant to `Action`, implement it in the core, and give it an `ActionOutcome`. Queries and command handlers never write state. Core observers persist external facts through their runtime/store paths (rule 2). `dispatch` logs the actor, arguments, and outcome; `Core::commit` completes the success log with its database writes. External effects and earlier committed steps are not rolled back by a later failure.
2. **Agents report through the session runtime and request changes through actions.** Codex notifications, Claude Code stream-json reports, Pi RPC events, and Antigravity ACP events are observations: they become turns, states, items, and events without going through `dispatch`, like facts from GitHub. An agent's MCP request uses `dispatch` as `Actor::Agent { session_id }`. Dispatch applies one actor/action policy (`crates/core/src/policy.rs`) and records these identities alongside the historical actor label. Read agents through their own extension points, never by scraping a terminal.
3. **Record meaningful changes as events**, in the same transaction as the corresponding state write. Readiness rules (`readiness.rs`) are pure functions of `Facts` assembled by queries from current records, effective attention, and fresh environment checks. Events supply activity and snooze-wake facts and durable automation triggers; they are not the sole readiness input. No model computes readiness. To add a rule, add it where its priority belongs, give it a stable id and a plain next-action label, and test it in `readiness.rs`.
4. **Conditional actions: the rule is the "if", the workflow is the "then".** Stream agent actions come from attached stream workflows (Flow steps and `StateActionRule`s projected by `workflows/attached_view.rs`) and enabled workflows with a `PersonStarted { rule }` trigger. Core readiness supplies the condition; the saved graph supplies the work, target stream, agent, inline instructions (or linked shared node), and session continuation. Seed default workflows and shared nodes through append-only migrations (`0001_initial.sql` seeds the attached `Manual`, `Semi-automatic`, and `Teammate PR` workflows with inline instructions and `taskDefinitionId: null`; legacy `task_definitions` remain for compatibility with older workflows). Editing, pausing, or archiving a workflow changes or removes its buttons. Non-agent calls to action remain in `readiness::calls_to_action`. Every state-changing button carries exactly one dispatchable `Action`; the interface adds only who's asking and presentation. Never assemble agent prompts or rule-to-task mappings in the interface.
5. **The interface is always `Actor::Human`.** Other actors call `Core::dispatch` from Rust. The workflow runner is `Actor::Automation`; its admission, start, and expiry actions are refused from any other actor. A run's progress after its session starts is observed from the session (`workflows::runs::settle_for_session`, called whenever a session's state is saved), not dispatched. The interface has no filesystem, process, network, or credential access; `capabilities/default.json` grants only folder/file dialogs and opening HTTP and HTTPS links (Finder reveal goes through a scoped Rust command).
6. **Keep Tauri command handlers thin.** They forward to `Core` through `spawn_blocking` and nothing more, so the same operations can later be exposed through another transport.
7. **The core owns external observations.** PR snapshots fetched from `gh` retain their fetch time; provider adapters normalize session notifications and hook reports into session records. Keep these facts apart from the user's editable fields. Callers request a refresh or operation rather than supplying replacement observations.
8. **Report broken state; never paper over it.** A missing clone or worktree is an error the user sees, not a silent switch to another checkout. Show real tool errors (`ApiError.detail`) instead of guessing.
9. **Shell out to `git` and `gh`** using the resolved paths in `ToolPaths`, through `tools::process::Invocation`, which sets a timeout and disables prompts.
10. **Migrations are append-only.** Never edit or remove a migration once it is on main, even before a release: preview builds have already run it on real data. Add `NNNN_name.sql` and list it in `db::MIGRATIONS`.
11. **High-volume streams (PTY output, agent tokens) use Tauri channels**, not events.
12. **Types crossing to the interface serialize camelCase.** Structs use `#[serde(rename_all = "camelCase")]`; tagged enums with fields use `rename_all = "snake_case", rename_all_fields = "camelCase"` (snake_case tags, camelCase fields). Missing `rename_all_fields` silently produces snake_case fields; the generated TypeScript types will show it.

## Rust strictness

The policy lives in `[workspace.lints]` in the root `Cargo.toml`, and `scripts/check.sh` runs clippy with `-D warnings`, so any lint at `warn` fails the gate. In short:

- `unsafe_code` is **forbidden**.
- `clippy::all` and `clippy::pedantic` are on.
- No panicking shortcuts outside tests: `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`, indexing or slicing that can panic, and `as` casts are denied. Use `?`, typed errors (`thiserror`), `get()`, and `try_from`.
- No `println!`/`eprintln!`/`dbg!`; use `tracing`.
- Unused `Result`s and `#[must_use]` values are errors. Discard deliberately with a named binding (`let _previous = ...`).
- **`#[allow]` is denied.** The only escape hatch is `#[expect(lint, reason = "...")]`, scoped as narrowly as possible. It fails the build if the lint stops firing, so stale exceptions can't pile up.
- Don't weaken the policy in `Cargo.toml` or `clippy.toml` to get a change through. If a lint is genuinely wrong for this codebase, propose the policy change explicitly.

## TypeScript strictness

`strict` plus `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, and friends in `tsconfig.json`. ESLint runs `strictTypeChecked` with `--max-warnings 0`: no `any`, no non-null assertions (`!`), no type assertions (`as`, except `as const`), exhaustive `switch`es, and `@ts-expect-error` only with a description. Types that cross the Rust boundary come from `src/bindings`; don't hand-write duplicates. Desktop ESLint rules (`apps/desktop/eslint.config.js`) also enforce shared conventions: keep backend queries and `useDispatch` in `src/api/queries.ts`, use the shared form controls, `Icons.tsx`, `lib/sessionProviders.ts`, `lib/keyboardTargets.ts`, and `lib/storage.ts`.

## Interface writing

Use plain words and short sentences. Name things for what they are ("Intent", "Sub-streams", "Worktree"), give each action one place in the interface, and keep helper text to a line. Show real errors instead of explaining around them.

⌘↩ does the main action everywhere (`lib/submitShortcut.ts`): in a dialog, the `.button-primary` in its footer; elsewhere, the submit button of the surrounding `<form>`. So give every dialog exactly one primary footer button, disable it while the action can't run, and put other submit surfaces in a `<form>` with a `type="submit"` button. Don't add per-field ⌘↩ handlers.

## Testing

- Core behavior is tested in Rust (`crates/core/tests/core/`, rooted at `crates/core/tests/core/main.rs`) against real temporary git repositories, with fakes for GitHub and the clock. New actions need tests there, including the failure paths and the action log entries.
- Core tests each cost tens of git processes, which is most of what a check costs a laptop. Start from `make_repo` or `register_clone`, which copy a prebuilt repository, rather than building one with git. `scripts/check.sh` targets 75% of local CPU cores across a RAM- and core-aware lock pool (1 slot below 16 cores or on `<= 24 GB` RAM, up to 2 on 16+ cores or `< 48 GB` RAM, up to 3 on 24+ cores and `48+ GB` RAM), runs Rust and JS lanes sequentially on `<= 16 GB` RAM with capped default `CARGO_BUILD_JOBS` (`<= 3`, or `<= 4` on `<= 24 GB`) and JS workers (`<= 2`), sizes each run from the slots active when it starts (so runs starting together stay within the budget), and caps test threads at ten solo—scaling down to `12 / active_slots` when starting tests concurrently—because more is slower on macOS (override with `CHECK_CPU_PERCENT=<1-100>`, `CHECK_MAX_CONCURRENT=<N>`, `CHECK_MEMORY_GB=<N>`, `CARGO_BUILD_JOBS=<N>`, `CHECK_JS_JOBS=<N>`, or `CHECK_NO_LOCK=1`; a plain `cargo test --workspace` isn't capped). Rust tests isolate git calls from the contributor's `~/.gitconfig` (`ToolPaths::isolate_git_config`, `Git::with_isolated_config`, and `git_command`). Keep new tests off shared ports and global state, or they fail intermittently.
- Never write unit tests after writing code. If you want to add a unit test, do so BEFORE writing the code, taking a TDD approach.
- Tests never call the real Claude Code either: `ToolPaths::claude` is the fake `claude`. In print mode (`-p --input-format stream-json`) it answers each prompt in stream-json (`reply …`, `speak …`, `think …`, `run …`, `edit …`, `create …`, `plan`, `search …`, `deny …`, `fail`, `hang`, `crash`). When Claude Code's stream-json changes, check it live (`live_claude`) and update `src/claude/` and the fake.
- Tests never call the real Pi either: `ToolPaths::pi` is the fake `pi`, which speaks `--mode rpc` JSONL and plays MergeTray's Pi extension (it asks before `edit`/`write` outside the working folder; commands run without a question). Its prompts are scripted by text (`reply …`, `speak …`, `think …`, `run …`, `edit …`, `create …`, `outside …`, `deny …`, `fail`, `retry`, `steer`, `hang`, `crash`). When Pi's RPC changes, check it live (`live_pi`) and update `src/pi/` and the fake.
- Tests never call the real Codex: the harness points `ToolPaths::codex` at the fake App Server, which is scripted by the turn text (`reply …`, `speak …`, `run …`, `edit …`, `ask`, `hang`, `fail`, `crash`). When the real protocol changes, regenerate its schema (`codex app-server generate-ts --out <dir>`), update `src/codex/`, and extend the fake to match.
- Tests never call the real Antigravity either: `ToolPaths::agy` is `fake-agy` (`crates/core/src/bin/fake-agy.rs`), which speaks ACP JSON-RPC (`agy acp`) and is scripted by the last line of each prompt (`ask`, `ask-once`, `echo`, `reply …`, `speak …`, `whoami`, `config`, `pid`, `fail`, `crash`, `hang`, `again`). When Antigravity's ACP behavior changes, check it live (`live_antigravity`) and update `src/sessions/antigravity.rs` and the fake.
- Pure interface logic (like `lib/tree.ts`) is tested with Vitest.
- For UI changes, start with `pnpm dev:web` and use browser automation to walk through the changed flow at the URL Vite reports (normally http://localhost:1420). The status bar says "Browser preview · mock data". Do not launch `pnpm dev` just to inspect or click through the UI: agents have encountered denied computer-use access and tooling that cannot attach to the unbundled development binary.
- The browser mock (`src/api/mock.ts`) only approximates the core. Browser checks verify presentation and interactions; Rust tests are the source of truth for backend behavior. Report what you verified and any native-only behavior that remains unverified.

## Working agreements

- Before committing, run the tests relevant to your change (and `cargo fmt` on Rust you touched). CI runs the checks a pull request's changes need, and the merge queue runs all of them. To check more before pushing, `./scripts/check.sh --changed` picks the same checks as pull request CI (`scripts/ci-changes.mjs`), and `./scripts/check.sh` runs everything.
- Commit `apps/desktop/src/bindings` exactly as `pnpm bindings` emits it. These files are intentionally excluded from Prettier; never format them, including with editor actions or explicit Prettier commands.
- Commit generated bindings along with the Rust change that produced them.
- Before opening a pull request, check the public docs in `apps/docs` and update any guides affected by user-facing changes.
- When MCP behavior changes, keep the [public guide](apps/docs/src/content/docs/agents/what-agents-can-do-in-mergetray.md) and [contributor guide](docs/MCP.md) in sync.
- Write PR titles as plain descriptions of the change; merged PR titles feed the draft release notes.
- Use the user's installed tools (`git`, `gh`, `codex`, `claude`, `pi`, `agy`); don't bundle them.
