//! Observation policy v1 targets Codex 0.159.2 or later and explicitly reviewed HTTP MCP
//! readers. Server annotations are a trust declaration, not remote enforcement.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;

pub use mergetray_types::sessions::{ExecutionPolicy, ObservationTool};

use super::SessionProvider;
use crate::codex::{REQUEST_TIMEOUT, rpc::RpcConnection};
use crate::error::CoreError;

pub(crate) fn validate(
    policy: &ExecutionPolicy,
    provider: SessionProvider,
) -> Result<(), CoreError> {
    // NOTE: Antigravity is allowed in `WorktreeOnly` (automatic) steps only
    // in repositories with config trust (`Antigravity::check_launch`).
    // It runs with `--dangerously-skip-permissions` when
    // `allow_automatic_full_access` is enabled (the default) or Full access
    // is configured on the step, and in ACP `auto` mode otherwise. MergeTray
    // enforces no worktree boundary for it. Revisit hardening this once
    // `agy acp` exposes verifiable MCP server identities and sandbox controls
    // (such as `--sandbox`).
    if let ExecutionPolicy::Observation { tools } = policy {
        if provider != SessionProvider::Codex {
            return Err(CoreError::invalid(
                "Observation permissions support Codex only.",
            ));
        }
        for (index, tool) in tools.iter().enumerate() {
            if matches!(tool.server.as_str(), "mergetray" | "codex_apps")
                || tool.server.is_empty()
                || !tool
                    .server
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                || tool.http_origin.is_empty()
                || tool.name.is_empty()
                || tool.descriptor.get("name").and_then(Value::as_str) != Some(&tool.name)
                || !read_only(&tool.descriptor)
                || tools
                    .iter()
                    .take(index)
                    .any(|prior| prior.server == tool.server && prior.name == tool.name)
            {
                return Err(CoreError::invalid(
                    "Select distinct supported read tools from the Codex catalog.",
                ));
            }
        }
    }
    Ok(())
}

/// Whether a session can run commands (build, test, format, lint), and if
/// not, why. Decided from the session's policy, so the interface can say so
/// before anyone sends it work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SessionCommands {
    Available,
    Unavailable { reason: String },
}

/// Automatic Claude Code and Pi steps run their commands in MergeTray's
/// sandbox (`sandbox.rs`): neither agent has one MergeTray can enforce.
pub(crate) fn sandboxes_commands(policy: &ExecutionPolicy, provider: SessionProvider) -> bool {
    *policy == ExecutionPolicy::WorktreeOnly
        && matches!(provider, SessionProvider::ClaudeCode | SessionProvider::Pi)
}

/// What `policy` lets `provider` run, given whether this computer has the
/// command sandbox.
pub fn commands(
    policy: &ExecutionPolicy,
    provider: SessionProvider,
    sandbox: bool,
) -> SessionCommands {
    match policy {
        ExecutionPolicy::Observation { .. } => SessionCommands::Unavailable {
            reason: "Observation sessions are read-only: they check, and never run commands or edit files.".to_owned(),
        },
        _ if sandboxes_commands(policy, provider) && !sandbox => SessionCommands::Unavailable {
            reason: format!(
                "Automatic {} steps can't run commands on this computer: MergeTray confines them with macOS sandbox-exec, which isn't available here.",
                provider.name()
            ),
        },
        ExecutionPolicy::Ordinary | ExecutionPolicy::WorktreeOnly => SessionCommands::Available,
    }
}

