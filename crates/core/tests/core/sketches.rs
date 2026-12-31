//! Sketches belong to a repository, live in MergeTray's data folder, and are
//! copied into the one stream that has each open, out of git.
use super::*;
use mergetray_core::ids::SketchId;
use mergetray_core::sketches::{DraftKind, DraftOp, Sketch, SketchBoard};

/// A stream whose worktree is a Next.js App Router app, committed so the
/// worktree starts clean.
pub(super) fn next_app(h: &Harness, fixture: &CloneFixture, title: &str) -> (StreamId, PathBuf) {
    let stream = h.create(title, Some(fixture.repository), None);
    let ActionOutcome::EnvironmentReady { environment, .. } = h
        .dispatch(Action::EnsureEnvironment { stream_id: stream })
        .unwrap()
    else {
        panic!("expected environment");
    };
    let root = PathBuf::from(environment.path);
    if !root.join("package.json").exists() {
        std::fs::write(
            root.join("package.json"),
            "{ \"dependencies\": { \"next\": \"15.0.0\" }, \"devDependencies\": { \"tailwindcss\": \"^4.1.0\" } }\n",
        )
        .unwrap();
        std::fs::create_dir_all(root.join("src/app")).unwrap();
        std::fs::write(root.join("src/app/layout.tsx"), "export default 1;\n").unwrap();
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-qm", "app"]);
    }
    (stream, root)
}

pub(super) fn sketches_of(outcome: ActionOutcome) -> (Vec<Sketch>, Option<SketchId>) {
    match outcome {
        ActionOutcome::SketchesChanged {
            sketches,
            sketch_id,
            ..
        } => (sketches, sketch_id),
        other => panic!("unexpected outcome {other:?}"),
    }
}

pub(super) fn new_sketch(h: &Harness, stream: StreamId, name: &str) -> SketchId {
    let (_, id) = sketches_of(
        h.dispatch(Action::CreateSketch {
            stream_id: stream,
            name: name.to_owned(),
        })
        .unwrap(),
    );
    id.unwrap()
}

pub(super) fn edit_draft(
    h: &Harness,
    stream: StreamId,
    sketch: SketchId,
    ops: Vec<DraftOp>,
) -> Result<(SketchBoard, Vec<String>), CoreError> {
    match h.dispatch(Action::EditDraft {
        stream_id: stream,
        sketch_id: sketch,
        ops,
    })? {
        ActionOutcome::DraftEdited { board, created, .. } => Ok((*board, created)),
        other => panic!("unexpected outcome {other:?}"),
    }
}

pub(super) fn frame(name: &str, x: i32, y: i32) -> DraftOp {
    DraftOp::CreateDraft {
        kind: DraftKind::Frame,
        name: name.to_owned(),
        x,
        y,
        classes: vec!["w-[240px]".to_owned(), "h-[160px]".to_owned()],
        text: None,
    }
}

fn home(h: &Harness, fixture: &CloneFixture, sketch: SketchId) -> PathBuf {
    h.worktrees
        .path()
        .join("sketches")
        .join(fixture.repository.to_string())
        .join(sketch.to_string())
}

fn status(root: &Path) -> String {
    git_output(root, &["status", "--porcelain", "--untracked-files=all"])
}

