use mergetray_core::sessions::{SessionProvider, SessionState};

use super::*;

#[test]
fn claude_file_references_include_untracked_files_and_use_the_stream_worktree() {
    let h = harness();
    let fixture = h.register_clone("file-completions");
    let stream = h.create("Files", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let environment = h.detail(stream).environment.unwrap().environment;
    let cwd = Path::new(&environment.path);
    std::fs::write(cwd.join(".gitignore"), "ignored.txt\n").unwrap();
    std::fs::write(cwd.join("local file.txt"), "local").unwrap();
    std::fs::write(cwd.join("ignored.txt"), "ignored").unwrap();
    let files = h
        .core
        .search_prompt_files(stream, SessionProvider::ClaudeCode, ".TXT")
        .unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].relative_path, "local file.txt");
    assert_eq!(Path::new(&files[0].path), cwd.join("local file.txt"));
    std::fs::rename(cwd, cwd.with_extension("moved")).unwrap();
    let error = h
        .core
        .search_prompt_files(stream, SessionProvider::ClaudeCode, "")
        .unwrap_err();
    assert!(error.to_string().contains("Working folder is missing"));
    std::fs::create_dir(cwd).unwrap();
    git(cwd, &["init", "-q"]);
    for provider in [
        SessionProvider::Codex,
        SessionProvider::ClaudeCode,
        SessionProvider::Pi,
    ] {
        let error = h.core.prompt_commands(stream, provider).unwrap_err();
        assert!(error.to_string().contains("Working folder"), "{error}");
        let error = h
            .core
            .search_prompt_files(stream, provider, "")
            .unwrap_err();
        assert!(error.to_string().contains("Working folder"), "{error}");
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "end-to-end test walks untrusted, Codex user-config trusted, explicit skip, and explicit trust states"
)]
fn codex_repository_trust_enforces_thread_config_and_skill_discovery() {
    use mergetray_core::sessions::ExecutionPolicy;

    let h = harness();
    let fixture = h.register_clone("codex-trust");
    let stream = h.create("Codex trust", Some(fixture.repository), None);

    // 1. Untrusted by default (agent_config_trusted == None, not in Codex user config).
    let view = h
        .core
        .list_repositories()
        .unwrap()
        .into_iter()
        .find(|view| view.repository.id == fixture.repository)
        .unwrap();
    assert_eq!(view.repository.agent_config_trusted, None);
    assert!(!view.codex_config_trusted);

    let untrusted_skills: Vec<_> = h
        .core
        .prompt_commands(stream, SessionProvider::Codex)
        .unwrap()
        .into_iter()
        .map(|cmd| cmd.name)
        .collect();
    assert!(
        untrusted_skills.iter().any(|name| name == "user-skill"),
        "{untrusted_skills:?}"
    );
    assert!(
        !untrusted_skills.iter().any(|name| name == "test-audit"),
        "untrusted Codex repo must not expose repo skills: {untrusted_skills:?}"
    );

    let (untrusted_session, _) = h.start_session(stream, "reply untrusted").unwrap();
    let env_path = h.detail(stream).environment.unwrap().environment.path;
    let untrusted_params = sessions::thread_start_params(&untrusted_session);
    assert_eq!(
        untrusted_params["config"]["projects"][&env_path]["trust_level"], "untrusted",
        "{untrusted_params}"
    );
    let _idle = h.wait_for_state(untrusted_session.id, SessionState::Idle);

    // 2. When Codex's own user config marks the repository trusted and MergeTray's choice is unset,
    // Codex treats it as trusted automatically without prompting.
    let codex_home = h.worktrees.path().join(".codex-home");
    std::fs::create_dir_all(&codex_home).unwrap();
    let clone_str = fixture.clone.to_str().unwrap();
    std::fs::write(
        codex_home.join("config.toml"),
        format!("[projects.\"{clone_str}\"]\ntrust_level = \"trusted\"\n"),
    )
    .unwrap();

    let view = h
        .core
        .list_repositories()
        .unwrap()
        .into_iter()
        .find(|view| view.repository.id == fixture.repository)
        .unwrap();
    assert_eq!(view.repository.agent_config_trusted, None);
    assert!(view.codex_config_trusted);

    let codex_trusted_skills: Vec<_> = h
        .core
        .prompt_commands(stream, SessionProvider::Codex)
        .unwrap()
        .into_iter()
        .map(|cmd| cmd.name)
        .collect();
    assert!(
        codex_trusted_skills.iter().any(|name| name == "test-audit"),
        "Codex user-config trust should allow repo skills: {codex_trusted_skills:?}"
    );

    let (auto_trusted_session, _) = h.start_session(stream, "reply codex-trusted").unwrap();
    let trusted_params = sessions::thread_start_params(&auto_trusted_session);
    assert_eq!(
        trusted_params["config"]["projects"][&env_path]["trust_level"], "trusted",
        "{trusted_params}"
    );
    let _idle = h.wait_for_state(auto_trusted_session.id, SessionState::Idle);

    // WorktreeOnly sessions stay untrusted even when Codex's user config trusts the repository.
    let ActionOutcome::SessionStarted {
        session: worktree_only,
        ..
    } = h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: ExecutionPolicy::WorktreeOnly,
            provider: SessionProvider::Codex,
            stream_id: stream,
            prompt: "reply auto".to_owned(),
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    else {
        panic!("expected WorktreeOnly session");
    };
    let worktree_only_params = sessions::thread_start_params(&worktree_only);
    assert_eq!(
        worktree_only_params["config"]["projects"][&env_path]["trust_level"], "untrusted",
        "{worktree_only_params}"
    );
    let _idle = h.wait_for_state(worktree_only.id, SessionState::Idle);

    // 3. Explicit "Skip project config" in MergeTray overrides Codex's own user config.
    let _skipped = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: false,
        })
        .unwrap();
    let skipped_skills: Vec<_> = h
        .core
        .prompt_commands(stream, SessionProvider::Codex)
        .unwrap()
        .into_iter()
        .map(|cmd| cmd.name)
        .collect();
    assert!(
        !skipped_skills.iter().any(|name| name == "test-audit"),
        "explicit Skip must hide repo skills even when Codex config trusts repo: {skipped_skills:?}"
    );
    let (skipped_session, _) = h.start_session(stream, "reply skipped").unwrap();
    let skipped_params = sessions::thread_start_params(&skipped_session);
    assert_eq!(
        skipped_params["config"]["projects"][&env_path]["trust_level"], "untrusted",
        "{skipped_params}"
    );
    let _idle = h.wait_for_state(skipped_session.id, SessionState::Idle);

    // 4. Explicit "Trust repository" in MergeTray trusts Codex even without Codex user config.
    std::fs::remove_file(codex_home.join("config.toml")).unwrap();
    let _trusted = h
        .dispatch(Action::SetRepositoryAgentConfigTrust {
            repository_id: fixture.repository,
            trusted: true,
        })
        .unwrap();
    let mergetray_trusted_skills: Vec<_> = h
        .core
        .prompt_commands(stream, SessionProvider::Codex)
        .unwrap()
        .into_iter()
        .map(|cmd| cmd.name)
        .collect();
    assert!(
        mergetray_trusted_skills
            .iter()
            .any(|name| name == "test-audit"),
        "{mergetray_trusted_skills:?}"
    );
    let (trusted_session, _) = h.start_session(stream, "reply trusted").unwrap();
    let mergetray_trusted_params = sessions::thread_start_params(&trusted_session);
    assert_eq!(
        mergetray_trusted_params["config"]["projects"][&env_path]["trust_level"], "trusted",
        "{mergetray_trusted_params}"
    );
    let _idle = h.wait_for_state(trusted_session.id, SessionState::Idle);
}

