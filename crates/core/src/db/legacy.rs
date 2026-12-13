//! Upgrade path for pre-squash databases and legacy `com.harvitronix.mergetray`
//! application data directories.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension};

use crate::error::CoreError;
use crate::fs_security;

/// Last schema `user_version` before `0001_initial.sql` was squashed.
const LEGACY_LATEST_VERSION: i64 = 146;

/// Pre-squash migrations `0001..=0146`, kept so databases created before the
/// `0001_initial.sql` squash can upgrade cleanly in place.
const LEGACY_MIGRATIONS: &[&str] = &[
    include_str!("legacy_migrations/0001_initial.sql"),
    include_str!("legacy_migrations/0002_many_streams_per_source.sql"),
    include_str!("legacy_migrations/0003_environments_and_terminals.sql"),
    include_str!("legacy_migrations/0004_sessions.sql"),
    include_str!("legacy_migrations/0005_session_model.sql"),
    include_str!("legacy_migrations/0006_decisions_and_pull_requests.sql"),
    include_str!("legacy_migrations/0007_session_review_and_end.sql"),
    include_str!("legacy_migrations/0008_terminal_sessions.sql"),
    include_str!("legacy_migrations/0009_oracles.sql"),
    include_str!("legacy_migrations/0010_stream_notes.sql"),
    include_str!("legacy_migrations/0011_settings.sql"),
    include_str!("legacy_migrations/0012_session_usage.sql"),
    include_str!("legacy_migrations/0013_usage_effort.sql"),
    include_str!("legacy_migrations/0014_local_checkout.sql"),
    include_str!("legacy_migrations/0015_automations.sql"),
    include_str!("legacy_migrations/0016_existing_worktree.sql"),
    include_str!("legacy_migrations/0017_one_pull_request_per_stream.sql"),
    include_str!("legacy_migrations/0018_remove_decisions.sql"),
    include_str!("legacy_migrations/0019_agent_actions.sql"),
    include_str!("legacy_migrations/0020_session_task.sql"),
    include_str!("legacy_migrations/0021_automation_memory.sql"),
    include_str!("legacy_migrations/0022_actor_oracle.sql"),
    include_str!("legacy_migrations/0023_task_definitions.sql"),
    include_str!("legacy_migrations/0024_automation_events.sql"),
    include_str!("legacy_migrations/0025_task_results.sql"),
    include_str!("legacy_migrations/0026_automation_tasks.sql"),
    include_str!("legacy_migrations/0027_global_oracle.sql"),
    include_str!("legacy_migrations/0028_oracle_history.sql"),
    include_str!("legacy_migrations/0029_oracle_model_settings.sql"),
    include_str!("legacy_migrations/0030_direct_completion.sql"),
    include_str!("legacy_migrations/0031_execution_policy.sql"),
    include_str!("legacy_migrations/0032_monitors.sql"),
    include_str!("legacy_migrations/0033_project_commands.sql"),
    include_str!("legacy_migrations/0034_activity_snooze_expiration.sql"),
    include_str!("legacy_migrations/0035_repositories.sql"),
    include_str!("legacy_migrations/0036_bounded_automations.sql"),
    include_str!("legacy_migrations/0037_comment_states.sql"),
    include_str!("legacy_migrations/0038_hidden_models.sql"),
    include_str!("legacy_migrations/0039_automation_duration.sql"),
    include_str!("legacy_migrations/0040_oracle_briefings.sql"),
    include_str!("legacy_migrations/0041_codex_questions.sql"),
    include_str!("legacy_migrations/0042_comment_snoozed_at.sql"),
    include_str!("legacy_migrations/0043_headless_claude.sql"),
    include_str!("legacy_migrations/0044_repository_excluded_files.sql"),
    include_str!("legacy_migrations/0045_snooze_morning_hour.sql"),
    include_str!("legacy_migrations/0046_webhook_listeners.sql"),
    include_str!("legacy_migrations/0047_listener_sources.sql"),
    include_str!("legacy_migrations/0048_triggers.sql"),
    include_str!("legacy_migrations/0049_trigger_source_deliveries.sql"),
    include_str!("legacy_migrations/0050_standalone_environments.sql"),
    include_str!("legacy_migrations/0051_local_review.sql"),
    include_str!("legacy_migrations/0052_session_item_types.sql"),
    include_str!("legacy_migrations/0053_session_reuse.sql"),
    include_str!("legacy_migrations/0054_local_repositories.sql"),
    include_str!("legacy_migrations/0055_automation_run_status_lookup.sql"),
    include_str!("legacy_migrations/0056_optional_task_mappings.sql"),
    include_str!("legacy_migrations/0057_automation_tasks_and_conditions.sql"),
    include_str!("legacy_migrations/0058_automation_event_lookup.sql"),
    include_str!("legacy_migrations/0059_automation_stream_lookup.sql"),
    include_str!("legacy_migrations/0060_credit_refill.sql"),
    include_str!("legacy_migrations/0061_branch_update_tasks.sql"),
    include_str!("legacy_migrations/0062_session_review_lookup.sql"),
    include_str!("legacy_migrations/0063_pi_sessions.sql"),
    include_str!("legacy_migrations/0064_model_selections.sql"),
    include_str!("legacy_migrations/0065_pending_approvals.sql"),
    include_str!("legacy_migrations/0066_read_sources.sql"),
    include_str!("legacy_migrations/0067_lifecycle_provenance.sql"),
    include_str!("legacy_migrations/0068_inherited_snoozes.sql"),
    include_str!("legacy_migrations/0069_final_answer_lookup.sql"),
    include_str!("legacy_migrations/0070_event_stream_kind_lookup.sql"),
    include_str!("legacy_migrations/0071_stream_involvement.sql"),
    include_str!("legacy_migrations/0072_session_usage_totals.sql"),
    include_str!("legacy_migrations/0073_oracle_usage_lookup.sql"),
    include_str!("legacy_migrations/0074_workflows.sql"),
    include_str!("legacy_migrations/0075_workflow_choice_ids.sql"),
    include_str!("legacy_migrations/0076_workflow_runs.sql"),
    include_str!("legacy_migrations/0077_workflow_memory_and_review.sql"),
    include_str!("legacy_migrations/0078_workflow_lifecycle.sql"),
    include_str!("legacy_migrations/0079_workflow_conditions.sql"),
    include_str!("legacy_migrations/0080_default_workflows.sql"),
    include_str!("legacy_migrations/0081_person_started_workflow_preferences.sql"),
    include_str!("legacy_migrations/0082_workflow_control_flow.sql"),
    include_str!("legacy_migrations/0083_inline_prompts.sql"),
    include_str!("legacy_migrations/0084_retire_legacy_automations.sql"),
    include_str!("legacy_migrations/0085_review_comments.sql"),
    include_str!("legacy_migrations/0086_agent_review_findings.sql"),
    include_str!("legacy_migrations/0087_address_local_comments.sql"),
    include_str!("legacy_migrations/0088_incremental_rereview.sql"),
    include_str!("legacy_migrations/0089_color_vision.sql"),
    include_str!("legacy_migrations/0090_cleared_review_history.sql"),
    include_str!("legacy_migrations/0091_open_review_comments_index.sql"),
    include_str!("legacy_migrations/0092_repository_merge_method.sql"),
    include_str!("legacy_migrations/0093_pull_request_agent_review.sql"),
    include_str!("legacy_migrations/0094_next_up_lifecycle.sql"),
    include_str!("legacy_migrations/0095_repository_preview_command.sql"),
    include_str!("legacy_migrations/0096_repository_preview_unavailable.sql"),
    include_str!("legacy_migrations/0097_preview_teardown.sql"),
    include_str!("legacy_migrations/0098_preview_urls.sql"),
    include_str!("legacy_migrations/0099_context_versions.sql"),
    include_str!("legacy_migrations/0100_applied_agent_edits.sql"),
    include_str!("legacy_migrations/0101_stream_activity_index.sql"),
    include_str!("legacy_migrations/0102_latest_agent_review_index.sql"),
    include_str!("legacy_migrations/0103_context_comments.sql"),
    include_str!("legacy_migrations/0104_context_comment_parents.sql"),
    include_str!("legacy_migrations/0105_stream_workflow.sql"),
    include_str!("legacy_migrations/0106_alpha_features.sql"),
    include_str!("legacy_migrations/0107_stream_work_types.sql"),
    include_str!("legacy_migrations/0108_stream_wake_index.sql"),
    include_str!("legacy_migrations/0109_workflow_classifier.sql"),
    include_str!("legacy_migrations/0110_workflow_run_session_steps.sql"),
    include_str!("legacy_migrations/0111_sessions_readiness_index.sql"),
    include_str!("legacy_migrations/0112_session_approval_level.sql"),
    include_str!("legacy_migrations/0113_review_coverage_prompt.sql"),
    include_str!("legacy_migrations/0114_address_comments_reply_prompt.sql"),
    include_str!("legacy_migrations/0115_telemetry_opt_out.sql"),
    include_str!("legacy_migrations/0116_default_agent.sql"),
    include_str!("legacy_migrations/0117_workflow_step_agents.sql"),
    include_str!("legacy_migrations/0118_sessions_working_index.sql"),
    include_str!("legacy_migrations/0119_workflow_memory_repositories.sql"),
    include_str!("legacy_migrations/0120_repository_agent_config_trust.sql"),
    include_str!("legacy_migrations/0121_planning_stage.sql"),
    include_str!("legacy_migrations/0122_stream_holds.sql"),
    include_str!("legacy_migrations/0123_workflow_change_approvals.sql"),
    include_str!("legacy_migrations/0124_stream_runs.sql"),
    include_str!("legacy_migrations/0125_manual_workflow.sql"),
    include_str!("legacy_migrations/0126_semi_automatic_workflow.sql"),
    include_str!("legacy_migrations/0127_shared_nodes.sql"),
    include_str!("legacy_migrations/0128_shared_default_links.sql"),
    include_str!("legacy_migrations/0129_automatic_step_limit.sql"),
    include_str!("legacy_migrations/0130_attach_shared_nodes.sql"),
    include_str!("legacy_migrations/0131_promote_stream_workflows.sql"),
    include_str!("legacy_migrations/0132_antigravity_sessions.sql"),
    include_str!("legacy_migrations/0133_workflow_step_sessions.sql"),
    include_str!("legacy_migrations/0134_session_queued_messages.sql"),
    include_str!("legacy_migrations/0135_scope_session_readiness.sql"),
    include_str!("legacy_migrations/0136_pull_request_stack_base_index.sql"),
    include_str!("legacy_migrations/0137_remove_oracle.sql"),
    include_str!("legacy_migrations/0138_state_action_workflows.sql"),
    include_str!("legacy_migrations/0139_mark_deleted_workflow_run_outputs_read.sql"),
    include_str!("legacy_migrations/0140_remove_respond_address_port.sql"),
    include_str!("legacy_migrations/0141_agent_approval_levels.sql"),
    include_str!("legacy_migrations/0142_remove_planning_findings.sql"),
    include_str!("legacy_migrations/0143_pull_request_agent_review_action.sql"),
    include_str!("legacy_migrations/0144_clean_up_shipped_prompts.sql"),
    include_str!("legacy_migrations/0145_agent_security_defaults.sql"),
    include_str!("legacy_migrations/0146_context_image_approvals.sql"),
];