pub fn description(policy: &ExecutionPolicy, provider: SessionProvider) -> String {
    match policy {
        ExecutionPolicy::Ordinary => crate::workflows::RUN_PERMISSIONS.to_owned(),
        ExecutionPolicy::WorktreeOnly if provider == SessionProvider::Antigravity => "Automatic: runs in a trusted repository with Full access (`--dangerously-skip-permissions`) when Allow Full access in automatic steps is enabled (the default) or configured on the step, and in Antigravity Auto mode otherwise. MergeTray can't limit its commands to the worktree.".to_owned(),
        ExecutionPolicy::WorktreeOnly => "Automatic: guarded worktree edits, commands that write only in the worktree with no network, and MergeTray tools. Requests for more access are declined.".to_owned(),
        ExecutionPolicy::Observation { tools } => format!(
            "Observation: read-only filesystem, no escalation or MergeTray writes; selected HTTP MCP readers: {}. Server behavior and authentication are not guaranteed.",
            tools
                .iter()
                .map(|t| format!("{}/{}", t.server, t.name))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn read_only(tool: &Value) -> bool {
    tool.pointer("/annotations/readOnlyHint")
        .and_then(Value::as_bool)
        == Some(true)
        && tool
            .pointer("/annotations/destructiveHint")
            .and_then(Value::as_bool)
            != Some(true)
}

fn supported(rpc: &RpcConnection) -> Result<(), CoreError> {
    if !rpc.supports_observation()? {
        return Err(CoreError::invalid(
            "Observation permissions require Codex 0.159.2 or later.",
        ));
    }
    Ok(())
}

/// What a worktree-only session keeps from the tools `tool_free_config`
/// turns off. Their commands and edits run inside the sandbox.
const SANDBOXED_FEATURES: [&str; 3] = ["shell_tool", "unified_exec", "apply_patch_freeform"];

/// Newer tools that can act outside the sandbox. The version isn't pinned:
/// the sandbox and tools Codex reports are checked before every turn.
const UNSANDBOXED_FEATURES: [&str; 3] = [
    "browser_use_full_cdp_access",
    "in_app_browser",
    "in_app_local_automation",
];

pub(super) const AUTOMATIC_APPROVAL_DENIED: &str = "Automatic steps can't ask for more access.";

fn has_disallowed_path_prefix(path: &std::path::Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    let trimmed = bytes
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .and_then(|start| bytes.get(start..))
        .unwrap_or(&[]);
    trimmed.starts_with(b"~")
        || trimmed
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"file://"))
}

/// Claude's explicitly prompted file tools may write only ordinary worktree paths.
pub(super) fn worktree_write(worktree: &std::path::Path, path: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    use std::path::Component;

    if path.as_os_str().is_empty() || has_disallowed_path_prefix(path) {
        return false;
    }
    let Ok(mut target) = worktree.canonicalize() else {
        return false;
    };
    let relative = if path.is_absolute() {
        let Ok(relative) = path
            .strip_prefix(worktree)
            .or_else(|_| path.strip_prefix(&target))
        else {
            return false;
        };
        relative
    } else {
        path
    };
    !relative.as_os_str().is_empty()
        && relative.components().all(|part| {
            let Component::Normal(name) = part else {
                return false;
            };
            if name.eq_ignore_ascii_case(".git") {
                return false;
            }
            target.push(name);
            match target.symlink_metadata() {
                Ok(info) => info.is_dir() || (info.is_file() && info.nlink() == 1),
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            }
        })
}

/// Automatic (`WorktreeOnly`) read/search tools may inspect only symlink-free
/// paths inside the worktree, never `.git` metadata or links escaping it.
/// Directory search tools (`Glob`, `Grep`) may target the worktree root itself
/// (`allow_root = true`); file reads (`Read`) require a path below the root.
pub(super) fn worktree_read(
    worktree: &std::path::Path,
    path: &std::path::Path,
    allow_root: bool,
) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    use std::path::Component;

    if path.as_os_str().is_empty() || has_disallowed_path_prefix(path) {
        return false;
    }
    let Ok(mut target) = worktree.canonicalize() else {
        return false;
    };
    let normalized;
    let relative = if path.is_absolute() {
        normalized = crate::fs_security::normalize_system_prefix(path);
        let Ok(relative) = path
            .strip_prefix(worktree)
            .or_else(|_| path.strip_prefix(&target))
            .or_else(|_| normalized.strip_prefix(&target))
        else {
            return false;
        };
        relative
    } else {
        path
    };
    let mut has_normal = false;
    for part in relative.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => {
                if name.eq_ignore_ascii_case(".git") {
                    return false;
                }
                has_normal = true;
                target.push(name);
                let ok = match target.symlink_metadata() {
                    Ok(info) => info.is_dir() || (info.is_file() && info.nlink() == 1),
                    Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                };
                if !ok {
                    return false;
                }
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    has_normal || allow_root
}

/// The brief an agent launches with. A session whose commands run in
/// MergeTray's sandbox learns where its limits are, so a check that fails on
/// them is reported rather than worked around.
pub(crate) fn brief_for_policy(brief: &str, _policy: &ExecutionPolicy, sandboxed: bool) -> String {
    if sandboxed {
        format!("{brief}\n\n{SANDBOX_BRIEF}")
    } else {
        brief.to_owned()
    }
}

pub(crate) const SANDBOX_BRIEF: &str = "Your commands run in MergeTray's sandbox. They can write only inside this worktree (not `.git`) and `$TMPDIR`, can't use the network, can read only this project, the system, and installed toolchains, and don't get environment variables that look like secrets. Run the repository's checks (build, tests, formatter, linter) after your last edit, before you finish. Run each one as its own command, without piping it or adding `|| true`, so MergeTray can see whether it passed. If one needs the network or files outside the worktree, say so instead of working around it.";

/// Turns off tools that can act outside the sandbox on newer Codex builds.
pub(crate) fn disable_unsandboxed_features(config: &mut serde_json::Map<String, Value>) {
    for feature in UNSANDBOXED_FEATURES {
        let _previous = config.insert(format!("features.{feature}"), json!(false));
    }
}

/// Replaces any inherited `mergetray` server entry with MergeTray's own
/// control server, clearing any disabled override added by `tool_free_config`.
pub(crate) fn install_mergetray_server(
    config: &mut serde_json::Map<String, Value>,
    mut server: Value,
    approve_tools: bool,
) {
    let _removed = config.remove("mcp_servers.mergetray.enabled");
    if let Value::Object(object) = &mut server {
        let _previous = object.insert("enabled".to_owned(), json!(true));
        if approve_tools {
            let _previous =
                object.insert("default_tools_approval_mode".to_owned(), json!("approve"));
        }
    }
    let _previous = config.insert("mcp_servers.mergetray".to_owned(), server);
}

fn configure_worktree_only(rpc: &RpcConnection, settings: &mut Value) -> Result<(), CoreError> {
    let mut config = tool_free_config(&effective_config(rpc, None)?)?;
    for feature in SANDBOXED_FEATURES {
        let _removed = config.remove(&format!("features.{feature}"));
    }
    disable_unsandboxed_features(&mut config);
    let _previous = config.insert(
        "sandbox_workspace_write.network_access".to_owned(),
        json!(false),
    );
    let _previous = config.insert(
        "sandbox_workspace_write.writable_roots".to_owned(),
        json!([]),
    );
    settings["sandbox"] = json!("workspace-write");
    settings["approvalPolicy"] = json!("never");
    settings["approvalsReviewer"] = json!("user");
    settings["config"] = Value::Object(config);
    Ok(())
}

/// Anything but MergeTray's own tools could act outside the sandbox.
fn check_worktree_only_tools(servers: &[Value]) -> Result<(), CoreError> {
    for server in servers {
        let name = crate::codex::required_str(server, "/name")?;
        let empty = server
            .get("tools")
            .and_then(Value::as_object)
            .is_some_and(serde_json::Map::is_empty);
        if name != "mergetray" && !empty {
            return Err(CoreError::invalid(format!(
                "The automatic step didn't start: its agent could use tools from {name}."
            )));
        }
    }
    Ok(())
}

pub(crate) fn configure(
    rpc: &RpcConnection,
    settings: &mut Value,
    policy: &ExecutionPolicy,
) -> Result<(), CoreError> {
    if matches!(policy, ExecutionPolicy::WorktreeOnly) {
        return configure_worktree_only(rpc, settings);
    }
    supported(rpc)?;
    validate(policy, SessionProvider::Codex)?;
    let ExecutionPolicy::Observation { tools } = policy else {
        return Ok(());
    };
    let inherited = effective_config(rpc, None)?;
    let mut config = tool_free_config(&inherited)?;
    let servers = inherited.get("mcp_servers").and_then(Value::as_object);
    for tool in tools {
        let server = servers
            .and_then(|servers| servers.get(&tool.server))
            .ok_or_else(|| {
                CoreError::invalid(format!(
                    "Observation reader {} is no longer configured.",
                    tool.server
                ))
            })?;
        if server.get("url").and_then(Value::as_str).is_none() || server.get("command").is_some() {
            return Err(CoreError::invalid(
                "Observation readers must be existing HTTP MCP servers; stdio and plugin servers are unsupported.",
            ));
        }
        let _previous = config.insert(format!("mcp_servers.{}.enabled", tool.server), json!(true));
        let names: Vec<_> = tools
            .iter()
            .filter(|t| t.server == tool.server)
            .map(|t| &t.name)
            .collect();
        let _previous = config.insert(
            format!("mcp_servers.{}.enabled_tools", tool.server),
            json!(names),
        );
    }
    settings["sandbox"] = json!("read-only");
    settings["approvalPolicy"] = json!("never");
    settings["approvalsReviewer"] = json!("user");
    settings["config"] = Value::Object(config);
    if let Some(Value::String(brief)) = settings.get_mut("developerInstructions") {
        brief.push_str("\n\nThis is an observation check. Report missing authentication or data access as failed or inconclusive. Tool availability and a completed turn do not prove deployment identity, evidence coverage or health.");
    }
    Ok(())
}

/// Codex's effective configuration for an optional working directory, as `config/read` reports it.
/// Passing `None` reads only user/system/managed layers without any project-layer config.
pub(crate) fn effective_config(
    rpc: &RpcConnection,
    cwd: Option<&str>,
) -> Result<serde_json::Map<String, Value>, CoreError> {
    let params = match cwd {
        Some(cwd) => json!({ "cwd": cwd, "includeLayers": false }),
        None => json!({ "includeLayers": false }),
    };
    let effective = rpc.request("config/read", &params, REQUEST_TIMEOUT)?;
    effective
        .get("config")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| CoreError::invalid("Codex did not return its effective configuration."))
}

