//! SQLite persistence: connection setup, migrations, and row mapping.

mod backup;
pub(crate) mod legacy;

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rusqlite::backup::Backup;
use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::de::DeserializeOwned;

use crate::actions::{ActionOutcome, ActionRecord, ActionStatus};
use crate::domain::{
    Attention, CommentState, Environment, LinkedSource, RepoRef, Repository, SnoozeScope, Stream,
    StreamClosure, StreamLink, StreamNote, TerminalEndReason, TerminalSession,
};
use crate::error::CoreError;
use crate::events::Event;
use crate::ids::{
    ActionId, DeviceId, EnvironmentId, EventId, LinkId, RepositoryId, SessionId, StreamId,
    TerminalId,
};
use crate::time::Timestamp;

/// Ordered migrations. Never edit one that is on main, released or not: preview
/// builds have already run it on real data. Append a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("migrations/0001_initial.sql"),
    include_str!("migrations/0002_agent_access_on_by_default.sql"),
    include_str!("migrations/0003_remove_runs_in_terminal.sql"),
    include_str!("migrations/0004_allow_detached_environment_repository.sql"),
    include_str!("migrations/0005_event_sequence.sql"),
    include_str!("migrations/0006_tool_images.sql"),
    include_str!("migrations/0007_github_review_comments.sql"),
    include_str!("migrations/0008_query_indexes.sql"),
    include_str!("migrations/0009_granular_mcp_permissions.sql"),
    include_str!("migrations/0010_planning_sessions.sql"),
    include_str!("migrations/0011_oracle.sql"),
    include_str!("migrations/0012_shared_node_archive.sql"),
    include_str!("migrations/0013_semi_automatic_archives_merged.sql"),
    include_str!("migrations/0014_device_identity.sql"),
    include_str!("migrations/0015_remote_access.sql"),
    include_str!("migrations/0016_telemetry_install_id.sql"),
    include_str!("migrations/0017_semi_automatic_fix_sessions.sql"),
    include_str!("migrations/0018_prepare_pr_step.sql"),
    include_str!("migrations/0019_repository_servers.sql"),
    include_str!("migrations/0020_pull_request_summaries.sql"),
    include_str!("migrations/0021_update_channel.sql"),
    include_str!("migrations/0022_prepare_pr_only_drafts.sql"),
    include_str!("migrations/0023_queued_message_send_state.sql"),
    include_str!("migrations/0024_stream_kind.sql"),
    include_str!("migrations/0025_pull_request_agent_re_review_action.sql"),
    include_str!("migrations/0026_promote_oracle.sql"),
    include_str!("migrations/0027_pull_request_comment_states.sql"),
    include_str!("migrations/0028_reviewed_read_answers.sql"),
    include_str!("migrations/0029_preview_simulator.sql"),
    include_str!("migrations/0030_pull_request_event_projections.sql"),
    include_str!("migrations/0031_oracle_prompt_overrides.sql"),
    include_str!("migrations/0032_spoken_queued_messages.sql"),
    include_str!("migrations/0033_remove_voice_acknowledgements.sql"),
    include_str!("migrations/0034_promote_voice_for_dingus.sql"),
    include_str!("migrations/0035_session_output_read_sources.sql"),
    include_str!("migrations/0036_dingus_skins.sql"),
    include_str!("migrations/0037_stream_pinned.sql"),
    include_str!("migrations/0038_sketches.sql"),
    include_str!("migrations/0039_stream_merges.sql"),
    include_str!("migrations/0040_pull_request_metric_changes.sql"),
    include_str!("migrations/0041_session_event_watches.sql"),
    include_str!("migrations/0042_repository_post_agent_reviews_to_github.sql"),
    include_str!("migrations/0043_history_search_fts.sql"),
];

/// Takes the lock that makes this process the database's only owner, in a
/// file next to it. The OS releases it when the process ends, however it ends.
///
/// Keeps trying for `wait` before giving up: a previous owner that just quit,
/// or a child process between fork and exec, can hold it briefly.
pub(crate) fn claim_ownership(path: &Path, wait: Duration) -> Result<File, CoreError> {
    let file =
        crate::fs_security::open_or_create_private_file_nofollow(&path.with_extension("lock"))?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                let left = wait.saturating_sub(started.elapsed());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(OWNERSHIP_RETRY));
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    Err(CoreError::invalid(format!(
        "Another copy of MergeTray is already using {}. Quit it first.",
        path.display()
    )))
}

/// How long [`claim_ownership`] keeps trying by default.
pub(crate) const OWNERSHIP_WAIT: Duration = Duration::from_secs(2);
const OWNERSHIP_RETRY: Duration = Duration::from_millis(50);

pub(crate) fn open(path: Option<&Path>) -> Result<Connection, CoreError> {
    open_for_core(path, None, Timestamp::from_millis(0))
}

pub(crate) fn open_for_core(
    path: Option<&Path>,
    default_device_name: Option<&str>,
    now: Timestamp,
) -> Result<Connection, CoreError> {
    let conn = match path {
        Some(path) => {
            backup::before_migration(path)?;
            prepare_sqlite_files(path)?;
            let mut conn = Connection::open(path)?;
            conn.pragma_update(None, "foreign_keys", true)?;
            conn.pragma_update(None, "busy_timeout", 5000)?;
            let _mode: String =
                conn.pragma_update_and_check(None, "journal_mode", "wal", |row| row.get(0))?;
            migrate(&mut conn)?;
            conn
        }
        None => open_in_memory()?,
    };
    let _identity = crate::device::ensure_identity(&conn, default_device_name, now)?;
    crate::settings::ensure_telemetry_install_id(&conn)?;
    Ok(conn)
}

/// Makes the database and any files a crash left beside it private. `SQLite`
/// gives the ones it creates later the database's own permissions.
///
/// Call before opening the database, never after: closing any handle to one of
/// these files drops every lock this process holds on it, including `SQLite`'s.
fn prepare_sqlite_files(path: &Path) -> Result<(), CoreError> {
    match crate::fs_security::create_private_file_nofollow(path) {
        Ok(_file) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            crate::fs_security::tighten_existing_file(path)?;
        }
        Err(error) => return Err(error.into()),
    }
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(suffix);
        crate::fs_security::tighten_existing_file(&PathBuf::from(sidecar))?;
    }
    Ok(())
}

/// Migrated once per process, then copied: replaying every migration for each
/// in-memory database is most of what a test costs.
static IN_MEMORY_TEMPLATE: Mutex<Option<Connection>> = Mutex::new(None);

fn open_in_memory() -> Result<Connection, CoreError> {
    let mut template = IN_MEMORY_TEMPLATE
        .lock()
        .map_err(|_poisoned| CoreError::LockPoisoned)?;
    if template.is_none() {
        let mut conn = Connection::open_in_memory()?;
        migrate(&mut conn)?;
        *template = Some(conn);
    }
    let mut conn = Connection::open_in_memory()?;
    if let Some(template) = template.as_ref() {
        Backup::new(template, &mut conn)?.run_to_completion(i32::MAX, Duration::ZERO, None)?;
    }
    drop(template);
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    Ok(conn)
}

pub(super) fn latest_schema_version() -> Result<i64, CoreError> {
    i64::try_from(MIGRATIONS.len()).map_err(|_overflow| CoreError::invalid("too many migrations"))
}

fn migrate(conn: &mut Connection) -> Result<(), CoreError> {
    let mut current: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if legacy::is_pre_squash_schema(conn, current)? {
        conn.pragma_update(None, "foreign_keys", false)?;
        let upgraded = legacy::upgrade_to_squashed(conn, current);
        conn.pragma_update(None, "foreign_keys", true)?;
        upgraded?;
        current = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    }
    let latest = latest_schema_version()?;
    if current > latest {
        return Err(CoreError::invalid(format!(
            "The database is at schema version {current}, but this build only knows version {latest}. \
             It was probably written by a newer MergeTray."
        )));
    }
    if current == latest {
        return Ok(());
    }
    // SQLite's procedure for schema changes that rebuild a table: foreign keys
    // off while migrating (it can't change inside a transaction), then check
    // every reference before turning them back on.
    conn.pragma_update(None, "foreign_keys", false)?;
    let migrated = apply_migrations(conn, current);
    conn.pragma_update(None, "foreign_keys", true)?;
    migrated
}

fn apply_migrations(conn: &mut Connection, current: i64) -> Result<(), CoreError> {
    for (version, sql) in (1_i64..).zip(MIGRATIONS.iter()) {
        if version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        let broken: Option<String> = tx
            .query_row(
                "SELECT \"table\" FROM pragma_foreign_key_check LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(table) = broken {
            return Err(CoreError::invalid(format!(
                "Migration {version} left broken references in {table}."
            )));
        }
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        tracing::info!(version, "applied database migration");
    }
    Ok(())
}

pub(crate) const SESSION_WORKING_STATES: &str =
    "('starting', 'working', 'waiting_for_approval', 'waiting_for_input')";
pub(crate) const WORKFLOW_EXECUTING_STATUSES: &str = "('preparing', 'running')";
pub(crate) const WORKFLOW_UNFINISHED_STATUSES: &str =
    "('queued', 'preparing', 'running', 'waiting', 'review')";
pub(crate) const WORKFLOW_WAITING_STATUSES: &str = "('queued', 'waiting', 'review')";

/// Reads a JSON text column into a typed value.
pub(crate) fn json_column<T: DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    parse_json(index, &row.get::<_, String>(index)?)
}

pub(crate) fn optional_json_column<T: DeserializeOwned>(
    row: &Row<'_>,
    index: usize,
) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(index)?
        .map(|text| parse_json(index, &text))
        .transpose()
}

pub(crate) fn parse_json<T: DeserializeOwned>(index: usize, text: &str) -> rusqlite::Result<T> {
    serde_json::from_str(text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

// ---- repositories ----------------------------------------------------------------

pub(crate) const REPOSITORY_COLUMNS: &str = "id, github_owner, github_name, clone_path, default_branch, created_at, launch_command, checks_command, excluded_files, merge_method, preview_unavailable, agent_config_trusted, post_agent_reviews_to_github";

pub(crate) fn repository_from_row(row: &Row<'_>) -> rusqlite::Result<Repository> {
    Ok(Repository {
        id: row.get(0)?,
        repo: match row.get::<_, Option<String>>(1)? {
            Some(owner) => Some(RepoRef {
                owner,
                name: row.get(2)?,
            }),
            None => None,
        },
        clone_path: row.get(3)?,
        default_branch: row.get(4)?,
        created_at: row.get(5)?,
        launch_command: row.get(6)?,
        checks_command: row.get(7)?,
        excluded_files: json_column(row, 8)?,
        merge_method: row
            .get::<_, Option<String>>(9)?
            .as_deref()
            .and_then(crate::pulls::MergeMethod::from_name),
        preview_unavailable: row.get(10)?,
        agent_config_trusted: row.get(11)?,
        post_agent_reviews_to_github: row.get(12)?,
    })
}

pub(crate) fn insert_repository(
    conn: &Connection,
    repository: &Repository,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            repository.id,
            repository.repo.as_ref().map(|repo| &repo.owner),
            repository.repo.as_ref().map(|repo| &repo.name),
            repository.clone_path,
            repository.default_branch,
            repository.created_at
        ],
    )?;
    Ok(())
}

pub(crate) fn update_repository_commands(
    conn: &Connection,
    repository: &Repository,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE repositories SET launch_command = ?2, checks_command = ?3, preview_unavailable = ?4 WHERE id = ?1",
        params![
            repository.id,
            repository.launch_command,
            repository.checks_command,
            repository.preview_unavailable,
        ],
    )?;
    Ok(())
}

pub(crate) fn update_repository_merge_method(
    conn: &Connection,
    repository: RepositoryId,
    method: crate::pulls::MergeMethod,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE repositories SET merge_method = ?2 WHERE id = ?1",
        params![repository, method.name()],
    )?;
    Ok(())
}

pub(crate) fn update_repository_excluded_files(
    conn: &Connection,
    repository: &Repository,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE repositories SET excluded_files = ?2 WHERE id = ?1",
        params![
            repository.id,
            serde_json::to_string(&repository.excluded_files)?
        ],
    )?;
    Ok(())
}

/// Every repository, by repository name.
pub(crate) fn all_repositories(conn: &Connection) -> Result<Vec<Repository>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {REPOSITORY_COLUMNS} FROM repositories ORDER BY lower(github_owner), lower(github_name)"
    ))?;
    Ok(statement
        .query_map([], repository_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn load_repository(
    conn: &Connection,
    id: RepositoryId,
) -> Result<Option<Repository>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {REPOSITORY_COLUMNS} FROM repositories WHERE id = ?1"),
            params![id],
            repository_from_row,
        )
        .optional()?)
}

pub(crate) fn require_repository(
    conn: &Connection,
    id: RepositoryId,
) -> Result<Repository, CoreError> {
    load_repository(conn, id)?.ok_or_else(|| CoreError::not_found("Repository", &id))
}

pub(crate) fn find_repository_by_repo(
    conn: &Connection,
    repo: &RepoRef,
) -> Result<Option<Repository>, CoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {REPOSITORY_COLUMNS} FROM repositories
                 WHERE lower(github_owner) = lower(?1) AND lower(github_name) = lower(?2)"
            ),
            params![repo.owner, repo.name],
            repository_from_row,
        )
        .optional()?)
}

pub(crate) fn find_repository_by_path(
    conn: &Connection,
    path: &str,
) -> Result<Option<Repository>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {REPOSITORY_COLUMNS} FROM repositories WHERE clone_path = ?1"),
            params![path],
            repository_from_row,
        )
        .optional()?)
}