/// The squashed baseline that a rebased pre-squash database must match.
const SQUASHED_INITIAL_SQL: &str = include_str!("migrations/0001_initial.sql");

const RETIRE_LEGACY_SQL: &str = "
DELETE FROM events WHERE kind IN ('automation_assessment_updated', 'monitor_updated');
DROP TABLE IF EXISTS automation_conditions;
DROP TABLE IF EXISTS automation_memory;
DROP TABLE IF EXISTS automation_requests;
DROP TABLE IF EXISTS automation_runs;
DROP TABLE IF EXISTS automation_tasks;
DROP TABLE IF EXISTS automations;
DROP TABLE IF EXISTS monitors;
";

/// Outcome of checking whether a legacy `com.harvitronix.mergetray` data
/// directory should be copied and migrated into the current data directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyDataMigration {
    /// No legacy database exists in the previous data directory.
    NoLegacyData,
    /// The current database already contains user data and was left untouched.
    TargetAlreadyPopulated,
    /// The current database is empty and the legacy database has no user data.
    LegacyEmpty,
    /// The legacy database was copied, migrated, and installed into the current
    /// data directory, leaving the legacy directory intact as a backup.
    Migrated,
}

/// Returns `true` when `conn` uses the pre-squash schema (`0001..=0146`).
///
/// Post-squash databases always have `workflows` and never have `automations`,
/// so a future post-squash `user_version` (such as `2`) is never mistaken for a
/// pre-squash database.
pub(super) fn is_pre_squash_schema(conn: &Connection, current: i64) -> Result<bool, CoreError> {
    if !(1..=LEGACY_LATEST_VERSION).contains(&current) {
        return Ok(false);
    }
    let has_automations = conn.table_exists(None, "automations")?;
    let has_workflows = conn.table_exists(None, "workflows")?;
    Ok(has_automations || !has_workflows)
}

