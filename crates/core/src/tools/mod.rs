//! External tools the core shells out to, chiefly `git` and `gh`.

pub mod github;

pub use mergetray_tools::{env, git, limits, process, tailscale};
