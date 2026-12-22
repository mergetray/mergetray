//! A task contract belongs to its first provider turn, never to later follow-ups.
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use super::{Session, TurnStatus};
use crate::db::SESSION_WORKING_STATES;
use crate::{db, domain::text_enum, error::CoreError, ids::SessionId};

text_enum!(TaskResultStatus {
    Pending => "pending",
    Valid => "valid",
    Invalid => "invalid",
    Unsuccessful => "unsuccessful",
});

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaskResult {
    pub session_id: SessionId,
    pub turn_id: Option<String>,
    pub status: TaskResultStatus,
    pub output: Option<String>,
    pub value: Option<Value>,
    pub error: Option<String>,
}

/// Deliberately supports a small strict Codex subset. Reject keywords rather than
/// silently accepting constraints the provider cannot enforce. The validator owns
/// JSON Schema semantics; this walk only checks provider capability.
pub(crate) fn validate_schema(schema: &Value) -> Result<(), CoreError> {
    if schema.get("type").and_then(Value::as_str) != Some("object") || schema.get("anyOf").is_some()
    {
        return Err(CoreError::invalid(
            "Result schema must have an object root without anyOf.",
        ));
    }
    supported_node(schema, 0)?;
    let _validator = validator(schema)?;
    Ok(())
}

fn validator(schema: &Value) -> Result<jsonschema::Validator, CoreError> {
    jsonschema::options()
        .with_draft(jsonschema::Draft::Draft202012)
        .build(schema)
        .map_err(|error| CoreError::invalid(format!("Invalid result schema: {error}")))
}

fn supported_node(schema: &Value, depth: usize) -> Result<(), CoreError> {
    if depth > 10 {
        return Err(CoreError::invalid(
            "Result schemas support at most 10 nesting levels.",
        ));
    }
    if schema.get("type").is_none() && schema.get("anyOf").is_none() {
        return Err(CoreError::invalid(
            "Each result schema node needs type or anyOf.",
        ));
    }
    let object = schema
        .as_object()
        .ok_or_else(|| CoreError::invalid("Each result schema node must be an object."))?;
    for key in object.keys() {
        if !matches!(
            key.as_str(),
            "type"
                | "properties"
                | "required"
                | "additionalProperties"
                | "items"
                | "anyOf"
                | "enum"
                | "const"
                | "description"
                | "title"
        ) {
            return Err(CoreError::invalid(format!(
                "Unsupported result schema keyword: {key}. Supported: type, properties, required, additionalProperties, items, anyOf, enum, const, description, title."
            )));
        }
    }
    let has_type = |name: &str| {
        schema.get("type").is_some_and(|value| {
            value.as_str() == Some(name)
                || value
                    .as_array()
                    .is_some_and(|types| types.iter().any(|value| value.as_str() == Some(name)))
        })
    };
    if has_type("object") {
        let properties = schema
            .get("properties")
            .and_then(Value::as_object)
            .ok_or_else(|| CoreError::invalid("Object result schemas need properties."))?;
        let required = schema
            .get("required")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                CoreError::invalid("Object result schemas must require every property.")
            })?;
        if schema.get("additionalProperties") != Some(&Value::Bool(false))
            || required.len() != properties.len()
            || properties
                .keys()
                .any(|key| !required.contains(&Value::String(key.clone())))
        {
            return Err(CoreError::invalid(
                "Object result schemas must require every property and set additionalProperties to false.",
            ));
        }
    }
    if has_type("array") && schema.get("items").is_none() {
        return Err(CoreError::invalid(
            "Array result schemas need an items schema.",
        ));
    }
    if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
        for child in properties.values() {
            supported_node(child, depth + 1)?;
        }
    }
    if let Some(items) = schema.get("items") {
        supported_node(items, depth + 1)?;
    }
    if let Some(variants) = schema.get("anyOf").and_then(Value::as_array) {
        for child in variants {
            supported_node(child, depth + 1)?;
        }
    }
    Ok(())
}

pub(crate) fn insert(conn: &Connection, session: &Session) -> Result<(), CoreError> {
    if session
        .task
        .as_ref()
        .and_then(crate::prompts::AgentTask::result_schema)
        .is_some()
    {
        let _rows = conn.execute(
            "INSERT INTO task_results (session_id, status) VALUES (?1, 'pending')",
            params![session.id],
        )?;
    }
    Ok(())
}