pub(crate) fn open_streams_in_repository(
    conn: &Connection,
    repository_id: RepositoryId,
) -> Result<Vec<(StreamId, String)>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT id, title FROM streams
         WHERE repository_id = ?1 AND attention != 'done'
         ORDER BY created_at, id",
    )?;
    Ok(statement
        .query_map(params![repository_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn archived_stream_ids_in_repository(
    conn: &Connection,
    repository_id: RepositoryId,
) -> Result<Vec<StreamId>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT id FROM streams
         WHERE repository_id = ?1 AND attention = 'done'
         ORDER BY created_at, id",
    )?;
    Ok(statement
        .query_map(params![repository_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Whether any stream in `stream_ids` still has a live working session.
pub(crate) fn has_working_session_in_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
) -> Result<bool, CoreError> {
    if stream_ids.is_empty() {
        return Ok(false);
    }
    let stream_ids_json = serde_json::to_string(stream_ids)?;
    Ok(conn.query_row(
        &format!(
            "SELECT EXISTS(
                 SELECT 1 FROM sessions
                 WHERE stream_id IN (SELECT value FROM json_each(?1))
                   AND ended_at IS NULL
                   AND state IN {SESSION_WORKING_STATES}
             )"
        ),
        params![&stream_ids_json],
        |row| row.get(0),
    )?)
}

/// Returns `id` if that repository still exists, or `None` if it was removed.
pub(crate) fn existing_repository_id(
    conn: &Connection,
    id: Option<RepositoryId>,
) -> Result<Option<RepositoryId>, CoreError> {
    match id {
        Some(id) if load_repository(conn, id)?.is_some() => Ok(Some(id)),
        _ => Ok(None),
    }
}

/// Whether any stream in `stream_ids` still has an un-ended terminal row.
pub(crate) fn has_open_terminal_in_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
) -> Result<bool, CoreError> {
    if stream_ids.is_empty() {
        return Ok(false);
    }
    let stream_ids_json = serde_json::to_string(stream_ids)?;
    Ok(conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM terminals
             WHERE stream_id IN (SELECT value FROM json_each(?1))
               AND ended_at IS NULL
         )",
        params![&stream_ids_json],
        |row| row.get(0),
    )?)
}

/// All session ids belonging to `stream_ids`.
pub(crate) fn session_ids_for_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
) -> Result<Vec<SessionId>, CoreError> {
    if stream_ids.is_empty() {
        return Ok(Vec::new());
    }
    let stream_ids_json = serde_json::to_string(stream_ids)?;
    stream_session_ids(conn, &stream_ids_json)
}

/// Detaches any remaining streams, environments, and events from `repository_id`
/// so the repository row can be deleted without dropping archived history, and
/// records stream-scoped events for each surviving stream changed by removal.
pub(crate) fn detach_repository_records(
    conn: &Connection,
    repository_id: RepositoryId,
    action_id: ActionId,
    now: Timestamp,
) -> Result<(), CoreError> {
    let retired_environments: Vec<(EnvironmentId, StreamId)> = {
        let mut statement = conn.prepare(
            "SELECT id, stream_id FROM environments
             WHERE repository_id = ?1 AND state = 'active'
             ORDER BY id",
        )?;
        statement
            .query_map(params![repository_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?
    };
    let detached_streams: Vec<StreamId> = {
        let mut statement =
            conn.prepare("SELECT id FROM streams WHERE repository_id = ?1 ORDER BY id")?;
        statement
            .query_map(params![repository_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?
    };

    let _retired = conn.execute(
        "UPDATE environments
         SET state = 'retired', retired_at = ?2, repository_id = NULL
         WHERE repository_id = ?1 AND state = 'active'",
        params![repository_id, now],
    )?;
    let _detached_envs = conn.execute(
        "UPDATE environments SET repository_id = NULL WHERE repository_id = ?1",
        params![repository_id],
    )?;
    let _detached_streams = conn.execute(
        "UPDATE streams SET repository_id = NULL WHERE repository_id = ?1",
        params![repository_id],
    )?;
    let _detached_events = conn.execute(
        "UPDATE events SET repository_id = NULL WHERE repository_id = ?1",
        params![repository_id],
    )?;

    for (environment_id, stream_id) in retired_environments {
        insert_event(
            conn,
            &Event {
                id: EventId::generate(),
                stream_id: Some(stream_id),
                repository_id: None,
                action_id: Some(action_id),
                payload: crate::events::EventPayload::EnvironmentRetired { environment_id },
                occurred_at: now,
            },
        )?;
    }
    for stream_id in detached_streams {
        insert_event(
            conn,
            &Event {
                id: EventId::generate(),
                stream_id: Some(stream_id),
                repository_id: None,
                action_id: Some(action_id),
                payload: crate::events::EventPayload::StreamMoved {
                    from: Some(repository_id),
                    to: None,
                },
                occurred_at: now,
            },
        )?;
    }
    Ok(())
}

/// Permanently deletes a set of archived streams and all of their child records,
/// preserving action log and workflow run history while reparenting any surviving
/// children outside the set.
pub(crate) fn purge_archived_streams(
    conn: &Connection,
    stream_ids: &[StreamId],
    action_id: ActionId,
    now: Timestamp,
) -> Result<(), CoreError> {
    if stream_ids.is_empty() {
        return Ok(());
    }
    let stream_ids_json = serde_json::to_string(stream_ids)?;
    reparent_surviving_children(conn, stream_ids, &stream_ids_json, action_id, now)?;
    let _cleared_parents = conn.execute(
        "UPDATE streams SET parent_id = NULL WHERE id IN (SELECT value FROM json_each(?1))",
        params![&stream_ids_json],
    )?;

    let session_ids = stream_session_ids(conn, &stream_ids_json)?;
    let session_ids_json = serde_json::to_string(&session_ids)?;
    detach_session_references(conn, &session_ids, &session_ids_json)?;

    let _wf_runs = conn.execute(
        "UPDATE workflow_runs
         SET stream_id = NULL,
             run_json = json_set(run_json, '$.streamId', NULL)
         WHERE stream_id IN (SELECT value FROM json_each(?1))",
        params![&stream_ids_json],
    )?;
    for table in [
        "stream_runs",
        "workflow_conditions",
        "stream_previews",
        "review_comments",
        "pull_request_comment_states",
    ] {
        let _deleted = conn.execute(
            &format!("DELETE FROM {table} WHERE stream_id IN (SELECT value FROM json_each(?1))"),
            params![&stream_ids_json],
        )?;
    }
    let _clear_prev_reviews = conn.execute(
        "UPDATE code_reviews SET previous_review_id = NULL
         WHERE stream_id IN (SELECT value FROM json_each(?1))",
        params![&stream_ids_json],
    )?;
    let _comment_states = conn.execute(
        "DELETE FROM comment_states
         WHERE link_id IN (
             SELECT id FROM stream_links WHERE stream_id IN (SELECT value FROM json_each(?1))
         )",
        params![&stream_ids_json],
    )?;
    for table in [
        "code_reviews",
        "stream_links",
        "pull_requests",
        "terminals",
        "stream_merges",
    ] {
        let _deleted = conn.execute(
            &format!("DELETE FROM {table} WHERE stream_id IN (SELECT value FROM json_each(?1))"),
            params![&stream_ids_json],
        )?;
    }
    delete_session_rows(conn, &session_ids, &session_ids_json)?;
    for table in ["sessions", "environments", "events", "read_marks"] {
        let _deleted = conn.execute(
            &format!("DELETE FROM {table} WHERE stream_id IN (SELECT value FROM json_each(?1))"),
            params![&stream_ids_json],
        )?;
    }
    let _streams = conn.execute(
        "DELETE FROM streams WHERE id IN (SELECT value FROM json_each(?1))",
        params![&stream_ids_json],
    )?;
    Ok(())
}

fn reparent_surviving_children(
    conn: &Connection,
    stream_ids: &[StreamId],
    stream_ids_json: &str,
    action_id: ActionId,
    now: Timestamp,
) -> Result<(), CoreError> {
    let deleting: std::collections::HashSet<StreamId> = stream_ids.iter().copied().collect();
    let mut surviving_children = conn.prepare(
        "SELECT id, parent_id, repository_id, parent_relation FROM streams
         WHERE parent_id IN (SELECT value FROM json_each(?1))
           AND id NOT IN (SELECT value FROM json_each(?1))
         ORDER BY id",
    )?;
    let to_reparent: Vec<(
        StreamId,
        Option<StreamId>,
        Option<RepositoryId>,
        crate::domain::ParentRelation,
    )> = surviving_children
        .query_map(params![stream_ids_json], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(surviving_children);
    for (child_id, old_parent, child_repository_id, from_relation) in to_reparent {
        let mut ancestor = old_parent;
        let mut seen = vec![child_id];
        while let Some(parent_id) = ancestor {
            if !deleting.contains(&parent_id) {
                break;
            }
            if seen.contains(&parent_id) {
                ancestor = None;
                break;
            }
            seen.push(parent_id);
            ancestor = load_stream(conn, parent_id)?.and_then(|stream| stream.parent_id);
        }
        let relation = crate::lifecycle::parent_relation(conn, child_id, ancestor)?;
        let _updated = conn.execute(
            "UPDATE streams SET parent_id = ?2, parent_relation = ?3 WHERE id = ?1",
            params![child_id, ancestor, relation],
        )?;
        if old_parent != ancestor {
            insert_event(
                conn,
                &Event {
                    id: EventId::generate(),
                    stream_id: Some(child_id),
                    repository_id: child_repository_id,
                    action_id: Some(action_id),
                    payload: crate::events::EventPayload::ParentChanged {
                        from: old_parent,
                        to: ancestor,
                    },
                    occurred_at: now,
                },
            )?;
        }
        if from_relation != relation {
            insert_event(
                conn,
                &Event {
                    id: EventId::generate(),
                    stream_id: Some(child_id),
                    repository_id: child_repository_id,
                    action_id: Some(action_id),
                    payload: crate::events::EventPayload::ParentRelationChanged {
                        from: from_relation,
                        to: relation,
                    },
                    occurred_at: now,
                },
            )?;
        }
    }
    Ok(())
}

fn stream_session_ids(
    conn: &Connection,
    stream_ids_json: &str,
) -> Result<Vec<SessionId>, CoreError> {
    let mut statement = conn
        .prepare("SELECT id FROM sessions WHERE stream_id IN (SELECT value FROM json_each(?1))")?;
    Ok(statement
        .query_map(params![stream_ids_json], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

fn detach_session_references(
    conn: &Connection,
    session_ids: &[SessionId],
    session_ids_json: &str,
) -> Result<(), CoreError> {
    if session_ids.is_empty() {
        return Ok(());
    }
    for (table, column) in [
        ("actions", "actor_session_id"),
        ("workflow_runs", "session_id"),
        ("stream_runs", "session_id"),
        ("terminals", "session_id"),
    ] {
        let _updated = conn.execute(
            &format!(
                "UPDATE {table} SET {column} = NULL
                 WHERE {column} IN (SELECT value FROM json_each(?1))"
            ),
            params![session_ids_json],
        )?;
    }
    Ok(())
}

fn delete_session_rows(
    conn: &Connection,
    session_ids: &[SessionId],
    session_ids_json: &str,
) -> Result<(), CoreError> {
    if session_ids.is_empty() {
        return Ok(());
    }
    for table in [
        "session_turns",
        "session_items",
        "session_usage",
        "session_usage_totals",
        "session_refill_resumes",
        "session_queued_messages",
        "session_event_watches",
        "task_results",
        "approvals",
    ] {
        let _deleted = conn.execute(
            &format!("DELETE FROM {table} WHERE session_id IN (SELECT value FROM json_each(?1))"),
            params![session_ids_json],
        )?;
    }
    Ok(())
}

pub(crate) fn delete_repository(
    conn: &Connection,
    repository_id: RepositoryId,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "DELETE FROM repositories WHERE id = ?1",
        params![repository_id],
    )?;
    Ok(())
}

// ---- streams -----------------------------------------------------------------

pub(crate) const STREAM_COLUMNS: &str = "id, repository_id, parent_id, title, intent, origin, attention, snoozed_until, created_at, updated_at, snoozed_at, note, noted_at, parent_relation, closure_reason, closed_at, closed_by, snooze_scope, woken_at, work_type, device_id, kind, pinned_at";

pub(crate) fn stream_from_row(row: &Row<'_>) -> rusqlite::Result<Stream> {
    let attention: Attention = row.get(6)?;
    Ok(Stream {
        id: row.get(0)?,
        repository_id: row.get(1)?,
        parent_id: row.get(2)?,
        title: row.get(3)?,
        intent: row.get(4)?,
        origin: row.get(5)?,
        attention,
        snoozed_until: row.get(7)?,
        created_at: row.get(8)?,
        updated_at: row.get(9)?,
        snoozed_at: row.get(10)?,
        note: match (row.get::<_, Option<String>>(11)?, row.get(12)?) {
            (Some(text), Some(written_at)) => Some(StreamNote { text, written_at }),
            _ => None,
        },
        parent_relation: row.get(13)?,
        // Closure columns can outlive a reopen that didn't clear them.
        closure: row
            .get::<_, Option<Timestamp>>(15)?
            .filter(|_| attention == Attention::Done)
            .map(|closed_at| -> rusqlite::Result<_> {
                Ok(StreamClosure {
                    reason: row.get(14)?,
                    closed_at,
                    closed_by: row.get(16)?,
                })
            })
            .transpose()?,
        snooze_scope: row
            .get::<_, Option<SnoozeScope>>(17)?
            .filter(|_| attention == Attention::Snoozed),
        woken_at: row.get(18)?,
        work_type: row.get(19)?,
        device_id: row.get(20)?,
        kind: row.get(21)?,
        pinned_at: row.get(22)?,
    })
}

pub(crate) fn insert_stream(conn: &Connection, stream: &Stream) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO streams (id, repository_id, parent_id, title, intent, origin, attention, snoozed_until, created_at, updated_at,
             parent_relation, closure_reason, closed_at, closed_by, snoozed_at, snooze_scope, woken_at, work_type, device_id, kind, pinned_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
        params![
            stream.id,
            stream.repository_id,
            stream.parent_id,
            stream.title,
            stream.intent,
            stream.origin,
            stream.attention,
            stream.snoozed_until,
            stream.created_at,
            stream.updated_at,
            stream.parent_relation,
            stream.closure.as_ref().and_then(|c| c.reason),
            stream.closure.as_ref().map(|c| c.closed_at),
            stream.closure.as_ref().and_then(|c| c.closed_by),
            stream.snoozed_at,
            stream.snooze_scope,
            stream.woken_at,
            stream.work_type,
            stream.device_id,
            stream.kind,
            stream.pinned_at
        ],
    )?;
    Ok(())
}

pub(crate) fn update_stream(conn: &Connection, stream: &Stream) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE streams SET title = ?2, intent = ?3, attention = ?4, snoozed_until = ?5, updated_at = ?6,
             snoozed_at = ?7, note = ?8, noted_at = ?9, repository_id = ?10, parent_id = ?11,
             parent_relation = ?12, closure_reason = ?13, closed_at = ?14, closed_by = ?15,
             snooze_scope = ?16, woken_at = ?17, work_type = ?18, kind = ?19, pinned_at = ?20
         WHERE id = ?1",
        params![
            stream.id,
            stream.title,
            stream.intent,
            stream.attention,
            stream.snoozed_until,
            stream.updated_at,
            stream.snoozed_at,
            stream.note.as_ref().map(|note| note.text.as_str()),
            stream.note.as_ref().map(|note| note.written_at),
            stream.repository_id,
            stream.parent_id,
            stream.parent_relation,
            stream.closure.as_ref().and_then(|c| c.reason),
            stream.closure.as_ref().map(|c| c.closed_at),
            stream.closure.as_ref().and_then(|c| c.closed_by),
            stream.snooze_scope,
            stream.woken_at,
            stream.work_type,
            stream.kind,
            stream.pinned_at
        ],
    )?;
    Ok(())
}

pub(crate) fn load_stream(conn: &Connection, id: StreamId) -> Result<Option<Stream>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {STREAM_COLUMNS} FROM streams WHERE id = ?1"),
            params![id],
            stream_from_row,
        )
        .optional()?)
}

pub(crate) fn require_stream(conn: &Connection, id: StreamId) -> Result<Stream, CoreError> {
    load_stream(conn, id)?.ok_or_else(|| CoreError::not_found("Stream", &id))
}

pub(crate) fn load_oracle_stream(conn: &Connection) -> Result<Option<Stream>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {STREAM_COLUMNS} FROM streams WHERE origin = 'oracle' LIMIT 1"),
            [],
            stream_from_row,
        )
        .optional()?)
}

