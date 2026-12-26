//! Agent provider protocols (Codex, Claude Code, and Pi) and their shared
//! process, diff, and tool-summary helpers.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("mergetray-protocols currently supports macOS and Linux only.");

pub mod claude;
pub mod codex;
pub mod diffs;
pub mod pi;
pub mod processes;
pub mod tools;