/// Per-thread isolation for readers and automatic summaries. The observation
/// policy retains its separate version and catalog admission checks.
pub(crate) fn tool_free_config(
    inherited: &serde_json::Map<String, Value>,
) -> Result<serde_json::Map<String, Value>, CoreError> {
    let mut config = serde_json::Map::new();
    // These surfaces can execute outside the filesystem sandbox or acquire new
    // capabilities. Keep the list tied to the reviewed provider version.
    for feature in [
        "shell_tool",
        "unified_exec",
        "apply_patch_freeform",
        "js_repl",
        "code_mode",
        "code_mode_host",
        "computer_use",
        "browser_use",
        "browser_use_external",
        "apps",
        "connectors",
        "plugins",
        "remote_plugin",
        "multi_agent",
        "multi_agent_v2",
        "hooks",
        "plugin_hooks",
        "memories",
        "memory_tool",
        "image_generation",
        "imagegenext",
        "request_permissions_tool",
        "skill_mcp_dependency_install",
        "skill_env_var_dependency_prompt",
        "tool_suggest",
        "search_tool",
        "standalone_web_search",
        "workspace_dependencies",
    ] {
        let _previous = config.insert(format!("features.{feature}"), json!(false));
    }
    let _previous = config.insert("web_search".to_owned(), json!("disabled"));
    let _previous = config.insert("apps._default.enabled".to_owned(), json!(false));
    let servers = inherited.get("mcp_servers").and_then(Value::as_object);
    if let Some(servers) = servers {
        for name in servers.keys() {
            if !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                return Err(CoreError::invalid(
                    "MergeTray cannot disable an inherited MCP server with an unsupported configuration name.",
                ));
            }
            let _previous = config.insert(format!("mcp_servers.{name}.enabled"), json!(false));
        }
    }
    Ok(config)
}