pub(crate) fn oracle_stream_id(conn: &Connection) -> Result<Option<StreamId>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM streams WHERE origin = 'oracle' LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?)
}

pub(crate) fn is_oracle_stream(conn: &Connection, id: StreamId) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT origin = 'oracle' FROM streams WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(false))
}

/// Whether anything besides its events and read marks belongs to the stream.
pub(crate) fn stream_has_records(conn: &Connection, id: StreamId) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM stream_workflows WHERE stream_id = ?1 AND stage != 'planning')
             OR EXISTS(SELECT 1 FROM streams WHERE parent_id = ?1)
             OR EXISTS(SELECT 1 FROM stream_links WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM environments WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM terminals WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM pull_requests WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM workflow_runs WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM workflow_conditions WHERE stream_id = ?1)
             OR EXISTS(SELECT 1 FROM workflows WHERE state != 'archived'
                 AND json_extract(definition_json, '$.target.streamId') = ?1)",
        params![id],
        |row| row.get(0),
    )?)
}

/// Delete a stream with nothing else belonging to it, and its events and read marks.
pub(crate) fn delete_stream(conn: &Connection, id: StreamId) -> Result<(), CoreError> {
    let _events = conn.execute("DELETE FROM events WHERE stream_id = ?1", params![id])?;
    let _marks = conn.execute("DELETE FROM read_marks WHERE stream_id = ?1", params![id])?;
    let _stream = conn.execute("DELETE FROM streams WHERE id = ?1", params![id])?;
    Ok(())
}

pub(crate) fn stream_descendants(
    conn: &Connection,
    id: StreamId,
) -> Result<Vec<Stream>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "WITH RECURSIVE descendants(id) AS (
            SELECT id FROM streams WHERE parent_id = ?1
            UNION ALL
            SELECT streams.id FROM streams JOIN descendants ON streams.parent_id = descendants.id
        ) SELECT {STREAM_COLUMNS} FROM streams JOIN descendants USING (id)"
    ))?;
    Ok(statement
        .query_map(params![id], stream_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Whether any stream under `id` is still open, below done ones included.
pub(crate) fn stream_has_open_descendants(
    conn: &Connection,
    id: StreamId,
) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "WITH RECURSIVE below(id) AS (
            SELECT id FROM streams WHERE parent_id = ?1
            UNION SELECT s.id FROM streams s JOIN below ON s.parent_id = below.id
        ) SELECT EXISTS(SELECT 1 FROM streams JOIN below USING (id) WHERE attention != 'done')",
        params![id],
        |row| row.get(0),
    )?)
}

pub(crate) fn stream_has_pull_request(conn: &Connection, id: StreamId) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pull_requests WHERE stream_id = ?1)",
        params![id],
        |row| row.get(0),
    )?)
}

// ---- links -------------------------------------------------------------------

pub(crate) const LINK_COLUMNS: &str = "id, stream_id, role, source_json, created_at";

pub(crate) fn link_from_row(row: &Row<'_>) -> rusqlite::Result<StreamLink> {
    Ok(StreamLink {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        role: row.get(2)?,
        source: json_column(row, 3)?,
        created_at: row.get(4)?,
    })
}

pub(crate) fn insert_link(conn: &Connection, link: &StreamLink) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO stream_links (id, stream_id, role, kind, external_id, url, source_json, fetched_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            link.id,
            link.stream_id,
            link.role,
            link.source.kind(),
            link.source.external_id(),
            link.source.url(),
            serde_json::to_string(&link.source)?,
            link.source.fetched_at(),
            link.created_at
        ],
    )?;
    Ok(())
}

pub(crate) fn load_link(conn: &Connection, id: LinkId) -> Result<Option<StreamLink>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {LINK_COLUMNS} FROM stream_links WHERE id = ?1"),
            params![id],
            link_from_row,
        )
        .optional()?)
}

pub(crate) fn delete_link(conn: &Connection, id: LinkId) -> Result<(), CoreError> {
    let _states = conn.execute("DELETE FROM comment_states WHERE link_id = ?1", params![id])?;
    let _rows = conn.execute("DELETE FROM stream_links WHERE id = ?1", params![id])?;
    Ok(())
}

/// Replaces a link's fetched facts, keeping its identity and role.
pub(crate) fn update_link_source(conn: &Connection, link: &StreamLink) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE stream_links SET source_json = ?2, url = ?3, fetched_at = ?4 WHERE id = ?1",
        params![
            link.id,
            serde_json::to_string(&link.source)?,
            link.source.url(),
            link.source.fetched_at()
        ],
    )?;
    Ok(())
}

pub(crate) fn comment_states_for_stream(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Vec<CommentState>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT c.link_id, c.comment_id, c.viewed_at, c.snoozed, c.snoozed_until, c.done_at, c.snoozed_at
         FROM comment_states c JOIN stream_links l ON l.id = c.link_id
         WHERE l.stream_id = ?1 ORDER BY c.comment_id",
    )?;
    Ok(statement
        .query_map(params![stream_id], comment_state_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn load_comment_state(
    conn: &Connection,
    link_id: LinkId,
    comment_id: &str,
) -> Result<Option<CommentState>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT link_id, comment_id, viewed_at, snoozed, snoozed_until, done_at, snoozed_at
             FROM comment_states WHERE link_id = ?1 AND comment_id = ?2",
            params![link_id, comment_id],
            comment_state_from_row,
        )
        .optional()?)
}

pub(crate) fn save_comment_state(
    conn: &Connection,
    state: &CommentState,
    now: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO comment_states (link_id, comment_id, viewed_at, snoozed, snoozed_until, done_at, updated_at, snoozed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT (link_id, comment_id) DO UPDATE SET viewed_at = ?3, snoozed = ?4,
             snoozed_until = ?5, done_at = ?6, updated_at = ?7, snoozed_at = ?8",
        params![
            state.link_id,
            state.comment_id,
            state.viewed_at,
            state.snoozed,
            state.snoozed_until,
            state.done_at,
            now,
            state.snoozed_at
        ],
    )?;
    Ok(())
}

pub(crate) fn comment_state_from_row(row: &Row<'_>) -> rusqlite::Result<CommentState> {
    Ok(CommentState {
        link_id: row.get(0)?,
        comment_id: row.get(1)?,
        viewed_at: row.get(2)?,
        snoozed: row.get(3)?,
        snoozed_until: row.get(4)?,
        done_at: row.get(5)?,
        snoozed_at: row.get(6)?,
    })
}

/// Ids of every stream linked to an external item, oldest link first.
pub(crate) fn streams_linked_to(
    conn: &Connection,
    kind: &str,
    external_id: &str,
) -> Result<Vec<StreamId>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT stream_id FROM stream_links WHERE kind = ?1 AND external_id = ?2 ORDER BY created_at, id",
    )?;
    Ok(statement
        .query_map(params![kind, external_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Whether `stream_id` already links the external item.
pub(crate) fn stream_links_source(
    conn: &Connection,
    stream_id: StreamId,
    source: &LinkedSource,
) -> Result<bool, CoreError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM stream_links WHERE stream_id = ?1 AND kind = ?2 AND external_id = ?3",
            params![stream_id, source.kind(), source.external_id()],
            |_row| Ok(()),
        )
        .optional()?
        .is_some())
}

// ---- events ------------------------------------------------------------------

pub(crate) fn insert_event(conn: &Connection, event: &Event) -> Result<(), CoreError> {
    let sequence: i64 = conn.query_row(
        "UPDATE event_sequence
         SET last_sequence = max(last_sequence, (SELECT coalesce(max(recorded_sequence), 0) FROM events)) + 1
         WHERE id = 1
         RETURNING last_sequence",
        [],
        |row| row.get(0),
    )?;
    let _rows = conn.execute(
        "INSERT INTO events (id, stream_id, repository_id, action_id, kind, payload_json, occurred_at, recorded_sequence)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            event.id,
            event.stream_id,
            event.repository_id,
            event.action_id,
            event.payload.kind(),
            serde_json::to_string(&event.payload)?,
            event.occurred_at,
            sequence
        ],
    )?;
    Ok(())
}

pub(crate) const EVENT_COLUMNS: &str =
    "id, stream_id, repository_id, action_id, payload_json, occurred_at";

pub(crate) fn event_from_row(row: &Row<'_>) -> rusqlite::Result<Event> {
    Ok(Event {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        repository_id: row.get(2)?,
        action_id: row.get(3)?,
        payload: json_column(row, 4)?,
        occurred_at: row.get(5)?,
    })
}

// ---- action log --------------------------------------------------------------

pub(crate) struct ActionStart<'a> {
    pub id: ActionId,
    pub actor: crate::actions::Actor,
    pub actor_device_id: Option<DeviceId>,
    pub kind: &'a str,
    pub arguments_json: &'a str,
    pub stream_id: Option<StreamId>,
    pub started_at: Timestamp,
}

pub(crate) fn log_action_started(
    conn: &Connection,
    start: &ActionStart<'_>,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO actions (id, actor, kind, arguments_json, status, stream_id, started_at, actor_session_id, actor_trigger_id, actor_source_id, actor_device_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            start.id,
            start.actor.kind(),
            start.kind,
            start.arguments_json,
            ActionStatus::Running,
            start.stream_id,
            start.started_at,
            start.actor.session_id(),
            start.actor.trigger_id(),
            start.actor.source_id(),
            start.actor_device_id
        ],
    )?;
    Ok(())
}

pub(crate) fn log_action_succeeded(
    conn: &Connection,
    id: ActionId,
    outcome: &ActionOutcome,
    finished_at: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE actions SET status = ?2, outcome_json = ?3, finished_at = ?4,
             stream_id = COALESCE(?5, stream_id), repository_id = COALESCE(?6, repository_id)
         WHERE id = ?1",
        params![
            id,
            ActionStatus::Succeeded,
            outcome.logged_outcome()?,
            finished_at,
            outcome.stream().map(|stream| stream.id),
            outcome.repository_id()
        ],
    )?;
    Ok(())
}

pub(crate) fn log_action_failed(
    conn: &Connection,
    id: ActionId,
    error: &str,
    finished_at: Timestamp,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE actions SET status = ?2, error_message = ?3, finished_at = ?4 WHERE id = ?1",
        params![id, ActionStatus::Failed, error, finished_at],
    )?;
    Ok(())
}

/// Marks actions left running by a previous app process as failed.
pub(crate) fn fail_interrupted_actions(
    conn: &Connection,
    now: Timestamp,
) -> Result<usize, CoreError> {
    Ok(conn.execute(
        "UPDATE actions SET status = ?1, error_message = ?2, finished_at = ?3 WHERE status = ?4",
        params![
            ActionStatus::Failed,
            "Interrupted: the app exited before this action finished.",
            now,
            ActionStatus::Running
        ],
    )?)
}

pub(crate) const ACTION_COLUMNS: &str = "id, actor, kind, arguments_json, status, outcome_json, error_message, \
     stream_id, repository_id, started_at, finished_at, actor_session_id, actor_trigger_id, actor_source_id, actor_device_id";

pub(crate) fn action_from_row(row: &Row<'_>) -> rusqlite::Result<ActionRecord> {
    Ok(ActionRecord {
        id: row.get(0)?,
        actor: row.get(1)?,
        kind: row.get(2)?,
        arguments: json_column(row, 3)?,
        status: row.get(4)?,
        outcome: optional_json_column(row, 5)?,
        error: row.get(6)?,
        stream_id: row.get(7)?,
        repository_id: row.get(8)?,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
        actor_session_id: row.get(11)?,
        actor_trigger_id: row.get(12)?,
        actor_source_id: row.get(13)?,
        actor_device_id: row.get(14)?,
    })
}

// ---- environments ------------------------------------------------------------

pub(crate) const ENVIRONMENT_COLUMNS: &str = "id, stream_id, repository_id, path, branch, base_ref, base_commit, state, created_at, retired_at, kind";

pub(crate) fn environment_from_row(row: &Row<'_>) -> rusqlite::Result<Environment> {
    Ok(Environment {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        repository_id: row.get(2)?,
        path: row.get(3)?,
        branch: row.get(4)?,
        base_ref: row.get(5)?,
        base_commit: row.get(6)?,
        state: row.get(7)?,
        created_at: row.get(8)?,
        retired_at: row.get(9)?,
        kind: row.get(10)?,
    })
}

