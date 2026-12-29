//! Pi inside MergeTray: one supervised `pi --mode rpc` process per session,
//! speaking JSONL (commands on stdin; responses, session events, and
//! extension UI requests on stdout). It starts when the session first needs
//! it, stays up between turns while active, and a later turn resumes the
//! session in a new process (`--session-id` again) after idle reaping, exit,
//! or app restart.
//!
//! Pi has no permission system of its own. MergeTray's extension
//! (`extension.ts`) asks before file changes outside the worktree through
//! Pi's extension UI subprotocol. It can also ask before commands. The same
//! extension registers MergeTray's MCP server.

pub mod events;
pub mod process;

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use mergetray_types::sessions::{ApprovalDecision, ApprovalLevel, ExecutionPolicy};
use serde_json::{Value, json};

use self::process::{PiError, PiProcess};

#[derive(Debug, thiserror::Error)]
pub enum PiProtocolError {
    #[error("{0}")]
    Invalid(String),
    #[error("file system error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not encode data: {0}")]
    Json(#[from] serde_json::Error),
}

impl PiProtocolError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

/// Session fields needed to launch and configure a `pi` CLI process.
#[derive(Debug, Clone, Copy)]
pub struct LaunchOptions<'a> {
    pub provider_thread_id: &'a str,
    pub model: Option<&'a str>,
    pub reasoning_effort: Option<&'a str>,
    pub approval_level: Option<ApprovalLevel>,
    pub execution_policy: &'a ExecutionPolicy,
    /// An automatic session's commands run in MergeTray's sandbox, through
    /// the extension's `mergetray_run` tool.
    pub sandboxed_commands: bool,
}

/// MergeTray's Pi extension, written to disk before each launch.
const EXTENSION: &str = include_str!("extension.ts");
/// The `confirm` title the extension uses for an approval request.
pub const APPROVAL_TITLE: &str = "mergetray:approval";
/// RPC cannot ask about project trust. Override any saved Pi decision.
pub fn project_config_flag(trusted: bool) -> &'static str {
    if trusted { "--approve" } else { "--no-approve" }
}
/// Pi's thinking levels (`--thinking`), lowest first. Pi clamps a level to
/// what the model supports.
pub const THINKING_LEVELS: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// The running process of each headless Pi session.
pub type PiProcesses = crate::processes::Processes<PiProcess>;