pub(crate) fn verify_settings(response: &Value, policy: &ExecutionPolicy) -> Result<(), CoreError> {
    if policy.is_ordinary() {
        return Ok(());
    }
    if matches!(policy, ExecutionPolicy::WorktreeOnly) {
        let applied = |path: &str, value: Value| response.pointer(path) == Some(&value);
        if applied("/approvalPolicy", json!("never"))
            && applied("/sandbox/type", json!("workspaceWrite"))
            && applied("/sandbox/networkAccess", json!(false))
            && applied("/sandbox/writableRoots", json!([]))
        {
            return Ok(());
        }
        return Err(CoreError::invalid(
            "The automatic step didn't start: Codex didn't apply its limits.",
        ));
    }
    if response.get("approvalPolicy") != Some(&json!("never"))
        || response.get("sandbox") != Some(&json!({ "type": "readOnly", "networkAccess": false }))
    {
        return Err(CoreError::invalid(
            "Codex did not apply the observation filesystem and approval policy.",
        ));
    }
    Ok(())
}

/// Always use the exact launched thread, full inventory, and every page. Missing
/// access is distinct from an unsafe or changed catalog. Neither permits a turn.
pub(crate) fn verify_inventory(
    rpc: &RpcConnection,
    thread_id: &str,
    policy: &ExecutionPolicy,
) -> Result<(), CoreError> {
    if matches!(policy, ExecutionPolicy::WorktreeOnly) {
        return check_worktree_only_tools(&inventory(rpc, Some(thread_id))?);
    }
    supported(rpc)?;
    let ExecutionPolicy::Observation { tools } = policy else {
        return Ok(());
    };
    let servers = inventory(rpc, Some(thread_id))?;
    let mut seen = Vec::new();
    for server in &servers {
        let name = crate::codex::required_str(server, "/name")?;
        let catalog = server
            .get("tools")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                CoreError::invalid("Unsafe observation catalog: missing tool inventory.")
            })?;
        let inactive = server
            .get("runtimeStatus")
            .is_some_and(|status| status.is_null() || status == "disabled");
        if !tools.iter().any(|t| t.server == name) && (!catalog.is_empty() || !inactive) {
            return Err(CoreError::invalid(format!(
                "Unsafe observation catalog: unselected server {name}."
            )));
        }
        if server
            .get("resources")
            .and_then(Value::as_array)
            .is_none_or(|r| !r.is_empty())
            || server
                .get("resourceTemplates")
                .and_then(Value::as_array)
                .is_none_or(|r| !r.is_empty())
        {
            return Err(CoreError::invalid(
                "Unsafe observation catalog: MCP resources are unsupported.",
            ));
        }
        for (key, descriptor) in catalog {
            let selected = tools.iter().find(|t| t.server == name && t.name == *key);
            if !selected.is_some_and(|t| {
                t.descriptor == *descriptor
                    && read_only(descriptor)
                    && server.get("httpOrigin").and_then(Value::as_str) == Some(&t.http_origin)
                    && server.get("pluginId").is_some_and(Value::is_null)
            }) {
                return Err(CoreError::invalid(format!(
                    "Unsafe observation catalog: unexpected or changed tool {name}/{key}."
                )));
            }
            seen.push((name.clone(), key.clone()));
        }
    }
    for tool in tools {
        if !seen.contains(&(tool.server.clone(), tool.name.clone())) {
            return Err(CoreError::invalid(format!(
                "Observation access unavailable: {}/{} was not discovered. Check the existing connection and authentication.",
                tool.server, tool.name
            )));
        }
    }
    Ok(())
}