/// Upgrades a pre-squash database from `current` (`1..=146`) through `146`,
/// prunes retired legacy automation events and tables, and rebases
/// `user_version` to `1` (the squashed `0001_initial.sql` baseline).
///
/// Caller must disable `foreign_keys` before invoking and re-enable them after.
pub(super) fn upgrade_to_squashed(conn: &mut Connection, current: i64) -> Result<(), CoreError> {
    // The Workflow preview used version 103 before merging context comments
    // from main. Its table moved to 105; keep saved stages and fill the gap.
    // Version 104 also covers restarting after the comments upgrade commits.
    let workflow_preview =
        matches!(current, 103 | 104) && conn.table_exists(None, "stream_workflows")?;
    for (version, sql) in (1_i64..).zip(LEGACY_MIGRATIONS.iter()) {
        if version <= current {
            continue;
        }
        let tx = conn.transaction()?;
        if workflow_preview && version == 104 {
            let context_comments = LEGACY_MIGRATIONS
                .get(102)
                .ok_or_else(|| CoreError::invalid("missing legacy migration 0103"))?;
            tx.execute_batch(context_comments)?;
        }
        if !(workflow_preview && version == 105) {
            tx.execute_batch(sql)?;
        }
        check_foreign_keys(&tx, &format!("Legacy migration {version}"))?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        tracing::info!(version, "applied legacy database migration");
    }

    let tx = conn.transaction()?;
    tx.execute_batch(RETIRE_LEGACY_SQL)?;
    rebuild_as_squashed_schema(&tx)?;
    check_foreign_keys(&tx, "Legacy schema rebase")?;
    tx.pragma_update(None, "user_version", 1_i64)?;
    tx.commit()?;
    tracing::info!(
        from_version = current,
        "migrated pre-squash database to schema version 1"
    );
    Ok(())
}

