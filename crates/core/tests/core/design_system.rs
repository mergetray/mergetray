//! Detecting a repository's design system: an agent finds the components it
//! already has and describes them in `.mergetray/`, for the Design canvas.

use mergetray_core::design_progress::{DesignState, DesignWorkKind};
use mergetray_core::sessions::{ApprovalLevel, SessionProvider, SessionState};
use mergetray_core::settings::AgentPreference;

use super::*;

fn detect(stream_id: StreamId) -> Action {
    Action::DetectDesignSystem {
        stream_id,
        provider: Some(SessionProvider::Codex),
        packages: Vec::new(),
    }
}

#[test]
fn detecting_the_design_system_starts_an_agent_that_describes_the_repos_own_components() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    // A person's Full Access default isn't for a session they didn't word themselves.
    let _pref = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Codex,
                level: Some(ApprovalLevel::CodexFullAccess),
            },
        })
        .unwrap();

    let ActionOutcome::SessionStarted { session, .. } = h.dispatch(detect(stream)).unwrap() else {
        panic!("expected a session");
    };
    assert_eq!(session.stream_id, stream);
    assert_eq!(session.approval_level, Some(ApprovalLevel::CodexAuto));
    let prompt = sessions::first_turn_params(&session)["input"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    for asked in [
        "widgets",
        "components it already has",
        ".mergetray/library.ts",
        ".design.tsx",
        "/mergetray/library.json",
        "/mergetray/<component>/<example>",
        "data-mergetray-layers",
        "restart_preview",
        "Don't start a dev server of your own",
        "one component at a time",
        "`props` search parameter",
        // The example shows the component alone, outside the app's layout,
        // without editing the app's own files.
        "without changing any of the app's existing files",
        "pages/mergetray/[[...entry]].tsx",
        "app/layout.tsx",
        "nextjs-portal",
        "min-h-screen",
        // Apps whose routing could still bring the layout back.
        "reaches this page rather than one of the app's own routes",
        "only a `pages` folder",
    ] {
        assert!(prompt.contains(asked), "{asked} isn't in: {prompt}");
    }
    assert!(
        !prompt.contains("src/app/mergetray/[[...entry]]/page.tsx`, showing"),
        "the example page is no longer an App Router page: {prompt}"
    );
    let records = h.core.action_log(10).unwrap();
    assert!(
        records
            .iter()
            .any(|entry| entry.kind == "detect_design_system"
                && entry.actor == ActorKind::Human
                && entry.status == ActionStatus::Succeeded),
        "{records:?}"
    );
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
}

#[test]
fn a_stream_without_a_repository_has_no_design_system_to_detect() {
    let h = harness();
    let stream = h.create("Loose", None, None);
    let error = h.dispatch(detect(stream)).unwrap_err();
    assert!(error.to_string().contains("repository"), "{error}");
    let records = h.core.action_log(10).unwrap();
    assert!(
        records
            .iter()
            .any(|entry| entry.kind == "detect_design_system"
                && entry.status == ActionStatus::Failed),
        "{records:?}"
    );
}

#[test]
fn only_a_person_detects_the_design_system() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    assert!(h.core.dispatch(Actor::Automation, detect(stream)).is_err());
    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    assert!(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: session.id
                },
                detect(stream)
            )
            .is_err()
    );
}