fn inventory(rpc: &RpcConnection, thread_id: Option<&str>) -> Result<Vec<Value>, CoreError> {
    let mut cursor: Option<String> = None;
    let mut cursors = std::collections::HashSet::new();
    let mut servers = Vec::new();
    loop {
        let page = rpc.request(
            "mcpServerStatus/list",
            &json!({ "threadId": thread_id, "cursor": cursor, "detail": "full" }),
            REQUEST_TIMEOUT,
        )?;
        let data = page.get("data").and_then(Value::as_array).ok_or_else(|| {
            CoreError::invalid("Codex does not support the full observation inventory.")
        })?;
        servers.extend(data.iter().cloned());
        match page.get("nextCursor") {
            Some(Value::Null) => return Ok(servers),
            Some(Value::String(next)) if cursors.insert(next.clone()) => {
                cursor = Some(next.clone());
            }
            _ => {
                return Err(CoreError::invalid(
                    "Codex returned an invalid observation inventory cursor.",
                ));
            }
        }
    }
}

impl crate::Core {
    /// Selection inventory is advisory; launch always checks the thread catalog.
    /// Catalog presence never establishes authenticated access to underlying data.
    pub fn observation_tools(&self) -> Result<Vec<ObservationTool>, CoreError> {
        let rpc = self.codex.connection()?;
        supported(&rpc)?;
        let effective = rpc.request(
            "config/read",
            &json!({ "includeLayers": false }),
            REQUEST_TIMEOUT,
        )?;
        let configured = effective
            .pointer("/config/mcp_servers")
            .and_then(Value::as_object);
        let mut tools = Vec::new();
        for server in inventory(&rpc, None)? {
            if server.get("pluginId") != Some(&Value::Null) {
                continue;
            }
            let Some(origin) = server.get("httpOrigin").and_then(Value::as_str) else {
                continue;
            };
            let name = crate::codex::required_str(&server, "/name")?;
            if matches!(name.as_str(), "mergetray" | "codex_apps")
                || !configured.and_then(|c| c.get(&name)).is_some_and(|s| {
                    s.get("url").and_then(Value::as_str).is_some() && s.get("command").is_none()
                })
            {
                continue;
            }
            if let Some(catalog) = server.get("tools").and_then(Value::as_object) {
                for (key, descriptor) in catalog {
                    if read_only(descriptor) {
                        tools.push(ObservationTool {
                            server: name.clone(),
                            name: key.clone(),
                            http_origin: origin.to_owned(),
                            descriptor: descriptor.clone(),
                        });
                    }
                }
            }
        }
        Ok(tools)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_that_edit_code_can_run_commands() {
        for provider in [
            SessionProvider::Codex,
            SessionProvider::ClaudeCode,
            SessionProvider::Pi,
            SessionProvider::Antigravity,
        ] {
            for sandbox in [true, false] {
                assert_eq!(
                    commands(&ExecutionPolicy::Ordinary, provider, sandbox),
                    SessionCommands::Available,
                    "{provider:?}"
                );
            }
            assert_eq!(
                commands(&ExecutionPolicy::WorktreeOnly, provider, true),
                SessionCommands::Available,
                "{provider:?}"
            );
        }
        // Codex and Antigravity don't need MergeTray's sandbox.
        for provider in [SessionProvider::Codex, SessionProvider::Antigravity] {
            assert!(!sandboxes_commands(
                &ExecutionPolicy::WorktreeOnly,
                provider
            ));
            assert_eq!(
                commands(&ExecutionPolicy::WorktreeOnly, provider, false),
                SessionCommands::Available
            );
        }
        for provider in [SessionProvider::ClaudeCode, SessionProvider::Pi] {
            assert!(sandboxes_commands(&ExecutionPolicy::WorktreeOnly, provider));
            assert!(!sandboxes_commands(&ExecutionPolicy::Ordinary, provider));
        }
    }

    #[test]
    fn sessions_say_when_they_cannot_run_commands() {
        for provider in [SessionProvider::ClaudeCode, SessionProvider::Pi] {
            let SessionCommands::Unavailable { reason } =
                commands(&ExecutionPolicy::WorktreeOnly, provider, false)
            else {
                panic!("{provider:?} ran commands without a sandbox");
            };
            assert!(reason.contains(provider.name()), "{reason}");
        }
        // Observation is read-only on purpose: it checks, it never edits.
        let observation = ExecutionPolicy::Observation { tools: Vec::new() };
        let SessionCommands::Unavailable { reason } =
            commands(&observation, SessionProvider::Codex, true)
        else {
            panic!("observation ran commands");
        };
        assert!(reason.contains("read-only"), "{reason}");
    }

    #[test]
    fn automatic_writes_cannot_follow_links_or_touch_git_metadata() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        std::fs::create_dir(&worktree).unwrap();
        let outside = root.path().join("outside");
        std::fs::write(&outside, "outside").unwrap();
        std::os::unix::fs::symlink(root.path(), worktree.join("link")).unwrap();
        std::fs::hard_link(&outside, worktree.join("hardlink")).unwrap();
        assert!(worktree_write(
            &worktree,
            std::path::Path::new("src/new.txt")
        ));
        for path in [".Git/config", "link/outside", "hardlink", "../outside"] {
            assert!(
                !worktree_write(&worktree, std::path::Path::new(path)),
                "{path}"
            );
        }
        assert!(!worktree_write(&worktree, &outside));
    }

