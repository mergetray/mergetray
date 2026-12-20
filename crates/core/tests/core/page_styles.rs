//! Style changes made on the previewed page land in the stream's CSS files.
use super::*;
use mergetray_core::page_styles::{StyleChange, StyleEdit, StyleRule, WrittenStyles};

const SHEET: &str =
    ":root { --body: #aaa; }\n\n.tagline {\n  margin: 14px 0 0;\n  color: var(--body);\n}\n";

fn site(h: &Harness) -> (CloneFixture, StreamId, PathBuf) {
    let fixture = h.register_clone("site");
    let stream = h.create("Site", Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected environment");
    };
    let root = PathBuf::from(environment.path);
    std::fs::create_dir_all(root.join("apps/website")).unwrap();
    std::fs::write(root.join("apps/website/style.css"), SHEET).unwrap();
    (fixture, stream, root)
}

fn edit(
    h: &Harness,
    stream_id: StreamId,
    sheet: &str,
    changes: &[(&str, &str)],
    written: Option<WrittenStyles>,
) -> Result<StyleEdit, CoreError> {
    let action = Action::EditPageStyles {
        stream_id,
        rule: StyleRule {
            sheet: sheet.to_owned(),
            path: vec![".tagline".to_owned()],
            index: 0,
            zero: Vec::new(),
        },
        changes: changes
            .iter()
            .map(|&(property, value)| StyleChange {
                property: property.to_owned(),
                value: Some(value.to_owned()),
            })
            .collect(),
        written,
    };
    match h.dispatch(action)? {
        ActionOutcome::PageStylesEdited { edit, .. } => Ok(edit),
        other => panic!("unexpected outcome {other:?}"),
    }
}

#[test]
fn writes_changes_and_puts_the_original_back() {
    let h = harness();
    let (_fixture, stream, root) = site(&h);
    let file = root.join("apps/website/style.css");
    let first = edit(&h, stream, "/style.css", &[("color", "#3b1600")], None).unwrap();
    assert_eq!(
        (first.file.as_str(), first.line),
        ("apps/website/style.css", 3)
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        SHEET.replace("var(--body)", "#3b1600")
    );
    let second = edit(
        &h,
        stream,
        "/style.css?v=2",
        &[("color", "#3b1600"), ("margin-top", "20px")],
        Some(first.styles),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        SHEET
            .replace("var(--body)", "#3b1600")
            .replace("14px", "20px")
    );
    let _reset = edit(&h, stream, "/style.css", &[], Some(second.styles)).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), SHEET);
    let logged = h.core.action_log(1).unwrap();
    assert_eq!(logged.first().unwrap().kind, "edit_page_styles");
}

#[test]
fn keeps_what_someone_else_changed_in_the_rule() {
    let h = harness();
    let (_fixture, stream, root) = site(&h);
    let file = root.join("apps/website/style.css");
    let both = [("color", "red"), ("opacity", "0.5")];
    let first = edit(&h, stream, "/style.css", &both, None).unwrap();
    let theirs = |css: &str| css.replace("14px 0 0;", "99px 0 0; /* theirs */");
    std::fs::write(&file, theirs(&std::fs::read_to_string(&file).unwrap())).unwrap();
    let second = edit(
        &h,
        stream,
        "/style.css",
        &[("color", "blue")],
        Some(first.styles),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        theirs(SHEET).replace("var(--body)", "blue")
    );
    // Resetting leaves a value they changed after us, too.
    let now = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, now.replace("blue", "green")).unwrap();
    let _reset = edit(&h, stream, "/style.css", &[], Some(second.styles)).unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        theirs(SHEET).replace("var(--body)", "green")
    );
}