#[test]
fn prompt_commands_without_a_folder_use_private_tempdir_not_shared_tmp() {
    use std::os::unix::fs::PermissionsExt;

    let probe_dir = tempfile::tempdir().unwrap();
    let claude_log = probe_dir.path().join("claude.log");
    let pi_log = probe_dir.path().join("pi.log");
    let fake_claude = probe_dir.path().join("claude");
    let fake_pi = probe_dir.path().join("pi");
    std::fs::write(
        &fake_claude,
        format!(
            r#"#!/bin/sh
mode=$(stat -c '%a' "$PWD" 2>/dev/null || stat -f '%Lp' "$PWD")
printf 'CWD=%s MODE=%s ARGS=%s\n' "$PWD" "$mode" "$*" >> '{}'
printf '{{"type":"control_response","response":{{"subtype":"success","request_id":"mergetray-completions","response":{{"commands":[]}}}}}}\n'
"#,
            claude_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        &fake_pi,
        format!(
            r#"#!/bin/sh
mode=$(stat -c '%a' "$PWD" 2>/dev/null || stat -f '%Lp' "$PWD")
printf 'CWD=%s MODE=%s ARGS=%s\n' "$PWD" "$mode" "$*" >> '{}'
printf '{{"type":"response","id":"get_commands","success":true,"data":{{"commands":[]}}}}\n'
"#,
            pi_log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake_pi, std::fs::Permissions::from_mode(0o755)).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut deps = deps(
        Arc::new(FakeGitHub::default()),
        Arc::new(ManualClock::new(Timestamp::from_millis(0))),
        dir.path(),
    );
    deps.tools.claude = Some(fake_claude);
    deps.tools.pi = Some(fake_pi);
    let core = Core::open(&dir.path().join("mergetray.sqlite"), deps).unwrap();
    let ActionOutcome::StreamCreated { stream } = core
        .dispatch(
            Actor::Human,
            Action::CreateStream {
                title: "Idea".to_owned(),
                intent: String::new(),
                repository_id: None,
                parent_id: None,
                source: None,
                local_checkout: false,
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            },
        )
        .unwrap()
    else {
        panic!("expected StreamCreated");
    };

    let _claude_cmds = core
        .prompt_commands(stream.id, SessionProvider::ClaudeCode)
        .unwrap();
    let _pi_cmds = core
        .prompt_commands(stream.id, SessionProvider::Pi)
        .unwrap();
    core.shutdown();

    let shared_tmp = std::env::temp_dir().canonicalize().unwrap();
    for (label, path) in [("claude", &claude_log), ("pi", &pi_log)] {
        let record = std::fs::read_to_string(path).unwrap();
        let cwd = record
            .strip_prefix("CWD=")
            .and_then(|rest| rest.split(" MODE=").next())
            .unwrap();
        assert_ne!(
            Path::new(cwd),
            shared_tmp.as_path(),
            "{label} prompt_commands must not run in shared temp dir: {record}"
        );
        assert!(
            record.contains("MODE=700 "),
            "{label} prompt_commands cwd should be 0700: {record}"
        );
        assert!(
            !Path::new(cwd).exists(),
            "{label} scratch dir should be cleaned up after probe: {cwd}"
        );
    }
}