    #[test]
    fn automatic_reads_stay_inside_worktree_without_following_links_or_git_metadata() {
        let root = tempfile::tempdir().unwrap();
        let worktree = root.path().join("worktree");
        let nested = worktree.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        let inside = nested.join("lib.rs");
        std::fs::write(&inside, "pub fn ok() {}").unwrap();
        let outside = root.path().join("outside.txt");
        std::fs::write(&outside, "secret").unwrap();
        std::os::unix::fs::symlink(root.path(), worktree.join("link-dir")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("link-file")).unwrap();
        std::fs::hard_link(&outside, worktree.join("hardlink")).unwrap();

        assert!(worktree_read(
            &worktree,
            std::path::Path::new("src/lib.rs"),
            false
        ));
        assert!(worktree_read(
            &worktree,
            std::path::Path::new("./src/lib.rs"),
            false
        ));
        assert!(worktree_read(&worktree, &inside, false));
        assert!(!worktree_read(&worktree, std::path::Path::new("."), false));
        assert!(worktree_read(&worktree, std::path::Path::new("."), true));
        assert!(worktree_read(&worktree, &worktree, true));
        assert!(!worktree_read(&worktree, std::path::Path::new(""), true));

        for blocked in [
            ".git/config",
            ".GIT/HEAD",
            "link-dir/outside.txt",
            "link-file",
            "hardlink",
            "../outside.txt",
            "~",
            "~/.ssh",
            "~/Library/Application Support/com.mergetray.app/mergetray.sqlite",
            "~root/.ssh/id_rsa",
            " ~/secret",
            "file:///etc/passwd",
            "FILE:///etc/passwd",
        ] {
            assert!(
                !worktree_read(&worktree, std::path::Path::new(blocked), true),
                "{blocked}"
            );
            assert!(
                !worktree_write(&worktree, std::path::Path::new(blocked)),
                "{blocked}"
            );
        }
        assert!(!worktree_read(&worktree, &outside, true));
    }