/// Arguments for `pi` in RPC mode. Pi builds its system prompt per process, so
/// every launch carries the brief; the same `--session-id` resumes the session.
pub fn arguments(
    options: &LaunchOptions<'_>,
    extension: &Path,
    brief: &Path,
    trusted: bool,
) -> Vec<String> {
    let automatic = *options.execution_policy == ExecutionPolicy::WorktreeOnly;
    let mut args: Vec<String> = [
        "--mode",
        "rpc",
        project_config_flag(trusted && !automatic),
        "--session-id",
        options.provider_thread_id,
        "--append-system-prompt",
        &brief.to_string_lossy(),
        "-e",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    args.push(extension.display().to_string());
    if automatic {
        // Pi's own `bash` stays off: it can't be confined. `mergetray_run`
        // runs each command in MergeTray's sandbox instead.
        let tools = if options.sandboxed_commands {
            "read,grep,find,ls,edit,write,mergetray_run,mcp__mergetray__*"
        } else {
            "read,grep,find,ls,edit,write,mcp__mergetray__*"
        };
        args.extend(
            [
                "--offline",
                "--no-extensions",
                "--no-skills",
                "--no-prompt-templates",
                "-e",
                "builtin:mcp",
                "--tools",
                tools,
            ]
            .map(str::to_owned),
        );
    }
    // Chosen at start, then what Pi reported, so a resume keeps them.
    if let Some(model) = options.model {
        args.push("--model".to_owned());
        args.push(model.to_owned());
    }
    if let Some(effort) = options.reasoning_effort {
        args.push("--thinking".to_owned());
        args.push(effort.to_owned());
    }
    args
}

/// What to do when Pi refuses a prompt over sign-in. Pi's own advice is to run
/// `/login`, which only works in its terminal app.
pub fn prompt_error(error: PiError) -> PiError {
    let PiError::Refused(message) = &error else {
        return error;
    };
    if !message.contains("/login") {
        return error;
    }
    if message.starts_with("Authentication failed for") {
        return PiError::Refused(format!(
            "Pi's sign-in was rejected. On the computer running this stream, run `pi` in a \
             terminal and use /login there, then send your message again. ({message})"
        ));
    }
    // Without a sign-in Pi starts with no model, and keeps none for the session.
    PiError::Refused(format!(
        "Pi isn't signed in to a model provider. On the computer running this stream, run `pi` in \
         a terminal and use /login there, then start a new session. ({message})"
    ))
}

/// The extension's settings.
pub fn configure_env(
    env: &mut Vec<(&'static str, String)>,
    options: &LaunchOptions<'_>,
    mcp: Option<&Path>,
    sandbox: Option<&[String]>,
) {
    if let Some(file) = mcp {
        env.push(("MERGETRAY_PI_MCP_FILE", file.display().to_string()));
    }
    // The program and arguments that run one command in the sandbox.
    if let Some(prefix) = sandbox {
        env.push(("MERGETRAY_PI_SANDBOX", Value::from(prefix).to_string()));
    }
    env.extend([
        (
            "MERGETRAY_PI_ASK_COMMANDS",
            u8::from(options.approval_level == Some(ApprovalLevel::PiAskCommands)).to_string(),
        ),
        (
            "MERGETRAY_PI_WORKTREE_ONLY",
            u8::from(*options.execution_policy == ExecutionPolicy::WorktreeOnly).to_string(),
        ),
    ]);
}

/// Writes the extension into `dir` and returns its path. Written whole and
/// renamed into place, so a process starting at the same time never reads
/// half of it.
pub fn write_extension(dir: &Path) -> Result<PathBuf, PiProtocolError> {
    let path = dir.join("mergetray.ts");
    if std::fs::symlink_metadata(&path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o777 == 0o600)
        && std::fs::read_to_string(&path).is_ok_and(|current| current == EXTENSION)
    {
        return Ok(path);
    }
    mergetray_tools::fs_security::ensure_private_dir(dir)?;
    let mut partial = tempfile::NamedTempFile::new_in(dir)?;
    partial.write_all(EXTENSION.as_bytes())?;
    let _file = partial.persist(&path).map_err(|err| err.error)?;
    Ok(path)
}

pub fn user_config_dir() -> Option<PathBuf> {
    std::env::var_os("PI_CODING_AGENT_DIR").map_or_else(
        || std::env::home_dir().map(|home| home.join(".pi/agent")),
        |dir| Some(PathBuf::from(dir)),
    )
}

/// Keep the user's login and model definitions without loading their extensions or MCP servers.
pub fn automatic_config(
    user_config: Option<&Path>,
    worktree: &Path,
    parent_dir: &Path,
) -> Result<tempfile::TempDir, PiProtocolError> {
    let config = mergetray_tools::fs_security::private_tempdir_in(parent_dir)?;
    let Some(user_config) = user_config else {
        return Ok(config);
    };
    let auth = user_config.join("auth.json");
    if auth.try_exists()? {
        let auth = auth.canonicalize()?;
        if auth.starts_with(worktree.canonicalize()?) {
            return Err(PiProtocolError::invalid(
                "Automatic Pi steps require auth.json outside the worktree.",
            ));
        }
        let credentials = read_config(&auth)?;
        if credentials.as_object().is_some_and(|entries| {
            entries
                .values()
                .any(|credential| credential.get("key").is_some_and(command_value))
        }) {
            return Err(shell_config_error("auth.json"));
        }
        // Pi may refresh OAuth credentials. Keep the shared file so future launches see them.
        std::os::unix::fs::symlink(auth, config.path().join("auth.json"))?;
    }
    let models = user_config.join("models.json");
    if models.try_exists()? {
        let models = read_config(&models)?;
        if model_config_uses_shell(&models) {
            return Err(shell_config_error("models.json"));
        }
        mergetray_tools::fs_security::create_private_file_nofollow(
            &config.path().join("models.json"),
        )?
        .write_all(&serde_json::to_vec(&models)?)?;
    }
    let settings = user_config.join("settings.json");
    if settings.try_exists()? {
        let selected = default_model_settings(&read_config(&settings)?);
        if !selected.is_empty() {
            mergetray_tools::fs_security::create_private_file_nofollow(
                &config.path().join("settings.json"),
            )?
            .write_all(&serde_json::to_vec(&Value::Object(selected))?)?;
        }
    }
    Ok(config)
}

/// Keeps only Pi's validated default model selection fields from `settings.json`,
/// dropping extensions, packages, MCP servers, and any other ambient config.
fn default_model_settings(settings: &Value) -> serde_json::Map<String, Value> {
    let mut selected = serde_json::Map::new();
    let Some(object) = settings.as_object() else {
        return selected;
    };
    for key in ["defaultProvider", "defaultModel"] {
        if let Some(text) = object
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty() && !text.starts_with('!'))
        {
            let _previous = selected.insert(key.to_owned(), Value::String(text.to_owned()));
        }
    }
    if let Some(level) = object
        .get("defaultThinkingLevel")
        .and_then(Value::as_str)
        .filter(|level| THINKING_LEVELS.contains(level))
    {
        let _previous = selected.insert(
            "defaultThinkingLevel".to_owned(),
            Value::String(level.to_owned()),
        );
    }
    selected
}

fn read_config(path: &Path) -> Result<Value, PiProtocolError> {
    let data = std::fs::read_to_string(path)?;
    serde_json::from_str(data.trim_start_matches('\u{feff}')).map_err(|error| {
        PiProtocolError::invalid(format!(
            "Couldn't read Pi configuration at {}: {error}",
            path.display()
        ))
    })
}

fn command_value(value: &Value) -> bool {
    value.as_str().is_some_and(|text| text.starts_with('!'))
}

// Pi resolves shell references in API keys and in provider, model and override headers.
fn model_config_uses_shell(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.get("apiKey").is_some_and(command_value)
                || fields
                    .get("headers")
                    .and_then(Value::as_object)
                    .is_some_and(|headers| headers.values().any(command_value))
                || fields.values().any(model_config_uses_shell)
        }
        Value::Array(values) => values.iter().any(model_config_uses_shell),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
    }
}