#[test]
fn a_new_sketch_is_kept_in_the_data_folder_and_copied_into_the_stream_out_of_git() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let (sketches, id) = sketches_of(
        h.dispatch(Action::CreateSketch {
            stream_id: stream,
            name: "Pricing ideas".to_owned(),
        })
        .unwrap(),
    );
    let id = id.unwrap();
    let [sketch] = sketches.as_slice() else {
        panic!("expected one sketch, got {sketches:?}");
    };
    assert_eq!(sketch.name, "Pricing ideas");
    assert_eq!(sketch.key, "pricing-ideas");
    assert_eq!(sketch.made_in_stream_id, Some(stream));
    assert_eq!(sketch.open_in_stream_id, Some(stream));
    assert_eq!(sketch.made_in.as_deref(), Some("Pricing"));

    assert!(home(&h, &fixture, id).join("board.json").is_file());
    assert!(
        root.join(".mergetray/drafts/pricing-ideas/board.json")
            .is_file()
    );
    assert!(root.join(".mergetray/drafts/index.ts").is_file());
    let route = root.join("src/app/mergetray/drafts/[[...entry]]/page.tsx");
    let page = std::fs::read_to_string(&route).unwrap();
    assert!(page.contains("../../../../../.mergetray/drafts"), "{page}");
    assert!(page.contains("NODE_ENV"), "{page}");
    let css = std::fs::read_to_string(route.with_file_name("drafts.css")).unwrap();
    assert!(
        css.contains("@source \"../../../../../.mergetray/drafts\""),
        "{css}"
    );

    // Nothing shows in the diff, and .gitignore isn't touched.
    assert_eq!(status(&root), "");
    let exclude = git_output(
        &root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    let exclude = std::fs::read_to_string(Path::new(&exclude).join("info/exclude")).unwrap();
    assert!(exclude.contains("/.mergetray/drafts/"), "{exclude}");
    assert!(exclude.contains("/src/app/mergetray/drafts/"), "{exclude}");

    let board = h.core.sketch_board(stream, id).unwrap();
    assert_eq!(board.route, "/mergetray/drafts/pricing-ideas");
    assert!(board.renderable);
    assert!(board.drafts.is_empty());
}

#[test]
fn sketches_are_renamed_reordered_and_deleted() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let first = new_sketch(&h, stream, "Sketch 1");
    let second = new_sketch(&h, stream, "Sketch 1");
    let names = |sketches: &[Sketch]| {
        sketches
            .iter()
            .map(|sketch| (sketch.name.clone(), sketch.key.clone()))
            .collect::<Vec<_>>()
    };
    let (sketches, _) = sketches_of(
        h.dispatch(Action::RenameSketch {
            stream_id: stream,
            sketch_id: second,
            name: "Cards".to_owned(),
        })
        .unwrap(),
    );
    // The folder keeps the key it was made with.
    assert_eq!(
        names(&sketches),
        [
            ("Sketch 1".to_owned(), "sketch-1".to_owned()),
            ("Cards".to_owned(), "sketch-1-2".to_owned())
        ]
    );
    let (sketches, _) = sketches_of(
        h.dispatch(Action::ReorderSketches {
            stream_id: stream,
            sketch_ids: vec![second, first],
        })
        .unwrap(),
    );
    assert_eq!(sketches[0].id, second);
    assert!(
        h.dispatch(Action::RenameSketch {
            stream_id: stream,
            sketch_id: first,
            name: "  ".to_owned(),
        })
        .is_err()
    );
    let (sketches, _) = sketches_of(
        h.dispatch(Action::DeleteSketch {
            stream_id: stream,
            sketch_id: second,
        })
        .unwrap(),
    );
    assert_eq!(
        names(&sketches),
        [("Sketch 1".to_owned(), "sketch-1".to_owned())]
    );
    assert!(!home(&h, &fixture, second).exists());
    assert!(!root.join(".mergetray/drafts/sketch-1-2").exists());
    let index = std::fs::read_to_string(root.join(".mergetray/drafts/index.ts")).unwrap();
    assert!(!index.contains("sketch-1-2"), "{index}");

    let mut kinds: Vec<_> = h
        .detail(stream)
        .events
        .iter()
        .map(|event| event.payload.kind())
        .filter(|kind| kind.starts_with("sketch"))
        .collect();
    kinds.sort_unstable();
    assert_eq!(
        kinds,
        [
            "sketch_created",
            "sketch_created",
            "sketch_deleted",
            "sketch_renamed",
            "sketches_reordered"
        ]
    );
}

