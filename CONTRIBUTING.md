# Contributing to MergeTray

Thanks for your interest in contributing to MergeTray!

## Prerequisites

The MergeTray desktop app currently supports **macOS 14 (Sonoma) or later only**. `mergetray-core` (including `mergetray-headless`) builds and passes tests on macOS and Linux.

- Xcode Command Line Tools (`xcode-select --install`)
- [Rust via rustup](https://rustup.rs/) (version pinned in
  [`rust-toolchain.toml`](rust-toolchain.toml))
- **Node.js 24+**
- **pnpm 11** — on Node.js 24, `corepack enable` activates the version in
  `package.json`; on Node.js 25+ (where Corepack is no longer bundled), install
  pnpm directly (`npm install -g pnpm` or `brew install pnpm`), or install
  Corepack first (`npm install -g corepack && corepack enable`)

## Development workflow

1. Install dependencies:

   ```sh
   pnpm install
   ```

2. Run the app locally:

   ```sh
   pnpm dev
   ```

   - Use `pnpm dev:web` to iterate on the React interface in a browser against
     mock data without compiling Rust.
   - Use `pnpm dev:docs` to preview the public documentation site (`apps/docs`).
   - Set `MERGETRAY_DATA_DIR` to point the app at a throwaway data directory.
   - Use `pnpm build:app` to build an unsigned local `.app`, or `pnpm install:app`
     to install it into `/Applications/MergeTray.app` (`pnpm install:app`
     refuses to replace a different installed version, such as a signed release
     build).

3. Regenerate TypeScript bindings if you change Rust types that cross the Tauri
   boundary:

   ```sh
   pnpm bindings
   ```

   Commit `apps/desktop/src/bindings` exactly as generated (do not run Prettier
   on generated bindings).

4. Update guides in `apps/docs` if your change affects user-facing behavior.

5. Run the tests relevant to your change before committing. CI runs the checks
   on every pull request; to run the same ones locally:

   ```sh
   ./scripts/check.sh --changed
   ```

   It compares your branch with `origin/main` and picks checks with the same
   rules as pull request CI. Without `--changed`, `./scripts/check.sh` runs
   `rustfmt`, `clippy` (with `-D warnings`), Rust tests (including binding
   drift checks), website/docs build, script tests, desktop Vite build (`pnpm
   --filter desktop build`), TypeScript typecheck, ESLint (`--max-warnings
   0`), Prettier, and Vitest.

   Locally, `./scripts/check.sh` targets 75% of CPU cores across a multi-slot
   lock pool (1 slot below 16 cores, 2 on 16+ cores, 3 on 24+ cores), scaling
   each run's budget at startup and Rust test threads before running tests as
   concurrent slots fill so macOS stays responsive. It also runs at utility
   priority, so the apps you are using get the processor first. Set
   `CHECK_CPU_PERCENT=100` to use all cores (or any integer `1`–`100`),
   `CHECK_MAX_CONCURRENT=<N>` to adjust the slot count, or `CHECK_NO_LOCK=1`
   to skip the cross-worktree lock.

   CI runs the same gate as separate lanes (`./scripts/check.sh --lane rustfmt`,
   `rust-core`, `rust-desktop`, `desktop`, `website`, or `licenses`). On a pull
   request, `scripts/ci-changes.mjs` picks the lanes from the changed files, so
   a docs-only change runs none and a pure `mergetray-core` change runs on
   Linux. Only `rust-desktop` needs macOS (gated by `rustfmt` on Linux); the
   others run on Linux. The required `check` job passes when every lane passed
   or was skipped.

## Architecture and conventions

See [AGENTS.md](AGENTS.md) for architecture rules, Rust and TypeScript
strictness policies, and testing conventions:

- State ownership and execution boundaries:
  [docs/STATE-AND-EVENTS.md](docs/STATE-AND-EVENTS.md)
- [MergeTray MCP](docs/MCP.md) and the [generated tool catalog](docs/MCP-TOOLS.md)
- Extending readiness rules and action buttons:
  [docs/EXTENDING-READINESS.md](docs/EXTENDING-READINESS.md)

## Security issues

Please do not open public issues for security vulnerabilities. Follow
[SECURITY.md](SECURITY.md) to report them privately.