/// One schema object (`table`, `index`, `trigger`, or `view`) from `sqlite_master`.
struct SchemaObject {
    kind: String,
    name: String,
    sql: String,
}

fn schema_objects(conn: &Connection) -> Result<Vec<SchemaObject>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT type, name, sql FROM sqlite_master
         WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%'
         ORDER BY rowid",
    )?;
    let objects = stmt
        .query_map([], |row| {
            Ok(SchemaObject {
                kind: row.get(0)?,
                name: row.get(1)?,
                sql: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(objects)
}

fn column_names(conn: &Connection, table: &str) -> Result<Vec<String>, CoreError> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let columns = stmt
        .query_map([table], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    Ok(columns)
}

fn quote_identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Rebuilds every table, index, and trigger exactly as `0001_initial.sql`
/// declares it, keeping the rows of every column the squashed schema still has.
///
/// The pre-squash migrations leave the same tables with different text (quoted
/// names from renames, appended columns), some without `STRICT`, and columns
/// and tables the squashed schema no longer has. Uses SQLite's table rebuild
/// procedure; the caller has turned `foreign_keys` off.
fn rebuild_as_squashed_schema(tx: &rusqlite::Transaction<'_>) -> Result<(), CoreError> {
    let squashed = Connection::open_in_memory()?;
    squashed.execute_batch(SQUASHED_INITIAL_SQL)?;
    let target = schema_objects(&squashed)?;
    let target_tables: Vec<&SchemaObject> = target
        .iter()
        .filter(|object| object.kind == "table")
        .collect();

    let existing = schema_objects(tx)?;
    for object in &existing {
        if object.kind != "table" {
            tx.execute_batch(&format!(
                "DROP {} IF EXISTS {}",
                object.kind.to_uppercase(),
                quote_identifier(&object.name)
            ))?;
        }
    }
    // Rename without rewriting other tables' references, so they keep naming
    // the rebuilt tables.
    tx.pragma_update(None, "legacy_alter_table", true)?;
    let mut copies = Vec::new();
    for object in existing.iter().filter(|object| object.kind == "table") {
        let moved = format!("legacy_rebuild_{}", object.name);
        tx.execute_batch(&format!(
            "ALTER TABLE {} RENAME TO {}",
            quote_identifier(&object.name),
            quote_identifier(&moved)
        ))?;
        copies.push((object.name.clone(), moved));
    }
    tx.pragma_update(None, "legacy_alter_table", false)?;

    for table in &target_tables {
        tx.execute_batch(&table.sql)?;
    }
    for (name, moved) in &copies {
        if target_tables.iter().any(|table| &table.name == name) {
            let kept = column_names(tx, moved)?;
            let columns = column_names(tx, name)?
                .into_iter()
                .filter(|column| kept.contains(column))
                .map(|column| quote_identifier(&column))
                .collect::<Vec<_>>()
                .join(", ");
            tx.execute_batch(&format!(
                "INSERT INTO {table} ({columns}) SELECT {columns} FROM {moved}",
                table = quote_identifier(name),
                moved = quote_identifier(moved),
            ))?;
        }
        tx.execute_batch(&format!("DROP TABLE {}", quote_identifier(moved)))?;
    }
    for object in target.iter().filter(|object| object.kind != "table") {
        tx.execute_batch(&object.sql)?;
    }
    Ok(())
}

fn check_foreign_keys(tx: &rusqlite::Transaction<'_>, step: &str) -> Result<(), CoreError> {
    let broken: Option<String> = tx
        .query_row(
            "SELECT \"table\" FROM pragma_foreign_key_check LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(table) = broken {
        return Err(CoreError::invalid(format!(
            "{step} left broken references in {table}."
        )));
    }
    Ok(())
}

/// Copies and migrates `database_file` from `legacy_dir` into `target_dir` when
/// `target_dir` has no database yet (or only a pristine empty database created
/// before this upgrade path shipped).
///
/// The original database in `legacy_dir` is never modified and stays in place
/// as a backup.
pub fn migrate_legacy_data_dir(
    legacy_dir: &Path,
    target_dir: &Path,
    database_file: &str,
) -> Result<LegacyDataMigration, CoreError> {
    let legacy_db = legacy_dir.join(database_file);
    match std::fs::symlink_metadata(&legacy_db) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => {
            return Err(CoreError::invalid(format!(
                "Legacy database {} is not a regular file.",
                legacy_db.display()
            )));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(LegacyDataMigration::NoLegacyData);
        }
        Err(error) => return Err(error.into()),
    }

    fs_security::ensure_private_dir(target_dir)?;
    let target_db = target_dir.join(database_file);
    let _target_lock = super::claim_ownership(&target_db, super::OWNERSHIP_WAIT)?;

    let target_existed = match std::fs::symlink_metadata(&target_db) {
        Ok(metadata) if metadata.file_type().is_file() => true,
        Ok(_) => {
            return Err(CoreError::invalid(format!(
                "Database {} is not a regular file.",
                target_db.display()
            )));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error.into()),
    };
    if target_existed && !is_pristine_post_squash_db(&target_db)? {
        return Ok(LegacyDataMigration::TargetAlreadyPopulated);
    }

    let _legacy_lock = super::claim_ownership(&legacy_db, super::OWNERSHIP_WAIT)?;

    let staging = append_suffix(&target_db, ".migrating");
    remove_sqlite_bundle(&staging);

    let staged = (|| -> Result<LegacyDataMigration, CoreError> {
        copy_sqlite_bundle(&legacy_db, &staging)?;
        let conn = super::open(Some(&staging))?;
        if target_existed && is_pristine_connection(&conn)? {
            drop(conn);
            return Ok(LegacyDataMigration::LegacyEmpty);
        }
        let (busy, log, checkpointed): (i64, i64, i64) =
            conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        if busy != 0 || checkpointed != log {
            return Err(CoreError::invalid(
                "Could not flush the migrated database journal before installing it.",
            ));
        }
        drop(conn);
        Ok(LegacyDataMigration::Migrated)
    })();

    match staged {
        Ok(LegacyDataMigration::Migrated) => {
            remove_sidecars(&staging);
            remove_sidecars(&target_db);
            std::fs::rename(&staging, &target_db)?;
            fs_security::tighten_existing_file(&target_db)?;
            copy_window_state_if_missing(legacy_dir, target_dir);
            tracing::info!(
                from = %legacy_db.display(),
                to = %target_db.display(),
                "migrated legacy MergeTray data directory"
            );
            Ok(LegacyDataMigration::Migrated)
        }
        Ok(outcome) => {
            remove_sqlite_bundle(&staging);
            Ok(outcome)
        }
        Err(error) => {
            remove_sqlite_bundle(&staging);
            Err(error)
        }
    }
}

fn is_pristine_post_squash_db(path: &Path) -> Result<bool, CoreError> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let latest = super::latest_schema_version()?;
    if version <= 0 || version > latest || is_pre_squash_schema(&conn, version)? {
        return Ok(false);
    }
    if !conn.table_exists(None, "workflows")? {
        return Ok(false);
    }
    is_pristine_connection(&conn)
}

fn is_pristine_connection(conn: &Connection) -> Result<bool, CoreError> {
    const USER_TABLES: &[&str] = &[
        "repositories",
        "streams",
        "sessions",
        "events",
        "triggers",
        "trigger_sources",
        "terminals",
        "pull_requests",
        "workflow_runs",
        "workflow_memory",
    ];
    for table in USER_TABLES {
        let has_rows: bool = conn.query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM {table})"),
            [],
            |row| row.get(0),
        )?;
        if has_rows {
            return Ok(false);
        }
    }
    // Checking for updates, updating via the in-app updater, or refreshing PRs
    // on an otherwise empty database should not prevent migrating legacy data.
    let has_user_actions: bool = conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM actions
             WHERE kind NOT IN ('check_for_updates', 'update_and_restart', 'sync_pull_requests')
         )",
        [],
        |row| row.get(0),
    )?;
    if has_user_actions {
        return Ok(false);
    }
    let has_custom_workflows: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM workflows WHERE id NOT LIKE '00000000-0000-7002-%')",
        [],
        |row| row.get(0),
    )?;
    Ok(!has_custom_workflows)
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

