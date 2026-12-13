//! Conditions on the JSON body, independent of how a delivery arrives.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::{clean_field, clean_path, path};
use crate::error::CoreError;

const MAX_CONDITIONS: usize = 20;

/// The original path/equals shape remains readable without a migration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged, rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub enum MatchRule {
    Equals { path: String, equals: String },
    All { all: Vec<MatchCondition> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum MatchCondition {
    Equals {
        path: String,
        equals: String,
    },
    /// A string is present in the current array and absent from the previous
    /// array. Both paths must resolve to arrays; missing is not empty.
    ItemAdded {
        path: String,
        previous_path: String,
        value: String,
    },
}

impl MatchRule {
    pub(super) fn validate(&self) -> Result<Self, CoreError> {
        match self {
            Self::Equals { path, equals } => {
                let (path, equals) = validate_equals(path, equals)?;
                Ok(Self::Equals { path, equals })
            }
            Self::All { all } => {
                if all.is_empty() || all.len() > MAX_CONDITIONS {
                    return Err(CoreError::invalid(format!(
                        "A match rule needs 1 to {MAX_CONDITIONS} conditions."
                    )));
                }
                Ok(Self::All {
                    all: all
                        .iter()
                        .map(MatchCondition::validate)
                        .collect::<Result<_, _>>()?,
                })
            }
        }
    }

    pub(super) fn matches(&self, payload: &Value) -> bool {
        match self {
            Self::Equals { path, equals } => equals_matches(payload, path, equals),
            Self::All { all } => all.iter().all(|condition| condition.matches(payload)),
        }
    }
}

/// The cleaned path and value of an equality check.
fn validate_equals(path: &str, equals: &str) -> Result<(String, String), CoreError> {
    Ok((
        clean_path(path, "The match path")?,
        clean_field(equals, "The match value")?,
    ))
}

fn equals_matches(payload: &Value, path: &str, equals: &str) -> bool {
    path::text(payload, path).as_deref() == Some(equals)
}

impl MatchCondition {
    fn validate(&self) -> Result<Self, CoreError> {
        match self {
            Self::Equals { path, equals } => {
                let (path, equals) = validate_equals(path, equals)?;
                Ok(Self::Equals { path, equals })
            }
            Self::ItemAdded {
                path,
                previous_path,
                value,
            } => Ok(Self::ItemAdded {
                path: clean_path(path, "The current collection path")?,
                previous_path: clean_path(previous_path, "The previous collection path")?,
                value: clean_field(value, "The added value")?,
            }),
        }
    }

    fn matches(&self, payload: &Value) -> bool {
        match self {
            Self::Equals { path, equals } => equals_matches(payload, path, equals),
            Self::ItemAdded {
                path,
                previous_path,
                value,
            } => {
                let Some(current) = path::lookup(payload, path).and_then(Value::as_array) else {
                    return false;
                };
                let Some(previous) = path::lookup(payload, previous_path).and_then(Value::as_array)
                else {
                    return false;
                };
                let contains =
                    |items: &[Value]| items.iter().any(|item| item.as_str() == Some(value));
                contains(current) && !contains(previous)
            }
        }
    }
}
