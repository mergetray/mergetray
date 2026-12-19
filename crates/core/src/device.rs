//! Local device identity for this MergeTray installation.

use std::sync::OnceLock;
#[cfg(target_os = "macos")]
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::error::CoreError;
use crate::ids::{ActionId, DeviceId};
use crate::time::Timestamp;

/// Maximum length for a device's display name.
pub const MAX_DEVICE_NAME_CHARS: usize = 80;

/// Fallback name when the operating system reports no usable computer name.
const FALLBACK_DEVICE_NAME: &str = "This computer";

/// This MergeTray installation's persistent identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeviceIdentity {
    pub id: DeviceId,
    pub name: String,
}

/// Validates and normalizes a person-supplied device name.
pub(crate) fn validate_device_name(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::invalid("A device needs a name."));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(CoreError::invalid("Device names must be a single line."));
    }
    if trimmed.chars().count() > MAX_DEVICE_NAME_CHARS {
        return Err(CoreError::invalid(format!(
            "Device names are limited to {MAX_DEVICE_NAME_CHARS} characters."
        )));
    }
    Ok(trimmed.to_owned())
}

/// Turns an OS-reported computer name or hostname into a valid default device name.
fn sanitize_default_device_name(raw: Option<&str>, strip_local_suffix: bool) -> String {
    let candidate = raw
        .and_then(|value| value.lines().find(|line| !line.trim().is_empty()))
        .map(str::trim)
        .map_or("", |value| {
            if strip_local_suffix {
                strip_local_domain(value)
            } else {
                value
            }
        });
    let cleaned: String = candidate
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_DEVICE_NAME_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        FALLBACK_DEVICE_NAME.to_owned()
    } else {
        cleaned.to_owned()
    }
}

fn strip_local_domain(hostname: &str) -> &str {
    hostname
        .strip_suffix(".local")
        .or_else(|| hostname.strip_suffix(".LOCAL"))
        .unwrap_or(hostname)
}

#[cfg(target_os = "macos")]
fn macos_computer_name() -> Option<String> {
    let output = crate::tools::process::Invocation::new(
        std::path::Path::new("/usr/sbin/scutil"),
        "/usr/sbin:/usr/bin:/bin",
    )
    .args(["--get", "ComputerName"])
    .timeout(Duration::from_secs(2))
    .output()
    .ok()?;
    if !output.success {
        return None;
    }
    let trimmed = output.stdout.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn uname_hostname() -> Option<String> {
    let uname = rustix::system::uname();
    let raw = uname.nodename().to_string_lossy();
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Resolves this computer's default display name once per process.
pub(crate) fn default_computer_name() -> String {
    static COMPUTER_NAME: OnceLock<String> = OnceLock::new();
    COMPUTER_NAME
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            if let Some(name) = macos_computer_name() {
                return sanitize_default_device_name(Some(&name), false);
            }
            let hostname = uname_hostname();
            sanitize_default_device_name(hostname.as_deref(), true)
        })
        .clone()
}

pub(crate) fn load_identity(conn: &Connection) -> Result<Option<DeviceIdentity>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT device_id, name FROM device_identity WHERE id = 1",
            [],
            |row| {
                Ok(DeviceIdentity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                })
            },
        )
        .optional()?)
}

pub(crate) fn require_identity(conn: &Connection) -> Result<DeviceIdentity, CoreError> {
    load_identity(conn)?.ok_or_else(|| CoreError::invalid("Local device identity is missing."))
}

/// Creates this database's device identity row on first open, leaving an existing row untouched.
pub(crate) fn ensure_identity(
    conn: &Connection,
    default_name: Option<&str>,
    now: Timestamp,
) -> Result<DeviceIdentity, CoreError> {
    if let Some(existing) = load_identity(conn)? {
        return Ok(existing);
    }
    let name = match default_name {
        Some(raw) => sanitize_default_device_name(Some(raw), false),
        None => default_computer_name(),
    };
    let device_id = DeviceId::generate();
    let _rows = conn.execute(
        "INSERT OR IGNORE INTO device_identity (id, device_id, name, created_at, updated_at)
         VALUES (1, ?1, ?2, ?3, ?3)",
        params![device_id, name, now],
    )?;
    require_identity(conn)
}

impl Core {
    /// This installation's immutable device identifier.
    pub const fn device_id(&self) -> DeviceId {
        self.device_id
    }

    /// This installation's persistent device identity (id and editable display name).
    pub fn device_identity(&self) -> Result<DeviceIdentity, CoreError> {
        let conn = self.lock()?;
        require_identity(&conn)
    }

    pub(crate) fn rename_device(
        &self,
        action_id: ActionId,
        name: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let name = validate_device_name(name)?;
        self.commit(action_id, |tx| {
            let now = self.now();
            let _rows = tx.execute(
                "UPDATE device_identity SET name = ?1, updated_at = ?2 WHERE id = 1",
                params![name, now],
            )?;
            let device = require_identity(tx)?;
            Ok(ActionOutcome::DeviceRenamed { device })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_device_name_trims_and_rejects_invalid_values() {
        assert_eq!(validate_device_name("  Studio  ").unwrap(), "Studio");
        assert_eq!(
            validate_device_name("Matt’s Mac Studio").unwrap(),
            "Matt’s Mac Studio"
        );
        let max_len = "a".repeat(MAX_DEVICE_NAME_CHARS);
        assert_eq!(validate_device_name(&max_len).unwrap(), max_len);

        assert!(validate_device_name("").is_err());
        assert!(validate_device_name("   \t  ").is_err());
        assert!(validate_device_name("Line 1\nLine 2").is_err());
        assert!(validate_device_name("Bell\u{0007}").is_err());
        assert!(validate_device_name(&"a".repeat(MAX_DEVICE_NAME_CHARS + 1)).is_err());
    }

    #[test]
    fn sanitize_default_device_name_handles_hostnames_length_and_fallback() {
        assert_eq!(
            sanitize_default_device_name(Some("Matts-Mac-Studio.local"), true),
            "Matts-Mac-Studio"
        );
        assert_eq!(
            sanitize_default_device_name(Some("Studio.local"), false),
            "Studio.local"
        );
        assert_eq!(
            sanitize_default_device_name(Some("   "), true),
            FALLBACK_DEVICE_NAME
        );
        assert_eq!(
            sanitize_default_device_name(None, true),
            FALLBACK_DEVICE_NAME
        );
        let long = "x".repeat(MAX_DEVICE_NAME_CHARS + 25);
        assert_eq!(
            sanitize_default_device_name(Some(&long), false)
                .chars()
                .count(),
            MAX_DEVICE_NAME_CHARS
        );
    }
}
