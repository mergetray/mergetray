//! Pi's models and commands, for choosing them. Pi answers in RPC mode
//! without a session: the commands go in on stdin, which then closes, and Pi
//! answers each before it shuts down. Nothing reaches a model.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use super::ModelOption;
use crate::error::CoreError;
use crate::pi::events::model_id;
use crate::pi::{model_thinking_levels, project_config_flag};
use crate::tools::process::Invocation;

/// How long Pi may take to start and answer.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(30);

/// Asks Pi, without a session, the given commands; returns each one's `data`.
fn ask(
    pi: &Path,
    path_env: &str,
    cwd: &Path,
    commands: &[&str],
    trusted: bool,
) -> Result<Vec<Value>, CoreError> {
    let input = commands.iter().fold(String::new(), |mut input, command| {
        input.push_str(&json!({ "id": command, "type": command }).to_string());
        input.push('\n');
        input
    });
    let output = Invocation::new(pi, path_env)
        .args([
            "--mode",
            "rpc",
            "--no-session",
            project_config_flag(trusted),
        ])
        .cwd(cwd)
        .stdin(input)
        .timeout(CATALOG_TIMEOUT)
        .run()?;
    let responses: Vec<Value> = output
        .stdout
        .split('\n')
        .filter_map(|line| serde_json::from_str::<Value>(line.trim_end_matches('\r')).ok())
        .filter(|record| record.get("type").and_then(Value::as_str) == Some("response"))
        .collect();
    commands
        .iter()
        .map(|command| {
            let response = responses
                .iter()
                .find(|response| response.get("id").and_then(Value::as_str) == Some(command))
                .ok_or_else(|| CoreError::invalid(format!("Pi didn't answer `{command}`.")))?;
            if response.get("success").and_then(Value::as_bool) == Some(true) {
                Ok(response.get("data").cloned().unwrap_or(Value::Null))
            } else {
                Err(CoreError::invalid(format!(
                    "Pi refused `{command}`: {}",
                    response
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("no reason given")
                )))
            }
        })
        .collect()
}

/// The models Pi is configured with (`provider/id`), its default marked, each
/// with the thinking levels it supports.
pub(crate) fn models(pi: &Path, path_env: &str) -> Result<Vec<ModelOption>, CoreError> {
    let scratch = crate::fs_security::private_tempdir()?;
    let answers = ask(
        pi,
        path_env,
        scratch.path(),
        &["get_state", "get_available_models"],
        false,
    )?;
    let [state, listed] = answers.as_slice() else {
        return Err(CoreError::invalid("Pi didn't list its models."));
    };
    let model_of = |model: &Value| {
        model_id(
            model.get("provider").and_then(Value::as_str),
            model.get("id").and_then(Value::as_str),
        )
    };
    let default = state.get("model").and_then(model_of);
    Ok(listed
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let id = model_of(model)?;
            let name = model
                .get("name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| model.get("id").and_then(Value::as_str).unwrap_or_default());
            let display_name = match model.get("provider").and_then(Value::as_str) {
                Some(provider) if !provider.is_empty() => format!("{name} ({provider})"),
                _ => name.to_owned(),
            };
            let is_default = default.as_deref() == Some(id.as_str());
            Some(ModelOption {
                id,
                display_name,
                resolved_id: None,
                is_default,
                efforts: model_thinking_levels(model),
                default_effort: is_default
                    .then(|| state.get("thinkingLevel").and_then(Value::as_str))
                    .flatten()
                    .map(ToOwned::to_owned),
            })
        })
        .collect())
}

/// Pi's commands for a working folder: extension commands, prompt
/// templates, and skills (`skill:<name>`), each run as `/<name>`.
pub(crate) fn commands(
    pi: &Path,
    path_env: &str,
    cwd: &Path,
    trusted: bool,
) -> Result<Value, CoreError> {
    let answers = ask(pi, path_env, cwd, &["get_commands"], trusted)?;
    Ok(answers
        .first()
        .and_then(|data| data.get("commands"))
        .cloned()
        .unwrap_or_else(|| json!([])))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn model_probe_runs_in_private_tempdir() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("pi");
        let log = dir.path().join("probe.log");
        std::fs::write(
            &program,
            format!(
                r#"#!/bin/sh
mode=$(stat -c '%a' "$PWD" 2>/dev/null || stat -f '%Lp' "$PWD")
printf 'CWD=%s MODE=%s ARGS=%s\n' "$PWD" "$mode" "$*" >> '{}'
printf '{{"type":"response","id":"get_state","success":true,"data":{{"model":{{"provider":"fake","id":"m1"}}}}}}\n'
printf '{{"type":"response","id":"get_available_models","success":true,"data":{{"models":[{{"provider":"fake","id":"m1","name":"M1","reasoning":false}}]}}}}\n'
"#,
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

        let listed = models(&program, "/usr/bin:/bin").unwrap();
        assert_eq!(listed.len(), 1);

        let shared_tmp = std::env::temp_dir().canonicalize().unwrap();
        let record = std::fs::read_to_string(&log).unwrap();
        let cwd = record
            .strip_prefix("CWD=")
            .and_then(|rest| rest.split(" MODE=").next())
            .unwrap();
        assert_ne!(
            Path::new(cwd),
            shared_tmp.as_path(),
            "Pi model probe must not run in shared temp dir: {record}"
        );
        assert!(
            record.contains("MODE=700 "),
            "Pi model probe cwd should be 0700: {record}"
        );
        assert!(
            record.contains("--no-approve"),
            "Pi model probe should pass --no-approve: {record}"
        );
    }
}
