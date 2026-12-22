//! Read-only composer catalogs from the selected harness and working folder.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;
use ts_rs::TS;

use super::SessionProvider;
use crate::codex::REQUEST_TIMEOUT;
use crate::db;
use crate::domain::{Environment, EnvironmentKind, EnvironmentState, Stream};
use crate::error::CoreError;
use crate::ids::StreamId;
use crate::service::Core;
use crate::tools::process::Invocation;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PromptCommand {
    pub name: String,
    pub description: String,
    /// Claude commands use `/name`; Codex skills use `$name`.
    pub invocation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PromptFile {
    pub relative_path: String,
    pub path: String,
}

#[derive(Deserialize)]
struct NativeCommand {
    name: String,
    /// Pi's extension commands may not have one.
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
struct Skill {
    #[serde(flatten)]
    command: NativeCommand,
    enabled: bool,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Deserialize)]
struct SkillsEntry {
    skills: Vec<Skill>,
    errors: Vec<SkillError>,
}

#[derive(Deserialize)]
struct SkillError {
    path: String,
    message: String,
}

#[derive(Deserialize)]
struct SkillsResponse {
    data: Vec<SkillsEntry>,
}

#[derive(Deserialize)]
struct FileMatch {
    root: String,
    path: String,
    match_type: String,
}

#[derive(Deserialize)]
struct SearchResponse {
    files: Vec<FileMatch>,
}

impl Core {
    /// Commands the harness offers, without starting a session or model turn.
    pub fn prompt_commands(
        &self,
        stream_id: StreamId,
        provider: SessionProvider,
    ) -> Result<Vec<PromptCommand>, CoreError> {
        let (stream, environment) = {
            let conn = self.lock()?;
            (
                db::require_stream(&conn, stream_id)?,
                db::environment_for_stream(&conn, stream_id)?,
            )
        };
        let cwd = self.prompt_directory(&stream, environment.as_ref())?;
        let cwd_path = cwd.path();
        let trusted = match provider {
            SessionProvider::Codex => self.trusts_codex_config(stream.repository_id, cwd_path)?,
            SessionProvider::ClaudeCode | SessionProvider::Pi | SessionProvider::Antigravity => {
                self.trusts_agent_config(stream.repository_id)?
            }
        };
        let (commands, prefix): (Vec<NativeCommand>, char) = match provider {
            SessionProvider::Codex => (self.codex_skills(cwd_path, trusted)?, '$'),
            SessionProvider::ClaudeCode => {
                let exe = self.deps.tools.claude()?;
                let request = json!({ "type": "control_request", "request_id": "mergetray-completions",
                    "request": { "subtype": "initialize" } });
                let output = Invocation::new(&exe, &self.deps.tools.path_env)
                    .args([
                        "-p",
                        "--input-format",
                        "stream-json",
                        "--output-format",
                        "stream-json",
                        "--verbose",
                    ])
                    .args(crate::claude::project_config_flags(trusted).iter().copied())
                    .cwd(cwd_path)
                    .stdin(format!("{request}\n"))
                    .run()?;
                let response = output
                    .stdout
                    .lines()
                    .map(serde_json::from_str::<serde_json::Value>)
                    .collect::<Result<Vec<_>, _>>()?
                    .into_iter()
                    .find(|message| {
                        message
                            .pointer("/response/request_id")
                            .and_then(serde_json::Value::as_str)
                            == Some("mergetray-completions")
                    })
                    .ok_or_else(|| {
                        CoreError::invalid("Claude Code did not report its command catalog.")
                    })?;
                let commands =
                    response
                        .pointer("/response/response/commands")
                        .ok_or_else(|| {
                            CoreError::invalid(format!(
                                "Claude Code command discovery failed: {response}"
                            ))
                        })?;
                (serde_json::from_value(commands.clone())?, '/')
            }
            SessionProvider::Antigravity => (Vec::new(), '/'),
            SessionProvider::Pi => {
                let exe = self.deps.tools.pi()?;
                let commands =
                    super::pi::commands(&exe, &self.deps.tools.path_env, cwd_path, trusted)?;
                (serde_json::from_value(commands)?, '/')
            }
        };
        Ok(commands
            .into_iter()
            .map(|command: NativeCommand| PromptCommand {
                invocation: format!("{prefix}{}", command.name),
                name: command.name,
                description: command.description,
            })
            .collect())
    }

    fn codex_skills(&self, cwd: &Path, trusted: bool) -> Result<Vec<NativeCommand>, CoreError> {
        // When the repository is untrusted, query skills from an empty scratch
        // directory so Codex never scans repo skills, and filter any repo-scoped entries.
        let scratch = (!trusted)
            .then(crate::fs_security::private_tempdir)
            .transpose()?;
        let skill_cwd = scratch.as_ref().map_or(cwd, tempfile::TempDir::path);
        let response: SkillsResponse = serde_json::from_value(self.codex.connection()?.request(
            "skills/list",
            &json!({ "cwds": [skill_cwd], "forceReload": true }),
            REQUEST_TIMEOUT,
        )?)?;
        let errors: Vec<_> = response
            .data
            .iter()
            .flat_map(|entry| &entry.errors)
            .map(|error| format!("{}: {}", error.path, error.message))
            .collect();
        if !errors.is_empty() {
            return Err(CoreError::invalid(errors.join("\n")));
        }
        Ok(response
            .data
            .into_iter()
            .flat_map(|entry| entry.skills)
            .filter(|skill| skill.enabled && (trusted || skill.scope.as_deref() != Some("repo")))
            .map(|skill| skill.command)
            .collect())
    }

    /// Codex supplies fuzzy matches; Claude Code and Pi have no file search API, so use Git.
    pub fn search_prompt_files(
        &self,
        stream_id: StreamId,
        provider: SessionProvider,
        query: &str,
    ) -> Result<Vec<PromptFile>, CoreError> {
        let (stream, environment) = {
            let conn = self.lock()?;
            (
                db::require_stream(&conn, stream_id)?,
                db::environment_for_stream(&conn, stream_id)?,
            )
        };
        if stream.repository_id.is_none() && environment.is_none() {
            return Ok(Vec::new());
        }
        let cwd = self.prompt_directory(&stream, environment.as_ref())?;
        let cwd_path = cwd.path();
        if provider == SessionProvider::Codex {
            let response: SearchResponse =
                serde_json::from_value(self.codex.connection()?.request(
                    "fuzzyFileSearch",
                    &json!({ "query": query, "roots": [cwd_path], "cancellationToken": null }),
                    REQUEST_TIMEOUT,
                )?)?;
            return Ok(response
                .files
                .into_iter()
                .filter(|file| file.match_type == "file")
                .take(20)
                .map(|file| PromptFile {
                    path: Path::new(&file.root)
                        .join(&file.path)
                        .to_string_lossy()
                        .into_owned(),
                    relative_path: file.path,
                })
                .collect());
        }
        if environment.is_some_and(|environment| environment.kind == EnvironmentKind::Standalone) {
            return standalone_files(cwd_path, query);
        }
        let output = self
            .git()?
            .command(cwd_path)
            .args([
                "ls-files",
                "--cached",
                "--others",
                "--exclude-standard",
                "--deduplicate",
                "-z",
            ])
            .run()?;
        let query = query.to_lowercase();
        Ok(output
            .stdout
            .split('\0')
            .filter(|path| !path.is_empty() && path.to_lowercase().contains(&query))
            .filter(|path| cwd_path.join(path).is_file())
            .take(20)
            .map(|path| PromptFile {
                relative_path: path.to_owned(),
                path: cwd_path.join(path).to_string_lossy().into_owned(),
            })
            .collect())
    }

    fn prompt_directory(
        &self,
        stream: &Stream,
        environment: Option<&Environment>,
    ) -> Result<PromptDirectory, CoreError> {
        let path = if let Some(environment) = environment {
            if environment.state == EnvironmentState::Retired {
                return Err(CoreError::invalid(
                    "Recreate this stream's worktree to browse its files and commands.",
                ));
            }
            PathBuf::from(&environment.path)
        } else {
            let Some(id) = stream.repository_id else {
                // Before its folder exists, probe in a private empty directory so only global harness commands load.
                return Ok(PromptDirectory::Scratch(
                    crate::fs_security::private_tempdir()?,
                ));
            };
            let repository = db::require_repository(&*self.lock()?, id)?;
            PathBuf::from(repository.clone_path)
        };
        if !path.is_dir() {
            return Err(CoreError::invalid(format!(
                "Working folder is missing: {}",
                path.display()
            )));
        }
        if let Some(repository_id) = stream.repository_id {
            let repository = self.repository(repository_id)?;
            let git = self.git()?;
            let (toplevel, common_dir) = git.toplevel_and_common_dir(&path)?;
            if toplevel.canonicalize()? != path.canonicalize()?
                || common_dir != git.common_dir(Path::new(&repository.clone_path))?
            {
                return Err(CoreError::invalid(format!(
                    "Working folder is no longer a worktree of this repository: {}",
                    path.display()
                )));
            }
        }
        Ok(PromptDirectory::Existing(path))
    }
}

enum PromptDirectory {
    Existing(PathBuf),
    Scratch(tempfile::TempDir),
}

impl PromptDirectory {
    fn path(&self) -> &Path {
        match self {
            Self::Existing(path) => path,
            Self::Scratch(dir) => dir.path(),
        }
    }
}

/// Claude has no file search API; ordinary folders cannot use Git's file list.
fn standalone_files(cwd: &Path, query: &str) -> Result<Vec<PromptFile>, CoreError> {
    let query = query.to_lowercase();
    let mut directories = vec![cwd.to_path_buf()];
    let mut files = Vec::new();
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
                directories.push(path);
            } else if path.is_file() {
                let relative = path
                    .strip_prefix(cwd)
                    .map_err(|error| CoreError::invalid(error.to_string()))?
                    .to_string_lossy()
                    .into_owned();
                if relative.to_lowercase().contains(&query) {
                    files.push(PromptFile {
                        relative_path: relative,
                        path: path.to_string_lossy().into_owned(),
                    });
                    if files.len() == 20 {
                        return Ok(files);
                    }
                }
            }
        }
    }
    Ok(files)
}
