//! Design tokens: what the checkout's own theme defines and where code
//! bypasses it, read with no agent, and an agent that adds the approved
//! tokens to the project's own system.

use mergetray_core::design_progress::{DesignState, DesignWorkKind};
use mergetray_core::design_tokens::{ApprovedToken, TokenCategory, TypeKind, UsageStatus};
use mergetray_core::sessions::{ApprovalLevel, SessionProvider, SessionState};

use super::*;

const THEME: &str = "@import \"tailwindcss\";\n@theme {\n  --color-brand: #0ea5e9;\n}\n:root {\n  --background: #ffffff;\n}\n.dark {\n  --background: #0a0a0a;\n}\n";

/// A stream whose checkout has a Tailwind v4 theme and a page with a
/// hard-coded colour, and the clone it's from, kept for the test's length.
fn themed_stream(h: &Harness) -> (StreamId, CloneFixture) {
    let fixture = h.register_clone("widgets");
    std::fs::write(
        fixture.seed.join("package.json"),
        r#"{"dependencies":{"next":"16","react":"19"},"devDependencies":{"tailwindcss":"4"}}"#,
    )
    .unwrap();
    std::fs::create_dir_all(fixture.seed.join("src/app")).unwrap();
    std::fs::write(fixture.seed.join("src/app/globals.css"), THEME).unwrap();
    std::fs::write(
        fixture.seed.join("src/app/page.tsx"),
        "export default function Page() { return <p className=\"bg-brand text-[#333333]\">Hi</p> }\n",
    )
    .unwrap();
    git(&fixture.seed, &["add", "."]);
    let _sha = commit(&fixture.seed, "Add a theme");
    git(&fixture.seed, &["push", "-q", "origin", "main"]);
    let stream = h.create("Design", Some(fixture.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap();
    (stream, fixture)
}

fn approved() -> Vec<ApprovedToken> {
    vec![
        ApprovedToken {
            name: "foreground".to_owned(),
            category: TokenCategory::Colour,
            kind: None,
            light: "#333333".to_owned(),
            dark: Some("oklch(0.79 0 0)".to_owned()),
        },
        ApprovedToken {
            name: "card".to_owned(),
            category: TokenCategory::Radius,
            kind: None,
            light: "6px".to_owned(),
            dark: None,
        },
        ApprovedToken {
            name: "body".to_owned(),
            category: TokenCategory::Typography,
            kind: Some(TypeKind::Size),
            light: "15px".to_owned(),
            dark: None,
        },
    ]
}

fn add(stream_id: StreamId, tokens: Vec<ApprovedToken>) -> Action {
    Action::AddDesignTokens {
        stream_id,
        provider: Some(SessionProvider::Codex),
        tokens,
    }
}

#[test]
fn a_stream_reads_its_design_tokens_from_the_checkout_without_an_agent() {
    let h = harness();
    let (stream, _fixture) = themed_stream(&h);
    let found = h.core.design_tokens(stream).unwrap().unwrap();
    assert!(found.tailwind);
    let brand = found
        .tokens
        .iter()
        .find(|token| token.name == "--color-brand")
        .unwrap();
    assert_eq!(brand.light.as_deref(), Some("#0ea5e9"));
    assert_eq!(brand.count, 1);
    let background = found
        .tokens
        .iter()
        .find(|token| token.name == "--background")
        .unwrap();
    assert_eq!(background.dark.as_deref(), Some("#0a0a0a"));
    let grey = found
        .usages
        .iter()
        .find(|usage| usage.id == "colour:#333333")
        .unwrap();
    assert_eq!(grey.status, UsageStatus::HardCoded);
    assert_eq!(grey.places[0].file, "src/app/page.tsx");
    assert!(!found.analysis.categories.is_empty());
    // Reading them changes nothing and starts nothing.
    let log = h.core.action_log(30).unwrap();
    assert!(
        log.iter()
            .all(|entry| entry.kind != "start_session" && entry.kind != "design_tokens"),
        "{log:?}"
    );

    let loose = h.create("Loose", None, None);
    assert!(h.core.design_tokens(loose).unwrap().is_none());
}

#[test]
fn adding_tokens_starts_an_agent_that_writes_them_into_the_projects_own_theme() {
    let h = harness();
    let (stream, _fixture) = themed_stream(&h);
    let ActionOutcome::SessionStarted { session, .. } =
        h.dispatch(add(stream, approved())).unwrap()
    else {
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
        "src/app/globals.css",
        "Tailwind v4",
        "`@theme`",
        "--color-foreground",
        "#333333",
        "oklch(0.79 0 0)",
        "--radius-card",
        "6px",
        "--text-body",
        "15px",
        "Don't change any usages",
        "light and dark",
        "type check and lint",
        "Don't commit",
    ] {
        assert!(prompt.contains(asked), "{asked} isn't in: {prompt}");
    }
    // Colours come first.
    let colour = prompt.find("--color-foreground").unwrap();
    let radius = prompt.find("--radius-card").unwrap();
    assert!(colour < radius, "{prompt}");

    let log = h.core.action_log(10).unwrap();
    let entry = log
        .iter()
        .find(|entry| entry.kind == "add_design_tokens")
        .unwrap();
    assert_eq!(entry.actor, ActorKind::Human);
    assert_eq!(entry.status, ActionStatus::Succeeded);
    // The log has exactly what was approved.
    assert!(
        entry.arguments.to_string().contains("foreground"),
        "{:?}",
        entry.arguments
    );

    // Its progress shows on the token pages, and no server restarts for it.
    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.kind, DesignWorkKind::Tokens);
    assert_eq!(progress.session_id, session.id);
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let progress = h.core.design_progress(stream).unwrap().unwrap();
    assert_eq!(progress.state, DesignState::Done);
}

#[test]
fn a_bad_proposal_is_refused_before_any_agent_starts() {
    let h = harness();
    let (stream, _fixture) = themed_stream(&h);
    let mut twice = approved();
    twice.push(ApprovedToken {
        name: "foreground".to_owned(),
        category: TokenCategory::Colour,
        kind: None,
        light: "#000000".to_owned(),
        dark: None,
    });
    let mut unnamed = approved();
    unnamed[0].name = " ".to_owned();
    let mut empty = approved();
    empty[1].light = String::new();
    let mut odd = approved();
    odd[0].name = "Fore ground".to_owned();
    let mut sneaky = approved();
    sneaky[0].light = "#333;\n} body { display: none".to_owned();
    let mut untyped = approved();
    untyped[2].kind = None;
    // Names the project or Tailwind already has: writing them would change
    // what every usage of them looks like.
    let mut theirs = approved();
    theirs[0].name = "brand".to_owned();
    let mut behind = approved();
    behind[0].name = "background".to_owned();
    let mut tailwinds = approved();
    tailwinds[0].name = "neutral-500".to_owned();
    let mut rounded = approved();
    rounded[1].name = "md".to_owned();
    for (tokens, said) in [
        (Vec::new(), "No tokens"),
        (twice, "foreground"),
        (unnamed, "name"),
        (empty, "value"),
        (odd, "Fore ground"),
        (sneaky, "value"),
        (untyped, "kind"),
        (theirs, "brand is already a token"),
        (behind, "background is already a token"),
        (tailwinds, "neutral-500 is already a token"),
        (rounded, "md is already a token"),
    ] {
        let error = h.dispatch(add(stream, tokens)).unwrap_err();
        assert!(error.to_string().contains(said), "{said}: {error}");
    }
    let log = h.core.action_log(30).unwrap();
    assert!(log.iter().all(|entry| entry.kind != "start_session"));
    assert!(
        log.iter()
            .any(|entry| entry.kind == "add_design_tokens" && entry.status == ActionStatus::Failed),
        "{log:?}"
    );
    assert!(h.core.design_progress(stream).unwrap().is_none());
}

#[test]
fn only_a_person_adds_design_tokens() {
    let h = harness();
    let (stream, _fixture) = themed_stream(&h);
    assert!(
        h.core
            .dispatch(Actor::Automation, add(stream, approved()))
            .is_err()
    );
    let (session, _) = h.start_session(stream, "reply ready").unwrap();
    assert!(
        h.core
            .dispatch(
                Actor::Agent {
                    session_id: session.id
                },
                add(stream, approved())
            )
            .is_err()
    );
}

#[test]
fn adding_tokens_needs_a_repository() {
    let h = harness();
    let stream = h.create("Loose", None, None);
    let error = h.dispatch(add(stream, approved())).unwrap_err();
    assert!(error.to_string().contains("repository"), "{error}");
}