fn copy_sqlite_bundle(source: &Path, destination: &Path) -> Result<(), CoreError> {
    copy_private_file(source, destination)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar_src = append_suffix(source, suffix);
        match std::fs::symlink_metadata(&sidecar_src) {
            Ok(metadata) if metadata.file_type().is_file() => {
                copy_private_file(&sidecar_src, &append_suffix(destination, suffix))?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn copy_private_file(source: &Path, destination: &Path) -> Result<(), CoreError> {
    let mut reader = fs_security::open_nofollow_read(source)?;
    let mut writer = fs_security::create_private_file_nofollow(destination)?;
    let _bytes = io::copy(&mut reader, &mut writer)?;
    writer.sync_all()?;
    Ok(())
}

fn remove_sqlite_bundle(path: &Path) {
    remove_if_exists(path);
    remove_sidecars(path);
}

fn remove_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        remove_if_exists(&append_suffix(path, suffix));
    }
}

fn remove_if_exists(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not remove temporary sqlite file");
        }
    }
}

fn copy_window_state_if_missing(legacy_dir: &Path, target_dir: &Path) {
    let source = legacy_dir.join(".window-state.json");
    let destination = target_dir.join(".window-state.json");
    if destination.exists() {
        return;
    }
    if let Err(error) = copy_private_file(&source, &destination)
        && !matches!(&error, CoreError::Io(io_error) if io_error.kind() == io::ErrorKind::NotFound)
    {
        tracing::warn!(%error, "could not copy legacy window state");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use rusqlite::Connection;

    use super::*;
    use crate::db;

    fn build_pre_squash_db(path: &Path, target_version: usize) -> Connection {
        let mut conn = Connection::open(path).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        for (idx, sql) in LEGACY_MIGRATIONS.iter().take(target_version).enumerate() {
            let version = i64::try_from(idx + 1).unwrap();
            let tx = conn.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", version).unwrap();
            tx.commit().unwrap();
        }
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        conn
    }

    fn seed_user_data_v142(conn: &Connection) {
        conn.execute_batch(
            r#"INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
             VALUES ('01900000-0000-7000-8000-000000000001', 'acme', 'app', '/tmp/acme-app', 'main', 100);
             INSERT INTO streams (id, repository_id, parent_id, title, intent, origin, attention, created_at, updated_at)
             VALUES ('01900000-0000-7000-8000-000000000011', '01900000-0000-7000-8000-000000000001', NULL, 'Existing work', 'Keep this', 'user', 'active', 100, 100);
             INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at)
             VALUES ('01900000-0000-7000-8000-000000000021', '01900000-0000-7000-8000-000000000011', '01900000-0000-7000-8000-000000000001', 'worktree', '/tmp/wt', 'mergetray/existing', 'main', '0000000000000000000000000000000000000000', 'active', 100);
             INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at)
             VALUES ('01900000-0000-7000-8000-000000000031', '01900000-0000-7000-8000-000000000011', '01900000-0000-7000-8000-000000000021', 'codex', 'thread-1', 'Work', '', 'idle', 100, 100);
             INSERT INTO events (id, stream_id, repository_id, action_id, kind, payload_json, occurred_at)
             VALUES (
                 '01900000-0000-7000-8000-000000000041',
                 '01900000-0000-7000-8000-000000000011',
                 '01900000-0000-7000-8000-000000000001',
                 NULL,
                 'automation_assessment_updated',
                 '{"kind":"automation_assessment_updated","automationId":"01900000-0000-7000-8000-000000000099","outcome":null,"finding":"old"}',
                 100
             );"#,
        )
        .unwrap();
    }

    fn normalized_schema(conn: &Connection) -> BTreeMap<(String, String), String> {
        let mut stmt = conn
            .prepare("SELECT type, name, sql FROM sqlite_master WHERE sql IS NOT NULL")
            .unwrap();
        stmt.query_map([], |row| {
            let kind: String = row.get(0)?;
            let name: String = row.get(1)?;
            let sql: String = row.get(2)?;
            let compact = sql.split_whitespace().collect::<Vec<_>>().join(" ");
            Ok(((kind, name), compact))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    }

    fn latest_schema_version(conn: &Connection) -> i64 {
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn pre_squash_v142_database_upgrades_to_squashed_schema_and_prunes_retired_events() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("mergetray.sqlite");
        let conn = build_pre_squash_db(&db_path, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        let migrated = db::open(Some(&db_path)).unwrap();
        let fresh = db::open(None).unwrap();
        assert_eq!(
            latest_schema_version(&migrated),
            latest_schema_version(&fresh)
        );
        assert_eq!(normalized_schema(&migrated), normalized_schema(&fresh));

        let repo_count: i64 = migrated
            .query_row("SELECT COUNT(*) FROM repositories", [], |row| row.get(0))
            .unwrap();
        let stream_count: i64 = migrated
            .query_row("SELECT COUNT(*) FROM streams", [], |row| row.get(0))
            .unwrap();
        let session_count: i64 = migrated
            .query_row("SELECT COUNT(*) FROM sessions", [], |row| row.get(0))
            .unwrap();
        let retired_events: i64 = migrated
            .query_row(
                "SELECT COUNT(*) FROM events WHERE kind IN ('automation_assessment_updated', 'monitor_updated')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(repo_count, 1);
        assert_eq!(stream_count, 1);
        assert_eq!(session_count, 1);
        assert_eq!(retired_events, 0);
    }

    #[test]
    fn pre_squash_v146_and_v1_databases_upgrade_cleanly_to_squashed_schema() {
        let fresh = db::open(None).unwrap();
        let expected_version = latest_schema_version(&fresh);
        let expected_schema = normalized_schema(&fresh);

        for start_version in [1_usize, 146] {
            let dir = tempfile::tempdir().unwrap();
            let db_path = dir.path().join(format!("v{start_version}.sqlite"));
            drop(build_pre_squash_db(&db_path, start_version));

            let migrated = db::open(Some(&db_path)).unwrap();
            assert_eq!(
                latest_schema_version(&migrated),
                expected_version,
                "start_version={start_version}"
            );
            assert_eq!(
                normalized_schema(&migrated),
                expected_schema,
                "start_version={start_version}"
            );
        }
    }

    #[test]
    fn pre_squash_workflow_preview_v103_upgrades_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("preview.sqlite");
        let conn = build_pre_squash_db(&db_path, 102);
        conn.execute_batch(LEGACY_MIGRATIONS[104]).unwrap();
        conn.pragma_update(None, "user_version", 103).unwrap();
        drop(conn);

        let migrated = db::open(Some(&db_path)).unwrap();
        let fresh = db::open(None).unwrap();
        assert_eq!(
            latest_schema_version(&migrated),
            latest_schema_version(&fresh)
        );
        assert_eq!(normalized_schema(&migrated), normalized_schema(&fresh));
    }

    #[test]
    fn post_squash_newer_schema_version_is_still_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("future.sqlite");
        let conn = db::open(Some(&db_path)).unwrap();
        let latest = latest_schema_version(&conn);
        let future = latest + 1;
        conn.pragma_update(None, "user_version", future).unwrap();
        drop(conn);

        let error = db::open(Some(&db_path)).unwrap_err().to_string();
        assert!(
            error.contains(&format!("schema version {future}")),
            "{error}"
        );
        assert!(
            error.contains(&format!("only knows version {latest}")),
            "{error}"
        );
    }

    #[test]
    fn legacy_data_dir_migrates_missing_target_with_wal_and_preserves_backup() {
        let root = tempfile::tempdir().unwrap();
        let scratch_dir = root.path().join("scratch");
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&scratch_dir).unwrap();
        std::fs::create_dir_all(&legacy_dir).unwrap();

        // Snapshot an uncheckpointed WAL bundle while the writer is still open,
        // so the seeded rows live only in the -wal file when migration runs.
        let scratch_db = scratch_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&scratch_db, 142);
        let _mode: String = conn
            .pragma_update_and_check(None, "journal_mode", "wal", |row| row.get(0))
            .unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        seed_user_data_v142(&conn);

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let _db_bytes = std::fs::copy(&scratch_db, &legacy_db).unwrap();
        let _wal_bytes = std::fs::copy(
            scratch_dir.join("mergetray.sqlite-wal"),
            legacy_dir.join("mergetray.sqlite-wal"),
        )
        .unwrap();
        drop(conn);

        let wal_path = legacy_dir.join("mergetray.sqlite-wal");
        assert!(wal_path.exists());
        assert!(std::fs::metadata(&wal_path).unwrap().len() > 0);

        std::fs::write(legacy_dir.join(".window-state.json"), r#"{"width":1200}"#).unwrap();

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::Migrated);

        let target_db = target_dir.join("mergetray.sqlite");
        let migrated = db::open(Some(&target_db)).unwrap();
        let stream_title: String = migrated
            .query_row("SELECT title FROM streams LIMIT 1", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stream_title, "Existing work");
        assert_eq!(
            std::fs::read_to_string(target_dir.join(".window-state.json")).unwrap(),
            r#"{"width":1200}"#
        );

        // Original legacy database remains untouched at version 142 as a backup.
        let legacy_check = Connection::open(&legacy_db).unwrap();
        let legacy_version: i64 = legacy_check
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(legacy_version, 142);
    }

    #[test]
    fn legacy_data_dir_replaces_pristine_empty_target() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        // Simulate launching 0.2.266 once: creates a pristine empty v1 DB in the new directory.
        let target_db = target_dir.join("mergetray.sqlite");
        drop(db::open(Some(&target_db)).unwrap());

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::Migrated);

        let migrated = db::open(Some(&target_db)).unwrap();
        let count: i64 = migrated
            .query_row("SELECT COUNT(*) FROM streams", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn legacy_data_dir_does_not_overwrite_populated_target() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        let target_db = target_dir.join("mergetray.sqlite");
        let target_conn = db::open(Some(&target_db)).unwrap();
        target_conn
            .execute_batch(
                "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
                 VALUES ('01900000-0000-7000-8000-000000000009', 'new', 'repo', '/tmp/new', 'main', 200);",
            )
            .unwrap();
        drop(target_conn);

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::TargetAlreadyPopulated);

        let target_conn = db::open(Some(&target_db)).unwrap();
        let owner: String = target_conn
            .query_row("SELECT github_owner FROM repositories", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(owner, "new");
    }

    #[test]
    fn legacy_data_dir_refuses_when_legacy_lock_is_held() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        let _held = db::claim_ownership(&legacy_db, Duration::from_millis(10)).unwrap();

        let error = migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite")
            .unwrap_err()
            .to_string();
        assert!(error.contains("Quit it first"), "{error}");
        assert!(!target_dir.join("mergetray.sqlite").exists());
    }

    #[test]
    fn legacy_data_dir_replaces_target_with_only_update_and_sync_actions() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        // Simulate launching 0.2.266, checking for updates, syncing, and using
        // the in-app updater to install the build with this migration fix.
        let target_db = target_dir.join("mergetray.sqlite");
        let target_conn = db::open(Some(&target_db)).unwrap();
        target_conn
            .execute_batch(
                "INSERT INTO actions (id, actor, kind, arguments_json, status, started_at)
                 VALUES
                     ('01900000-0000-7000-8000-000000000101', 'human', 'check_for_updates', '{}', 'succeeded', 100),
                     ('01900000-0000-7000-8000-000000000102', 'human', 'sync_pull_requests', '{}', 'succeeded', 101),
                     ('01900000-0000-7000-8000-000000000103', 'human', 'update_and_restart', '{}', 'succeeded', 102);",
            )
            .unwrap();
        drop(target_conn);

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::Migrated);

        let migrated = db::open(Some(&target_db)).unwrap();
        let count: i64 = migrated
            .query_row("SELECT COUNT(*) FROM streams", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn legacy_data_dir_does_not_overwrite_target_with_mutating_action() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        let target_db = target_dir.join("mergetray.sqlite");
        let target_conn = db::open(Some(&target_db)).unwrap();
        target_conn
            .execute_batch(
                "INSERT INTO actions (id, actor, kind, arguments_json, status, started_at)
                 VALUES ('01900000-0000-7000-8000-000000000104', 'human', 'set_settings', '{}', 'succeeded', 100);",
            )
            .unwrap();
        drop(target_conn);

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::TargetAlreadyPopulated);
    }

    #[test]
    fn legacy_data_dir_does_not_overwrite_newer_schema_target() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        // Simulate a database from a newer MergeTray whose schema dropped a table.
        let target_db = target_dir.join("mergetray.sqlite");
        let target_conn = db::open(Some(&target_db)).unwrap();
        let future = latest_schema_version(&target_conn) + 1;
        target_conn
            .execute_batch("DROP TABLE trigger_sources;")
            .unwrap();
        target_conn
            .pragma_update(None, "user_version", future)
            .unwrap();
        drop(target_conn);

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::TargetAlreadyPopulated);

        let check = Connection::open(&target_db).unwrap();
        assert_eq!(latest_schema_version(&check), future);
    }

    #[test]
    fn legacy_data_dir_refuses_when_target_lock_is_held() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        let conn = build_pre_squash_db(&legacy_db, 142);
        seed_user_data_v142(&conn);
        drop(conn);

        let target_db = target_dir.join("mergetray.sqlite");
        let target_conn = db::open(Some(&target_db)).unwrap();
        target_conn
            .execute_batch(
                "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
                 VALUES ('01900000-0000-7000-8000-000000000009', 'new', 'repo', '/tmp/new', 'main', 200);",
            )
            .unwrap();
        drop(target_conn);

        let _held = db::claim_ownership(&target_db, Duration::from_millis(10)).unwrap();

        let error = migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite")
            .unwrap_err()
            .to_string();
        assert!(error.contains("Quit it first"), "{error}");
    }

    #[test]
    fn legacy_data_dir_returns_legacy_empty_when_both_are_pristine() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");
        std::fs::create_dir_all(&legacy_dir).unwrap();
        std::fs::create_dir_all(&target_dir).unwrap();

        let legacy_db = legacy_dir.join("mergetray.sqlite");
        drop(build_pre_squash_db(&legacy_db, 142));

        let target_db = target_dir.join("mergetray.sqlite");
        drop(db::open(Some(&target_db)).unwrap());

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::LegacyEmpty);
    }

    #[test]
    fn legacy_data_dir_noops_when_legacy_database_is_absent() {
        let root = tempfile::tempdir().unwrap();
        let legacy_dir = root.path().join("com.harvitronix.mergetray");
        let target_dir = root.path().join("com.mergetray.app");

        let outcome =
            migrate_legacy_data_dir(&legacy_dir, &target_dir, "mergetray.sqlite").unwrap();
        assert_eq!(outcome, LegacyDataMigration::NoLegacyData);
        assert!(!target_dir.exists());
    }
}
