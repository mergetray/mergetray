//! Private filesystem helpers: owner-only permissions and symlink defense.

use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use nix::errno::Errno;
use nix::fcntl::OFlag;

/// Owner-only directory permissions (`rwx------`).
pub const DIR_MODE: u32 = 0o700;
/// Owner-only file permissions (`rw-------`).
pub const FILE_MODE: u32 = 0o600;

/// Ensures `path` exists as a real (non-symlink) directory with mode `0700`.
/// Any missing ancestor directories created along the way also receive `0700`.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    if path.as_os_str().is_empty() {
        return Ok(());
    }
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => tighten_dir_metadata(path, &metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            DirBuilder::new()
                .recursive(true)
                .mode(DIR_MODE)
                .create(path)?;
            let metadata = std::fs::symlink_metadata(path)?;
            tighten_dir_metadata(path, &metadata)
        }
        Err(error) => Err(error),
    }
}

/// Creates a single new directory at `path` with mode `0700`, failing if it
/// already exists.
pub fn create_private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().mode(DIR_MODE).create(path)
}

/// Creates a fresh empty temporary directory with owner-only (`0700`) permissions.
pub fn private_tempdir() -> io::Result<tempfile::TempDir> {
    tempfile::Builder::new()
        .permissions(Permissions::from_mode(DIR_MODE))
        .tempdir()
}

/// Creates a fresh empty temporary directory inside `dir` with owner-only
/// (`0700`) permissions.
pub fn private_tempdir_in(dir: &Path) -> io::Result<tempfile::TempDir> {
    ensure_private_dir(dir)?;
    tempfile::Builder::new()
        .permissions(Permissions::from_mode(DIR_MODE))
        .tempdir_in(dir)
}

/// Tightens an existing directory to `0700` without creating it or following
/// symlinks. Returns `Ok(())` when `path` does not exist.
pub fn tighten_existing_dir(path: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => tighten_dir_metadata(path, &metadata),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn tighten_dir_metadata(path: &Path, metadata: &std::fs::Metadata) -> io::Result<()> {
    if !metadata.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular directory.", path.display()),
        ));
    }
    if metadata.permissions().mode() & 0o777 != DIR_MODE {
        std::fs::set_permissions(path, Permissions::from_mode(DIR_MODE))?;
    }
    Ok(())
}

/// Tightens an existing regular file to `0600` without following symlinks.
/// Returns `Ok(())` when `path` does not exist.
pub fn tighten_existing_file(path: &Path) -> io::Result<()> {
    let file = match open_nofollow_read(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) if is_symlink_error(&error) => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not a regular file.", path.display()),
            ));
        }
        Err(error) => return Err(error),
    };
    if file.metadata()?.permissions().mode() & 0o777 != FILE_MODE {
        file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    }
    Ok(())
}

/// Opens an existing regular file for reading without following a final symlink.
pub fn open_nofollow_read(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(OFlag::O_NOFOLLOW.bits())
        .open(path)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular file.", path.display()),
        ));
    }
    Ok(file)
}

/// Opens an existing regular file for reading, refusing both final symlinks
/// and intermediate symlinked directories (while allowing macOS's root `/tmp`
/// and `/var` aliases to `/private/{tmp,var}`).
pub fn open_nofollow_ancestors_read(path: &Path) -> io::Result<File> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} must be an absolute path.", path.display()),
        ));
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "{} cannot contain parent directory references.",
                path.display()
            ),
        ));
    }
    let normalized = normalize_system_prefix(path);
    let _pre = verify_no_symlinks(&normalized)?;
    let file = open_nofollow_read(&normalized)?;
    let post = verify_no_symlinks(&normalized)?;
    let opened = file.metadata()?;
    if post.dev() != opened.dev() || post.ino() != opened.ino() {
        return Err(io::Error::from(Errno::ELOOP));
    }
    Ok(file)
}

/// Normalizes macOS root `/tmp` and `/var` symlink aliases to `/private/{tmp,var}`.
pub fn normalize_system_prefix(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        for (alias, target, expected_link) in [
            ("/tmp", "/private/tmp", "private/tmp"),
            ("/var", "/private/var", "private/var"),
        ] {
            if let Ok(rest) = path.strip_prefix(alias)
                && std::fs::read_link(alias).is_ok_and(|link| link == Path::new(expected_link))
            {
                return Path::new(target).join(rest);
            }
        }
    }
    path.to_path_buf()
}