    fn applied() -> Value {
        json!({
            "approvalPolicy": "never",
            "sandbox": {
                "type": "workspaceWrite", "writableRoots": [], "networkAccess": false,
                "excludeTmpdirEnvVar": false, "excludeSlashTmp": false,
            },
        })
    }

    #[test]
    fn worktree_only_settings_must_be_exactly_what_codex_applied() {
        let policy = ExecutionPolicy::WorktreeOnly;
        assert!(verify_settings(&applied(), &policy).is_ok());
        for (path, value) in [
            ("/approvalPolicy", json!("on-request")),
            ("/approvalPolicy", Value::Null),
            ("/sandbox/networkAccess", json!(true)),
            ("/sandbox/networkAccess", Value::Null),
            ("/sandbox/type", json!("dangerFullAccess")),
            ("/sandbox/type", json!("externalSandbox")),
            // Such as the Git folder, where an agent could add a hook.
            ("/sandbox/writableRoots", json!(["/clone/.git"])),
            ("/sandbox", Value::Null),
        ] {
            let mut response = applied();
            *response.pointer_mut(path).unwrap() = value.clone();
            assert!(
                verify_settings(&response, &policy).is_err(),
                "{path} = {value}"
            );
        }
    }

    #[test]
    fn worktree_only_sessions_get_no_tools_but_mergetrays() {
        let server = |name: &str, tools: Value| json!({ "name": name, "tools": tools });
        let tool = json!({ "create_pull_request": {} });
        assert!(check_worktree_only_tools(&[server("mergetray", tool.clone())]).is_ok());
        assert!(check_worktree_only_tools(&[server("github", json!({}))]).is_ok());
        assert!(check_worktree_only_tools(&[server("github", tool)]).is_err());
        assert!(check_worktree_only_tools(&[json!({ "name": "github" })]).is_err());
        assert!(check_worktree_only_tools(&[json!({ "tools": {} })]).is_err());
    }

    #[test]
    fn install_mergetray_server_replaces_an_inherited_mergetray_entry_without_enabling_others() {
        let inherited: serde_json::Map<String, Value> = serde_json::from_value(json!({
            "mcp_servers": {
                "reader": { "url": "https://reader.example/mcp" },
                "mergetray": { "url": "https://user-mergetray.example/mcp" }
            }
        }))
        .unwrap();
        let mut config = tool_free_config(&inherited).unwrap();
        disable_unsandboxed_features(&mut config);
        assert_eq!(
            config.get("mcp_servers.mergetray.enabled"),
            Some(&json!(false))
        );
        install_mergetray_server(
            &mut config,
            json!({ "command": "mergetray", "args": ["mcp"] }),
            true,
        );

        assert_eq!(
            config.get("mcp_servers.reader.enabled"),
            Some(&json!(false))
        );
        assert!(config.get("mcp_servers.mergetray.enabled").is_none());
        assert_eq!(config["mcp_servers.mergetray"]["enabled"], json!(true));
        assert_eq!(
            config["mcp_servers.mergetray"]["default_tools_approval_mode"],
            json!("approve")
        );
        assert_eq!(
            config.get("features.browser_use_full_cdp_access"),
            Some(&json!(false))
        );
    }
}
