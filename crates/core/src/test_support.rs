//! Helpers shared by unit tests and integration tests.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::tools::process::Invocation;

static STAGED: AtomicU64 = AtomicU64::new(0);

/// Writes an executable script at `path` that can be run right away.
///
/// Tests that write a fake executable with `std::fs::write` and then run it
/// fail at random on Linux with "Text file busy" (`ETXTBSY`): a child forked
/// by another test thread inherits the write descriptor until it execs, and
/// the kernel refuses to run a file that is open for writing. Closing or
/// renaming the file doesn't help, because the inherited descriptor still
/// refers to the same file. So a short-lived `/bin/sh` writes the contents,
/// and this process never opens the file for writing. It only sets the mode
/// and renames the staged file into place, which replaces any file already
/// at `path`. Programs that run the script without going through our own
/// spawn code (git hooks, login shells) are covered too.
pub fn write_executable(path: &Path, contents: impl Into<String>) -> std::io::Result<()> {
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        )
    })?;
    let staged = path.with_file_name(format!(
        ".{}.{}-{}.staged",
        name.to_string_lossy(),
        std::process::id(),
        STAGED.fetch_add(1, Ordering::Relaxed)
    ));
    let staged_arg = staged.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{} is not valid UTF-8", staged.display()),
        )
    })?;
    let _written = Invocation::new(Path::new("/bin/sh"), "/usr/bin:/bin")
        .args(["-c", "exec cat > \"$1\"", "sh", staged_arg])
        .stdin(contents)
        .run()
        .map_err(std::io::Error::other)?;
    std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
    std::fs::rename(&staged, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_executable_replaces_the_file_with_a_runnable_script() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake tool");
        std::fs::write(&path, "old").unwrap();

        write_executable(&path, "#!/bin/sh\nprintf 'ran %s' \"$1\"\n").unwrap();

        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o755
        );
        let output = Invocation::new(&path, "/usr/bin:/bin")
            .arg("ok")
            .run()
            .unwrap();
        assert_eq!(output.stdout, "ran ok");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("fake tool")]);
    }
}
