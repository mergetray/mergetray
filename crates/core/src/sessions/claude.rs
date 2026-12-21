//! Claude Code model choices used by sessions inside MergeTray.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use super::ModelOption;
use super::usage::base_model;
use crate::error::CoreError;
use crate::tools::process::Invocation;

/// Claude Code's efforts (`--effort`).
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
/// Claude Code's model aliases (`--model`), which always mean the latest of each.
const MODELS: &[(&str, &str)] = &[
    ("fable", "Fable"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];

/// How long Claude Code may take to report its model catalog.
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(20);
const MODELS_REQUEST_ID: &str = "mergetray-models";

/// What each alias meant when Claude Code last reported its models.
pub(crate) type KnownModels = Mutex<HashMap<String, String>>;

/// The models to offer: Claude Code's aliases, named for the version each
/// means today ("Opus 5.5"), with the one Claude Code's default resolves to
/// marked default. Discovered via a single `control_request: initialize` call
/// in print mode so nothing reaches the API. If that fails, the last good
/// answer in `known` stands. Any alias it can't resolve keeps its plain name.
pub(crate) fn models(
    claude: Option<&Path>,
    path_env: &str,
    known: &KnownModels,
) -> Vec<ModelOption> {
    // Probe before locking, so a slow Claude Code holds nobody else up.
    let reported = claude
        .and_then(|claude| resolve_models(claude, path_env))
        .filter(|models| !models.is_empty());
    let resolved = {
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reported) = reported {
            *known = reported;
        }
        known.clone()
    };
    let default = resolved.get("default").map(|id| base_model(id).to_owned());
    MODELS
        .iter()
        .map(|(alias, name)| {
            let resolved_id = resolved.get(*alias).cloned();
            ModelOption {
                id: (*alias).to_owned(),
                display_name: resolved_id
                    .as_deref()
                    .and_then(model_display_name)
                    .unwrap_or_else(|| (*name).to_owned()),
                is_default: resolved_id
                    .as_deref()
                    .is_some_and(|id| default.as_deref() == Some(base_model(id))),
                resolved_id,
                efforts: EFFORTS.iter().map(|effort| (*effort).to_owned()).collect(),
                default_effort: None,
            }
        })
        .collect()
}

/// Maps each alias (and `"default"`) reported by `initialize` to its full model id.
fn resolve_models(claude: &Path, path_env: &str) -> Option<HashMap<String, String>> {
    let scratch = crate::fs_security::private_tempdir().ok()?;
    let request = json!({
        "type": "control_request",
        "request_id": MODELS_REQUEST_ID,
        "request": { "subtype": "initialize" },
    });
    let output = Invocation::new(claude, path_env)
        .args([
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--no-session-persistence",
        ])
        .args(crate::claude::project_config_flags(false).iter().copied())
        .cwd(scratch.path())
        .timeout(RESOLVE_TIMEOUT)
        .stdin(format!("{request}\n"))
        .output()
        .ok()?;
    let response = output
        .stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|message| {
            message.pointer("/type").and_then(Value::as_str) == Some("control_response")
                && message.pointer("/response/subtype").and_then(Value::as_str) == Some("success")
                && message
                    .pointer("/response/request_id")
                    .and_then(Value::as_str)
                    == Some(MODELS_REQUEST_ID)
        })?;
    let models = response
        .pointer("/response/response/models")
        .and_then(Value::as_array)?;
    Some(
        models
            .iter()
            .filter_map(|entry| {
                let value = entry
                    .get("value")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())?;
                let resolved = entry
                    .get("resolvedModel")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())?;
                Some((value.to_owned(), resolved.to_owned()))
            })
            .collect(),
    )
}

