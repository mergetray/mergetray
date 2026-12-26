//! Discarding a new stream nobody has put anything in: it's deleted outright.

use super::*;

fn discard(h: &Harness, stream_id: StreamId) -> Result<ActionOutcome, CoreError> {
    h.dispatch(Action::DiscardStream { stream_id })
}

fn refusal(h: &Harness, stream_id: StreamId) -> String {
    ApiError::from(discard(h, stream_id).unwrap_err()).message
}

#[test]
fn an_untouched_stream_is_deleted_and_the_log_keeps_its_actions() {
    let h = harness();
    let kept = h.create("Kept", None, None);
    let stream = h.create("Untitled stream", None, None);
    // Naming it is still untouched.
    let _edited = h
        .dispatch(Action::EditStream {
            stream_id: stream,
            title: Some("Second thoughts".to_owned()),
            intent: None,
        })
        .unwrap();

    let outcome = discard(&h, stream).unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::StreamDiscarded { stream_id: stream }
    );

    let listed: Vec<StreamId> = h
        .core
        .list_streams()
        .unwrap()
        .into_iter()
        .map(|summary| summary.stream.id)
        .collect();
    assert_eq!(listed, vec![kept]);
    let error = ApiError::from(h.core.stream_detail(stream).unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::NotFound);
    let log = h.core.action_log(3).unwrap();
    assert_eq!(log[0].kind, "discard_stream");
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[2].kind, "create_stream");
}

#[test]
fn a_stream_with_anything_in_it_is_archived_instead() {
    let h = harness();

    let written = h.create("Written", None, None);
    let _edited = h
        .dispatch(Action::EditStream {
            stream_id: written,
            title: None,
            intent: Some("## Problem\n\nIt breaks.".to_owned()),
        })
        .unwrap();
    assert!(refusal(&h, written).contains("Archive it instead"));

    let parent = h.create("Parent", None, None);
    let _child = h.create("Child", None, Some(parent));
    assert!(refusal(&h, parent).contains("Archive it instead"));

    let fixture = h.register_clone("widgets");
    let worked = h.create("Worked on", Some(fixture.repository), None);
    let _ready = h
        .dispatch(Action::EnsureEnvironment { stream_id: worked })
        .unwrap();
    assert!(refusal(&h, worked).contains("Archive it instead"));

    let noted = h.create("Noted", None, None);
    let _noted = h
        .dispatch(Action::SetNote {
            stream_id: noted,
            text: "Come back to this".to_owned(),
        })
        .unwrap();
    assert!(refusal(&h, noted).contains("Archive it instead"));

    assert_eq!(h.core.list_streams().unwrap().len(), 5);
    assert_eq!(
        h.core.action_log(1).unwrap()[0].status,
        ActionStatus::Failed
    );
}
#[test]
fn discarding_a_stream_removes_orphaned_context_images_without_following_symlinks() {
    let h = harness();
    let stream = h.create("Draft with image", None, None);
    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("draft.png");
    std::fs::write(&shot, b"png").unwrap();

    let ActionOutcome::ContextImageAdded { path: stored, .. } = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: shot.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    let stored_path = Path::new(&stored);
    let stream_dir = stored_path.parent().unwrap().to_path_buf();
    let images_root = stream_dir.parent().unwrap().to_path_buf();
    assert!(stored_path.exists());

    let outcome = discard(&h, stream).unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::StreamDiscarded { stream_id: stream }
    );
    assert!(
        !stream_dir.exists(),
        "discarding the stream should remove its orphaned context-images directory"
    );

    // If a stream's context-images entry is a symlink, discarding must not delete its target.
    let symlinked = h.create("Symlinked images", None, None);
    let victim = tempfile::tempdir().unwrap();
    let victim_file = victim.path().join("keep.txt");
    std::fs::write(&victim_file, b"keep").unwrap();
    let link_dir = images_root.join(symlinked.to_string());
    std::os::unix::fs::symlink(victim.path(), &link_dir).unwrap();

    let outcome = discard(&h, symlinked).unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::StreamDiscarded {
            stream_id: symlinked
        }
    );
    assert_eq!(std::fs::read(&victim_file).unwrap(), b"keep");
}

#[test]
fn discarding_a_stream_removes_uploaded_stream_files_without_following_symlinks() {
    use base64::Engine as _;

    let h = harness();
    let stream = h.create("Draft with attachment", None, None);
    let data_base64 = base64::engine::general_purpose::STANDARD.encode(b"hello");

    let ActionOutcome::StreamFileUploaded { path: stored, .. } = h
        .dispatch(Action::UploadStreamFile {
            stream_id: stream,
            file_name: "notes.txt".to_owned(),
            data_base64,
        })
        .unwrap()
    else {
        panic!("expected StreamFileUploaded");
    };
    let stored_path = Path::new(&stored);
    let stream_dir = stored_path
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let files_root = stream_dir.parent().unwrap().to_path_buf();
    assert!(stored_path.exists());

    let outcome = discard(&h, stream).unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::StreamDiscarded { stream_id: stream }
    );
    assert!(
        !stream_dir.exists(),
        "discarding the stream should remove its uploaded stream-files directory"
    );

    // If a stream's stream-files entry is a symlink, discarding must not delete its target.
    let symlinked = h.create("Symlinked stream files", None, None);
    let victim = tempfile::tempdir().unwrap();
    let victim_file = victim.path().join("keep.txt");
    std::fs::write(&victim_file, b"keep").unwrap();
    let link_dir = files_root.join(symlinked.to_string());
    std::os::unix::fs::symlink(victim.path(), &link_dir).unwrap();

    let outcome = discard(&h, symlinked).unwrap();
    assert_eq!(
        outcome,
        ActionOutcome::StreamDiscarded {
            stream_id: symlinked
        }
    );
    assert_eq!(std::fs::read(&victim_file).unwrap(), b"keep");
}