#[test]
fn opening_in_another_stream_saves_back_and_moves_the_copy() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (first, first_root) = next_app(&h, &fixture, "First");
    let (second, second_root) = next_app(&h, &fixture, "Second");
    let id = new_sketch(&h, first, "Ideas");
    let (_, created) = edit_draft(&h, first, id, vec![frame("Card", 0, 0)]).unwrap();
    // An agent in the first stream edits the draft as a file.
    let draft = first_root.join(format!(".mergetray/drafts/ideas/{}.draft.tsx", created[0]));
    let edited = std::fs::read_to_string(&draft)
        .unwrap()
        .replace("w-[240px]", "w-[300px]");
    std::fs::write(&draft, &edited).unwrap();

    // Listed in every stream of the repository, saying where it was made.
    let listed = h.core.sketches(second).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].made_in.as_deref(), Some("First"));
    assert_eq!(listed[0].open_in.as_deref(), Some("First"));

    let (sketches, _) = sketches_of(
        h.dispatch(Action::OpenSketch {
            stream_id: second,
            sketch_id: id,
        })
        .unwrap(),
    );
    assert_eq!(sketches[0].open_in_stream_id, Some(second));
    assert!(!first_root.join(".mergetray/drafts/ideas").exists());
    let moved = second_root.join(format!(".mergetray/drafts/ideas/{}.draft.tsx", created[0]));
    assert_eq!(std::fs::read_to_string(moved).unwrap(), edited);
    let index = std::fs::read_to_string(first_root.join(".mergetray/drafts/index.ts")).unwrap();
    assert!(!index.contains("ideas"), "{index}");
    assert_eq!(status(&second_root), "");
}

#[test]
fn opening_elsewhere_waits_while_an_agent_works_where_it_is() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (first, first_root) = next_app(&h, &fixture, "First");
    let (second, _second_root) = next_app(&h, &fixture, "Second");
    let id = new_sketch(&h, first, "Ideas");
    let (_session, _) = h.start_session(first, "hang").unwrap();
    let message = h
        .dispatch(Action::OpenSketch {
            stream_id: second,
            sketch_id: id,
        })
        .unwrap_err()
        .to_string();
    assert!(message.contains("agent"), "{message}");
    assert!(
        first_root
            .join(".mergetray/drafts/ideas/board.json")
            .exists()
    );
    assert_eq!(
        h.core.sketches(second).unwrap()[0].open_in_stream_id,
        Some(first)
    );
}

#[test]
fn sketch_files_are_never_written_through_a_symlink() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let outside = tempfile::tempdir().unwrap();
    let theirs = outside.path().join("theirs.txt");
    std::fs::write(&theirs, "keep me").unwrap();
    // A file in the sketch's folder that points out of the worktree.
    std::fs::create_dir_all(root.join(".mergetray/drafts/ideas")).unwrap();
    std::os::unix::fs::symlink(&theirs, root.join(".mergetray/drafts/ideas/board.json")).unwrap();
    let message = h
        .dispatch(Action::CreateSketch {
            stream_id: stream,
            name: "Ideas".to_owned(),
        })
        .unwrap_err()
        .to_string();
    assert!(message.contains("symlink"), "{message}");
    assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "keep me");
    // Or a folder on the way there.
    std::fs::remove_dir_all(root.join(".mergetray")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join(".mergetray")).unwrap();
    let message = h
        .dispatch(Action::CreateSketch {
            stream_id: stream,
            name: "Ideas".to_owned(),
        })
        .unwrap_err()
        .to_string();
    assert!(message.contains("symlink"), "{message}");
    assert!(!outside.path().join("drafts").exists());
    assert!(h.core.sketches(stream).unwrap().is_empty());
}

#[test]
fn save_back_picks_up_an_agents_edit() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let (_, created) = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    let name = format!("{}.draft.tsx", created[0]);
    let draft = root.join(".mergetray/drafts/ideas").join(&name);
    let edited = std::fs::read_to_string(&draft)
        .unwrap()
        .replace("h-[160px]", "h-[90px]");
    std::fs::write(&draft, &edited).unwrap();
    std::fs::write(root.join(".mergetray/drafts/ideas/notes.md"), "hi\n").unwrap();

    assert_eq!(h.core.save_sketches_back().unwrap(), 1);
    let saved = home(&h, &fixture, id);
    assert_eq!(std::fs::read_to_string(saved.join(&name)).unwrap(), edited);
    assert_eq!(
        std::fs::read_to_string(saved.join("notes.md")).unwrap(),
        "hi\n"
    );
    // Nothing new: nothing saved.
    assert_eq!(h.core.save_sketches_back().unwrap(), 0);
}

