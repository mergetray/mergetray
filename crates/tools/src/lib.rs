//! External tools MergeTray shells out to, plus process and environment helpers.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("mergetray-tools currently supports macOS and Linux only.");

pub mod env;
pub mod fs_security;
pub mod git;
pub mod github;
pub mod limits;
pub mod process;
pub mod tailscale;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
