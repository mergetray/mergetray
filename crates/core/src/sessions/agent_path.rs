use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use serde_json::{Value, json};

use super::sandbox::shell_quote;

#[derive(Debug)]
pub(crate) struct AgentPath {
    pub(crate) value: String,
    bin: Option<tempfile::TempDir>,
}

impl AgentPath {
    pub(crate) fn new(root: &Path, path: &str) -> std::io::Result<Self> {
        let Some(pnpm) = crate::tools::env::find_executable(path, "pnpm") else {
            return Ok(Self {
                value: path.to_owned(),
                bin: None,
            });
        };
        // Even a filtered lint can install across every project below the
        // current directory. Check at execution time, after the shell's cd.
        let bin = crate::fs_security::private_tempdir()?;
        let wrapper = bin.path().join("pnpm");
        let script = format!(
            r#"#!/bin/sh
root={}
if [ . -ef "$root" ] || [ .. -ef "$root" ]; then
    echo "MergeTray blocked pnpm in a shared worktree folder. Change to the intended checkout first." >&2
    exit 1
fi
exec {} "$@"
"#,
            shell_quote(&root.to_string_lossy()),
            shell_quote(&pnpm.to_string_lossy())
        );
        fs::write(&wrapper, script)?;
        fs::set_permissions(wrapper, fs::Permissions::from_mode(0o700))?;
        Ok(Self {
            value: format!("{}:{path}", bin.path().display()),
            bin: Some(bin),
        })
    }

    pub(super) fn child_env(
        &self,
        session: &super::Session,
        environment: &crate::domain::Environment,
    ) -> Vec<(&'static str, String)> {
        crate::tools::env::child_env(&self.value, session.stream_id, &environment.branch)
    }

    // Claude restores a shell snapshot that can replace the inherited PATH.
    pub(super) fn claude_settings(&self) -> Option<Value> {
        let bin = shell_quote(&self.bin.as_ref()?.path().to_string_lossy());
        let export = shell_quote(&format!(r#"export PATH={bin}:"$PATH""#));
        let command = format!(
            r#"if [ -n "${{CLAUDE_ENV_FILE:-}}" ]; then printf '%s\n' {export} >> "$CLAUDE_ENV_FILE"; fi"#
        );
        let hook = json!({"type": "command", "command": command});
        Some(json!({"hooks": {"SessionStart": [{"hooks": [hook]}]}}))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use crate::tools::process::Invocation;

    #[test]
    fn pnpm_checks_the_shells_current_folder_after_cd() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("team's worktrees");
        let checkout = root.join("repo/one");
        fs::create_dir_all(checkout.join("packages/next")).unwrap();
        fs::create_dir_all(root.join("other/two")).unwrap();
        crate::test_support::write_executable(&dir.path().join("pnpm"), "#!/bin/sh\necho \"$@\"")
            .unwrap();
        let path = super::AgentPath::new(&root, dir.path().to_str().unwrap()).unwrap();
        let run = |cd: &str| {
            Invocation::new(Path::new("/bin/sh"), &path.value)
                .cwd(&checkout)
                .args(["-c", &format!("{cd} && pnpm --filter next lint")])
                .output()
                .unwrap()
        };
        for cd in ["cd ..", "cd ../.."] {
            let output = run(cd);
            assert!(!output.success);
            assert!(output.stderr.contains("MergeTray"));
        }
        for cd in ["cd packages/next && cd ../..", "cd ../../other/two"] {
            assert_eq!(run(cd).stdout, "--filter next lint\n");
        }
    }

    #[test]
    fn claude_hook_guards_missing_env_file() {
        let dir = tempfile::tempdir().unwrap();
        crate::test_support::write_executable(&dir.path().join("pnpm"), "#!/bin/sh\n").unwrap();
        let path = super::AgentPath::new(dir.path(), dir.path().to_str().unwrap()).unwrap();
        let settings = path.claude_settings().unwrap();
        let command = settings["hooks"]["SessionStart"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();

        let without_env = Invocation::new(Path::new("/bin/sh"), &path.value)
            .env_remove("CLAUDE_ENV_FILE")
            .args(["-c", command])
            .output()
            .unwrap();
        assert!(without_env.success, "stderr: {}", without_env.stderr);
        assert!(without_env.stderr.is_empty());

        let env_file = dir.path().join("claude.env");
        let with_env = Invocation::new(Path::new("/bin/sh"), &path.value)
            .env("CLAUDE_ENV_FILE", env_file.to_str().unwrap())
            .args(["-c", command])
            .output()
            .unwrap();
        assert!(with_env.success, "stderr: {}", with_env.stderr);
        assert!(
            fs::read_to_string(&env_file)
                .unwrap()
                .starts_with("export PATH=")
        );
    }
}