#[test]
fn a_sketch_that_cant_be_read_doesnt_hold_up_the_others_and_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let h = harness();
    let fixture = h.register_clone("site");
    let (stuck, stuck_root) = next_app(&h, &fixture, "Stuck");
    let _stuck_sketch = new_sketch(&h, stuck, "Stuck ideas");
    let unreadable = stuck_root.join(".mergetray/drafts/stuck-ideas/locked.md");
    std::fs::write(&unreadable, "no\n").unwrap();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    std::fs::write(root.join(".mergetray/drafts/ideas/notes.md"), "hi\n").unwrap();

    // The unreadable one is skipped, whichever comes first; the other is saved,
    // and the runner hears which one couldn't be.
    let saved = h.core.save_sketches_back();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644)).unwrap();
    let message = saved.unwrap_err().to_string();
    assert!(message.contains("“Stuck ideas”"), "{message}");
    assert_eq!(
        std::fs::read_to_string(home(&h, &fixture, id).join("notes.md")).unwrap(),
        "hi\n"
    );
}

#[test]
fn retiring_saves_sketches_first_and_a_failed_save_stops_it() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let (_, created) = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    let name = format!("{}.draft.tsx", created[0]);
    let draft = root.join(".mergetray/drafts/ideas").join(&name);
    let edited = std::fs::read_to_string(&draft)
        .unwrap()
        .replace("h-[160px]", "h-[90px]");
    std::fs::write(&draft, &edited).unwrap();

    // The data folder can't be written: retiring stops, saying why.
    let saved = home(&h, &fixture, id);
    std::fs::remove_dir_all(&saved).unwrap();
    std::fs::write(&saved, "in the way").unwrap();
    let refused = h.dispatch(Action::RetireEnvironment {
        stream_id: stream,
        force: false,
    });
    std::fs::remove_file(&saved).unwrap();
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("“Ideas”"), "{message}");
    assert!(root.exists());

    // The excluded files aren't uncommitted changes, so it retires.
    let _retired = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap();
    assert!(!root.exists());
    assert_eq!(std::fs::read_to_string(saved.join(&name)).unwrap(), edited);

    // Still there for another stream of the repository.
    let (other, other_root) = next_app(&h, &fixture, "Other");
    let _opened = h
        .dispatch(Action::OpenSketch {
            stream_id: other,
            sketch_id: id,
        })
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(other_root.join(".mergetray/drafts/ideas").join(&name)).unwrap(),
        edited
    );
}