fn verify_no_symlinks(path: &Path) -> io::Result<std::fs::Metadata> {
    let mut current = PathBuf::new();
    let mut last_metadata = None;
    let components: Vec<_> = path.components().collect();
    let last_index = components.len().saturating_sub(1);
    for (index, component) in components.into_iter().enumerate() {
        match component {
            Component::RootDir => {
                current.push(component.as_os_str());
            }
            Component::CurDir => {}
            Component::Normal(segment) => {
                current.push(segment);
                let metadata = std::fs::symlink_metadata(&current)?;
                if metadata.file_type().is_symlink() {
                    return Err(io::Error::from(Errno::ELOOP));
                }
                if index < last_index && !metadata.file_type().is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        format!("{} is not a regular directory.", current.display()),
                    ));
                }
                last_metadata = Some(metadata);
            }
            Component::ParentDir | Component::Prefix(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{} is not a valid absolute path.", path.display()),
                ));
            }
        }
    }
    last_metadata.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular file.", path.display()),
        )
    })
}

/// Creates a brand-new `0600` file for writing without following symlinks.
pub fn create_private_file_nofollow(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(FILE_MODE)
        .custom_flags(OFlag::O_NOFOLLOW.bits())
        .open(path)
}

/// Opens or creates a `0600` regular file for writing without following
/// symlinks, tightening permissions on the open descriptor if needed.
pub fn open_or_create_private_file_nofollow(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(FILE_MODE)
        .custom_flags(OFlag::O_NOFOLLOW.bits())
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a regular file.", path.display()),
        ));
    }
    if metadata.permissions().mode() & 0o777 != FILE_MODE {
        file.set_permissions(Permissions::from_mode(FILE_MODE))?;
    }
    Ok(file)
}

/// Whether `error` is `ELOOP`, reported by `O_NOFOLLOW` when the target is a symlink.
pub fn is_symlink_error(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .is_some_and(|code| Errno::from_raw(code) == Errno::ELOOP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ensure_private_dir_accepts_empty_parent_path() {
        let parent = Path::new("mergetray.sqlite").parent().unwrap();
        assert!(parent.as_os_str().is_empty());
        ensure_private_dir(parent).unwrap();
    }

    #[test]
    fn private_dir_and_file_helpers_enforce_modes_and_reject_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("a/b");
        ensure_private_dir(&nested).unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&nested)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            DIR_MODE
        );
        // Existing loose directory is tightened.
        std::fs::set_permissions(&nested, Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&nested).unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&nested)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            DIR_MODE
        );

        // Symlinked directory is refused.
        let link_dir = dir.path().join("link-dir");
        std::os::unix::fs::symlink(&nested, &link_dir).unwrap();
        assert!(ensure_private_dir(&link_dir).is_err());
        assert!(tighten_existing_dir(&link_dir).is_err());

        // File creation and nofollow read.
        let file_path = nested.join("secret.dat");
        let file = create_private_file_nofollow(&file_path).unwrap();
        drop(file);
        assert_eq!(
            std::fs::symlink_metadata(&file_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            FILE_MODE
        );
        let link_file = nested.join("link.dat");
        std::os::unix::fs::symlink(&file_path, &link_file).unwrap();
        let err = open_nofollow_read(&link_file).unwrap_err();
        assert!(is_symlink_error(&err), "{err}");
        assert!(tighten_existing_file(&link_file).is_err());
    }

    #[test]
    fn private_tempdir_in_creates_owner_only_subdir_inside_parent() {
        let outer = tempfile::tempdir().unwrap();
        let parent = outer.path().join("launch");
        let created = private_tempdir_in(&parent).unwrap();
        assert_eq!(created.path().parent(), Some(parent.as_path()));
        assert_eq!(
            std::fs::symlink_metadata(&parent)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            DIR_MODE
        );
        assert_eq!(
            std::fs::symlink_metadata(created.path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            DIR_MODE
        );
    }

    #[test]
    fn tighten_existing_file_handles_missing_loose_symlink_and_dir() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.dat");
        tighten_existing_file(&missing).unwrap();

        let loose = dir.path().join("loose.dat");
        std::fs::write(&loose, b"data").unwrap();
        std::fs::set_permissions(&loose, Permissions::from_mode(0o644)).unwrap();
        tighten_existing_file(&loose).unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&loose)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            FILE_MODE
        );

        let target = dir.path().join("target.dat");
        std::fs::write(&target, b"target").unwrap();
        std::fs::set_permissions(&target, Permissions::from_mode(0o644)).unwrap();
        let link = dir.path().join("link.dat");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let err = tighten_existing_file(&link).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            std::fs::symlink_metadata(&target)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644
        );

        let subdir = dir.path().join("subdir");
        std::fs::create_dir(&subdir).unwrap();
        let err = tighten_existing_file(&subdir).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }
}
