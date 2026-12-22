//! A copy of the database from before each schema change. Migrations have no
//! rollback, and an older build can't open a newer schema.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::Connection;

use crate::error::CoreError;

const KEPT: usize = 2;

/// Copies the database at `path` to `backups/<name>/schema-<version>.sqlite`
/// beside it if this build is about to migrate it. Call before opening the
/// database, while owning it. A failure must stop the migration.
pub(super) fn before_migration(path: &Path) -> Result<(), CoreError> {
    if !path.try_exists()? {
        return Ok(());
    }
    let Some(version) = version_to_back_up(path)? else {
        return Ok(());
    };
    copy(path, version).map_err(|error| {
        CoreError::invalid(format!(
            "Could not back up {} before updating it, so it was left as it was: {error}",
            path.display()
        ))
    })
}

/// The schema version, if this build will change it. Leaves the database as a
/// single file, with its write-ahead log folded in, so one copy is complete.
fn version_to_back_up(path: &Path) -> Result<Option<i64>, CoreError> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let outdated = version < super::latest_schema_version()?
        || super::legacy::is_pre_squash_schema(&conn, version)?;
    if version == 0 || !outdated {
        return Ok(None);
    }
    let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    if busy != 0 {
        return Err(CoreError::invalid(format!(
            "Could not back up {} because another program is using it. Quit it first.",
            path.display()
        )));
    }
    // Closed here, before the copy: closing any other handle to the file would
    // drop the locks SQLite holds on it.
    conn.close().map_err(|(_conn, error)| error)?;
    Ok(Some(version))
}

fn copy(path: &Path, version: i64) -> Result<(), CoreError> {
    let directory = directory(path);
    if let Some(parent) = directory.parent() {
        crate::fs_security::ensure_private_dir(parent)?;
    }
    crate::fs_security::ensure_private_dir(&directory)?;
    let backup = directory.join(format!("schema-{version}.sqlite"));
    let partial = directory.join("partial");
    match std::fs::remove_file(&partial) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    // On APFS this clones the file: instant, and sharing its disk space until
    // either copy changes.
    let bytes = std::fs::copy(path, &partial)?;
    crate::fs_security::tighten_existing_file(&partial)?;
    std::fs::rename(&partial, &backup)?;
    tracing::info!(version, bytes, backup = %backup.display(), "backed up the database");
    if let Err(error) = prune(&directory) {
        tracing::warn!(%error, "could not remove old database backups");
    }
    Ok(())
}

/// Named for the database, so development and release backups stay apart.
fn directory(path: &Path) -> PathBuf {
    path.with_file_name("backups")
        .join(path.file_stem().unwrap_or_default())
}

/// Keeps the newest backups. One per schema version, so restarting after a
/// failed migration can't push out the version before it.
fn prune(directory: &Path) -> std::io::Result<()> {
    let mut backups: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let ours = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("schema-")?.strip_suffix(".sqlite"))
            .is_some_and(|version| version.parse::<i64>().is_ok());
        if ours {
            backups.push((std::fs::metadata(&path)?.modified()?, path));
        }
    }
    backups.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    for (_, path) in backups.into_iter().skip(KEPT) {
        std::fs::remove_file(path)?;
    }
    Ok(())
}