#[test]
fn releasing_a_local_checkout_saves_its_sketches_first() {
    let h = harness();
    let fixture = h.register_clone("site");
    let ActionOutcome::StreamCreated { stream } = h
        .dispatch(Action::CreateStream {
            title: "Pricing".to_owned(),
            intent: String::new(),
            repository_id: Some(fixture.repository),
            parent_id: None,
            source: None,
            local_checkout: true,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .unwrap()
    else {
        panic!("expected a stream");
    };
    let (stream, root) = (stream.id, fixture.clone.clone());
    std::fs::write(
        root.join("package.json"),
        "{ \"dependencies\": { \"next\": \"15.0.0\" }, \"devDependencies\": { \"tailwindcss\": \"^4.1.0\" } }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src/app")).unwrap();
    std::fs::write(root.join("src/app/layout.tsx"), "export default 1;\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "app"]);
    let id = new_sketch(&h, stream, "Ideas");
    let (_, created) = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    let name = format!("{}.draft.tsx", created[0]);
    let draft = root.join(".mergetray/drafts/ideas").join(&name);
    let edited = std::fs::read_to_string(&draft)
        .unwrap()
        .replace("h-[160px]", "h-[90px]");
    std::fs::write(&draft, &edited).unwrap();

    // Its home can't be written: the checkout stays this stream's, saying why.
    let saved = home(&h, &fixture, id);
    std::fs::remove_dir_all(&saved).unwrap();
    std::fs::write(&saved, "in the way").unwrap();
    let refused = h.dispatch(Action::RetireEnvironment {
        stream_id: stream,
        force: false,
    });
    std::fs::remove_file(&saved).unwrap();
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("“Ideas”"), "{message}");
    assert!(
        h.detail(stream)
            .environment
            .is_some_and(|environment| environment.environment.state
                == mergetray_core::domain::EnvironmentState::Active)
    );

    // Released: the folder stays, and its sketch's latest files are home.
    let _released = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap();
    assert!(draft.exists());
    assert_eq!(std::fs::read_to_string(saved.join(&name)).unwrap(), edited);
}

#[test]
fn a_forced_retire_goes_ahead_without_saving() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let saved = home(&h, &fixture, id);
    std::fs::write(root.join(".mergetray/drafts/ideas/new.md"), "x\n").unwrap();
    std::fs::remove_dir_all(&saved).unwrap();
    std::fs::write(&saved, "in the way").unwrap();
    let _retired = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: true,
        })
        .unwrap();
    assert!(!root.exists());
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "in the way");
}

#[test]
fn only_a_person_changes_sketches() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, _root) = next_app(&h, &fixture, "Pricing");
    let refused = h.core.dispatch(
        Actor::Automation,
        Action::CreateSketch {
            stream_id: stream,
            name: "Ideas".to_owned(),
        },
    );
    assert!(refused.is_err());
    assert!(h.core.sketches(stream).unwrap().is_empty());
}

#[test]
fn a_next_app_without_tailwind_4_gets_no_route() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    std::fs::write(
        root.join("package.json"),
        "{ \"dependencies\": { \"next\": \"15.0.0\", \"tailwindcss\": \"^3.4.0\" } }\n",
    )
    .unwrap();
    git(&root, &["commit", "-qam", "tailwind 3"]);
    let id = new_sketch(&h, stream, "Ideas");
    assert!(!root.join("src/app/mergetray/drafts").exists());
    assert!(root.join(".mergetray/drafts/ideas/board.json").is_file());
    assert!(!h.core.sketch_board(stream, id).unwrap().renderable);
}

#[test]
fn deleting_a_sketch_never_deletes_through_a_symlinked_folder() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    // The drafts folder now points out of the worktree, at a folder with an `ideas` of its own.
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(outside.path().join("ideas")).unwrap();
    std::fs::write(outside.path().join("ideas/keep.txt"), "keep me").unwrap();
    std::fs::remove_dir_all(root.join(".mergetray/drafts")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join(".mergetray/drafts")).unwrap();
    let message = h
        .dispatch(Action::DeleteSketch {
            stream_id: stream,
            sketch_id: id,
        })
        .unwrap_err()
        .to_string();
    assert!(message.contains("symlink"), "{message}");
    assert_eq!(
        std::fs::read_to_string(outside.path().join("ideas/keep.txt")).unwrap(),
        "keep me"
    );
}

#[test]
fn save_back_never_reads_through_a_symlinked_folder() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let _made = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    let saved = home(&h, &fixture, id);
    assert!(saved.join("board.json").is_file());
    // The sketch's folder swapped for a link to an empty folder elsewhere.
    let outside = tempfile::tempdir().unwrap();
    std::fs::remove_dir_all(root.join(".mergetray/drafts/ideas")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join(".mergetray/drafts/ideas")).unwrap();
    // Not saved, and the runner hears why.
    let message = h.core.save_sketches_back().unwrap_err().to_string();
    assert!(message.contains("symlink"), "{message}");
    assert!(saved.join("board.json").is_file());
    // Retiring stops, saying why, rather than saving the empty folder home.
    let message = h
        .dispatch(Action::RetireEnvironment {
            stream_id: stream,
            force: false,
        })
        .unwrap_err()
        .to_string();
    assert!(message.contains("symlink"), "{message}");
    assert!(saved.join("board.json").is_file());
}

