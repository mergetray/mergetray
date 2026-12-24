//! Shared setup status types for coding agents and CLI prerequisites.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Whether an installed tool is signed in (or configured with credentials).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ToolAuthStatus {
    SignedIn,
    SignedOut,
    Unknown,
}

/// Availability and sign-in state of one coding agent or CLI prerequisite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ToolSetupStatus {
    pub path: Option<String>,
    pub auth: Option<ToolAuthStatus>,
}
