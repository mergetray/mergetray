@AGENTS.md

## Claude Code notes

- `AGENTS.md` (imported above) is the shared guidance for every agent. Put repository rules there, not here, so Codex and others see them too.
- Rust tools live in `~/.cargo/bin`. If `cargo` isn't found in a non-login shell, run `source ~/.cargo/env` first.
- Agents can't take screenshots of the native window. For visual checks, run `pnpm dev:web` and use a browser, then ask the user to confirm native-only behavior in the desktop app.