#[test]
fn save_back_lists_the_drafts_an_editor_added_or_took_out() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let (_, created) = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    let folder = root.join(".mergetray/drafts/ideas");
    let index = || std::fs::read_to_string(root.join(".mergetray/drafts/index.ts")).unwrap();
    let card = format!("./ideas/{}.draft\"", created[0]);
    assert!(index().contains(&card), "{}", index());
    // An editor takes the draft out and adds another, stamped, with its place on the board.
    let draft = std::fs::read_to_string(folder.join(format!("{}.draft.tsx", created[0])))
        .unwrap()
        .replace(&format!("\"{}\"", created[0]), "\"n90\"");
    std::fs::remove_file(folder.join(format!("{}.draft.tsx", created[0]))).unwrap();
    std::fs::write(folder.join("n90.draft.tsx"), draft).unwrap();
    let mut board: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(folder.join("board.json")).unwrap()).unwrap();
    board["drafts"] = serde_json::json!([{ "id": "n90", "x": 0, "y": 0 }]);
    std::fs::write(folder.join("board.json"), board.to_string()).unwrap();

    assert_eq!(h.core.save_sketches_back().unwrap(), 1);
    assert!(!index().contains(&card), "{}", index());
    assert!(index().contains("./ideas/n90.draft\""), "{}", index());
    // Home already matches: the list is still put right.
    std::fs::remove_file(root.join(".mergetray/drafts/index.ts")).unwrap();
    assert_eq!(h.core.save_sketches_back().unwrap(), 0);
    assert!(index().contains("./ideas/n90.draft\""), "{}", index());
}

#[test]
fn a_draft_an_editor_adds_without_a_place_is_still_listed_for_the_route() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let (_, created) = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    let folder = root.join(".mergetray/drafts/ideas");
    // Stamped, but board.json doesn't place it: the board the core reads puts it at 0, 0.
    let draft = std::fs::read_to_string(folder.join(format!("{}.draft.tsx", created[0])))
        .unwrap()
        .replace(&format!("\"{}\"", created[0]), "\"n91\"");
    std::fs::write(folder.join("n91.draft.tsx"), draft).unwrap();
    assert_eq!(h.core.save_sketches_back().unwrap(), 1);
    let board = h.core.sketch_board(stream, id).unwrap();
    assert!(board.drafts.iter().any(|draft| draft.id == "n91"));
    let index = std::fs::read_to_string(root.join(".mergetray/drafts/index.ts")).unwrap();
    assert!(index.contains("./ideas/n91.draft\""), "{index}");
    // And the route places what the index lists that the board doesn't.
    let route =
        std::fs::read_to_string(root.join("src/app/mergetray/drafts/[[...entry]]/page.tsx"))
            .unwrap();
    assert!(route.contains("x: 0, y: 0"), "{route}");
}

#[test]
fn a_sketch_whose_folder_is_gone_isnt_listed_as_open_and_opening_restores_it() {
    let h = harness();
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let id = new_sketch(&h, stream, "Ideas");
    let _made = edit_draft(&h, stream, id, vec![frame("Card", 0, 0)]).unwrap();
    // As when the worktree was retired and made again: tracked files back, the sketch's not.
    std::fs::remove_dir_all(root.join(".mergetray/drafts/ideas")).unwrap();
    assert_eq!(h.core.sketches(stream).unwrap()[0].open_in_stream_id, None);
    let _opened = h
        .dispatch(Action::OpenSketch {
            stream_id: stream,
            sketch_id: id,
        })
        .unwrap();
    assert!(root.join(".mergetray/drafts/ideas/board.json").is_file());
    assert_eq!(
        h.core.sketches(stream).unwrap()[0].open_in_stream_id,
        Some(stream)
    );
}