#[test]
fn only_writes_the_one_matching_css_file_of_the_worktree() {
    let h = harness();
    let (_fixture, stream, root) = site(&h);
    let color: &[(&str, &str)] = &[("color", "red")];
    let refused = |sheet: &str| {
        edit(&h, stream, sheet, color, None)
            .unwrap_err()
            .to_string()
    };
    assert!(refused("/other.css").contains("No other.css"));
    assert!(refused("").contains("Only plain CSS"));
    assert!(refused("/src/App.vue").contains("App.vue"));

    // Outside the worktree, by name or through a link.
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.css");
    std::fs::write(&secret, SHEET).unwrap();
    assert!(refused(secret.to_str().unwrap()).contains("isn't in this stream's worktree"));
    std::os::unix::fs::symlink(&secret, root.join("linked.css")).unwrap();
    assert!(refused("/linked.css").contains("No linked.css"));
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), SHEET);

    // Two files it could be, until the page says which.
    std::fs::create_dir_all(root.join("apps/docs")).unwrap();
    std::fs::write(root.join("apps/docs/style.css"), SHEET).unwrap();
    assert!(refused("/style.css").contains("more than one style.css"));
    let exact = root.canonicalize().unwrap().join("apps/docs/style.css");
    let edited = edit(&h, stream, exact.to_str().unwrap(), color, None).unwrap();
    assert_eq!(edited.file, "apps/docs/style.css");
    assert_eq!(
        std::fs::read_to_string(root.join("apps/website/style.css")).unwrap(),
        SHEET
    );
}

#[test]
fn automations_cannot_write_page_styles() {
    let h = harness();
    let (_fixture, stream, _root) = site(&h);
    let action = Action::EditPageStyles {
        stream_id: stream,
        rule: StyleRule {
            sheet: "/style.css".to_owned(),
            path: vec![".tagline".to_owned()],
            index: 0,
            zero: Vec::new(),
        },
        changes: Vec::new(),
        written: None,
    };
    assert!(h.core.dispatch(Actor::Automation, action).is_err());
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = git_command(root, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn everything_can_be_put_back_after_the_page_reloads() {
    let h = harness();
    let (_fixture, stream, root) = site(&h);
    let _output = git(&root, &["add", "."]);
    let _output = git(&root, &["commit", "-m", "Add the site"]);
    assert_eq!(h.core.page_style_edits(stream).unwrap(), []);

    // Each turn starts over from what's in the file, as a page that reloaded does.
    let sheet = "/style.css";
    let first = edit(&h, stream, sheet, &[("padding-top", "12px")], None).unwrap();
    let both = [("padding-top", "12px"), ("padding-bottom", "12px")];
    let _first = edit(&h, stream, sheet, &both, Some(first.styles)).unwrap();
    let second = edit(&h, stream, sheet, &[("color", "red")], None).unwrap();
    let more = [("color", "red"), ("opacity", "0.5")];
    let second = edit(&h, stream, sheet, &more, Some(second.styles)).unwrap();
    let _second = edit(&h, stream, sheet, &[], Some(second.styles)).unwrap();
    let edits = h.core.page_style_edits(stream).unwrap();
    let [kept] = edits.as_slice() else {
        panic!("expected one rule: {edits:?}");
    };
    let names: Vec<_> = kept
        .changes
        .iter()
        .map(|one| one.property.as_str())
        .collect();
    assert_eq!(names, ["padding-top", "padding-bottom"]);
    let third = [("padding-top", "3px")];
    let third = edit(&h, stream, sheet, &third, Some(kept.written.clone())).unwrap();
    let _reset = edit(&h, stream, sheet, &[], Some(third.styles)).unwrap();
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
    assert_eq!(h.core.page_style_edits(stream).unwrap(), []);
}

#[test]
fn putting_back_stops_at_the_last_commit() {
    let h = harness();
    let (_fixture, stream, root) = site(&h);
    let sheet = "/style.css";
    let first = edit(&h, stream, sheet, &[("color", "red")], None).unwrap();
    let _output = git(&root, &["add", "."]);
    let _output = git(&root, &["commit", "-m", "Make it red"]);
    assert_eq!(h.core.page_style_edits(stream).unwrap(), []);
    let more = [("color", "red"), ("opacity", "0.5")];
    let _second = edit(&h, stream, sheet, &more, Some(first.styles)).unwrap();
    let edits = h.core.page_style_edits(stream).unwrap();
    let written = edits.first().unwrap().written.clone();
    let _reset = edit(&h, stream, sheet, &[], Some(written)).unwrap();
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
}
