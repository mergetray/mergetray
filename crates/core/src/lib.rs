//! MergeTray application core.
//!
//! Everything privileged lives here: persistence, git, GitHub, and the action
//! interface. This crate must not depend on Tauri, so the same operations can
//! later be exposed through another transport. See `AGENTS.md`.

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!("mergetray-core currently supports macOS and Linux only.");

pub mod actions;
mod closing;
pub mod code_reviews;
pub mod context;
pub mod context_comments;
pub mod context_images;
mod db;
pub mod design_progress;
pub mod design_sniff;
mod design_system;
pub mod design_tokens;
pub mod device;
pub mod dingus_skins;
mod drafts;
pub mod environments;
pub mod error;
pub mod events;
pub mod external_actions;
pub mod handoff;
pub mod history_search;
mod jsx;
mod lifecycle;
pub mod links;
mod local_merge;
pub mod local_socket;
pub mod metrics;
mod module_complete;
mod naming;
pub mod notifications;
pub mod page_source;
pub mod page_styles;
mod policy;
pub mod previews;
pub mod prompts;
pub mod pulls;
pub mod queries;
pub mod readiness;
pub mod reading;
pub mod remote;
pub mod remote_access;
pub mod request;
pub mod review_comments;
pub mod runtime;
mod service;
pub mod sessions;
pub mod settings;
pub mod setup;
pub mod signals;
pub mod simulator;
pub mod sketches;
mod snooze;
pub mod sources;
pub mod status;
pub mod stream_code;
mod stream_merges;
pub mod stream_workflow;
pub mod terminals;
pub mod triggers;
pub mod workflows;
mod workspace;
pub mod worktrees;

pub use db::legacy::{LegacyDataMigration, migrate_legacy_data_dir};
pub use mergetray_protocols::{claude, codex, pi};
pub use mergetray_tools as tools;
pub use mergetray_tools::fs_security;
#[cfg(any(test, feature = "test-fakes"))]
pub use mergetray_tools::test_support;
pub use mergetray_types::{domain, ids, time};
pub use pulls::SyncReport;
pub use request::{Request, RequestContext, Response};
pub use service::{ChangeNotifier, Core, CoreDeps};

pub mod tasks;

pub mod updates;
pub mod voice;
