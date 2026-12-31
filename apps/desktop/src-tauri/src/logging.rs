//! Where the app's log goes. Launched from Finder, the installed app has no
//! terminal, so it also writes to `~/Library/Logs/MergeTray/`, where Console
//! and a person can find it.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

/// Past this size at launch, the log moves aside to `MergeTray.old.log`.
const MAX_BYTES: u64 = 10 * 1024 * 1024;

static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();

/// The log file this run writes to, once one could be opened.
pub(crate) fn log_path() -> Option<&'static Path> {
    LOG_FILE.get().map(PathBuf::as_path)
}

/// Logs to stdout and, when it can be opened, the log file.
pub(crate) fn init(filter: EnvFilter, debug: bool) {
    let file = std::env::var_os("HOME")
        .map(|home| log_file(Path::new(&home), debug))
        .and_then(|path| open(&path).map(|file| (path, file)));
    let file_layer = file.map(|(path, file)| {
        let _set = LOG_FILE.set(path);
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(Mutex::new(file))
    });
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stdout)
                .and_then(file_layer)
                .with_filter(filter),
        )
        .init();
    if LOG_FILE.get().is_none() {
        tracing::warn!("could not open a log file; logging only to stdout");
    }
}

/// `~/Library/Logs/MergeTray/MergeTray.log`, or `MergeTray-dev.log` for a debug build.
fn log_file(home: &Path, debug: bool) -> PathBuf {
    let name = if debug {
        "MergeTray-dev.log"
    } else {
        "MergeTray.log"
    };
    home.join("Library/Logs/MergeTray").join(name)
}

fn open(path: &Path) -> Option<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).ok()?;
    }
    rotate_if_large(path, MAX_BYTES);
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Moves the log aside once it's larger than `limit`, replacing the last one.
fn rotate_if_large(path: &Path, limit: u64) {
    let large = std::fs::metadata(path).is_ok_and(|meta| meta.len() > limit);
    if large {
        let _moved = std::fs::rename(path, path.with_extension("old.log"));
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{log_file, rotate_if_large};

    #[test]
    fn release_and_debug_builds_log_to_separate_files_under_library_logs() {
        let home = Path::new("/Users/someone");
        assert_eq!(
            log_file(home, false),
            Path::new("/Users/someone/Library/Logs/MergeTray/MergeTray.log")
        );
        assert_eq!(
            log_file(home, true),
            Path::new("/Users/someone/Library/Logs/MergeTray/MergeTray-dev.log")
        );
    }

    #[test]
    fn a_large_log_moves_aside_and_a_small_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("MergeTray.log");
        std::fs::write(&path, "0123456789").unwrap();

        rotate_if_large(&path, 100);
        assert!(path.exists());

        rotate_if_large(&path, 5);
        assert!(!path.exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("MergeTray.old.log")).unwrap(),
            "0123456789"
        );
    }
}