#[test]
fn creating_a_design_system_starts_an_agent_with_a_starter_set_for_the_stack() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    std::fs::write(
        fixture.seed.join("package.json"),
        r#"{"dependencies":{"next":"16","react":"19"}}"#,
    )
    .unwrap();
    git(&fixture.seed, &["add", "package.json"]);
    let _sha = commit(&fixture.seed, "Add package.json");
    git(&fixture.seed, &["push", "-q", "origin", "main"]);
    let stream = h.create("Design", Some(fixture.repository), None);
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::CreateDesignSystem {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    let prompt = sessions::first_turn_params(&session)["input"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    for asked in [
        "Create a starter design system",
        "Next.js",
        "existing UI components",
        "stop without adding starter components",
        "Button",
        ".mergetray/library.ts",
        "restart_preview",
    ] {
        assert!(prompt.contains(asked), "{asked} isn't in: {prompt}");
    }
    assert_eq!(session.approval_level, Some(ApprovalLevel::CodexAuto));
    assert!(
        h.core
            .dispatch(
                Actor::Automation,
                Action::CreateDesignSystem {
                    stream_id: stream,
                    provider: None
                }
            )
            .is_err()
    );
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
}

#[test]
fn detecting_the_design_system_scopes_the_prompt_to_chosen_workspace_packages() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::DetectDesignSystem {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
            packages: vec!["packages/components".to_owned(), "apps/next".to_owned()],
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    let prompt = sessions::first_turn_params(&session)["input"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(prompt.contains("`packages/components`"), "{prompt}");
    assert!(prompt.contains("`apps/next`"), "{prompt}");
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
}

#[test]
fn a_stream_says_what_its_checkout_has_for_the_design_system_before_any_agent() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    std::fs::write(
        fixture.seed.join("package.json"),
        r#"{"dependencies":{"next":"16","react":"19"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(fixture.seed.join("src/components/ui")).unwrap();
    std::fs::write(
        fixture.seed.join("src/components/ui/button.tsx"),
        "export function Button() {}",
    )
    .unwrap();
    git(&fixture.seed, &["add", "."]);
    let _sha = commit(&fixture.seed, "Add a button");
    git(&fixture.seed, &["push", "-q", "origin", "main"]);
    let stream = h.create("Design", Some(fixture.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();
    let found = h.core.design_sniff(stream).unwrap().unwrap();
    assert_eq!(found.stack.as_deref(), Some("Next.js"));
    assert_eq!(found.count, 1);
    assert_eq!(found.names, ["Button"]);
    // No session started to find out.
    assert!(
        h.core
            .action_log(20)
            .unwrap()
            .iter()
            .all(|entry| entry.kind != "start_session")
    );
}

const DESIGN_FILE: &str = "export const meta = {\n  component: \"Button\",\n  file: \"src/components/ui/button.tsx\",\n  props: {},\n};\n\nexport const Default = () => <Button>Launch</Button>;\n";

#[test]
fn the_design_system_session_reports_its_progress_and_the_components_that_landed() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    assert_eq!(h.core.design_progress(stream).unwrap(), None);

    let ActionOutcome::SessionStarted { session, .. } = h.dispatch(detect(stream)).unwrap() else {
        panic!("expected a session");
    };
    let path = PathBuf::from(h.environment(stream).path);
    let ui = path.join("src/components/ui");
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("button.design.tsx"), DESIGN_FILE).unwrap();
    // Half written: not there yet.
    std::fs::write(ui.join("card.design.tsx"), DESIGN_FILE.get(..60).unwrap()).unwrap();

    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.session_id, session.id);
    assert_eq!(progress.kind, DesignWorkKind::Describe);
    let names: Vec<&str> = progress
        .landed
        .iter()
        .map(|each| each.name.as_str())
        .collect();
    assert_eq!(names, ["Button"]);
    assert_eq!(progress.landed[0].folder, "ui");
    assert_eq!(progress.landed[0].examples[0].slug, "default");

    // Done: the server's restart is still to come, then it's done.
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.state, DesignState::Restarting);
    assert!(progress.line.is_some(), "{progress:?}");
    let _pass = h.core.run_workflows();
    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.state, DesignState::Done);
    assert_eq!(progress.error, None);
    // Reading progress changes nothing.
    assert!(
        h.core
            .action_log(30)
            .unwrap()
            .iter()
            .all(|entry| entry.kind != "design_progress")
    );
}

#[test]
fn a_failed_design_system_session_reports_why() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    let ActionOutcome::SessionStarted { session, .. } = h
        .dispatch(Action::CreateDesignSystem {
            stream_id: stream,
            provider: Some(SessionProvider::Codex),
        })
        .unwrap()
    else {
        panic!("expected a session");
    };
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let _sent = h
        .dispatch(Action::SendFollowUp {
            approval_level: None,
            session_id: session.id,
            text: "fail".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap();
    let _failed = h.wait_for_state(session.id, SessionState::Failed);
    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.kind, DesignWorkKind::Create);
    assert_eq!(progress.state, DesignState::Failed);
    assert!(
        progress
            .error
            .as_deref()
            .is_some_and(|error| !error.is_empty()),
        "{progress:?}"
    );
}