pub(crate) fn load(
    conn: &Connection,
    session_id: SessionId,
) -> Result<Option<TaskResult>, CoreError> {
    Ok(conn.query_row("SELECT turn_id, status, output, value_json, error FROM task_results WHERE session_id = ?1", params![session_id], |row| Ok(TaskResult {
        session_id, turn_id: row.get(0)?, status: row.get(1)?, output: row.get(2)?, value: db::optional_json_column(row, 3)?, error: row.get(4)?,
    })).optional()?)
}

pub(crate) fn unsuccessful(
    conn: &Connection,
    session_id: SessionId,
    error: &str,
) -> Result<(), CoreError> {
    let _rows = conn.execute("UPDATE task_results SET status = 'unsuccessful', error = ?2 WHERE session_id = ?1 AND status = 'pending'", params![session_id, error])?;
    Ok(())
}

pub(crate) fn bind_turn(
    conn: &Connection,
    session: &Session,
    turn_id: &str,
) -> Result<(), CoreError> {
    let _rows = conn.execute("UPDATE task_results SET turn_id = ?2 WHERE session_id = ?1 AND turn_id IS NULL AND status = 'pending'", params![session.id, turn_id])?;
    if let Some(result) = load(conn, session.id)?
        && result.turn_id.as_deref() != Some(turn_id)
    {
        unsuccessful(conn, session.id, "The task turn was superseded.")?;
    }
    Ok(())
}

pub(crate) fn capture(
    conn: &Connection,
    session_id: SessionId,
    turn_id: &str,
    text: &str,
) -> Result<(), CoreError> {
    let _rows = conn.execute(&format!("UPDATE task_results SET output = ?3 WHERE session_id = ?1 AND turn_id = ?2 AND status = 'pending' AND EXISTS (SELECT 1 FROM sessions WHERE id = ?1 AND current_turn_id = ?2 AND state IN {SESSION_WORKING_STATES})"), params![session_id, turn_id, text])?;
    Ok(())
}

pub(crate) fn finish(
    conn: &Connection,
    session: &Session,
    turn_id: &str,
    status: TurnStatus,
    recorded: bool,
) -> Result<(), CoreError> {
    let Some(result) = load(conn, session.id)? else {
        return Ok(());
    };
    if result.status != TaskResultStatus::Pending || result.turn_id.as_deref() != Some(turn_id) {
        return Ok(());
    }
    if !recorded
        || status != TurnStatus::Completed
        || !session.state.is_active()
        || session.current_turn_id.as_deref() != Some(turn_id)
    {
        return unsuccessful(
            conn,
            session.id,
            "The task turn failed, was interrupted, or is no longer current.",
        );
    }
    let schema = session
        .task
        .as_ref()
        .and_then(crate::prompts::AgentTask::result_schema)
        .ok_or_else(|| CoreError::invalid("The task result has no snapshotted schema."))?;
    let parsed = result
        .output
        .as_deref()
        .ok_or_else(|| "The task turn produced no final answer.".to_owned())
        .and_then(|text| {
            serde_json::from_str::<Value>(text)
                .map_err(|error| format!("Final answer is not JSON: {error}"))
        });
    let checked = parsed.and_then(|value| {
        validator(schema)
            .map_err(|error| error.to_string())?
            .validate(&value)
            .map_err(|error| format!("Result does not match its schema: {error}"))?;
        Ok(value)
    });
    let (status, value, error) = match checked {
        Ok(value) => (
            TaskResultStatus::Valid,
            Some(serde_json::to_string(&value)?),
            None,
        ),
        Err(error) => (TaskResultStatus::Invalid, None, Some(error)),
    };
    let _rows = conn.execute("UPDATE task_results SET status = ?2, value_json = ?3, error = ?4 WHERE session_id = ?1 AND status = 'pending'", params![session.id, status, value, error])?;
    Ok(())
}

/// Appends JSON Schema output instructions for providers without native
/// structured-output enforcement (Antigravity and Pi).
pub(crate) fn append_schema_instructions(text: &str, schema: &str) -> String {
    format!(
        "{text}\n\nReturn only a single JSON object matching this JSON Schema, with no surrounding prose or markdown code fences:\n{schema}"
    )
}

/// Strips a single outer markdown code fence (` ``` ` or ` ```json `) from a
/// model's final answer before validating it against a result schema.
pub(crate) fn unwrap_json_fence(text: &str) -> &str {
    let trimmed = text.trim();
    if let Some(after_open) = trimmed.strip_prefix("```")
        && let Some((info, body)) = after_open.split_once('\n')
        && (info.trim().is_empty() || info.trim().eq_ignore_ascii_case("json"))
        && let Some(inner) = body.strip_suffix("```")
    {
        inner.trim()
    } else {
        text
    }
}