/// A readable name for a model id: `claude-opus-5-5` → "Opus 5.5",
/// `claude-haiku-4-5-20251001` → "Haiku 4.5". `None` if it isn't one.
pub(crate) fn model_display_name(id: &str) -> Option<String> {
    let mut parts = base_model(id).strip_prefix("claude-")?.split('-');
    let family = parts.next().filter(|family| !family.is_empty())?;
    let version: Vec<&str> = parts
        .take_while(|part| part.len() < 8 && part.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let mut name: String = family
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .chain(family.chars().skip(1))
        .collect();
    if !version.is_empty() {
        name.push(' ');
        name.push_str(&version.join("."));
    }
    Some(name)
}

/// Checks a chosen effort; Claude Code would refuse to start with another.
pub(crate) fn check_effort(effort: &str) -> Result<(), CoreError> {
    if EFFORTS.contains(&effort) {
        Ok(())
    } else {
        Err(CoreError::invalid(format!(
            "Claude Code's efforts are {}; \u{201c}{effort}\u{201d} isn't one of them.",
            EFFORTS.join(", ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::write_executable;

    use super::*;

    fn write_script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
        let program = dir.join(name);
        write_executable(&program, body).unwrap();
        program
    }

    fn expected_option(
        id: &str,
        display_name: &str,
        resolved_id: Option<&str>,
        is_default: bool,
    ) -> ModelOption {
        ModelOption {
            id: id.to_owned(),
            display_name: display_name.to_owned(),
            resolved_id: resolved_id.map(str::to_owned),
            is_default,
            efforts: EFFORTS.iter().map(|effort| (*effort).to_owned()).collect(),
            default_effort: None,
        }
    }

    #[test]
    fn model_probe_runs_in_private_tempdir_with_user_only_and_strict_mcp_flags() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("probe.log");
        let stdin_log = dir.path().join("stdin.log");
        let program = write_script(
            dir.path(),
            "claude",
            &format!(
                r#"#!/bin/sh
mode=$(stat -c '%a' "$PWD" 2>/dev/null || stat -f '%Lp' "$PWD")
printf 'CWD=%s MODE=%s ARGS=%s\n' "$PWD" "$mode" "$*" >> '{}'
cat > '{}'
printf '{{"type":"control_response","response":{{"subtype":"success","request_id":"mergetray-models","response":{{"models":[{{"value":"default","resolvedModel":"claude-opus-9-1[1m]","displayName":"Default (recommended)"}},{{"value":"opus","resolvedModel":"claude-opus-9-1","displayName":"Opus 9.1"}},{{"value":"fable","resolvedModel":"claude-fable-9-2","displayName":"Fable 9.2"}},{{"value":"sonnet","resolvedModel":"claude-sonnet-9-1","displayName":"Sonnet 9.1"}},{{"value":"haiku","resolvedModel":"claude-haiku-4-5-20251001","displayName":"Haiku 4.5"}},{{"value":"claude-opus-4-6","resolvedModel":"claude-opus-4-6","displayName":"Opus 4.6","overflow":true}}]}}}}}}\n'
"#,
                log.display(),
                stdin_log.display(),
            ),
        );

        let listed = models(Some(&program), "/usr/bin:/bin", &KnownModels::default());
        assert_eq!(
            listed,
            vec![
                expected_option("fable", "Fable 9.2", Some("claude-fable-9-2"), false),
                expected_option("opus", "Opus 9.1", Some("claude-opus-9-1"), true),
                expected_option("sonnet", "Sonnet 9.1", Some("claude-sonnet-9-1"), false),
                expected_option(
                    "haiku",
                    "Haiku 4.5",
                    Some("claude-haiku-4-5-20251001"),
                    false
                ),
            ]
        );

        let shared_tmp = std::env::temp_dir().canonicalize().unwrap();
        let records = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = records.lines().collect();
        assert_eq!(
            lines.len(),
            1,
            "expected a single initialize call: {records}"
        );
        let line = lines[0];
        let cwd = line
            .strip_prefix("CWD=")
            .and_then(|rest| rest.split(" MODE=").next())
            .unwrap();
        assert_ne!(Path::new(cwd), shared_tmp.as_path(), "{line}");
        for expected_flag in [
            "MODE=700 ",
            "--input-format stream-json",
            "--output-format stream-json",
            "--no-session-persistence",
            "--setting-sources user",
            "--strict-mcp-config",
        ] {
            assert!(line.contains(expected_flag), "{expected_flag} in {line}");
        }
        assert!(
            !line.contains("--settings"),
            "Claude model probe should not pass hook --settings: {line}"
        );

        let stdin_raw = std::fs::read_to_string(&stdin_log).unwrap();
        let request: Value = serde_json::from_str(stdin_raw.trim()).unwrap();
        assert_eq!(request["type"], "control_request");
        assert_eq!(request["request_id"], "mergetray-models");
        assert_eq!(request["request"]["subtype"], "initialize");
    }

    #[test]
    fn model_probe_falls_back_to_plain_names_when_unavailable_or_partial() {
        let expected_efforts: Vec<String> = EFFORTS.iter().map(|e| (*e).to_owned()).collect();
        let fallback = vec![
            ModelOption {
                id: "fable".to_owned(),
                display_name: "Fable".to_owned(),
                resolved_id: None,
                is_default: false,
                efforts: expected_efforts.clone(),
                default_effort: None,
            },
            ModelOption {
                id: "opus".to_owned(),
                display_name: "Opus".to_owned(),
                resolved_id: None,
                is_default: false,
                efforts: expected_efforts.clone(),
                default_effort: None,
            },
            ModelOption {
                id: "sonnet".to_owned(),
                display_name: "Sonnet".to_owned(),
                resolved_id: None,
                is_default: false,
                efforts: expected_efforts.clone(),
                default_effort: None,
            },
            ModelOption {
                id: "haiku".to_owned(),
                display_name: "Haiku".to_owned(),
                resolved_id: None,
                is_default: false,
                efforts: expected_efforts,
                default_effort: None,
            },
        ];

        assert_eq!(
            models(None, "/usr/bin:/bin", &KnownModels::default()),
            fallback
        );

        let dir = tempfile::tempdir().unwrap();
        let error_script = write_script(
            dir.path(),
            "claude-error",
            r#"#!/bin/sh
printf '{"type":"control_response","response":{"subtype":"error","request_id":"mergetray-models","error":"failed"}}\n'
"#,
        );
        assert_eq!(
            models(
                Some(&error_script),
                "/usr/bin:/bin",
                &KnownModels::default()
            ),
            fallback
        );

        let partial_script = write_script(
            dir.path(),
            "claude-partial",
            r#"#!/bin/sh
printf '{"type":"control_response","response":{"subtype":"success","request_id":"mergetray-models","response":{"models":[{"value":"default","resolvedModel":"claude-sonnet-9-1"},{"value":"sonnet","resolvedModel":"claude-sonnet-9-1"}]}}}\n'
"#,
        );
        let partial = models(
            Some(&partial_script),
            "/usr/bin:/bin",
            &KnownModels::default(),
        );
        assert_eq!(partial[0].display_name, "Fable");
        assert_eq!(partial[0].resolved_id, None);
        assert!(!partial[0].is_default);
        assert_eq!(partial[1].display_name, "Opus");
        assert_eq!(partial[1].resolved_id, None);
        assert!(!partial[1].is_default);
        assert_eq!(partial[2].display_name, "Sonnet 9.1");
        assert_eq!(partial[2].resolved_id.as_deref(), Some("claude-sonnet-9-1"));
        assert!(partial[2].is_default);
        assert_eq!(partial[3].display_name, "Haiku");
        assert_eq!(partial[3].resolved_id, None);
        assert!(!partial[3].is_default);
    }

    #[test]
    fn failed_model_probe_keeps_the_last_good_names() {
        let dir = tempfile::tempdir().unwrap();
        let reports = |name: &str, response: &str| {
            write_script(
                dir.path(),
                name,
                &format!("#!/bin/sh\nprintf '%s\\n' '{response}'\n"),
            )
        };
        let good = reports(
            "claude-good",
            r#"{"type":"control_response","response":{"subtype":"success","request_id":"mergetray-models","response":{"models":[{"value":"opus","resolvedModel":"claude-opus-9-1"},{"value":"sonnet","resolvedModel":"claude-sonnet-9-1"}]}}}"#,
        );
        let failed = reports(
            "claude-failed",
            r#"{"type":"control_response","response":{"subtype":"error","request_id":"mergetray-models","error":"failed"}}"#,
        );
        let empty = reports(
            "claude-empty",
            r#"{"type":"control_response","response":{"subtype":"success","request_id":"mergetray-models","response":{"models":[]}}}"#,
        );
        let newer = reports(
            "claude-newer",
            r#"{"type":"control_response","response":{"subtype":"success","request_id":"mergetray-models","response":{"models":[{"value":"opus","resolvedModel":"claude-opus-9-2"}]}}}"#,
        );
        let known = KnownModels::default();
        let path = "/usr/bin:/bin";

        let listed = models(Some(&good), path, &known);
        assert_eq!(listed[1].display_name, "Opus 9.1");
        assert_eq!(models(Some(&failed), path, &known), listed);
        assert_eq!(models(Some(&empty), path, &known), listed);
        assert_eq!(models(None, path, &known), listed);

        // A new report replaces everything known before.
        let updated = models(Some(&newer), path, &known);
        assert_eq!(updated[1].display_name, "Opus 9.2");
        assert_eq!(updated[2].display_name, "Sonnet");
    }
}