#[test]
fn a_page_says_which_file_it_comes_from_and_whether_the_stream_changed_it() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    std::fs::write(
        fixture.seed.join("package.json"),
        r#"{"dependencies":{"next":"16","react":"19"}}"#,
    )
    .unwrap();
    for page in ["src/app/page.tsx", "src/app/pricing/page.tsx"] {
        let file = fixture.seed.join(page);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "export default function Page() { return null }\n").unwrap();
    }
    git(&fixture.seed, &["add", "."]);
    let _sha = commit(&fixture.seed, "Add pages");
    git(&fixture.seed, &["push", "-q", "origin", "main"]);
    let stream = h.create("Design", Some(fixture.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();

    let home = h.core.page_source(stream, "/").unwrap().unwrap();
    assert_eq!(home.file, "src/app/page.tsx");
    assert!(!home.changed);

    // Changed in the stream, or new in it: Code can show it.
    let path = PathBuf::from(h.environment(stream).path);
    std::fs::write(
        path.join("src/app/pricing/page.tsx"),
        "export default function Pricing() { return null }\n",
    )
    .unwrap();
    let pricing = h
        .core
        .page_source(stream, "/pricing?plan=team")
        .unwrap()
        .unwrap();
    assert_eq!(pricing.file, "src/app/pricing/page.tsx");
    assert!(pricing.changed);
    std::fs::create_dir_all(path.join("src/app/team")).unwrap();
    std::fs::write(
        path.join("src/app/team/page.tsx"),
        "export default function Team() {}\n",
    )
    .unwrap();
    assert!(
        h.core
            .page_source(stream, "/team")
            .unwrap()
            .unwrap()
            .changed
    );

    assert_eq!(h.core.page_source(stream, "/missing").unwrap(), None);
    // Reading it changes nothing.
    assert!(
        h.core
            .action_log(30)
            .unwrap()
            .iter()
            .all(|entry| entry.kind != "page_source")
    );
}

#[test]
fn a_page_untracked_with_its_content_unchanged_is_unchanged_as_in_codes_branch_view() {
    use mergetray_core::stream_code::CodeScope;

    let h = harness();
    let fixture = h.register_clone("widgets");
    std::fs::write(
        fixture.seed.join("package.json"),
        r#"{"dependencies":{"next":"16","react":"19"}}"#,
    )
    .unwrap();
    let page = fixture.seed.join("src/app/page.tsx");
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, "export default function Page() { return null }\n").unwrap();
    git(&fixture.seed, &["add", "."]);
    let _sha = commit(&fixture.seed, "Add a page");
    git(&fixture.seed, &["push", "-q", "origin", "main"]);
    let stream = h.create("Design", Some(fixture.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();
    let path = PathBuf::from(h.environment(stream).path);
    let shown = |h: &Harness| {
        h.core
            .stream_code(stream, CodeScope::Branch)
            .unwrap()
            .unwrap()
            .files
            .iter()
            .any(|file| file.path == "src/app/page.tsx")
    };

    // Removed from the index but left on disk as it was: the Branch view
    // shows nothing for it, so neither does the page.
    git(&path, &["rm", "-q", "--cached", "src/app/page.tsx"]);
    assert!(!shown(&h));
    assert!(!h.core.page_source(stream, "/").unwrap().unwrap().changed);

    // Its content changes too: now both show it.
    std::fs::write(
        path.join("src/app/page.tsx"),
        "export default function Home() { return null }\n",
    )
    .unwrap();
    assert!(shown(&h));
    assert!(h.core.page_source(stream, "/").unwrap().unwrap().changed);
}

#[test]
fn a_page_in_a_repo_that_isnt_next_has_no_source() {
    let h = harness();
    let fixture = h.register_clone("widgets");
    let stream = h.create("Design", Some(fixture.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();
    assert_eq!(h.core.page_source(stream, "/").unwrap(), None);
}