/// Every environment with a worktree meant to exist (not retired).
pub(crate) fn active_environments(conn: &Connection) -> Result<Vec<Environment>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {ENVIRONMENT_COLUMNS} FROM environments WHERE state = 'active'"
    ))?;
    Ok(statement
        .query_map([], environment_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn environment_for_stream(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Option<Environment>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {ENVIRONMENT_COLUMNS} FROM environments WHERE stream_id = ?1"),
            params![stream_id],
            environment_from_row,
        )
        .optional()?)
}

pub(crate) fn insert_environment(
    conn: &Connection,
    environment: &Environment,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO environments (id, stream_id, repository_id, path, branch, base_ref, base_commit, state, created_at, retired_at, kind)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            environment.id,
            environment.stream_id,
            environment.repository_id,
            environment.path,
            environment.branch,
            environment.base_ref,
            environment.base_commit,
            environment.state,
            environment.created_at,
            environment.retired_at,
            environment.kind
        ],
    )?;
    Ok(())
}

/// The active environment at `path`, if some stream is using it.
pub(crate) fn active_environment_at(
    conn: &Connection,
    path: &str,
) -> Result<Option<Environment>, CoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {ENVIRONMENT_COLUMNS} FROM environments WHERE path = ?1 AND state = 'active'"
            ),
            params![path],
            environment_from_row,
        )
        .optional()?)
}

/// Records the branch a local checkout is on now.
pub(crate) fn update_environment_branch(
    conn: &Connection,
    environment: &Environment,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE environments SET branch = ?2 WHERE id = ?1",
        params![environment.id, environment.branch],
    )?;
    Ok(())
}

/// Records where an environment lives now and what kind it is, after it
/// moved (a worktree made elsewhere, recreated in MergeTray's folder).
pub(crate) fn update_environment_location(
    conn: &Connection,
    environment: &Environment,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE environments SET kind = ?2, path = ?3 WHERE id = ?1",
        params![environment.id, environment.kind, environment.path],
    )?;
    Ok(())
}

pub(crate) fn update_environment_state(
    conn: &Connection,
    environment: &Environment,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE environments SET state = ?2, retired_at = ?3 WHERE id = ?1",
        params![environment.id, environment.state, environment.retired_at],
    )?;
    Ok(())
}

// ---- terminals ---------------------------------------------------------------

pub(crate) const TERMINAL_COLUMNS: &str = "id, stream_id, environment_id, cwd, shell, started_at, ended_at, exit_code, end_reason, session_id";

pub(crate) fn terminal_from_row(row: &Row<'_>) -> rusqlite::Result<TerminalSession> {
    Ok(TerminalSession {
        id: row.get(0)?,
        stream_id: row.get(1)?,
        environment_id: row.get(2)?,
        cwd: row.get(3)?,
        shell: row.get(4)?,
        started_at: row.get(5)?,
        ended_at: row.get(6)?,
        exit_code: row.get(7)?,
        end_reason: row.get(8)?,
        session_id: row.get(9)?,
    })
}

pub(crate) fn insert_terminal(
    conn: &Connection,
    terminal: &TerminalSession,
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "INSERT INTO terminals (id, stream_id, environment_id, cwd, shell, started_at, session_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            terminal.id,
            terminal.stream_id,
            terminal.environment_id,
            terminal.cwd,
            terminal.shell,
            terminal.started_at,
            terminal.session_id
        ],
    )?;
    Ok(())
}

pub(crate) fn delete_terminal(conn: &Connection, id: TerminalId) -> Result<(), CoreError> {
    let _rows = conn.execute("DELETE FROM terminals WHERE id = ?1", params![id])?;
    Ok(())
}

pub(crate) fn load_terminal(
    conn: &Connection,
    id: TerminalId,
) -> Result<Option<TerminalSession>, CoreError> {
    Ok(conn
        .query_row(
            &format!("SELECT {TERMINAL_COLUMNS} FROM terminals WHERE id = ?1"),
            params![id],
            terminal_from_row,
        )
        .optional()?)
}

pub(crate) fn terminal_scrollback(conn: &Connection, id: TerminalId) -> Result<Vec<u8>, CoreError> {
    Ok(conn.query_row(
        "SELECT scrollback FROM terminals WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )?)
}

pub(crate) fn save_terminal_scrollback(
    conn: &Connection,
    id: TerminalId,
    scrollback: &[u8],
) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE terminals SET scrollback = ?2 WHERE id = ?1 AND ended_at IS NULL",
        params![id, scrollback],
    )?;
    Ok(())
}

/// Records a terminal's end. Returns `false` if it was already recorded.
pub(crate) fn end_terminal(
    conn: &Connection,
    id: TerminalId,
    end: &TerminalEnd<'_>,
) -> Result<bool, CoreError> {
    let rows = conn.execute(
        "UPDATE terminals SET ended_at = ?2, exit_code = ?3, end_reason = ?4, scrollback = ?5
         WHERE id = ?1 AND ended_at IS NULL",
        params![id, end.at, end.code, end.reason, end.scrollback],
    )?;
    Ok(rows > 0)
}

pub(crate) struct TerminalEnd<'a> {
    pub at: Timestamp,
    pub code: Option<i32>,
    pub reason: TerminalEndReason,
    pub scrollback: &'a [u8],
}

/// Marks terminals left open by a previous run (for example after a crash) as ended.
pub(crate) fn end_orphaned_terminals(
    conn: &Connection,
    now: Timestamp,
) -> Result<usize, CoreError> {
    Ok(conn.execute(
        "UPDATE terminals SET ended_at = ?1, end_reason = ?2 WHERE ended_at IS NULL",
        params![now, TerminalEndReason::AppQuit],
    )?)
}

/// A stream's recent shell terminals. Agent terminals show with their session.
pub(crate) fn recent_terminals(
    conn: &Connection,
    stream_id: StreamId,
    limit: u32,
) -> Result<Vec<TerminalSession>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {TERMINAL_COLUMNS} FROM terminals WHERE stream_id = ?1 AND session_id IS NULL
         ORDER BY started_at DESC, id DESC LIMIT ?2"
    ))?;
    Ok(statement
        .query_map(params![stream_id, limit], terminal_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// The latest terminal an agent session ran in.
pub(crate) fn latest_session_terminal(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<TerminalSession>, CoreError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {TERMINAL_COLUMNS} FROM terminals WHERE session_id = ?1
                 ORDER BY started_at DESC, rowid DESC LIMIT 1"
            ),
            params![session_id],
            terminal_from_row,
        )
        .optional()?)
}