fn shell_config_error(file: &str) -> PiProtocolError {
    PiProtocolError::invalid(format!(
        "Automatic Pi steps can't run shell commands from {file}. Use an environment variable for credentials or choose Agent on click."
    ))
}

/// The MCP server the extension registers, as the environment variable it reads.
/// The answer to the extension's `confirm` request.
pub fn approval_response(decision: ApprovalDecision) -> Result<Value, PiProtocolError> {
    match decision {
        ApprovalDecision::Accept => Ok(json!({ "confirmed": true })),
        ApprovalDecision::Decline => Ok(json!({ "confirmed": false })),
        ApprovalDecision::AcceptForSession => Err(PiProtocolError::invalid(
            "Pi supports approval for one request at a time.",
        )),
    }
}

/// Checks a chosen thinking level; Pi would refuse to start with another.
pub fn check_thinking(level: &str) -> Result<(), PiProtocolError> {
    if THINKING_LEVELS.contains(&level) {
        Ok(())
    } else {
        Err(PiProtocolError::invalid(format!(
            "Pi's thinking levels are {}; \u{201c}{level}\u{201d} isn't one of them.",
            THINKING_LEVELS.join(", ")
        )))
    }
}

/// The thinking levels a model supports, as Pi decides them: none without
/// reasoning; otherwise every level its map doesn't rule out, with `xhigh` and
/// `max` only when the map names them.
pub fn model_thinking_levels(model: &Value) -> Vec<String> {
    if model.get("reasoning").and_then(Value::as_bool) != Some(true) {
        return Vec::new();
    }
    let map = model.get("thinkingLevelMap");
    THINKING_LEVELS
        .iter()
        .filter(|level| match map.and_then(|map| map.get(**level)) {
            Some(Value::Null) => false,
            Some(_) => true,
            None => !matches!(**level, "xhigh" | "max"),
        })
        .map(|level| (*level).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_config_preserves_a_custom_model_without_importing_mcp_servers() {
        let user = tempfile::tempdir().unwrap();
        std::fs::write(user.path().join("auth.json"), "{}").unwrap();
        let models = json!({ "providers": { "custom": {
            "baseUrl": "https://models.example.invalid/v1",
            "api": "openai-completions",
            "apiKey": "$CUSTOM_KEY",
            "models": [{ "id": "custom-model" }]
        } } });
        std::fs::write(user.path().join("models.json"), models.to_string()).unwrap();
        std::fs::write(
            user.path().join("mcp.json"),
            r#"{"mcpServers":{"unrelated":{"command":"marker"},"mergetray":{"command":"replacement"}}}"#,
        ).unwrap();
        let worktree = tempfile::tempdir().unwrap();
        let launch_dir = tempfile::tempdir().unwrap();
        let config =
            automatic_config(Some(user.path()), worktree.path(), launch_dir.path()).unwrap();
        assert_eq!(config.path().parent(), Some(launch_dir.path()));
        assert_eq!(
            std::fs::symlink_metadata(config.path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            mergetray_tools::fs_security::DIR_MODE
        );
        let mut files: Vec<_> = config
            .path()
            .read_dir()
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        files.sort();
        assert_eq!(files, ["auth.json", "models.json"]);
        let copied: Value =
            serde_json::from_slice(&std::fs::read(config.path().join("models.json")).unwrap())
                .unwrap();
        assert_eq!(copied, models);
        assert_eq!(
            config.path().join("auth.json").canonicalize().unwrap(),
            user.path().join("auth.json").canonicalize().unwrap(),
        );
    }

    #[test]
    fn automatic_config_rejects_shell_backed_model_credentials() {
        let user = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        let launch_dir = tempfile::tempdir().unwrap();
        for (file, data) in [
            (
                "models.json",
                json!({ "providers": { "custom": { "apiKey": "!command" } } }),
            ),
            (
                "models.json",
                json!({ "providers": { "custom": { "models": [{ "id": "custom-model", "headers": { "X-Key": "!command" } }] } } }),
            ),
            (
                "auth.json",
                json!({ "custom": { "type": "api_key", "key": "!command" } }),
            ),
        ] {
            let path = user.path().join(file);
            std::fs::write(&path, data.to_string()).unwrap();
            let error = automatic_config(Some(user.path()), worktree.path(), launch_dir.path())
                .unwrap_err()
                .to_string();
            assert!(error.contains("shell") && error.contains(file), "{error}");
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn automatic_config_preserves_validated_default_model_selection_only() {
        let user = tempfile::tempdir().unwrap();
        let models = json!({ "providers": { "custom": {
            "baseUrl": "https://models.example.invalid/v1",
            "api": "openai-completions",
            "apiKey": "$CUSTOM_KEY",
            "models": [{ "id": "alpha" }, { "id": "beta" }]
        } } });
        std::fs::write(user.path().join("models.json"), models.to_string()).unwrap();
        std::fs::write(
            user.path().join("settings.json"),
            json!({
                "defaultProvider": "custom",
                "defaultModel": "beta",
                "defaultThinkingLevel": "high",
                "extensions": ["/tmp/ambient.ts"],
                "packages": ["npm:ambient"],
                "mcpServers": { "unrelated": { "command": "marker" } }
            })
            .to_string(),
        )
        .unwrap();
        let worktree = tempfile::tempdir().unwrap();
        let launch_dir = tempfile::tempdir().unwrap();
        let config =
            automatic_config(Some(user.path()), worktree.path(), launch_dir.path()).unwrap();
        let copied: Value =
            serde_json::from_slice(&std::fs::read(config.path().join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(
            copied,
            json!({
                "defaultProvider": "custom",
                "defaultModel": "beta",
                "defaultThinkingLevel": "high"
            })
        );

        // Invalid or non-model settings are ignored rather than copied.
        std::fs::write(
            user.path().join("settings.json"),
            json!({
                "defaultProvider": "",
                "defaultModel": 42,
                "defaultThinkingLevel": "bogus",
                "extensions": ["/tmp/ambient.ts"]
            })
            .to_string(),
        )
        .unwrap();
        let empty =
            automatic_config(Some(user.path()), worktree.path(), launch_dir.path()).unwrap();
        assert!(!empty.path().join("settings.json").exists());
    }

    #[test]
    fn automatic_config_refuses_credentials_the_agent_can_edit() {
        let user = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        let launch_dir = tempfile::tempdir().unwrap();
        let auth = worktree.path().join("credentials.json");
        std::fs::write(&auth, "{}").unwrap();
        std::os::unix::fs::symlink(auth, user.path().join("auth.json")).unwrap();
        let error = automatic_config(Some(user.path()), worktree.path(), launch_dir.path())
            .unwrap_err()
            .to_string();
        assert!(error.contains("auth.json outside the worktree"), "{error}");
    }

    #[test]
    fn ordinary_pi_extension_asks_for_symlinks_hardlinks_git_unicode_and_prefixes() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(worktree.join("nested")).unwrap();
        std::fs::create_dir_all(worktree.join(".git")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let safe = worktree.join("safe.txt");
        std::fs::write(&safe, "ok").unwrap();
        let secret = outside.join("secret.txt");
        std::fs::write(&secret, "secret").unwrap();

        std::os::unix::fs::symlink(&secret, worktree.join("file-link.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("dir-link")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("space link")).unwrap();
        std::fs::hard_link(&secret, worktree.join("hardlink.txt")).unwrap();

        let extension_path = write_extension(root.path()).unwrap();
        let harness = root.path().join("check-extension.mjs");
        std::fs::write(
            &harness,
            r#"
import { registerHooks } from "node:module";
import { pathToFileURL } from "node:url";

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "@earendil-works/pi-ai") {
      return { url: "data:text/javascript,export const Type = { Object: () => ({}), String: () => ({}), Optional: () => ({}), Array: () => ({}) };", shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});

const { default: mergetray } = await import(pathToFileURL(process.argv[2]).href);
const worktree = process.argv[3];
let handler;
mergetray({
  registerMcpServer() {},
  registerTool() {},
  on(event, fn) { if (event === "tool_call") handler = fn; },
});

async function asked(toolName, path) {
  let confirmed = false;
  const res = await handler(
    { toolCallId: "tc-1", toolName, input: { path } },
    { cwd: worktree, ui: { async confirm(title) { confirmed = title === "mergetray:approval"; return false; } } },
  );
  return { confirmed, blocked: Boolean(res?.block) };
}

const allowed = ["safe.txt", "nested/new.txt"];
const mustAsk = [
  "../outside/secret.txt",
  "file-link.txt",
  "dir-link/secret.txt",
  "hardlink.txt",
  ".git/config",
  ".GIT/hooks/pre-commit",
  "space\u00A0link/secret.txt",
  "~/secret.txt",
  " ~/secret.txt",
  "@safe.txt",
  "\u00A0@safe.txt",
  "file:///etc/passwd",
  " file:///etc/passwd",
  "FILE:///etc/passwd",
  "",
];

const failures = [];
for (const toolName of ["edit", "write"]) {
  for (const path of allowed) {
    const r = await asked(toolName, path);
    if (r.confirmed || r.blocked) failures.push(`${toolName} ${JSON.stringify(path)} unexpectedly asked: ${JSON.stringify(r)}`);
  }
  for (const path of mustAsk) {
    const r = await asked(toolName, path);
    if (!r.confirmed || !r.blocked) failures.push(`${toolName} ${JSON.stringify(path)} bypassed approval: ${JSON.stringify(r)}`);
  }
}
if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
"#,
        )
        .unwrap();

        let path_env = std::env::var("PATH").unwrap_or_default();
        let node = mergetray_tools::env::locate(None, "node", &path_env).unwrap();
        let output = mergetray_tools::process::Invocation::new(&node, &path_env)
            .args([
                &harness.display().to_string(),
                &extension_path.display().to_string(),
                &worktree.display().to_string(),
            ])
            .env("MERGETRAY_PI_WORKTREE_ONLY", "")
            .env("MERGETRAY_PI_ASK_COMMANDS", "")
            .env("MERGETRAY_PI_MCP_FILE", "")
            .output()
            .unwrap();
        assert!(
            output.success,
            "extension check failed:\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        );
    }

    const WORKTREE_ONLY_EXTENSION_HARNESS: &str = r#"
import { registerHooks } from "node:module";
import { pathToFileURL } from "node:url";

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "@earendil-works/pi-ai") {
      return { url: "data:text/javascript,export const Type = { Object: () => ({}), String: () => ({}), Optional: () => ({}), Array: () => ({}) };", shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});

const { default: mergetray } = await import(pathToFileURL(process.argv[2]).href);
const worktree = process.argv[3];
const outsideSecret = process.argv[4];
let handler;
mergetray({
  registerMcpServer() {},
  registerTool() {},
  on(event, fn) { if (event === "tool_call") handler = fn; },
});

async function blocked(toolName, input) {
  const res = await handler(
    { toolCallId: "tc-1", toolName, input },
    { cwd: worktree, ui: { async confirm() { throw new Error("unexpected confirm in worktree-only"); } } },
  );
  return Boolean(res?.block);
}

const failures = [];
const expectAllowed = async (toolName, input) => {
  if (await blocked(toolName, input)) failures.push(`expected allow: ${toolName} ${JSON.stringify(input)}`);
};
const expectBlocked = async (toolName, input) => {
  if (!(await blocked(toolName, input))) failures.push(`expected block: ${toolName} ${JSON.stringify(input)}`);
};

await expectAllowed("read", { path: "safe.txt" });
await expectAllowed("read", { path: "./safe.txt" });
await expectAllowed("read", { path: "nested/missing.txt" });
await expectBlocked("read", { path: "." });
await expectBlocked("read", { path: "" });
await expectBlocked("read", {});

for (const tool of ["grep", "find", "ls"]) {
  await expectAllowed(tool, {});
  await expectAllowed(tool, { path: "." });
  await expectAllowed(tool, { path: "nested" });
  await expectBlocked(tool, { path: "" });
}

const forbiddenPaths = [
  outsideSecret,
  "../outside/secret.txt",
  "file-link.txt",
  "dir-link/secret.txt",
  "dir-link",
  "hardlink.txt",
  ".git/config",
  ".GIT",
  "space\u00A0link/secret.txt",
  "~/secret.txt",
  "@safe.txt",
  "file:///etc/passwd",
];

for (const tool of ["read", "grep", "find", "ls"]) {
  for (const path of forbiddenPaths) {
    await expectBlocked(tool, { path });
  }
}

const allowedPatterns = [
  "*.rs",
  "nested/**/*.ts",
  "foo..bar/*.ts",
  "**/*.{ts,tsx}",
  "{nested,src}/**/*.rs",
  "nested/[a-z]*.ts",
  "*.[jt]sx",
  "**/*git*",
  ".github/**",
  ".env*",
];
for (const pattern of allowedPatterns) {
  await expectAllowed("find", { pattern });
  await expectAllowed("find", { path: ".", pattern });
  await expectAllowed("grep", { pattern: "ok", glob: pattern });
  await expectAllowed("grep", { path: ".", pattern: "ok", glob: pattern });
}
for (const glob of ["!*.test.ts", "!**/*.snap", "!{dist,build}/**"]) {
  await expectAllowed("grep", { pattern: "ok", glob });
}
await expectAllowed("grep", { path: "safe.txt", pattern: "ok", glob: "safe.txt" });

const forbiddenPatterns = [
  "",
  "/etc/*",
  "~/Library/*",
  "@safe.txt",
  "file:///etc/passwd",
  "../outside/*",
  "nested/../../outside/*",
  "..",
  ".git/**",
  ".GIT/**",
  "{/etc/*,*.ts}",
  "{~/.ssh/*,*.ts}",
  "{..,nested}/*",
  ".{.,a}/*",
  "{.,a}{.,b}/*",
  "{.git,nested}/**",
  ".{git,github}/config",
  "{.git}/config",
  "{-..0}/*",
  "{unclosed",
  "unopened}",
  "[.][.]/*",
  ".[.]/*",
  "[.-.][.-.]/*",
  "[.]git/**",
  ".[g]it/**",
  ".[gG]it/**",
  ".[!G]it/**",
  ".[^G]it/**",
  ".[!A-Z]it/**",
  ".g[!I]t/**",
  ".g[i]t/**",
  "[^a]git/**",
  "[!a][!a]/*",
  "[/]etc/*",
  "[unclosed",
  "unclosed]",
  "\\.\\./outside/*",
  ".\\git/**",
  "\\/etc/*",
  "@(..|nested)/*",
  "+(.)/*",
  "@(.git|nested)/**",
  "!(foo)/**",
  "dir-link/*",
  "file-link.txt",
  "hardlink.txt",
  "space\u00A0link/*",
  ".*",
  "??/*",
];
for (const pattern of forbiddenPatterns) {
  await expectBlocked("find", { pattern });
  await expectBlocked("find", { path: ".", pattern });
  await expectBlocked("grep", { pattern: "secret", glob: pattern });
  await expectBlocked("grep", { path: ".", pattern: "secret", glob: pattern });
}
for (const glob of ["!/etc/*", "!../outside/*", "!.git/**", "![.][.]/*"]) {
  await expectBlocked("grep", { pattern: "secret", glob });
}
await expectBlocked("find", { pattern: 123 });
await expectBlocked("find", { pattern: null });
await expectBlocked("grep", { pattern: "secret", glob: 123 });
await expectBlocked("grep", { pattern: "secret", glob: null });
const deepSequentialBraces = "{a}".repeat(10000);
await expectBlocked("find", { pattern: deepSequentialBraces });
await expectBlocked("grep", { pattern: "secret", glob: deepSequentialBraces });

await expectAllowed("mcp__mergetray__read_context", {});
await expectBlocked("bash", { command: "ls" });

if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
"#;

    fn options(policy: &ExecutionPolicy, sandboxed_commands: bool) -> LaunchOptions<'_> {
        LaunchOptions {
            provider_thread_id: "c0ffee",
            model: None,
            reasoning_effort: None,
            approval_level: None,
            execution_policy: policy,
            sandboxed_commands,
        }
    }

    #[test]
    fn automatic_pi_gets_the_sandboxed_command_tool_only_with_a_sandbox() {
        let tools = |sandboxed| {
            let args = arguments(
                &options(&ExecutionPolicy::WorktreeOnly, sandboxed),
                Path::new("/extension.ts"),
                Path::new("/brief"),
                false,
            );
            let at = args.iter().position(|arg| arg == "--tools").unwrap();
            args[at + 1].clone()
        };
        assert_eq!(
            tools(true),
            "read,grep,find,ls,edit,write,mergetray_run,mcp__mergetray__*"
        );
        assert_eq!(
            tools(false),
            "read,grep,find,ls,edit,write,mcp__mergetray__*"
        );

        let prefix = ["/usr/bin/sandbox-exec".to_owned(), "-p".to_owned()];
        let mut env = Vec::new();
        configure_env(
            &mut env,
            &options(&ExecutionPolicy::WorktreeOnly, true),
            None,
            Some(&prefix),
        );
        let sandbox = env
            .iter()
            .find(|(name, _)| *name == "MERGETRAY_PI_SANDBOX")
            .map(|(_, value)| serde_json::from_str::<Value>(value).unwrap());
        assert_eq!(sandbox, Some(json!(prefix)));
        let mut env = Vec::new();
        configure_env(
            &mut env,
            &options(&ExecutionPolicy::Ordinary, false),
            None,
            None,
        );
        assert!(env.iter().all(|(name, _)| *name != "MERGETRAY_PI_SANDBOX"));
    }

    const SANDBOXED_RUN_HARNESS: &str = r#"
import { existsSync } from "node:fs";
import { registerHooks } from "node:module";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "@earendil-works/pi-ai") {
      return { url: "data:text/javascript,export const Type = { Object: () => ({}), String: () => ({}), Optional: () => ({}), Array: () => ({}), Number: () => ({}) };", shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});

const { default: mergetray } = await import(pathToFileURL(process.argv[2]).href);
const worktree = process.argv[3];
const tools = new Map();
let handler;
mergetray({
  registerMcpServer() {},
  registerTool(tool) { tools.set(tool.name, tool); },
  on(event, fn) { if (event === "tool_call") handler = fn; },
});
const ctx = { cwd: worktree, ui: { async confirm() { throw new Error("unexpected confirm"); } } };
const blocked = async (toolName) =>
  Boolean((await handler({ toolCallId: "tc", toolName, input: { command: "ls" } }, ctx))?.block);

const failures = [];
const run = tools.get("mergetray_run");
if (process.env.MERGETRAY_PI_SANDBOX) {
  if (!run) failures.push("mergetray_run isn't registered");
  // Otherwise Pi runs it alongside an edit in the same message.
  if (run?.executionMode !== "sequential") failures.push("mergetray_run runs alongside other tools");
  if (await blocked("mergetray_run")) failures.push("mergetray_run is blocked");
  if (!(await blocked("bash"))) failures.push("bash isn't blocked");
  const result = await run.execute("tc", { command: "pwd; echo out; echo err >&2; exit 3" }, undefined, undefined, ctx);
  const text = result.content.map((part) => part.text).join("");
  for (const expected of [worktree, "out", "err", "Exit code 3"]) {
    if (!text.includes(expected)) failures.push(`missing ${expected} in ${JSON.stringify(text)}`);
  }
  const quick = await run.execute("tc", { command: "sleep 5", timeout: 1 }, undefined, undefined, ctx);
  const timedOut = quick.content.map((part) => part.text).join("");
  if (!timedOut.includes("timed out")) failures.push(`no timeout in ${JSON.stringify(timedOut)}`);
  const timeoutArg = await run.execute("tc", { command: "echo \"$0\"", timeout: 9 }, undefined, undefined, ctx);
  if (!timeoutArg.content.map((part) => part.text).join("").startsWith("9\n")) {
    failures.push("the sandbox wasn't given the timeout");
  }
  // Something left in the background stops when its command ends.
  await run.execute("tc", { command: "(sleep 1; touch leftover) >/dev/null 2>&1 &" }, undefined, undefined, ctx);
  await new Promise((done) => setTimeout(done, 1500));
  if (existsSync(join(worktree, "leftover"))) failures.push("a background process outlived its command");
} else {
  if (run) failures.push("mergetray_run registered without a sandbox");
  if (!(await blocked("mergetray_run"))) failures.push("mergetray_run allowed without a sandbox");
}
if (failures.length > 0) {
  console.error(failures.join("\n"));
  process.exit(1);
}
"#;

    #[test]
    fn automatic_pi_runs_commands_through_the_sandbox_prefix() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        std::fs::create_dir_all(&worktree).unwrap();
        let worktree = worktree.canonicalize().unwrap();
        let extension_path = write_extension(root.path()).unwrap();
        let harness = root.path().join("check-sandboxed-run.mjs");
        std::fs::write(&harness, SANDBOXED_RUN_HARNESS).unwrap();
        let path_env = std::env::var("PATH").unwrap_or_default();
        let node = mergetray_tools::env::locate(None, "node", &path_env).unwrap();
        // A shell stands in for the sandbox: the extension appends the
        // timeout (`$1`) and the command (`$2`), which it runs as `$0` = the
        // timeout.
        for sandbox in [
            r#"["/bin/sh","-c","exec /bin/sh -c \"$2\" \"$1\"","run"]"#,
            "",
        ] {
            let output = mergetray_tools::process::Invocation::new(&node, &path_env)
                .args([
                    &harness.display().to_string(),
                    &extension_path.display().to_string(),
                    &worktree.display().to_string(),
                ])
                .env("MERGETRAY_PI_WORKTREE_ONLY", "1")
                .env("MERGETRAY_PI_ASK_COMMANDS", "")
                .env("MERGETRAY_PI_MCP_FILE", "")
                .env("MERGETRAY_PI_SANDBOX", sandbox)
                .output()
                .unwrap();
            assert!(
                output.success,
                "sandboxed run check ({sandbox:?}) failed:\nstdout: {}\nstderr: {}",
                output.stdout, output.stderr
            );
        }
    }

    #[test]
    fn automatic_pi_extension_confines_reads_and_searches_to_worktree() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(worktree.join("nested")).unwrap();
        std::fs::create_dir_all(worktree.join(".git")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let safe = worktree.join("safe.txt");
        std::fs::write(&safe, "ok").unwrap();
        let secret = outside.join("secret.txt");
        std::fs::write(&secret, "secret").unwrap();

        std::os::unix::fs::symlink(&secret, worktree.join("file-link.txt")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("dir-link")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("space link")).unwrap();
        std::fs::hard_link(&secret, worktree.join("hardlink.txt")).unwrap();

        let extension_path = write_extension(root.path()).unwrap();
        let harness = root.path().join("check-worktree-only-reads.mjs");
        std::fs::write(&harness, WORKTREE_ONLY_EXTENSION_HARNESS).unwrap();

        let path_env = std::env::var("PATH").unwrap_or_default();
        let node = mergetray_tools::env::locate(None, "node", &path_env).unwrap();
        let output = mergetray_tools::process::Invocation::new(&node, &path_env)
            .args([
                &harness.display().to_string(),
                &extension_path.display().to_string(),
                &worktree.display().to_string(),
                &secret.display().to_string(),
            ])
            .env("MERGETRAY_PI_WORKTREE_ONLY", "1")
            .env("MERGETRAY_PI_ASK_COMMANDS", "")
            .env("MERGETRAY_PI_MCP_FILE", "")
            .output()
            .unwrap();
        assert!(
            output.success,
            "worktree-only extension check failed:\nstdout: {}\nstderr: {}",
            output.stdout, output.stderr
        );
    }
}
