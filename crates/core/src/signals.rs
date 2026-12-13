//! Local MCP access for agent sessions.

use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// How an agent process reaches MergeTray's session-scoped MCP tools.
#[derive(Debug, Clone)]
pub struct AgentSignals {
    /// Final path of the control socket.
    pub socket: PathBuf,
    /// Executable used for the MCP bridge.
    pub forwarder: String,
    /// The command line, before `hook <trigger id> …`, that delivers to
    /// this engine's command trigger sources. Empty when the host can't.
    pub hook: Vec<String>,
}

impl AgentSignals {
    /// Private `0700` directory for ephemeral MCP control tokens, scoped to
    /// this control socket so concurrent release and dev instances do not
    /// share or clear each other's active token files.
    pub(crate) fn token_dir(&self) -> PathBuf {
        if self.socket.file_name().is_some() {
            self.socket.with_extension("tokens")
        } else {
            PathBuf::from("control-tokens")
        }
    }

    pub(crate) fn mcp_server(&self, token_file: &Path) -> serde_json::Value {
        serde_json::json!({
            "command": self.forwarder,
            "args": ["mcp"],
            "env": {
                "MERGETRAY_CONTROL_SOCKET": self.socket,
                "MERGETRAY_CONTROL_TOKEN_FILE": token_file,
            }
        })
    }
}

/// Keep launch inputs and control tokens outside the worktree and out of `$TMPDIR`,
/// inside a `0700` directory with `0600` file permissions.
pub(crate) fn private_file_in(dir: &Path, contents: &[u8]) -> io::Result<tempfile::TempPath> {
    crate::fs_security::ensure_private_dir(dir)?;
    let mut file = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(
            crate::fs_security::FILE_MODE,
        ))
        .tempfile_in(dir)?;
    file.write_all(contents)?;
    Ok(file.into_temp_path())
}

/// Removes leftover files, symlinks, and ephemeral subdirectories inside a
/// private runtime folder from an earlier crashed run, without following symlinks.
pub(crate) fn remove_stale_files(dir: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.file_type().is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_file() || file_type.is_symlink() {
            let _removed = std::fs::remove_file(entry.path());
        } else if file_type.is_dir() {
            let _removed = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_dir_and_private_files_stay_in_private_directory_out_of_tmpdir() {
        let outer = tempfile::tempdir().unwrap();
        let socket = outer.path().join("app-data/mergetray.control.sock");
        let signals = AgentSignals {
            socket,
            forwarder: "mergetray".to_owned(),
            hook: Vec::new(),
        };
        let token_dir = signals.token_dir();
        assert_eq!(
            token_dir,
            outer.path().join("app-data/mergetray.control.tokens")
        );

        let dev_signals = AgentSignals {
            socket: outer.path().join("app-data/mergetray-dev.control.sock"),
            forwarder: "mergetray".to_owned(),
            hook: Vec::new(),
        };
        let dev_token_dir = dev_signals.token_dir();
        assert_eq!(
            dev_token_dir,
            outer.path().join("app-data/mergetray-dev.control.tokens")
        );
        assert_ne!(token_dir, dev_token_dir);

        let file = private_file_in(&token_dir, b"secret-token").unwrap();
        assert_eq!(file.parent(), Some(token_dir.as_path()));
        assert_eq!(
            std::fs::symlink_metadata(&token_dir)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            crate::fs_security::DIR_MODE
        );
        assert_eq!(
            std::fs::symlink_metadata(&file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            crate::fs_security::FILE_MODE
        );
        drop(file);

        // Stale leftover file, stray symlink, and nested dir (containing a symlink)
        // are removed without touching symlink targets.
        let outside_target = outer.path().join("keep.txt");
        std::fs::write(&outside_target, b"keep").unwrap();
        let stale = token_dir.join("leftover");
        std::fs::write(&stale, b"dead").unwrap();
        let stray_link = token_dir.join("stray-link");
        std::os::unix::fs::symlink(&outside_target, &stray_link).unwrap();
        let stale_dir = token_dir.join("pi-config-leftover");
        std::fs::create_dir(&stale_dir).unwrap();
        std::os::unix::fs::symlink(&outside_target, stale_dir.join("auth.json")).unwrap();

        remove_stale_files(&token_dir);
        assert!(!stale.exists());
        assert!(std::fs::symlink_metadata(&stray_link).is_err());
        assert!(std::fs::symlink_metadata(&stale_dir).is_err());
        assert!(outside_target.is_file());
    }
}