pub(crate) fn links_for_stream(
    conn: &Connection,
    stream_id: StreamId,
) -> Result<Vec<StreamLink>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {LINK_COLUMNS} FROM stream_links WHERE stream_id = ?1 ORDER BY created_at"
    ))?;
    Ok(statement
        .query_map(params![stream_id], link_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_databases_start_migrated_and_share_nothing() {
        let first = open(None).unwrap();
        first.execute_batch("CREATE TABLE scratch (id)").unwrap();
        let second = open(None).unwrap();

        let version: i64 = second
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, i64::try_from(MIGRATIONS.len()).unwrap());
        let foreign_keys: bool = second
            .pragma_query_value(None, "foreign_keys", |row| row.get(0))
            .unwrap();
        assert!(foreign_keys);
        let streams: i64 = second
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'streams'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(streams, 1);
        let scratch: i64 = second
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'scratch'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(scratch, 0);
    }

    /// Names the database [`other_process_takes_the_database`] tries to take.
    const TAKE_DATABASE: &str = "MERGETRAY_TEST_TAKE_DATABASE";

    /// Not a check of its own: the other process in
    /// [`an_open_database_stays_locked_against_other_processes`], since a
    /// process never sees its own locks.
    #[test]
    fn other_process_takes_the_database() {
        let Some(path) = std::env::var_os(TAKE_DATABASE) else {
            return;
        };
        let conn = Connection::open(path).unwrap();
        conn.pragma_update(None, "busy_timeout", 0).unwrap();
        // Leaving write-ahead logging needs the database to itself.
        let taken: rusqlite::Result<String> =
            conn.pragma_update_and_check(None, "journal_mode", "delete", |row| row.get(0));
        assert_eq!(
            taken.unwrap_err().sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy)
        );
    }

    /// Without its locks, the next program to open the database truncates the
    /// `-shm` file this process has mapped, which kills it with SIGBUS.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "The other process is this test binary, not a tool"
    )]
    fn an_open_database_stays_locked_against_other_processes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mergetray.sqlite");
        let _conn = open(Some(&path)).unwrap();

        let other = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "db::tests::other_process_takes_the_database"])
            .env(TAKE_DATABASE, &path)
            .output()
            .unwrap();

        let output = String::from_utf8_lossy(&other.stdout);
        assert!(output.contains("1 passed"), "{output}");
    }

    /// A database file as an older build left it, at schema `version`.
    fn database_at(path: &Path, version: i64) {
        let mut conn = Connection::open(path).unwrap();
        let _mode: String = conn
            .pragma_update_and_check(None, "journal_mode", "wal", |row| row.get(0))
            .unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        for (number, sql) in (1_i64..=version).zip(MIGRATIONS.iter()) {
            let tx = conn.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", number).unwrap();
            tx.commit().unwrap();
        }
    }

    fn version_of(path: &Path) -> i64 {
        Connection::open(path)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    fn backup_names(directory: &Path) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_database_is_backed_up_before_it_is_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mergetray.sqlite");
        let backups = dir.path().join("backups/mergetray");

        // A new database has nothing to back up, and nor does a current one.
        drop(open(Some(&path)).unwrap());
        drop(open(Some(&path)).unwrap());
        assert!(!backups.exists());
        std::fs::remove_file(&path).unwrap();

        database_at(&path, 18);
        // Left in the write-ahead log, as after a crash.
        let writer = Connection::open(&path).unwrap();
        writer.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        writer
            .execute_batch("UPDATE settings SET snooze_morning_hour = 11")
            .unwrap();
        let crashed = dir.path().join("crashed.sqlite");
        for suffix in ["", "-wal"] {
            let mut from = path.as_os_str().to_os_string();
            from.push(suffix);
            let mut to = crashed.as_os_str().to_os_string();
            to.push(suffix);
            let _bytes = std::fs::copy(from, to).unwrap();
        }
        drop(open(Some(&crashed)).unwrap());

        let backup = dir.path().join("backups/crashed/schema-18.sqlite");
        assert_eq!(version_of(&crashed), latest_schema_version().unwrap());
        assert_eq!(version_of(&backup), 18);
        let hour: i64 = Connection::open(&backup)
            .unwrap()
            .query_row("SELECT snooze_morning_hour FROM settings", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(hour, 11);
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(&backup).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_last_two_schema_backups_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mergetray.sqlite");
        let backups = dir.path().join("backups/mergetray");
        for version in [16, 17, 18, 18] {
            for suffix in ["", "-wal", "-shm"] {
                let mut file = path.as_os_str().to_os_string();
                file.push(suffix);
                let _missing = std::fs::remove_file(file);
            }
            database_at(&path, version);
            drop(open(Some(&path)).unwrap());
        }
        assert_eq!(
            backup_names(&backups),
            ["schema-17.sqlite", "schema-18.sqlite"]
        );
    }

    #[test]
    fn a_failed_backup_leaves_the_database_unmigrated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mergetray.sqlite");
        database_at(&path, 18);
        std::fs::write(dir.path().join("backups"), "in the way").unwrap();

        let error = open(Some(&path)).unwrap_err();

        assert!(error.to_string().contains("back up"), "{error}");
        assert_eq!(version_of(&path), 18);
    }

    #[test]
    fn migration_0009_backfills_granular_mcp_permissions_from_existing_setting() {
        for legacy_value in [0_i64, 1_i64] {
            let mut conn = Connection::open_in_memory().unwrap();
            conn.pragma_update(None, "foreign_keys", false).unwrap();
            for (version, sql) in (1_i64..=8).zip(MIGRATIONS.iter().take(8)) {
                let tx = conn.transaction().unwrap();
                tx.execute_batch(sql).unwrap();
                tx.pragma_update(None, "user_version", version).unwrap();
                tx.commit().unwrap();
            }
            let _rows = conn
                .execute(
                    "UPDATE settings SET allow_cross_stream_and_automation_mcp = ?1 WHERE id = 1",
                    [legacy_value],
                )
                .unwrap();

            migrate(&mut conn).unwrap();

            let (reads, orchestration, runs, config): (bool, bool, bool, bool) = conn
                .query_row(
                    "SELECT allow_cross_stream_reads_mcp, allow_cross_stream_orchestration_mcp,
                            allow_workflow_runs_mcp, allow_workflow_configuration_mcp
                     FROM settings WHERE id = 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .unwrap();
            let expected = legacy_value == 1;
            assert_eq!(reads, expected);
            assert_eq!(orchestration, expected);
            assert_eq!(runs, expected);
            assert_eq!(config, expected);

            let legacy_col_exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info('settings')
                                   WHERE name = 'allow_cross_stream_and_automation_mcp')",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(!legacy_col_exists);
        }
    }

    /// Whether a definition's `merged` step marks the stream Done.
    fn merged_resolves(definition: &serde_json::Value) -> Option<bool> {
        definition["nodes"]
            .as_array()?
            .iter()
            .find(|node| node["id"] == "merged")?["body"]["resolveStream"]
            .as_bool()
    }

    /// The JSON column `sql` reads for `id`.
    fn json_row(conn: &Connection, sql: &str, id: &str) -> serde_json::Value {
        let json: String = conn.query_row(sql, [id], |row| row.get(0)).unwrap();
        serde_json::from_str(&json).unwrap()
    }

    /// A foreign-key-free in-memory database migrated to `version`.
    fn connection_at_version(version: usize) -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        for (number, sql) in (1_i64..).zip(MIGRATIONS.iter().take(version)) {
            let tx = conn.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", number).unwrap();
            tx.commit().unwrap();
        }
        conn
    }

    /// A stream named `id` with one run of `workflow` holding `run`.
    fn insert_stream_run(
        conn: &Connection,
        id: &str,
        workflow: &str,
        active: bool,
        run: &serde_json::Value,
    ) {
        let _stream = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES (?1, ?1, '', 'user', 'active', 0, 0)",
                [id],
            )
            .unwrap();
        let _run = conn
            .execute(
                "INSERT INTO stream_runs (id, stream_id, workflow_id, active, started_at, run_json)
                 VALUES (?1, ?1, ?2, ?3, 0, ?4)",
                params![id, workflow, active, run.to_string()],
            )
            .unwrap();
    }

    #[test]
    fn semi_automatic_upgrades_saved_approved_and_active_definitions() {
        const MANUAL: &str = "00000000-0000-7002-8000-000000000001";
        const SEMI: &str = "00000000-0000-7002-8000-000000000002";
        const SAVED: &str = "SELECT definition_json FROM workflows WHERE id = ?1";
        const APPROVED: &str =
            "SELECT definition_json FROM workflow_approvals WHERE workflow_id = ?1";
        const RUN: &str = "SELECT run_json FROM stream_runs WHERE id = ?1";
        let conn = connection_at_version(12);
        let semi = json_row(&conn, SAVED, SEMI);
        let manual = json_row(&conn, SAVED, MANUAL);
        assert_eq!(merged_resolves(&semi), Some(false));
        assert_eq!(merged_resolves(&manual), Some(false));
        // An edited workflow keeps its session choices.
        let mut renamed = semi.clone();
        for node in renamed["nodes"].as_array_mut().unwrap() {
            if node["id"] == "merged" {
                node["id"] = "landed".into();
            }
        }
        // Manual, with a switch to Semi-automatic queued.
        let switching = serde_json::json!({
            "definition": manual,
            "switchTo": { "revision": 1, "definition": semi },
        });
        // (stream, workflow, active, run)
        let runs = [
            (
                "active-semi",
                SEMI,
                true,
                serde_json::json!({ "revision": 1, "definition": semi }),
            ),
            (
                "ended-semi",
                SEMI,
                false,
                serde_json::json!({ "revision": 1, "definition": semi }),
            ),
            (
                "manual",
                MANUAL,
                true,
                serde_json::json!({ "definition": manual }),
            ),
            (
                "renamed",
                SEMI,
                true,
                serde_json::json!({ "revision": 2, "definition": renamed }),
            ),
            ("switching", MANUAL, true, switching.clone()),
            ("ended-switching", MANUAL, false, switching),
        ];
        for (stream, workflow, active, json) in &runs {
            insert_stream_run(&conn, stream, workflow, *active, json);
        }

        // Through 0017; 0018 then inserts a Prepare PR step.
        for migration in MIGRATIONS.get(12..17).unwrap() {
            conn.execute_batch(migration).unwrap();
        }
        conn.pragma_update(None, "user_version", 17_i64).unwrap();

        let saved = json_row(&conn, SAVED, SEMI);
        assert_eq!(merged_resolves(&saved), Some(true));
        assert_eq!(saved, json_row(&conn, APPROVED, SEMI));
        assert_eq!(
            merged_resolves(&json_row(&conn, SAVED, MANUAL)),
            Some(false)
        );
        assert_eq!(
            merged_resolves(&json_row(&conn, APPROVED, MANUAL)),
            Some(false)
        );
        // Ended runs, Manual, and a renamed step are left alone.
        for (stream, _, _, json) in &runs {
            if matches!(
                *stream,
                "ended-semi" | "manual" | "renamed" | "ended-switching"
            ) {
                assert_eq!(json_row(&conn, RUN, stream), *json, "{stream}");
            }
        }
        let switched = json_row(&conn, RUN, "switching");
        assert_eq!(merged_resolves(&switched["definition"]), Some(false));
        assert_eq!(switched["switchTo"]["definition"], saved);
        // Nothing else in a rewritten run changes.
        let mut expected = runs[0].3.clone();
        for node in expected["definition"]["nodes"].as_array_mut().unwrap() {
            if node["id"] == "merged" {
                node["body"]["resolveStream"] = true.into();
            } else if node["id"] == "fix" || node["id"] == "pr-fix" {
                node["body"]["sessionFrom"] = "build".into();
            }
        }
        assert_eq!(saved, expected["definition"]);
        assert_eq!(json_row(&conn, RUN, "active-semi"), expected);
    }

    #[test]
    fn migration_0014_adds_device_identity_and_nullable_provenance_columns() {
        let mut conn = connection_at_version(13);
        let stream_id = StreamId::generate();
        let action_id = ActionId::generate();
        let _rows = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES (?1, 'Legacy stream', '', 'user', 'active', 1, 1)",
                [stream_id],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO actions (id, actor, kind, arguments_json, status, started_at)
                 VALUES (?1, 'human', 'set_settings', '{}', 'succeeded', 1)",
                [action_id],
            )
            .unwrap();

        migrate(&mut conn).unwrap();

        let stream_device_id: Option<String> = conn
            .query_row(
                "SELECT device_id FROM streams WHERE id = ?1",
                [stream_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stream_device_id, None);

        let action_device_id: Option<String> = conn
            .query_row(
                "SELECT actor_device_id FROM actions WHERE id = ?1",
                [action_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(action_device_id, None);

        let table_exists: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'device_identity')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(table_exists);
    }

    #[test]
    fn migration_0015_adds_remote_access_tables_off_by_default() {
        let mut conn = connection_at_version(14);
        migrate(&mut conn).unwrap();

        let (enabled, port, updated_at): (bool, u16, i64) = conn
            .query_row(
                "SELECT enabled, port, updated_at FROM remote_access_config WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert!(!enabled);
        assert_eq!(port, 47323);
        assert_eq!(updated_at, 0);

        for table in [
            "remote_access_config",
            "remote_pairing_codes",
            "remote_paired_devices",
            "remote_hosts",
        ] {
            let exists: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(exists, "missing table {table}");
        }

        // Multiple revoked paired devices may all have NULL token_hash.
        let first = DeviceId::generate();
        let second = DeviceId::generate();
        for id in [first, second] {
            let _rows = conn
                .execute(
                    "INSERT INTO remote_paired_devices (device_id, name, token_hash, paired_at, last_seen_at, revoked_at)
                     VALUES (?1, 'Revoked Mac', NULL, 10, 10, 20)",
                    [id],
                )
                .unwrap();
        }
    }

    fn heavy_pr_snapshot_json(number: u32, state: &str) -> String {
        serde_json::json!({
            "number": number,
            "title": format!("PR #{number}"),
            "body": "x".repeat(4096),
            "url": format!("https://github.com/acme/widgets/pull/{number}"),
            "state": state,
            "isDraft": false,
            "headBranch": format!("branch-{number}"),
            "headSha": format!("sha-{number}"),
            "baseBranch": "main",
            "author": "alice",
            "viewerIsAuthor": true,
            "reviewRequestedFromViewer": false,
            "approvedBy": ["bob"],
            "changesRequestedBy": [],
            "reviewRequestedFrom": [],
            "reviewThreads": [{"id": "t1", "resolved": false, "outdated": false, "body": "note", "createdAt": "", "comments": 1}],
            "checks": {"state": "passing", "passed": 1, "failed": 0, "pending": 0, "failing": [], "runs": []},
            "mergeable": "mergeable",
            "mergeState": "clean",
            "autoMerge": false,
            "additions": 10,
            "deletions": 2,
            "changedFiles": 1,
            "files": [{"path": "src/lib.rs", "additions": 10, "deletions": 2}],
            "updatedAt": "2026-05-01T00:00:00Z",
            "timeline": [{"kind": "comment", "text": "hi", "occurredAt": "", "body": "long comment"}],
            "deployments": [{"environment": "preview", "state": "active", "url": null, "sha": "sha", "creator": null, "updatedAt": ""}],
            "avatars": {"alice": "https://example.com/a.png"}
        })
        .to_string()
    }

    const PREPARE_SEMI: &str = "00000000-0000-7002-8000-000000000002";
    const PREPARE_SAVED: &str = "SELECT definition_json FROM workflows WHERE id = ?1";
    const PREPARE_APPROVED: &str =
        "SELECT definition_json FROM workflow_approvals WHERE workflow_id = ?1";
    const PREPARE_RUN: &str = "SELECT run_json FROM stream_runs WHERE id = ?1";

    fn prepare_step(definition: &serde_json::Value) -> serde_json::Value {
        definition["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["id"] == "prepare-pr")
            .unwrap()
            .clone()
    }

    #[test]
    fn migration_0026_drops_only_the_oracle_alpha_feature() {
        for (before, after) in [
            (
                r#"["expand_build_preview","oracle","split_attention_by_phase"]"#,
                r#"["expand_build_preview","split_attention_by_phase"]"#,
            ),
            // The column is NOT NULL, so dropping the last feature must leave an empty list.
            (r#"["oracle"]"#, "[]"),
            ("[]", "[]"),
        ] {
            let mut conn = connection_at_version(25);
            let _changed = conn
                .execute("UPDATE settings SET alpha_features = ?1", [before])
                .unwrap();
            migrate(&mut conn).unwrap();
            let features: String = conn
                .query_row("SELECT alpha_features FROM settings", [], |row| row.get(0))
                .unwrap();
            assert_eq!(features, after, "migrating {before}");
        }
    }

    #[test]
    fn migration_0034_drops_only_the_voice_for_dingus_alpha_feature() {
        for (before, after) in [
            (
                r#"["expand_build_preview","voice_for_dingus","split_attention_by_phase"]"#,
                r#"["expand_build_preview","split_attention_by_phase"]"#,
            ),
            (r#"["voice_for_dingus"]"#, "[]"),
            ("[]", "[]"),
        ] {
            let mut conn = connection_at_version(33);
            let _changed = conn
                .execute("UPDATE settings SET alpha_features = ?1", [before])
                .unwrap();
            migrate(&mut conn).unwrap();
            let features: String = conn
                .query_row("SELECT alpha_features FROM settings", [], |row| row.get(0))
                .unwrap();
            assert_eq!(features, after, "migrating {before}");
        }
    }

    #[test]
    fn migration_0028_marks_read_answers_reviewed() {
        /// A turn: its id, whether it gave a final answer, and whether that was read.
        type Turn = (&'static str, bool, bool);
        let mut conn = connection_at_version(27);
        // (session, ended, reviewed cursor, turns)
        let sessions: [(&str, bool, Option<&str>, &[Turn]); 5] = [
            (
                "read",
                false,
                None,
                &[("t1", true, true), ("t2", true, true)],
            ),
            (
                "unread",
                false,
                None,
                &[("t1", true, true), ("t2", true, false)],
            ),
            (
                "cursor",
                false,
                Some("t1"),
                &[("t1", true, false), ("t2", true, true)],
            ),
            ("ended", true, None, &[("t1", true, true)]),
            (
                "working",
                false,
                None,
                &[("t1", true, true), ("t2", false, false)],
            ),
        ];
        for (session, ended, cursor, turns) in sessions {
            let _stream = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, ?1, '', 'user', 'active', 0, 0)",
                    [session],
                )
                .unwrap();
            let _environment = conn
                .execute(
                    "INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at)
                     VALUES (?1, ?1, NULL, 'standalone', ?1, '', '', '', 'active', 0)",
                    [session],
                )
                .unwrap();
            let _session = conn
                .execute(
                    "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id,
                         title, brief, state, created_at, updated_at, reviewed_turn_id, ended_at)
                     VALUES (?1, ?1, ?1, 'codex', ?1, '', '', 'idle', 0, 0, ?2, ?3)",
                    params![session, cursor, ended.then_some(1_i64)],
                )
                .unwrap();
            for (at, (turn, answer, read)) in (1_i64..).zip(turns.iter()) {
                // The last turn of "working" is still running.
                let status = if session == "working" && !answer {
                    "in_progress"
                } else {
                    "completed"
                };
                let _turn = conn
                    .execute(
                        "INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
                         VALUES (?1, ?2, ?3, ?4, ?4)",
                        params![session, turn, status, at],
                    )
                    .unwrap();
                let item = serde_json::json!({ "type": "agent_message", "finalAnswer": answer });
                let _item = conn
                    .execute(
                        "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                         VALUES (?1, ?2, ?2, ?3, ?4, ?3)",
                        params![session, turn, at, item.to_string()],
                    )
                    .unwrap();
                if *read {
                    let _mark = conn
                        .execute(
                            "INSERT INTO read_marks (stream_id, source)
                             VALUES (?1, json_object('type', 'session_output', 'sessionId', ?1, 'turnId', ?2))",
                            params![session, turn],
                        )
                        .unwrap();
                }
            }
        }
        migrate(&mut conn).unwrap();
        let reviewed = |session: &str| -> Option<String> {
            conn.query_row(
                "SELECT reviewed_turn_id FROM sessions WHERE id = ?1",
                [session],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(reviewed("read").as_deref(), Some("t2"));
        assert_eq!(reviewed("unread"), None, "unread answers still need review");
        assert_eq!(reviewed("cursor").as_deref(), Some("t2"));
        assert_eq!(reviewed("ended"), None);
        assert_eq!(reviewed("working").as_deref(), Some("t1"));
    }

    #[test]
    fn migration_0033_removes_dingus_quick_reactions_from_chats() {
        let mut conn = connection_at_version(32);
        let _stream = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES ('s', 's', '', 'user', 'active', 0, 0)",
                [],
            )
            .unwrap();
        let _environment = conn
            .execute(
                "INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at)
                 VALUES ('s', 's', NULL, 'standalone', 's', '', '', '', 'active', 0)",
                [],
            )
            .unwrap();
        let _session = conn
            .execute(
                "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id,
                     title, brief, state, created_at, updated_at)
                 VALUES ('s', 's', 's', 'codex', 's', '', '', 'idle', 0, 0)",
                [],
            )
            .unwrap();
        let items = [
            (
                "user",
                serde_json::json!({ "type": "user_message", "text": "Check payments" }),
            ),
            (
                "ack-1",
                serde_json::json!({ "type": "acknowledgement", "text": "On it." }),
            ),
            (
                "reply",
                serde_json::json!({ "type": "agent_message", "text": "Done.", "finalAnswer": true }),
            ),
        ];
        for (seq, (item_id, item)) in (1_i64..).zip(items) {
            let _item = conn
                .execute(
                    "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                     VALUES ('s', ?1, 't1', ?2, ?3, ?2)",
                    params![item_id, seq, item.to_string()],
                )
                .unwrap();
        }
        migrate(&mut conn).unwrap();
        let mut kept = conn
            .prepare("SELECT item_id FROM session_items ORDER BY seq")
            .unwrap();
        let kept: Vec<String> = kept
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(kept, ["user", "reply"]);
    }

    #[test]
    fn migration_0022_makes_prepare_pr_only_draft() {
        const SEMI: &str = PREPARE_SEMI;
        const NODE: &str = "00000000-0000-7003-8000-000000000012";
        const SAVED: &str = PREPARE_SAVED;
        const APPROVED: &str = PREPARE_APPROVED;
        const SHARED: &str = "SELECT settings_json FROM shared_nodes WHERE id = ?1";
        const RUN: &str = PREPARE_RUN;
        let conn = connection_at_version(21);
        let semi = json_row(&conn, SAVED, SEMI);
        let old = prepare_step(&semi)["body"]["instructions"].clone();
        assert!(old.as_str().unwrap().contains("run any required checks"));
        let run = serde_json::json!({ "revision": 1, "definition": semi });
        insert_stream_run(&conn, "active", SEMI, true, &run);
        insert_stream_run(&conn, "ended", SEMI, false, &run);
        let switching = serde_json::json!({
            "definition": semi,
            "switchTo": { "revision": 1, "definition": semi },
        });
        insert_stream_run(&conn, "switching", SEMI, true, &switching);

        // Only 0022; later migrations change the definitions too.
        conn.execute_batch(MIGRATIONS.get(21).unwrap()).unwrap();

        let revision: u32 = conn
            .query_row(
                "SELECT revision FROM shared_nodes WHERE id = ?1",
                [NODE],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(revision, 2);
        let new = crate::pulls::PREPARE_PULL_REQUEST_INSTRUCTIONS;
        assert_eq!(json_row(&conn, SHARED, NODE)["instructions"], new);
        let saved = json_row(&conn, SAVED, SEMI);
        for step in [
            prepare_step(&saved),
            prepare_step(&json_row(&conn, APPROVED, SEMI)),
            prepare_step(&json_row(&conn, RUN, "active")["definition"]),
            prepare_step(&json_row(&conn, RUN, "switching")["definition"]),
            prepare_step(&json_row(&conn, RUN, "switching")["switchTo"]["definition"]),
        ] {
            assert_eq!(step["body"]["instructions"], new);
            assert_eq!(step["shared"]["revision"], 2);
        }
        // Nothing else in the definition changes.
        let mut expected = semi.clone();
        for node in expected["nodes"].as_array_mut().unwrap() {
            if node["id"] == "prepare-pr" {
                node["body"]["instructions"] = new.into();
                node["shared"]["revision"] = 2.into();
            }
        }
        assert_eq!(saved, expected);
        assert_eq!(json_row(&conn, RUN, "ended"), run);
    }

    #[test]
    fn migration_0022_syncs_other_workflows_linking_prepare_pr() {
        const CUSTOM: &str = "custom-workflow";
        const SAVED: &str = PREPARE_SAVED;
        const APPROVED: &str = PREPARE_APPROVED;
        const RUN: &str = PREPARE_RUN;
        let mut conn = connection_at_version(21);
        let semi = json_row(&conn, SAVED, PREPARE_SEMI);
        let old = prepare_step(&semi)["body"]["instructions"].clone();
        // A user workflow linking the node from a second step and a State ->
        // Action entry, so the sync isn't tied to the shipped workflow.
        let mut custom = semi.clone();
        custom["id"] = CUSTOM.into();
        let mut second = prepare_step(&semi);
        second["id"] = "prepare-again".into();
        custom["nodes"].as_array_mut().unwrap().push(second);
        custom["attached"]["stateActions"] = serde_json::json!([
            { "state": "other", "node": { "id": "unlinked", "body": { "instructions": old } } },
            { "state": "ready", "node": prepare_step(&semi) },
        ]);
        let _rows = conn
            .execute(
                "INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
                 VALUES (?1, ?2, 1, 'enabled', 0, 0)",
                params![CUSTOM, custom.to_string()],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO workflow_approvals (workflow_id, revision, definition_json, approved_at)
                 VALUES (?1, 1, ?2, 0)",
                params![CUSTOM, custom.to_string()],
            )
            .unwrap();
        let custom_run = serde_json::json!({
            "definition": custom,
            "switchTo": { "revision": 1, "definition": custom },
        });
        insert_stream_run(&conn, "custom", CUSTOM, true, &custom_run);

        migrate(&mut conn).unwrap();

        let new = crate::pulls::PREPARE_PULL_REQUEST_INSTRUCTIONS;
        let custom_run = json_row(&conn, RUN, "custom");
        for definition in [
            json_row(&conn, SAVED, CUSTOM),
            json_row(&conn, APPROVED, CUSTOM),
            custom_run["definition"].clone(),
            custom_run["switchTo"]["definition"].clone(),
        ] {
            let nodes = definition["nodes"].as_array().unwrap();
            let actions = definition["attached"]["stateActions"].as_array().unwrap();
            let linked = nodes
                .iter()
                .filter(|node| node["id"] == "prepare-pr" || node["id"] == "prepare-again");
            for step in linked.chain([&actions[1]["node"]]) {
                assert_eq!(step["body"]["instructions"], new);
                assert_eq!(step["shared"]["revision"], 2);
            }
            // Order is kept, and unlinked entries keep their text.
            assert_eq!(nodes.last().unwrap()["id"], "prepare-again");
            assert_eq!(actions[0]["state"], "other");
            assert_eq!(actions[0]["node"]["body"]["instructions"], old);
        }
    }

    #[test]
    fn migration_0022_keeps_an_edited_prepare_pr_node() {
        const SEMI: &str = "00000000-0000-7002-8000-000000000002";
        const NODE: &str = "00000000-0000-7003-8000-000000000012";
        let conn = connection_at_version(21);
        let semi = "SELECT definition_json FROM workflows WHERE id = ?1";
        let approved = "SELECT definition_json FROM workflow_approvals WHERE workflow_id = ?1";
        let before = [json_row(&conn, semi, SEMI), json_row(&conn, approved, SEMI)];
        let _rows = conn
            .execute(
                "UPDATE shared_nodes
                 SET settings_json = json_set(settings_json, '$.instructions', 'Mine.'),
                     revision = 3
                 WHERE id = ?1",
                [NODE],
            )
            .unwrap();

        // Only 0022; later migrations change the definitions too.
        conn.execute_batch(MIGRATIONS.get(21).unwrap()).unwrap();

        let (revision, settings): (u32, String) = conn
            .query_row(
                "SELECT revision, settings_json FROM shared_nodes WHERE id = ?1",
                [NODE],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(revision, 3);
        let settings: serde_json::Value = serde_json::from_str(&settings).unwrap();
        assert_eq!(settings["instructions"], "Mine.");
        // Linked steps keep the old text at revision 1 too.
        let after = [json_row(&conn, semi, SEMI), json_row(&conn, approved, SEMI)];
        for definition in &after {
            let step = definition["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|node| node["id"] == "prepare-pr")
                .unwrap();
            let instructions = step["body"]["instructions"].as_str().unwrap();
            assert!(instructions.contains("run any required checks"));
            assert_eq!(step["shared"]["revision"], 1);
        }
        assert_eq!(after, before);
    }

    const RE_REVIEW: &str = "00000000-0000-7003-8000-000000000013";

    /// The definition with Re-review added after its other state actions.
    fn with_re_review(definition: &serde_json::Value) -> serde_json::Value {
        let mut upgraded = definition.clone();
        let actions = upgraded["attached"]["stateActions"].as_array_mut().unwrap();
        let mut rule = actions
            .iter()
            .find(|rule| rule["id"] == "pr-agent-review")
            .unwrap()
            .clone();
        rule["id"] = "pr-agent-re-review".into();
        rule["state"] = "pr_agent_re_review_needed".into();
        rule["automatic"] = false.into();
        rule["node"]["id"] = "pr-agent-re-review".into();
        rule["node"]["label"] = "Re-review".into();
        if rule["node"]["shared"].is_object() {
            rule["node"]["shared"]["nodeId"] = RE_REVIEW.into();
            rule["node"]["shared"]["revision"] = 1.into();
        }
        actions.push(rule);
        upgraded
    }

    #[test]
    fn migration_0025_adds_re_review_to_shipped_own_stream_workflows() {
        const MANUAL: &str = "00000000-0000-7002-8000-000000000001";
        const SEMI: &str = PREPARE_SEMI;
        const TEAMMATE: &str = "00000000-0000-7002-8000-000000000003";
        const AGENT_REVIEW: &str = "00000000-0000-7003-8000-000000000006";
        const SHARED: &str = "SELECT settings_json FROM shared_nodes WHERE id = ?1";
        const SAVED: &str = PREPARE_SAVED;
        const APPROVED: &str = PREPARE_APPROVED;
        const RUN: &str = PREPARE_RUN;
        let mut conn = connection_at_version(24);
        let semi = json_row(&conn, SAVED, SEMI);
        let manual = json_row(&conn, SAVED, MANUAL);
        let teammate = json_row(&conn, SAVED, TEAMMATE);
        // An edited copy: its Agent review runs on its own with other instructions.
        let mut edited = semi.clone();
        // One with a workflow-only Agent review.
        let mut unlinked = semi.clone();
        for rule in unlinked["attached"]["stateActions"].as_array_mut().unwrap() {
            if rule["id"] == "pr-agent-review" {
                let _shared = rule["node"].as_object_mut().unwrap().remove("shared");
            }
        }
        // A copy whose Agent review was removed, and one that handles re-reviews.
        let mut removed = semi.clone();
        let mut handled = semi.clone();
        for rule in edited["attached"]["stateActions"].as_array_mut().unwrap() {
            if rule["id"] == "pr-agent-review" {
                rule["automatic"] = true.into();
                rule["node"]["body"]["instructions"] = "Mine.".into();
            }
        }
        removed["attached"]["stateActions"]
            .as_array_mut()
            .unwrap()
            .retain(|rule| rule["id"] != "pr-agent-review");
        for rule in handled["attached"]["stateActions"].as_array_mut().unwrap() {
            if rule["id"] == "pr-merge-base" {
                rule["state"] = "pr_agent_re_review_needed".into();
            }
        }
        let run = |definition: &serde_json::Value| serde_json::json!({ "revision": 1, "definition": definition });
        let switching = serde_json::json!({
            "revision": 1,
            "definition": manual,
            "switchTo": { "revision": 1, "definition": semi },
        });
        for (id, workflow, active, json) in [
            ("active", SEMI, true, run(&semi)),
            ("ended", SEMI, false, run(&semi)),
            ("edited", SEMI, true, run(&edited)),
            ("unlinked", SEMI, true, run(&unlinked)),
            ("removed", SEMI, true, run(&removed)),
            ("handled", SEMI, true, run(&handled)),
            ("teammate", TEAMMATE, true, run(&teammate)),
            ("switching", MANUAL, true, switching),
        ] {
            insert_stream_run(&conn, id, workflow, active, &json);
        }

        migrate(&mut conn).unwrap();

        for (id, before) in [(SEMI, &semi), (MANUAL, &manual)] {
            assert_eq!(json_row(&conn, SAVED, id), with_re_review(before));
            assert_eq!(json_row(&conn, APPROVED, id), with_re_review(before));
        }
        assert_eq!(json_row(&conn, SAVED, TEAMMATE), teammate);
        assert_eq!(json_row(&conn, RUN, "active"), run(&with_re_review(&semi)));
        assert_eq!(
            json_row(&conn, RUN, "edited"),
            run(&with_re_review(&edited))
        );
        assert_eq!(
            json_row(&conn, RUN, "unlinked"),
            run(&with_re_review(&unlinked))
        );
        let mut shared = json_row(&conn, SHARED, AGENT_REVIEW);
        shared["name"] = "Re-review".into();
        assert_eq!(json_row(&conn, SHARED, RE_REVIEW), shared);
        assert_eq!(
            json_row(&conn, RUN, "switching"),
            serde_json::json!({
                "revision": 1,
                "definition": with_re_review(&manual),
                "switchTo": { "revision": 1, "definition": with_re_review(&semi) },
            })
        );
        for (id, before) in [
            ("ended", &semi),
            ("removed", &removed),
            ("handled", &handled),
            ("teammate", &teammate),
        ] {
            assert_eq!(json_row(&conn, RUN, id), run(before), "{id}");
        }
    }

    #[test]
    fn migration_0020_backfills_and_tracks_pull_request_summaries() {
        let mut conn = connection_at_version(19);
        for stream in [
            "stream-open",
            "stream-merged",
            "stream-closed",
            "stream-moved",
        ] {
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, ?1, '', 'user', 'active', 0, 0)",
                    [stream],
                )
                .unwrap();
        }
        for (id, stream, number, state) in [
            ("pr-open", "stream-open", 1, "open"),
            ("pr-merged", "stream-merged", 2, "merged"),
            ("pr-closed", "stream-closed", 3, "closed"),
        ] {
            let _rows = conn
                .execute(
                    "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                     VALUES (?1, ?2, 'acme', 'widgets', ?3, ?4, ?5, 100, ?3)",
                    params![id, stream, number, state, heavy_pr_snapshot_json(number, state)],
                )
                .unwrap();
        }

        migrate(&mut conn).unwrap();

        let summary_ids = |conn: &Connection| -> Vec<String> {
            conn.prepare("SELECT pull_request_id FROM pull_request_summaries ORDER BY created_at")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };

        // Backfill includes merged & closed PRs and omits open PRs.
        assert_eq!(summary_ids(&conn), vec!["pr-merged", "pr-closed"]);

        // Heavy fields are stripped while summary fields remain intact.
        let merged_summary: serde_json::Value = json_row(
            &conn,
            "SELECT summary_json FROM pull_request_summaries WHERE pull_request_id = ?1",
            "pr-merged",
        );
        assert_eq!(merged_summary["number"], 2);
        assert_eq!(merged_summary["headBranch"], "branch-2");
        assert_eq!(merged_summary["approvedBy"], serde_json::json!(["bob"]));
        for heavy in [
            "body",
            "reviewThreads",
            "timeline",
            "files",
            "deployments",
            "avatars",
        ] {
            assert!(
                merged_summary.get(heavy).is_none(),
                "summary_json should omit {heavy}"
            );
        }

        // Transitioning open -> merged populates pull_request_summaries.
        let _rows = conn
            .execute(
                "UPDATE pull_requests SET state = 'merged', snapshot_json = ?2, fetched_at = 200 WHERE id = 'pr-open'",
                params!["pr-open", heavy_pr_snapshot_json(1, "merged")],
            )
            .unwrap();
        assert_eq!(
            summary_ids(&conn),
            vec!["pr-open", "pr-merged", "pr-closed"]
        );

        // Moving stream_id updates pull_request_summaries.
        let _rows = conn
            .execute(
                "UPDATE pull_requests SET stream_id = 'stream-moved' WHERE id = 'pr-merged'",
                [],
            )
            .unwrap();
        let moved_stream: String = conn
            .query_row(
                "SELECT stream_id FROM pull_request_summaries WHERE pull_request_id = 'pr-merged'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(moved_stream, "stream-moved");

        // Reopening a closed PR removes it from pull_request_summaries.
        let _rows = conn
            .execute(
                "UPDATE pull_requests SET state = 'open', snapshot_json = ?1 WHERE id = 'pr-closed'",
                params![heavy_pr_snapshot_json(3, "open")],
            )
            .unwrap();
        assert_eq!(summary_ids(&conn), vec!["pr-open", "pr-merged"]);

        // Deleting a PR removes its summary row even when foreign_keys = OFF.
        let _rows = conn
            .execute("DELETE FROM pull_requests WHERE id = 'pr-open'", [])
            .unwrap();
        assert_eq!(summary_ids(&conn), vec!["pr-merged"]);
    }

    fn insert_pr_changed_event(conn: &Connection, id: &str, stream: &str, changes: &str, seq: i64) {
        let payload = format!(
            r#"{{"type":"pull_request_changed","pullRequestId":"pr-1","number":1,"changes":{changes}}}"#
        );
        let _rows = conn
            .execute(
                "INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
                 VALUES (?1, ?2, 'pull_request_changed', ?3, ?4, ?4)",
                params![id, stream, payload, seq],
            )
            .unwrap();
    }

    fn seed_migration_0030_fixture(conn: &Connection) {
        for stream in ["stream-a", "stream-b"] {
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, ?1, '', 'user', 'active', 0, 0)",
                    [stream],
                )
                .unwrap();
        }
        insert_pr_changed_event(conn, "ev-pushed", "stream-a", r#"[{"type":"pushed"}]"#, 1);
        insert_pr_changed_event(
            conn,
            "ev-read",
            "stream-a",
            r#"[{"type":"checks_passed"}]"#,
            2,
        );
        insert_pr_changed_event(
            conn,
            "ev-unread",
            "stream-a",
            r#"[{"type":"checks_failed","checks":["ci"]},{"type":"changes_requested","by":"bob"}]"#,
            3,
        );
        insert_pr_changed_event(
            conn,
            "ev-conflict",
            "stream-a",
            r#"[{"type":"conflicts_appeared"}]"#,
            4,
        );
        insert_pr_changed_event(
            conn,
            "ev-older-fail",
            "stream-b",
            r#"[{"type":"checks_failed","checks":["lint"]}]"#,
            5,
        );
        insert_pr_changed_event(
            conn,
            "ev-newer-fail",
            "stream-b",
            r#"[{"type":"checks_failed","checks":["test"]}]"#,
            10,
        );
        let _rows = conn
            .execute(
                "INSERT INTO read_marks (stream_id, source)
                 VALUES ('stream-a', json_object('type', 'pull_request_update', 'eventId', 'ev-read'))",
                [],
            )
            .unwrap();
    }

    #[test]
    fn migration_0030_backfills_pull_request_event_projections() {
        let mut conn = connection_at_version(29);
        seed_migration_0030_fixture(&conn);
        migrate(&mut conn).unwrap();

        let read_sources: Vec<(String, String, i64, bool)> = conn
            .prepare(
                "SELECT event_id, stream_id, recorded_sequence, is_read
                 FROM pull_request_read_sources ORDER BY recorded_sequence",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let status_rows: Vec<(String, String, i64)> = conn
            .prepare(
                "SELECT stream_id, change_type, recorded_sequence
                 FROM pull_request_status_occurrences ORDER BY stream_id, change_type",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        assert_eq!(
            read_sources,
            vec![
                ("ev-read".to_owned(), "stream-a".to_owned(), 2, true),
                ("ev-unread".to_owned(), "stream-a".to_owned(), 3, false),
                ("ev-older-fail".to_owned(), "stream-b".to_owned(), 5, false),
                ("ev-newer-fail".to_owned(), "stream-b".to_owned(), 10, false),
            ]
        );
        assert_eq!(
            status_rows,
            vec![
                ("stream-a".to_owned(), "changes_requested".to_owned(), 3),
                ("stream-a".to_owned(), "checks_failed".to_owned(), 3),
                ("stream-a".to_owned(), "conflicts_appeared".to_owned(), 4),
                ("stream-b".to_owned(), "checks_failed".to_owned(), 10),
            ]
        );
    }

    #[test]
    fn migration_0030_triggers_track_marks_deletes_and_updates() {
        let mut conn = connection_at_version(29);
        seed_migration_0030_fixture(&conn);
        migrate(&mut conn).unwrap();

        let is_read = |conn: &Connection, id: &str| -> Option<bool> {
            conn.query_row(
                "SELECT is_read FROM pull_request_read_sources WHERE event_id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
        };
        let occurrence = |conn: &Connection, stream: &str, kind: &str| -> Option<i64> {
            conn.query_row(
                "SELECT recorded_sequence FROM pull_request_status_occurrences
                 WHERE stream_id = ?1 AND change_type = ?2",
                params![stream, kind],
                |row| row.get(0),
            )
            .optional()
            .unwrap()
        };

        // Live read_marks insert & delete toggle is_read.
        let _rows = conn
            .execute(
                "INSERT INTO read_marks (stream_id, source)
                 VALUES ('stream-a', json_object('type', 'pull_request_update', 'eventId', 'ev-unread'))",
                [],
            )
            .unwrap();
        assert_eq!(is_read(&conn, "ev-unread"), Some(true));
        let _rows = conn
            .execute(
                "DELETE FROM read_marks WHERE stream_id = 'stream-a'
                 AND source = json_object('type', 'pull_request_update', 'eventId', 'ev-unread')",
                [],
            )
            .unwrap();
        assert_eq!(is_read(&conn, "ev-unread"), Some(false));

        // Pre-existing read mark before event insert initializes is_read = 1.
        let _rows = conn
            .execute(
                "INSERT INTO read_marks (stream_id, source)
                 VALUES ('stream-b', json_object('type', 'pull_request_update', 'eventId', 'ev-premarked'))",
                [],
            )
            .unwrap();
        insert_pr_changed_event(
            &conn,
            "ev-premarked",
            "stream-b",
            r#"[{"type":"viewer_review_requested"}]"#,
            12,
        );
        assert_eq!(is_read(&conn, "ev-premarked"), Some(true));
        assert_eq!(
            occurrence(&conn, "stream-b", "viewer_review_requested"),
            Some(12)
        );

        // Deleting latest occurrence recomputes previous max; deleting last removes it (even with FK OFF).
        let _rows = conn
            .execute("DELETE FROM events WHERE id = 'ev-newer-fail'", [])
            .unwrap();
        assert_eq!(occurrence(&conn, "stream-b", "checks_failed"), Some(5));
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let _rows = conn
            .execute("DELETE FROM events WHERE id = 'ev-older-fail'", [])
            .unwrap();
        assert_eq!(occurrence(&conn, "stream-b", "checks_failed"), None);
        assert_eq!(is_read(&conn, "ev-older-fail"), None);

        // Updating an event refreshes both projections.
        let _rows = conn
            .execute(
                "UPDATE events SET payload_json = ?1, recorded_sequence = 20 WHERE id = 'ev-pushed'",
                [r#"{"type":"pull_request_changed","pullRequestId":"pr-1","number":1,"changes":[{"type":"checks_failed","checks":["build"]}]}"#],
            )
            .unwrap();
        assert_eq!(is_read(&conn, "ev-pushed"), Some(false));
        assert_eq!(occurrence(&conn, "stream-a", "checks_failed"), Some(20));
    }

    #[test]
    fn migration_0030_meaningful_change_filter_matches_rust() {
        let conn = open(None).unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES ('stream-a', 'stream-a', '', 'user', 'active', 0, 0)",
                [],
            )
            .unwrap();
        let all_changes = [
            crate::pulls::PullRequestChange::Merged,
            crate::pulls::PullRequestChange::MergeQueueRejected {
                reason: "checks".to_owned(),
            },
            crate::pulls::PullRequestChange::Closed,
            crate::pulls::PullRequestChange::Reopened,
            crate::pulls::PullRequestChange::ReadyForReview,
            crate::pulls::PullRequestChange::ConvertedToDraft,
            crate::pulls::PullRequestChange::ReviewRequested {
                from: "bob".to_owned(),
            },
            crate::pulls::PullRequestChange::ViewerReviewRequested,
            crate::pulls::PullRequestChange::ViewerMentioned,
            crate::pulls::PullRequestChange::ReviewUpdated,
            crate::pulls::PullRequestChange::Approved {
                by: "alice".to_owned(),
            },
            crate::pulls::PullRequestChange::ChangesRequested {
                by: "bob".to_owned(),
            },
            crate::pulls::PullRequestChange::ChecksFailed {
                checks: vec!["ci".to_owned()],
            },
            crate::pulls::PullRequestChange::ChecksPassed,
            crate::pulls::PullRequestChange::ChecksSettled,
            crate::pulls::PullRequestChange::ConflictsAppeared,
            crate::pulls::PullRequestChange::ConflictsResolved,
            crate::pulls::PullRequestChange::Pushed,
            crate::pulls::PullRequestChange::Updated,
        ];
        for (idx, change) in all_changes.iter().enumerate() {
            let ev_id = format!("ev-variant-{idx}");
            let changes_json = serde_json::to_string(&[change]).unwrap();
            insert_pr_changed_event(
                &conn,
                &ev_id,
                "stream-a",
                &changes_json,
                100 + i64::try_from(idx).unwrap(),
            );
            let projected: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pull_request_read_sources WHERE event_id = ?1)",
                    [&ev_id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                projected,
                crate::reading::meaningful_change(change),
                "SQL projection disagreed with reading::meaningful_change for {change:?}"
            );
        }
    }

    fn seed_migration_0035_fixture(conn: &Connection) {
        conn.execute_batch(
            r#"
            INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
            VALUES ('stream-a', 'A', '', 'user', 'active', 0, 0),
                   ('stream-b', 'B', '', 'user', 'done', 0, 0);

            INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at)
            VALUES ('env-a', 'stream-a', NULL, 'standalone', '/tmp/env-a', '', '', '', 'active', 0),
                   ('env-b', 'stream-b', NULL, 'standalone', '/tmp/env-b', '', '', '', 'active', 0);

            INSERT INTO workflows (id, definition_json, revision, state, created_at, updated_at)
            VALUES ('wf-1', '{}', 1, 'enabled', 0, 0);

            INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id,
                                  title, brief, state, created_at, updated_at)
            VALUES ('sess-a', 'stream-a', 'env-a', 'codex', 'thr-a', 'A', '', 'idle', 0, 0),
                   ('sess-b', 'stream-b', 'env-b', 'codex', 'thr-b', 'B', '', 'idle', 0, 0);

            INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
            VALUES ('sess-a', 't-inprog', 'in_progress', 1, NULL),
                   ('sess-a', 't-nonfinal', 'completed', 2, 20),
                   ('sess-a', 't-null-ts', 'completed', 3, NULL),
                   ('sess-a', 't-read', 'completed', 4, 40),
                   ('sess-a', 't-unread', 'completed', 5, 50),
                   ('sess-a', 't-wf-failed', 'completed', 6, 60),
                   ('sess-a', 't-wf-attn', 'completed', 7, 70),
                   ('sess-a', 't-wf-reviewed', 'completed', 8, 80),
                   ('sess-a', 't-wf-released', 'completed', 9, 90),
                   ('sess-b', 't-wf-done', 'completed', 10, 100);

            INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
            VALUES ('sess-a', 'i1', 't-inprog', 1, '{"type":"agent_message","text":"x","finalAnswer":true}', 10),
                   ('sess-a', 'i2', 't-nonfinal', 2, '{"type":"agent_message","text":"x","finalAnswer":false}', 20),
                   ('sess-a', 'i3', 't-null-ts', 3, '{"type":"agent_message","text":"x","finalAnswer":true}', 30),
                   ('sess-a', 'i4', 't-read', 4, '{"type":"agent_message","text":"x","finalAnswer":true}', 40),
                   ('sess-a', 'i5', 't-unread', 5, '{"type":"agent_message","text":"x","finalAnswer":true}', 50),
                   ('sess-a', 'i6', 't-wf-failed', 6, '{"type":"agent_message","text":"x","finalAnswer":true}', 60),
                   ('sess-a', 'i7', 't-wf-attn', 7, '{"type":"agent_message","text":"x","finalAnswer":true}', 70),
                   ('sess-a', 'i8', 't-wf-reviewed', 8, '{"type":"agent_message","text":"x","finalAnswer":true}', 80),
                   ('sess-a', 'i9', 't-wf-released', 9, '{"type":"agent_message","text":"x","finalAnswer":true}', 90),
                   ('sess-b', 'i10', 't-wf-done', 10, '{"type":"agent_message","text":"x","finalAnswer":true}', 100);

            INSERT INTO read_marks (stream_id, source)
            VALUES ('stream-a', json_object('type', 'session_output', 'sessionId', 'sess-a', 'turnId', 't-read'));

            INSERT INTO workflow_runs (id, workflow_id, status, stream_id, queued_at, run_json)
            VALUES ('wr-failed', 'wf-1', 'failed', 'stream-a', 1,
                    '{"needsAttention":false,"reviewedAt":null,"steps":[{"sessionId":"sess-a","turnId":"t-wf-failed"}]}'),
                   ('wr-attn', 'wf-1', 'succeeded', 'stream-a', 2,
                    '{"needsAttention":true,"reviewedAt":null,"steps":[{"sessionId":"sess-a","turnId":"t-wf-attn"}]}'),
                   ('wr-reviewed', 'wf-1', 'succeeded', 'stream-a', 3,
                    '{"needsAttention":false,"reviewedAt":999,"steps":[{"sessionId":"sess-a","turnId":"t-wf-reviewed"}]}'),
                   ('wr-released', 'wf-1', 'succeeded', 'stream-a', 4,
                    '{"needsAttention":false,"reviewedAt":null,"steps":[{"sessionId":"sess-a","turnId":"t-wf-released"}]}'),
                   ('wr-done', 'wf-1', 'succeeded', 'stream-b', 5,
                    '{"needsAttention":false,"reviewedAt":null,"steps":[{"sessionId":"sess-b","turnId":"t-wf-done"}]}');
            "#,
        )
        .unwrap();
    }

    #[test]
    fn migration_0035_backfills_session_output_read_sources() {
        let mut conn = connection_at_version(34);
        seed_migration_0035_fixture(&conn);
        migrate(&mut conn).unwrap();

        let rows: Vec<(String, String, String, Option<i64>, bool, bool)> = conn
            .prepare(
                "SELECT session_id, turn_id, stream_id, completed_at, is_read, workflow_owned
                 FROM session_output_read_sources
                 ORDER BY completed_at, turn_rowid",
            )
            .unwrap()
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        assert_eq!(
            rows,
            vec![
                (
                    "sess-a".to_owned(),
                    "t-null-ts".to_owned(),
                    "stream-a".to_owned(),
                    None,
                    false,
                    false
                ),
                (
                    "sess-a".to_owned(),
                    "t-read".to_owned(),
                    "stream-a".to_owned(),
                    Some(40),
                    true,
                    false
                ),
                (
                    "sess-a".to_owned(),
                    "t-unread".to_owned(),
                    "stream-a".to_owned(),
                    Some(50),
                    false,
                    false
                ),
                (
                    "sess-a".to_owned(),
                    "t-wf-failed".to_owned(),
                    "stream-a".to_owned(),
                    Some(60),
                    false,
                    true
                ),
                (
                    "sess-a".to_owned(),
                    "t-wf-attn".to_owned(),
                    "stream-a".to_owned(),
                    Some(70),
                    false,
                    true
                ),
                (
                    "sess-a".to_owned(),
                    "t-wf-reviewed".to_owned(),
                    "stream-a".to_owned(),
                    Some(80),
                    false,
                    true
                ),
                (
                    "sess-a".to_owned(),
                    "t-wf-released".to_owned(),
                    "stream-a".to_owned(),
                    Some(90),
                    false,
                    false
                ),
                (
                    "sess-b".to_owned(),
                    "t-wf-done".to_owned(),
                    "stream-b".to_owned(),
                    Some(100),
                    false,
                    true
                ),
            ]
        );
    }

    fn projected_session_output(
        conn: &Connection,
        session: &str,
        turn: &str,
    ) -> Option<(String, Option<i64>, bool, bool)> {
        conn.query_row(
            "SELECT stream_id, completed_at, is_read, workflow_owned
             FROM session_output_read_sources
             WHERE session_id = ?1 AND turn_id = ?2",
            params![session, turn],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .unwrap()
    }

    #[test]
    fn migration_0035_triggers_track_turns_items_and_marks() {
        let mut conn = connection_at_version(34);
        seed_migration_0035_fixture(&conn);
        migrate(&mut conn).unwrap();
        let exec = |sql: &str| {
            let _rows = conn.execute(sql, []).unwrap();
        };

        // 1. Finishing an in-progress turn with a final answer adds it; reverting removes it.
        assert_eq!(projected_session_output(&conn, "sess-a", "t-inprog"), None);
        exec(
            "UPDATE session_turns SET status = 'completed', completed_at = 110 WHERE session_id = 'sess-a' AND turn_id = 't-inprog'",
        );
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-inprog"),
            Some(("stream-a".to_owned(), Some(110), false, false))
        );
        exec(
            "UPDATE session_turns SET status = 'in_progress', completed_at = NULL WHERE session_id = 'sess-a' AND turn_id = 't-inprog'",
        );
        assert_eq!(projected_session_output(&conn, "sess-a", "t-inprog"), None);

        // 2. Late final-answer item insert and multi-final-answer delete.
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-nonfinal"),
            None
        );
        exec(
            "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
             VALUES ('sess-a', 'i-late-1', 't-nonfinal', 20, '{\"type\":\"agent_message\",\"text\":\"ok\",\"finalAnswer\":true}', 25),
                    ('sess-a', 'i-late-2', 't-nonfinal', 21, '{\"type\":\"agent_message\",\"text\":\"ok2\",\"finalAnswer\":true}', 26)",
        );
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-nonfinal"),
            Some(("stream-a".to_owned(), Some(20), false, false))
        );
        exec("DELETE FROM session_items WHERE item_id = 'i-late-1'");
        assert!(projected_session_output(&conn, "sess-a", "t-nonfinal").is_some());
        exec("DELETE FROM session_items WHERE item_id = 'i-late-2'");
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-nonfinal"),
            None
        );

        // 3. Updating non-final item to final and back, plus UPSERT on an already-projected turn.
        exec(
            "UPDATE session_items SET item_json = '{\"type\":\"agent_message\",\"text\":\"ok\",\"finalAnswer\":true}' WHERE item_id = 'i2'",
        );
        assert!(projected_session_output(&conn, "sess-a", "t-nonfinal").is_some());
        exec(
            "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
             VALUES ('sess-a', 'i2', 't-nonfinal', 2, '{\"type\":\"agent_message\",\"text\":\"ok2\",\"finalAnswer\":true}', 22)
             ON CONFLICT (session_id, item_id) DO UPDATE SET item_json = excluded.item_json, completed_at = excluded.completed_at",
        );
        assert!(projected_session_output(&conn, "sess-a", "t-nonfinal").is_some());
        exec(
            "UPDATE session_items SET item_json = '{\"type\":\"agent_message\",\"text\":\"x\",\"finalAnswer\":false}' WHERE item_id = 'i2'",
        );
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-nonfinal"),
            None
        );

        // 4. Live read_marks insert & delete + pre-existing read_mark before turn completes.
        exec(
            "INSERT INTO read_marks (stream_id, source) VALUES ('stream-a', json_object('type', 'session_output', 'sessionId', 'sess-a', 'turnId', 't-unread'))",
        );
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-unread"),
            Some(("stream-a".to_owned(), Some(50), true, false))
        );
        exec(
            "DELETE FROM read_marks WHERE stream_id = 'stream-a' AND source = json_object('type', 'session_output', 'sessionId', 'sess-a', 'turnId', 't-unread')",
        );
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-unread"),
            Some(("stream-a".to_owned(), Some(50), false, false))
        );
        exec(
            "INSERT INTO read_marks (stream_id, source) VALUES ('stream-a', json_object('type', 'session_output', 'sessionId', 'sess-a', 'turnId', 't-inprog'))",
        );
        exec(
            "UPDATE session_turns SET status = 'completed', completed_at = 115 WHERE session_id = 'sess-a' AND turn_id = 't-inprog'",
        );
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-inprog"),
            Some(("stream-a".to_owned(), Some(115), true, false))
        );
    }

    #[test]
    fn migration_0035_triggers_track_workflows_and_deletes() {
        let mut conn = connection_at_version(34);
        seed_migration_0035_fixture(&conn);
        migrate(&mut conn).unwrap();

        // 1. Workflow run status/needsAttention/reviewedAt updates and delete.
        let _rows = conn
            .execute(
                "UPDATE workflow_runs SET status = 'succeeded' WHERE id = 'wr-failed'",
                [],
            )
            .unwrap();
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-wf-failed"),
            Some(("stream-a".to_owned(), Some(60), false, false))
        );
        let _rows = conn
            .execute(
                "UPDATE workflow_runs SET run_json = json_set(run_json, '$.needsAttention', json('false'))
                 WHERE id = 'wr-attn'",
                [],
            )
            .unwrap();
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-wf-attn"),
            Some(("stream-a".to_owned(), Some(70), false, false))
        );
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        let _rows = conn
            .execute("DELETE FROM workflow_runs WHERE id = 'wr-reviewed'", [])
            .unwrap();
        assert_eq!(
            projected_session_output(&conn, "sess-a", "t-wf-reviewed"),
            Some(("stream-a".to_owned(), Some(80), false, false))
        );

        // 2. Stream attention toggling done <-> active updates workflow_owned for workflow turns.
        assert_eq!(
            projected_session_output(&conn, "sess-b", "t-wf-done"),
            Some(("stream-b".to_owned(), Some(100), false, true))
        );
        let _rows = conn
            .execute(
                "UPDATE streams SET attention = 'active' WHERE id = 'stream-b'",
                [],
            )
            .unwrap();
        assert_eq!(
            projected_session_output(&conn, "sess-b", "t-wf-done"),
            Some(("stream-b".to_owned(), Some(100), false, false))
        );
        let _rows = conn
            .execute(
                "UPDATE streams SET attention = 'done' WHERE id = 'stream-b'",
                [],
            )
            .unwrap();
        assert_eq!(
            projected_session_output(&conn, "sess-b", "t-wf-done"),
            Some(("stream-b".to_owned(), Some(100), false, true))
        );

        // 3. Deleting a session or turn removes its projected rows (even with FK OFF).
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let _rows = conn
            .execute("DELETE FROM sessions WHERE id = 'sess-b'", [])
            .unwrap();
        assert_eq!(projected_session_output(&conn, "sess-b", "t-wf-done"), None);

        let _rows = conn
            .execute(
                "DELETE FROM session_turns WHERE session_id = 'sess-a' AND turn_id = 't-unread'",
                [],
            )
            .unwrap();
        assert_eq!(projected_session_output(&conn, "sess-a", "t-unread"), None);
    }

    fn projected_pr_metric_changes(
        conn: &Connection,
    ) -> Vec<(String, i64, String, String, String, i64)> {
        conn.prepare(
            "SELECT event_id, change_index, stream_id, pull_request_id, change_type, occurred_at
             FROM pull_request_metric_changes
             ORDER BY occurred_at, event_id, change_index",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    }

    #[test]
    fn migration_0040_backfills_and_tracks_pull_request_metric_changes() {
        let mut conn = connection_at_version(39);
        for stream in ["stream-a", "stream-b"] {
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, ?1, '', 'user', 'active', 0, 0)",
                    [stream],
                )
                .unwrap();
        }
        insert_pr_changed_event(&conn, "ev-noise", "stream-a", r#"[{"type":"pushed"}]"#, 10);
        insert_pr_changed_event(
            &conn,
            "ev-multi",
            "stream-a",
            r#"[{"type":"pushed"},{"type":"checks_failed","checks":["ci"]},{"type":"changes_requested","by":"bob"}]"#,
            20,
        );
        insert_pr_changed_event(&conn, "ev-merged", "stream-b", r#"[{"type":"merged"}]"#, 30);

        migrate(&mut conn).unwrap();

        assert_eq!(
            projected_pr_metric_changes(&conn),
            vec![
                (
                    "ev-multi".to_owned(),
                    1,
                    "stream-a".to_owned(),
                    "pr-1".to_owned(),
                    "checks_failed".to_owned(),
                    20,
                ),
                (
                    "ev-multi".to_owned(),
                    2,
                    "stream-a".to_owned(),
                    "pr-1".to_owned(),
                    "changes_requested".to_owned(),
                    20,
                ),
                (
                    "ev-merged".to_owned(),
                    0,
                    "stream-b".to_owned(),
                    "pr-1".to_owned(),
                    "merged".to_owned(),
                    30,
                ),
            ]
        );

        // Live INSERT trigger projects only metric-relevant changes.
        insert_pr_changed_event(
            &conn,
            "ev-live-noise",
            "stream-a",
            r#"[{"type":"checks_passed"},{"type":"updated"}]"#,
            40,
        );
        insert_pr_changed_event(
            &conn,
            "ev-live-fail",
            "stream-a",
            r#"[{"type":"checks_failed","checks":["lint"]}]"#,
            50,
        );
        assert_eq!(projected_pr_metric_changes(&conn).len(), 4);

        // Live UPDATE trigger refreshes projected rows (and clears when no longer metric-relevant).
        let _rows = conn
            .execute(
                "UPDATE events SET payload_json = ?1, occurred_at = 55 WHERE id = 'ev-live-fail'",
                [r#"{"type":"pull_request_changed","pullRequestId":"pr-2","number":2,"changes":[{"type":"merged"}]}"#],
            )
            .unwrap();
        assert!(projected_pr_metric_changes(&conn).contains(&(
            "ev-live-fail".to_owned(),
            0,
            "stream-a".to_owned(),
            "pr-2".to_owned(),
            "merged".to_owned(),
            55,
        )));
        let _rows = conn
            .execute(
                "UPDATE events SET payload_json = ?1 WHERE id = 'ev-live-fail'",
                [r#"{"type":"pull_request_changed","pullRequestId":"pr-2","number":2,"changes":[{"type":"pushed"}]}"#],
            )
            .unwrap();
        assert_eq!(projected_pr_metric_changes(&conn).len(), 3);

        // Explicit DELETE trigger clears projected rows even with foreign_keys = OFF.
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let _rows = conn
            .execute("DELETE FROM events WHERE id = 'ev-multi'", [])
            .unwrap();
        assert_eq!(
            projected_pr_metric_changes(&conn),
            vec![(
                "ev-merged".to_owned(),
                0,
                "stream-b".to_owned(),
                "pr-1".to_owned(),
                "merged".to_owned(),
                30,
            )]
        );
    }

    #[test]
    fn migration_0040_is_idempotent_on_version_rewind() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        for (number, sql) in (1_i64..=40).zip(MIGRATIONS.iter()) {
            let tx = conn.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", number).unwrap();
            tx.commit().unwrap();
        }
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES ('stream-a', 'stream-a', '', 'user', 'active', 0, 0)",
                [],
            )
            .unwrap();
        insert_pr_changed_event(&conn, "ev-m", "stream-a", r#"[{"type":"merged"}]"#, 10);
        conn.pragma_update(None, "user_version", 39_i64).unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(projected_pr_metric_changes(&conn).len(), 1);
    }
}
