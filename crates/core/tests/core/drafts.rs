//! The canvas writes drafts as plain JSX with Tailwind classes, changing only
//! the elements it names.
use super::sketches::{edit_draft, frame, new_sketch, next_app};
use super::*;
use mergetray_core::ids::SketchId;
use mergetray_core::sketches::{DraftKind, DraftNode, DraftOp, DraftProp};

struct Drawn {
    h: Harness,
    fixture: CloneFixture,
    stream: StreamId,
    root: PathBuf,
    sketch: SketchId,
}

fn drawn() -> Drawn {
    drawn_in(harness())
}

fn drawn_in(h: Harness) -> Drawn {
    let fixture = h.register_clone("site");
    let (stream, root) = next_app(&h, &fixture, "Pricing");
    let sketch = new_sketch(&h, stream, "Ideas");
    Drawn {
        h,
        fixture,
        stream,
        root,
        sketch,
    }
}

impl Drawn {
    fn edit(&self, ops: Vec<DraftOp>) -> Result<Vec<String>, CoreError> {
        edit_draft(&self.h, self.stream, self.sketch, ops).map(|(_, created)| created)
    }

    fn file(&self, draft: &str) -> PathBuf {
        self.root
            .join(".mergetray/drafts/ideas")
            .join(format!("{draft}.draft.tsx"))
    }

    fn read(&self, draft: &str) -> String {
        std::fs::read_to_string(self.file(draft)).unwrap()
    }

    fn board(&self) -> serde_json::Value {
        serde_json::from_str(
            &std::fs::read_to_string(self.root.join(".mergetray/drafts/ideas/board.json")).unwrap(),
        )
        .unwrap()
    }
}

fn draft(body: &str) -> String {
    format!("export default function Draft() {{\n  return (\n    {body}\n  );\n}}\n")
}

fn text(parent: &str, name: &str, x: i32, y: i32, words: &str) -> DraftOp {
    DraftOp::Insert {
        parent: parent.to_owned(),
        index: None,
        kind: DraftKind::Text,
        name: name.to_owned(),
        classes: vec!["text-[16px]".to_owned()],
        text: Some(words.to_owned()),
        x: Some(x),
        y: Some(y),
    }
}

const CARD: &str = r#"<div className="w-[240px] h-[160px]" data-mt-node="n1" data-mt-name="Card" data-mt-kind="frame" />"#;

#[test]
fn a_new_draft_is_a_file_and_a_place_on_the_board() {
    let d = drawn();
    let created = d.edit(vec![frame("Card", 120, -40)]).unwrap();
    assert_eq!(created, ["n1"]);
    assert_eq!(d.read("n1"), draft(CARD));
    assert_eq!(
        d.board(),
        serde_json::json!({ "drafts": [{ "id": "n1", "x": 120, "y": -40 }], "next": 2 })
    );
    let index = std::fs::read_to_string(d.root.join(".mergetray/drafts/index.ts")).unwrap();
    assert!(
        index.contains("import draft0_0 from \"./ideas/n1.draft\";"),
        "{index}"
    );
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    let [placed] = board.drafts.as_slice() else {
        panic!("expected one draft");
    };
    assert_eq!((placed.id.as_str(), placed.x, placed.y), ("n1", 120, -40));
    assert_eq!(placed.root.kind, DraftKind::Frame);
    assert_eq!(
        placed.root.classes,
        Some(vec!["w-[240px]".to_owned(), "h-[160px]".to_owned()])
    );
}

#[test]
fn inserting_into_a_free_frame_positions_the_child_and_keeps_the_rest() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    // Someone's code around the element stays byte for byte.
    let theirs = format!("// kept\n{}", d.read("n1"));
    std::fs::write(d.file("n1"), &theirs).unwrap();
    let created = d.edit(vec![text("n1", "Title", 16, 12, "Hello")]).unwrap();
    assert_eq!(created, ["n2"]);
    assert_eq!(
        d.read("n1"),
        format!(
            "// kept\n{}",
            draft(
                "<div className=\"relative w-[240px] h-[160px]\" data-mt-node=\"n1\" data-mt-name=\"Card\" data-mt-kind=\"frame\">\n      <p className=\"absolute left-[16px] top-[12px] text-[16px]\" data-mt-node=\"n2\" data-mt-name=\"Title\" data-mt-kind=\"text\">Hello</p>\n    </div>"
            )
        )
    );
}

#[test]
fn classes_replace_their_own_kind_and_text_is_escaped() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![
            DraftOp::SetClasses {
                node: "n1".to_owned(),
                add: vec!["bg-[#ff0000]".to_owned(), "w-[300px]".to_owned()],
                remove: Vec::new(),
            },
            text("n1", "Title", 0, 0, "Hi"),
        ])
        .unwrap();
    let _made = d
        .edit(vec![
            DraftOp::SetClasses {
                node: "n1".to_owned(),
                add: vec!["bg-[#00ff00]".to_owned(), "rounded-[8px]".to_owned()],
                remove: vec!["h-[160px]".to_owned()],
            },
            DraftOp::SetText {
                node: "n2".to_owned(),
                text: "Two\nlines {here}".to_owned(),
            },
            DraftOp::Rename {
                node: "n2".to_owned(),
                name: "Heading".to_owned(),
            },
        ])
        .unwrap();
    let file = d.read("n1");
    assert!(
        file.contains(r#"className="relative w-[300px] bg-[#00ff00] rounded-[8px]""#),
        "{file}"
    );
    assert!(
        file.contains(r#"data-mt-name="Heading" data-mt-kind="text">{"Two\nlines {here}"}</p>"#),
        "{file}"
    );
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    let title = &board.drafts[0].root.children[0];
    assert_eq!(title.text.as_deref(), Some("Two\nlines {here}"));
    assert_eq!(title.name, "Heading");
}

#[test]
fn moving_nests_in_free_and_auto_layout_frames_and_out_to_the_board() {
    let d = drawn();
    let _made = d
        .edit(vec![frame("Free", 0, 0), frame("Row", 400, 0)])
        .unwrap();
    let _made = d
        .edit(vec![DraftOp::SetClasses {
            node: "n2".to_owned(),
            add: vec!["flex".to_owned(), "gap-[8px]".to_owned()],
            remove: Vec::new(),
        }])
        .unwrap();
    // A loose text on the board is its own draft.
    let created = d
        .edit(vec![DraftOp::CreateDraft {
            kind: DraftKind::Text,
            name: "Loose".to_owned(),
            x: 30,
            y: 40,
            classes: vec!["text-[16px]".to_owned()],
            text: Some("Hey".to_owned()),
        }])
        .unwrap();
    assert_eq!(created, ["n3"]);
    assert!(d.file("n3").exists());

    // Into the free frame: absolute at its offset; its own file goes.
    let _made = d
        .edit(vec![DraftOp::Move {
            node: "n3".to_owned(),
            parent: Some("n1".to_owned()),
            index: None,
            x: 30,
            y: 40,
        }])
        .unwrap();
    assert!(!d.file("n3").exists());
    assert!(
        d.read("n1").contains(
            r#"<p className="absolute left-[30px] top-[40px] text-[16px]" data-mt-node="n3""#
        ),
        "{}",
        d.read("n1")
    );
    assert_eq!(d.board()["drafts"].as_array().unwrap().len(), 2);

    // Into the auto-layout frame: no positioning, just order.
    let _made = d
        .edit(vec![DraftOp::Move {
            node: "n3".to_owned(),
            parent: Some("n2".to_owned()),
            index: Some(0),
            x: 0,
            y: 0,
        }])
        .unwrap();
    assert_eq!(
        d.read("n1"),
        draft(
            r#"<div className="relative w-[240px] h-[160px]" data-mt-node="n1" data-mt-name="Free" data-mt-kind="frame" />"#
        )
    );
    assert!(
        d.read("n2").contains(r#"<p className="text-[16px]" data-mt-node="n3" data-mt-name="Loose" data-mt-kind="text">Hey</p>"#),
        "{}",
        d.read("n2")
    );

    // Out onto the board: its own draft again, at its board position.
    let _made = d
        .edit(vec![DraftOp::Move {
            node: "n3".to_owned(),
            parent: None,
            index: None,
            x: 700,
            y: 10,
        }])
        .unwrap();
    assert_eq!(
        d.read("n3"),
        draft(
            r#"<p className="text-[16px]" data-mt-node="n3" data-mt-name="Loose" data-mt-kind="text">Hey</p>"#
        )
    );
    assert_eq!(
        d.board()["drafts"][2],
        serde_json::json!({ "id": "n3", "x": 700, "y": 10 })
    );
}

#[test]
fn frame_selection_is_one_gesture() {
    let d = drawn();
    let _made = d
        .edit(vec![frame("A", 100, 100), frame("B", 400, 100)])
        .unwrap();
    let created = d
        .edit(vec![
            DraftOp::CreateDraft {
                kind: DraftKind::Frame,
                name: "Frame 3".to_owned(),
                x: 100,
                y: 100,
                classes: vec!["w-[540px]".to_owned(), "h-[160px]".to_owned()],
                text: None,
            },
            DraftOp::Move {
                node: "n1".to_owned(),
                parent: Some("$0".to_owned()),
                index: None,
                x: 0,
                y: 0,
            },
            DraftOp::Move {
                node: "n2".to_owned(),
                parent: Some("$0".to_owned()),
                index: None,
                x: 300,
                y: 0,
            },
        ])
        .unwrap();
    assert_eq!(created, ["n3"]);
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    assert_eq!(board.drafts.len(), 1);
    let ids: Vec<_> = board.drafts[0]
        .root
        .children
        .iter()
        .map(|child: &DraftNode| child.id.clone())
        .collect();
    assert_eq!(ids, ["n1", "n2"]);
    // One step back undoes the whole gesture.
    let _undone =
        d.h.dispatch(Action::UndoDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            redo: false,
        })
        .unwrap();
    assert_eq!(
        d.h.core
            .sketch_board(d.stream, d.sketch)
            .unwrap()
            .drafts
            .len(),
        2
    );
}

#[test]
fn deleting_a_root_deletes_its_draft() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 0, 0, "Hi")]).unwrap();
    let _made = d
        .edit(vec![DraftOp::Delete {
            node: "n2".to_owned(),
        }])
        .unwrap();
    assert_eq!(
        d.read("n1"),
        draft(
            r#"<div className="relative w-[240px] h-[160px]" data-mt-node="n1" data-mt-name="Card" data-mt-kind="frame" />"#
        )
    );
    let _made = d
        .edit(vec![DraftOp::Place {
            node: "n1".to_owned(),
            x: 5,
            y: 6,
        }])
        .unwrap();
    assert_eq!(
        d.board()["drafts"][0],
        serde_json::json!({ "id": "n1", "x": 5, "y": 6 })
    );
    let _made = d
        .edit(vec![DraftOp::Delete {
            node: "n1".to_owned(),
        }])
        .unwrap();
    assert!(!d.file("n1").exists());
    assert_eq!(d.board()["drafts"], serde_json::json!([]));
}

#[test]
fn a_stale_node_or_classes_it_cant_read_are_refused_and_nothing_changes() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let before = d.read("n1");
    let stale = d.edit(vec![
        DraftOp::Rename {
            node: "n1".to_owned(),
            name: "Renamed".to_owned(),
        },
        DraftOp::SetText {
            node: "n9".to_owned(),
            text: "x".to_owned(),
        },
    ]);
    let message = stale.unwrap_err().to_string();
    assert!(message.contains("isn't in the sketch"), "{message}");
    assert_eq!(d.read("n1"), before);

    std::fs::write(
        d.file("n1"),
        before.replace(
            r#"className="w-[240px] h-[160px]""#,
            "className={cn(\"w-4\")}",
        ),
    )
    .unwrap();
    let message = d
        .edit(vec![DraftOp::SetClasses {
            node: "n1".to_owned(),
            add: vec!["bg-[#fff]".to_owned()],
            remove: Vec::new(),
        }])
        .unwrap_err()
        .to_string();
    assert!(message.contains("aren't plain text"), "{message}");

    let failed = d.h.core.action_log(5).unwrap();
    assert_eq!(failed[0].kind, "edit_draft");
    assert_eq!(failed[0].status, ActionStatus::Failed);
}

#[test]
fn an_agents_element_without_an_id_is_listed_and_stamped_by_an_action_not_a_read() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let theirs = d.read("n1").replace(
        "data-mt-kind=\"frame\" />",
        "data-mt-kind=\"frame\">\n      <span className=\"text-[12px]\">New</span>\n    </div>",
    );
    std::fs::write(d.file("n1"), &theirs).unwrap();
    // Reading the board writes nothing: it says the element has no id yet.
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    assert_eq!(board.unstamped, 1);
    assert_eq!(board.drafts[0].root.children[0].id, "");
    assert_eq!(d.read("n1"), theirs);
    // The canvas asks for ids, as an action.
    let ActionOutcome::DraftEdited { board, .. } =
        d.h.dispatch(Action::StampDraftIds {
            stream_id: d.stream,
            sketch_id: d.sketch,
        })
        .unwrap()
    else {
        panic!("expected the board");
    };
    let added = &board.drafts[0].root.children[0];
    assert_eq!(
        (added.id.as_str(), added.kind, added.text.as_deref()),
        ("n2", DraftKind::Text, Some("New"))
    );
    assert_eq!(board.unstamped, 0);
    assert!(
        d.read("n1")
            .contains(r#"<span className="text-[12px]" data-mt-node="n2">New</span>"#),
        "{}",
        d.read("n1")
    );
}

#[test]
fn a_bordered_frame_keeps_its_layers_inside_its_border() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![
            DraftOp::SetClasses {
                node: "n1".to_owned(),
                add: vec!["border-[4px]".to_owned()],
                remove: Vec::new(),
            },
            DraftOp::Insert {
                parent: "n1".to_owned(),
                index: None,
                kind: DraftKind::Rect,
                name: "Box".to_owned(),
                classes: vec!["w-[40px]".to_owned(), "h-[20px]".to_owned()],
                text: None,
                x: Some(900),
                y: Some(900),
            },
        ])
        .unwrap();
    // 240 − 4 − 4 − 40 across, 160 − 4 − 4 − 20 down.
    assert!(
        d.read("n1")
            .contains(r#"className="absolute left-[192px] top-[132px] w-[40px] h-[20px]""#),
        "{}",
        d.read("n1")
    );
}

#[test]
fn the_board_keeps_its_background_out_of_the_drafts() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let card = d.read("n1");
    let (board, _) = edit_draft(
        &d.h,
        d.stream,
        d.sketch,
        vec![DraftOp::SetBackground {
            color: Some("#1e1e24".to_owned()),
        }],
    )
    .unwrap();
    assert_eq!(board.background.as_deref(), Some("#1e1e24"));
    assert_eq!(d.board()["background"], "#1e1e24");
    assert_eq!(d.read("n1"), card);
    assert!(
        d.edit(vec![DraftOp::SetBackground {
            color: Some("red; } body { x".to_owned()),
        }])
        .is_err()
    );
    let (board, _) = edit_draft(
        &d.h,
        d.stream,
        d.sketch,
        vec![DraftOp::SetBackground { color: None }],
    )
    .unwrap();
    assert_eq!(board.background, None);
}

#[test]
fn pasted_layers_get_the_next_free_name_for_their_kind() {
    let d = drawn();
    let _made = d
        .edit(vec![DraftOp::CreateDraft {
            kind: DraftKind::Rect,
            name: "Rectangle 2".to_owned(),
            x: 0,
            y: 0,
            classes: vec!["w-[10px]".to_owned()],
            text: None,
        }])
        .unwrap();
    let copied =
        d.h.core
            .draft_layers(d.stream, d.sketch, &["n1".to_owned()])
            .unwrap();
    let _pasted = d
        .edit(vec![
            paste(None, None, 20, 0, &copied[0]),
            paste(None, None, 40, 0, &copied[0]),
            paste(
                None,
                None,
                60,
                0,
                r#"<div className="w-[1px]" data-mt-name="Card" data-mt-kind="frame" />"#,
            ),
        ])
        .unwrap();
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    let names: Vec<_> = board
        .drafts
        .iter()
        .map(|draft| draft.root.name.clone())
        .collect();
    // A name of its own stays as it is.
    assert_eq!(names, ["Rectangle 2", "Rectangle 3", "Rectangle 4", "Card"]);
}

#[test]
fn a_pasted_name_matching_one_just_given_is_still_renamed() {
    let d = drawn();
    let _made = d
        .edit(vec![DraftOp::CreateDraft {
            kind: DraftKind::Rect,
            name: "Rectangle 2".to_owned(),
            x: 0,
            y: 0,
            classes: vec!["w-[10px]".to_owned()],
            text: None,
        }])
        .unwrap();
    // From another sketch: "Rectangle 1" and "Rectangle 3" in one frame.
    let _pasted = d
        .edit(vec![paste(
            None,
            None,
            20,
            0,
            r#"<div className="relative w-[100px]" data-mt-name="Frame 1" data-mt-kind="frame"><div className="w-[1px]" data-mt-name="Rectangle 1" data-mt-kind="rect" /><div className="w-[1px]" data-mt-name="Rectangle 3" data-mt-kind="rect" /></div>"#,
        )])
        .unwrap();
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    let pasted = &board.drafts[1].root;
    let names: Vec<_> = pasted
        .children
        .iter()
        .map(|child| child.name.as_str())
        .collect();
    assert_eq!(pasted.name, "Frame 1");
    assert_eq!(names, ["Rectangle 3", "Rectangle 4"]);
}

#[test]
fn undo_goes_back_one_gesture_and_redo_forward() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 0, 0, "Hi")]).unwrap();
    let with_text = d.read("n1");
    let undo = |redo| {
        d.h.dispatch(Action::UndoDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            redo,
        })
    };
    let _undone = undo(false).unwrap();
    assert_eq!(d.read("n1"), draft(CARD));
    let _redone = undo(true).unwrap();
    assert_eq!(d.read("n1"), with_text);
    let _undone = undo(false).unwrap();
    let _undone = undo(false).unwrap();
    assert!(!d.file("n1").exists());
    assert!(undo(false).is_err());

    // Someone changed the sketch since: undo won't overwrite it.
    let _redone = undo(true).unwrap();
    std::fs::write(d.file("n1"), "// theirs\n").unwrap();
    let message = undo(false).unwrap_err().to_string();
    assert!(message.contains("changed since"), "{message}");
    assert_eq!(d.read("n1"), "// theirs\n");
}

#[test]
fn only_a_person_edits_drafts() {
    let d = drawn();
    for actor in [
        Actor::Automation,
        Actor::Agent {
            session_id: mergetray_core::ids::SessionId::generate(),
        },
    ] {
        let refused = d.h.core.dispatch(
            actor,
            Action::EditDraft {
                stream_id: d.stream,
                sketch_id: d.sketch,
                ops: vec![frame("Card", 0, 0)],
            },
        );
        assert!(refused.is_err());
    }
    assert!(!d.file("n1").exists());
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let logged = d.h.core.action_log(1).unwrap();
    assert_eq!(logged[0].kind, "edit_draft");
    assert_eq!(logged[0].status, ActionStatus::Succeeded);
    assert_eq!(logged[0].actor, ActorKind::Human);
    assert_eq!(logged[0].arguments["ops"][0]["type"], "create_draft");
}

fn library(d: &Drawn) {
    std::fs::create_dir_all(d.root.join(".mergetray")).unwrap();
    std::fs::write(
        d.root.join(".mergetray/library.ts"),
        "export const library = [];\n",
    )
    .unwrap();
    std::fs::create_dir_all(d.root.join("src/lib")).unwrap();
    std::fs::write(
        d.root.join("src/lib/utils.ts"),
        "export function cn(...inputs: string[]) { return inputs.join(\" \"); }\n",
    )
    .unwrap();
    std::fs::write(
        d.root.join("tsconfig.json"),
        "{ \"compilerOptions\": { \"paths\": { \"@/*\": [\"./src/*\"] } } }\n",
    )
    .unwrap();
}

fn convert(d: &Drawn, node: &str, props: Vec<DraftProp>) -> Result<ActionOutcome, CoreError> {
    d.h.dispatch(Action::ConvertDraft {
        stream_id: d.stream,
        sketch_id: d.sketch,
        node: node.to_owned(),
        name: "Pricing card".to_owned(),
        folder: "ui".to_owned(),
        props,
    })
}

#[test]
fn converting_writes_a_component_and_puts_an_instance_in_the_draft() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![
            text("n1", "Title", 16, 12, "Pro"),
            text("n1", "Price", 16, 40, "$12"),
        ])
        .unwrap();
    library(&d);
    let outcome = convert(
        &d,
        "n1",
        vec![DraftProp {
            node: "n2".to_owned(),
            name: "title".to_owned(),
        }],
    )
    .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = outcome else {
        panic!("expected a session, got {outcome:?}");
    };
    let component =
        std::fs::read_to_string(d.root.join("src/components/ui/pricing-card.tsx")).unwrap();
    assert_eq!(
        component,
        r#"import type { ComponentProps } from "react";
import { cn } from "@/lib/utils";

export type PricingCardProps = Omit<ComponentProps<"div">, "title"> & {
  title?: string;
};

export function PricingCard({ title = "Pro", className, ...props }: PricingCardProps) {
  return (
    <div className={cn("relative w-[240px] h-[160px]", className)} {...props}>
      <p className="absolute left-[16px] top-[12px] text-[16px]">{title}</p>
      <p className="absolute left-[16px] top-[40px] text-[16px]">$12</p>
    </div>
  );
}
"#
    );
    assert_eq!(
        d.read("n1"),
        format!(
            "import {{ PricingCard }} from \"../../../src/components/ui/pricing-card\";\n\n{}",
            draft(
                r#"<PricingCard data-mt-node="n1" data-mt-name="Pricing card" data-mt-kind="instance" />"#
            )
        )
    );
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    assert_eq!(board.drafts[0].root.kind, DraftKind::Instance);
    assert_eq!(
        board.drafts[0].root.component.as_deref(),
        Some("PricingCard")
    );
    // The component ships with the stream's diff; the sketch stays out.
    let changed = git_output(&d.root, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(
        changed.contains("src/components/ui/pricing-card.tsx"),
        "{changed}"
    );
    assert!(!changed.contains("drafts"), "{changed}");
    // The agent is asked for the design file.
    let prompt = d.h.core.stream_sessions(d.stream, 10).unwrap();
    assert!(
        prompt
            .iter()
            .any(|summary| summary.session.id == session.id)
    );
    let progress = d.h.core.design_progress(d.stream).unwrap().unwrap();
    assert_eq!(progress.session_id, session.id);
}

#[test]
fn a_nested_frame_keeps_its_place_as_the_instances_classes() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![DraftOp::Insert {
            parent: "n1".to_owned(),
            index: None,
            kind: DraftKind::Frame,
            name: "Badge".to_owned(),
            classes: vec!["w-[40px]".to_owned(), "h-[20px]".to_owned()],
            text: None,
            x: Some(8),
            y: Some(8),
        }])
        .unwrap();
    library(&d);
    let _converted = convert(&d, "n2", Vec::new()).unwrap();
    let component =
        std::fs::read_to_string(d.root.join("src/components/ui/pricing-card.tsx")).unwrap();
    assert!(
        component.contains(r#"<div className={cn("w-[40px] h-[20px]", className)} {...props} />"#),
        "{component}"
    );
    assert!(
        d.read("n1").contains(r#"<PricingCard className="absolute left-[8px] top-[8px]" data-mt-node="n2" data-mt-name="Pricing card" data-mt-kind="instance" />"#),
        "{}",
        d.read("n1")
    );
}

/// A free frame inside a free frame: the inner one is placed with `absolute`, and holds a layer.
fn nested_free_frame(d: &Drawn) {
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![DraftOp::Insert {
            parent: "n1".to_owned(),
            index: None,
            kind: DraftKind::Frame,
            name: "Badge".to_owned(),
            classes: vec!["w-[80px]".to_owned(), "h-[40px]".to_owned()],
            text: None,
            x: Some(8),
            y: Some(8),
        }])
        .unwrap();
    let _made = d.edit(vec![text("n2", "Label", 4, 4, "New")]).unwrap();
    library(d);
}

#[test]
fn a_converted_free_frame_still_holds_its_layers() {
    let d = drawn();
    nested_free_frame(&d);
    let _converted = convert(&d, "n2", Vec::new()).unwrap();
    let component =
        std::fs::read_to_string(d.root.join("src/components/ui/pricing-card.tsx")).unwrap();
    // `cn` lets the instance's `absolute` win over the component's own `relative`.
    assert!(
        component.contains(
            r#"<div className={cn("relative w-[80px] h-[40px]", className)} {...props}>"#
        ),
        "{component}"
    );
    assert!(
        component.contains(r#"<p className="absolute left-[4px] top-[4px] text-[16px]">New</p>"#),
        "{component}"
    );
}

#[test]
fn without_cn_a_converted_free_frame_is_relative_unless_placed() {
    let d = drawn();
    nested_free_frame(&d);
    std::fs::remove_file(d.root.join("src/lib/utils.ts")).unwrap();
    let _converted = convert(&d, "n2", Vec::new()).unwrap();
    let component =
        std::fs::read_to_string(d.root.join("src/components/ui/pricing-card.tsx")).unwrap();
    // Tailwind writes `.relative` after `.absolute`, so both classes would lose the placement.
    assert!(
        component.contains(r#"<div className={["w-[80px] h-[40px]", /(^|\s)(absolute|fixed|sticky)(\s|$)/.test(className ?? "") ? "" : "relative", className].filter(Boolean).join(" ")} {...props}>"#),
        "{component}"
    );
}

#[test]
fn a_conversion_whose_agent_cant_start_keeps_the_sketchs_undo() {
    // Fail startup explicitly. An unset path would discover the contributor's Pi.
    let d = drawn_in(harness_with_tools(|tools| {
        tools.pi = Some("/usr/bin/false".into());
    }));
    let _set =
        d.h.dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::DefaultAgent {
                provider: mergetray_core::sessions::SessionProvider::Pi,
            },
        })
        .unwrap();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 16, 12, "Pro")]).unwrap();
    library(&d);
    let drawn = d.read("n1");
    let _refused = convert(&d, "n1", Vec::new()).unwrap_err();
    assert!(!d.root.join("src/components/ui/pricing-card.tsx").exists());
    assert_eq!(d.read("n1"), drawn);
    // What was drawn before can still be undone.
    let _undone =
        d.h.dispatch(Action::UndoDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            redo: false,
        })
        .unwrap();
    assert!(!d.read("n1").contains("Title"), "{}", d.read("n1"));
}

#[test]
fn a_converted_sketch_opens_only_where_its_component_is() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![frame("Badge", 400, 0)]).unwrap();
    library(&d);
    let converted = convert(&d, "n1", Vec::new()).unwrap();
    let ActionOutcome::SessionStarted { session, .. } = converted else {
        panic!("expected a session, got {converted:?}");
    };
    // Opening elsewhere waits for an agent working where the sketch is open,
    // so let the design agent's turn end first.
    wait_until("the design agent's turn to end", || {
        !d.h.session(session.id).summary.session.state.is_active()
    });
    // Another stream's worktree doesn't have the uncommitted component.
    let (other, other_root) = next_app(&d.h, &d.fixture, "Elsewhere");
    let open = || {
        d.h.dispatch(Action::OpenSketch {
            stream_id: other,
            sketch_id: d.sketch,
        })
    };
    let message = open().unwrap_err().to_string();
    assert!(
        message.contains("src/components/ui/pricing-card"),
        "{message}"
    );
    // Nothing moved: it's still open, and whole, where it was.
    assert!(d.file("n1").is_file());
    assert!(!other_root.join(".mergetray/drafts/ideas").exists());
    // Once that stream has the component, it opens there.
    std::fs::create_dir_all(other_root.join("src/components/ui")).unwrap();
    let _copied = std::fs::copy(
        d.root.join("src/components/ui/pricing-card.tsx"),
        other_root.join("src/components/ui/pricing-card.tsx"),
    )
    .unwrap();
    let _opened = open().unwrap();
    assert!(
        other_root
            .join(".mergetray/drafts/ideas/n1.draft.tsx")
            .is_file()
    );
}

#[test]
fn a_converted_sketch_reopened_in_a_remade_worktree_needs_its_component() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![frame("Badge", 400, 0)]).unwrap();
    library(&d);
    let _converted = convert(&d, "n1", Vec::new()).unwrap();
    let _saved = d.h.core.save_sketches_back().unwrap();
    // The worktree made again has neither the sketch's copy nor the uncommitted component.
    std::fs::remove_dir_all(d.root.join(".mergetray/drafts/ideas")).unwrap();
    std::fs::remove_file(d.root.join("src/components/ui/pricing-card.tsx")).unwrap();
    let message =
        d.h.dispatch(Action::OpenSketch {
            stream_id: d.stream,
            sketch_id: d.sketch,
        })
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("src/components/ui/pricing-card"),
        "{message}"
    );
    assert!(!d.root.join(".mergetray/drafts/ideas").exists());
}

#[test]
fn converting_needs_a_design_system_and_a_frame() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 0, 0, "Hi")]).unwrap();
    let message = convert(&d, "n1", Vec::new()).unwrap_err().to_string();
    assert!(message.contains("design system"), "{message}");
    library(&d);
    let message = convert(&d, "n2", Vec::new()).unwrap_err().to_string();
    assert!(message.contains("frame"), "{message}");
    assert!(!d.root.join("src/components/ui/pricing-card.tsx").exists());
}

#[test]
fn inserting_into_a_frame_that_holds_text_keeps_it() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let theirs = d.read("n1").replace(
        "data-mt-kind=\"frame\" />",
        "data-mt-kind=\"frame\">\n      Hello {items.length}\n    </div>",
    );
    std::fs::write(d.file("n1"), theirs).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 0, 0, "Hi")]).unwrap();
    let file = d.read("n1");
    assert!(
        file.contains("data-mt-kind=\"frame\">\n      Hello {items.length}\n      <p className=\"absolute left-[0px] top-[0px] text-[16px]\" data-mt-node=\"n2\""),
        "{file}"
    );
}

#[test]
fn a_nested_layer_is_kept_inside_its_frame() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![DraftOp::Insert {
            parent: "n1".to_owned(),
            index: None,
            kind: DraftKind::Rect,
            name: "Box".to_owned(),
            classes: vec!["w-[40px]".to_owned(), "h-[20px]".to_owned()],
            text: None,
            x: Some(-20),
            y: Some(500),
        }])
        .unwrap();
    assert!(
        d.read("n1")
            .contains(r#"className="absolute left-[0px] top-[140px] w-[40px] h-[20px]""#),
        "{}",
        d.read("n1")
    );
    let _made = d
        .edit(vec![DraftOp::Move {
            node: "n2".to_owned(),
            parent: Some("n1".to_owned()),
            index: None,
            x: 900,
            y: -5,
        }])
        .unwrap();
    assert!(
        d.read("n1")
            .contains(r#"className="absolute left-[200px] top-[0px] w-[40px] h-[20px]""#),
        "{}",
        d.read("n1")
    );
}

#[test]
fn reserved_words_arent_prop_names() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 0, 0, "Hi")]).unwrap();
    library(&d);
    // `cn` is the class helper the component imports.
    for word in ["default", "class", "for", "new", "function", "cn"] {
        let message = convert(
            &d,
            "n1",
            vec![DraftProp {
                node: "n2".to_owned(),
                name: word.to_owned(),
            }],
        )
        .unwrap_err()
        .to_string();
        assert!(
            message.contains("can't be a prop's name"),
            "{word}: {message}"
        );
    }
    assert!(!d.root.join("src/components/ui/pricing-card.tsx").exists());
}

#[test]
fn convert_isnt_a_step_undo_can_take_back() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    library(&d);
    let _converted = convert(&d, "n1", Vec::new()).unwrap();
    // The component file and its agent can't be undone, so nothing before it can.
    let message =
        d.h.dispatch(Action::UndoDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            redo: false,
        })
        .unwrap_err()
        .to_string();
    assert!(message.contains("Nothing to undo"), "{message}");
    assert!(d.read("n1").contains("<PricingCard"), "{}", d.read("n1"));
}

#[test]
fn an_instance_and_a_frame_holding_one_duplicate_with_their_import() {
    let d = drawn();
    let _made = d
        .edit(vec![frame("Card", 0, 0), frame("Holder", 400, 0)])
        .unwrap();
    library(&d);
    let _converted = convert(&d, "n1", Vec::new()).unwrap();
    let import = "import { PricingCard } from \"../../../src/components/ui/pricing-card\";\n";
    let copied =
        d.h.core
            .draft_layers(d.stream, d.sketch, &["n1".to_owned()])
            .unwrap();
    // Onto the board: a draft of its own, importing it.
    let created = d.edit(vec![paste(None, None, 0, 300, &copied[0])]).unwrap();
    let alone = d.read(&created[0]);
    assert!(alone.starts_with(import), "{alone}");
    assert!(
        alone.contains(&format!(
            r#"<PricingCard data-mt-node="{}" data-mt-name="Pricing card" data-mt-kind="instance" />"#,
            created[0]
        )),
        "{alone}"
    );
    // Into a frame: its draft gets the import, once.
    let _inside = d
        .edit(vec![
            paste(Some("n2"), None, 10, 10, &copied[0]),
            paste(Some("n2"), None, 20, 20, &copied[0]),
        ])
        .unwrap();
    let holder = d.read("n2");
    assert_eq!(holder.matches(import).count(), 1, "{holder}");
    assert_eq!(holder.matches("<PricingCard").count(), 2, "{holder}");
    // The frame holding them duplicates with its import too.
    let frames =
        d.h.core
            .draft_layers(d.stream, d.sketch, &["n2".to_owned()])
            .unwrap();
    let created = d.edit(vec![paste(None, None, 800, 0, &frames[0])]).unwrap();
    let copy = d.read(&created[0]);
    assert_eq!(copy.matches(import).count(), 1, "{copy}");
    assert_eq!(copy.matches("<PricingCard").count(), 2, "{copy}");
    // A component this sketch doesn't import still can't come in.
    let message = d
        .edit(vec![paste(None, None, 0, 0, r"<Other />")])
        .unwrap_err()
        .to_string();
    assert!(message.contains("can't be pasted"), "{message}");
}

fn paste(parent: Option<&str>, index: Option<u32>, x: i32, y: i32, source: &str) -> DraftOp {
    DraftOp::Paste {
        parent: parent.map(str::to_owned),
        index,
        x,
        y,
        source: source.to_owned(),
    }
}

#[test]
fn copied_layers_paste_with_fresh_ids_as_one_step() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![text("n1", "Title", 16, 12, "Pro")]).unwrap();
    let copied =
        d.h.core
            .draft_layers(d.stream, d.sketch, &["n1".to_owned()])
            .unwrap();
    assert_eq!(
        copied,
        [
            "<div className=\"relative w-[240px] h-[160px]\" data-mt-node=\"n1\" data-mt-name=\"Card\" data-mt-kind=\"frame\">\n  <p className=\"absolute left-[16px] top-[12px] text-[16px]\" data-mt-node=\"n2\" data-mt-name=\"Title\" data-mt-kind=\"text\">Pro</p>\n</div>"
        ]
    );
    // Twice in one gesture: each copy gets ids of its own.
    let created = d
        .edit(vec![
            paste(None, None, 300, 0, &copied[0]),
            paste(None, None, 600, 0, &copied[0]),
        ])
        .unwrap();
    assert_eq!(created, ["n3", "n5"]);
    assert_eq!(
        d.read("n3"),
        draft(
            "<div className=\"relative w-[240px] h-[160px]\" data-mt-node=\"n3\" data-mt-name=\"Card\" data-mt-kind=\"frame\">\n      <p className=\"absolute left-[16px] top-[12px] text-[16px]\" data-mt-node=\"n4\" data-mt-name=\"Title\" data-mt-kind=\"text\">Pro</p>\n    </div>"
        )
    );
    assert!(
        d.read("n5").contains("data-mt-node=\"n6\""),
        "{}",
        d.read("n5")
    );
    assert_eq!(
        d.board()["drafts"][1],
        serde_json::json!({ "id": "n3", "x": 300, "y": 0 })
    );
    // One undo takes the whole paste back.
    let _undone =
        d.h.dispatch(Action::UndoDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            redo: false,
        })
        .unwrap();
    assert!(!d.file("n3").exists() && !d.file("n5").exists());
}

#[test]
fn pasting_into_a_frame_places_it_like_a_move() {
    let d = drawn();
    let _made = d
        .edit(vec![frame("Free", 0, 0), frame("Row", 400, 0)])
        .unwrap();
    let _made = d
        .edit(vec![
            DraftOp::SetClasses {
                node: "n2".to_owned(),
                add: vec!["flex".to_owned()],
                remove: Vec::new(),
            },
            text("n2", "A", 0, 0, "A"),
            text("n2", "B", 0, 0, "B"),
        ])
        .unwrap();
    let copied =
        d.h.core
            .draft_layers(d.stream, d.sketch, &["n3".to_owned()])
            .unwrap();
    // Into the free frame, kept inside it.
    let created = d
        .edit(vec![paste(Some("n1"), None, 900, 10, &copied[0])])
        .unwrap();
    assert!(
        d.read("n1").contains(&format!(
            r#"<p className="absolute left-[240px] top-[10px] text-[16px]" data-mt-node="{}""#,
            created[0]
        )),
        "{}",
        d.read("n1")
    );
    // Right after A in the auto layout frame.
    let created = d
        .edit(vec![paste(Some("n2"), Some(1), 0, 0, &copied[0])])
        .unwrap();
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    let row = board.drafts.iter().find(|draft| draft.id == "n2").unwrap();
    let order: Vec<_> = row
        .root
        .children
        .iter()
        .map(|child| child.id.clone())
        .collect();
    assert_eq!(order, ["n3", created[0].as_str(), "n4"]);
}

#[test]
fn only_plain_drawn_markup_can_be_pasted() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let before = d.read("n1");
    for source in [
        r#"<div className={cn("a")} />"#,
        r"<div {...props} />",
        r"<p>{process.env.SECRET}</p>",
        r#"<div onClick="x" />"#,
        r"<PricingCard />",
        r#"<a href="javascript:alert(1)">x</a>"#,
        r"<script>x</script>",
        "<div /><div />",
        "not markup",
    ] {
        let message = d
            .edit(vec![paste(Some("n1"), None, 0, 0, source)])
            .unwrap_err()
            .to_string();
        assert!(message.contains("can't be pasted"), "{source}: {message}");
    }
    assert_eq!(d.read("n1"), before);
    // Text written as a string is fine.
    let _made = d
        .edit(vec![paste(
            Some("n1"),
            None,
            0,
            0,
            r#"<p className="text-[12px]">{"two\nlines"}</p>"#,
        )])
        .unwrap();
}

#[test]
fn a_layer_moved_out_of_auto_layout_into_a_free_frame_is_placed_where_it_was_dropped() {
    let d = drawn();
    let _made = d
        .edit(vec![frame("Row", 0, 0), frame("Free", 400, 0)])
        .unwrap();
    let _made = d
        .edit(vec![
            DraftOp::SetClasses {
                node: "n1".to_owned(),
                add: vec!["flex".to_owned(), "flex-col".to_owned()],
                remove: Vec::new(),
            },
            DraftOp::Insert {
                parent: "n1".to_owned(),
                index: None,
                kind: DraftKind::Rect,
                name: "Box".to_owned(),
                classes: vec!["w-[40px]".to_owned(), "h-[20px]".to_owned()],
                text: None,
                x: None,
                y: None,
            },
        ])
        .unwrap();
    assert!(
        d.read("n1")
            .contains(r#"<div className="w-[40px] h-[20px]" data-mt-node="n3""#),
        "{}",
        d.read("n1")
    );
    let _moved = d
        .edit(vec![DraftOp::Move {
            node: "n3".to_owned(),
            parent: Some("n2".to_owned()),
            index: None,
            x: 30,
            y: 40,
        }])
        .unwrap();
    assert!(
        d.read("n2").contains(r#"<div className="absolute left-[30px] top-[40px] w-[40px] h-[20px]" data-mt-node="n3""#),
        "{}",
        d.read("n2")
    );
    // And back into the auto layout frame: a plain layer in its flow again, its size kept.
    let _moved = d
        .edit(vec![DraftOp::Move {
            node: "n3".to_owned(),
            parent: Some("n1".to_owned()),
            index: Some(0),
            x: 0,
            y: 0,
        }])
        .unwrap();
    assert!(
        d.read("n1")
            .contains(r#"<div className="w-[40px] h-[20px]" data-mt-node="n3""#),
        "{}",
        d.read("n1")
    );
}

#[test]
fn a_frame_turned_auto_layout_takes_its_layers_into_its_flow() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d
        .edit(vec![DraftOp::Insert {
            parent: "n1".to_owned(),
            index: None,
            kind: DraftKind::Rect,
            name: "Box".to_owned(),
            classes: vec!["w-[40px]".to_owned(), "h-[20px]".to_owned()],
            text: None,
            x: Some(100),
            y: Some(30),
        }])
        .unwrap();
    assert!(d.read("n1").contains("absolute left-[100px] top-[30px]"));
    let _made = d
        .edit(vec![DraftOp::SetClasses {
            node: "n1".to_owned(),
            add: vec!["flex".to_owned(), "flex-col".to_owned()],
            remove: Vec::new(),
        }])
        .unwrap();
    // Free positions mean nothing in a flow: they go, the size stays.
    assert!(
        d.read("n1")
            .contains(r#"<div className="w-[40px] h-[20px]" data-mt-node="n2""#),
        "{}",
        d.read("n1")
    );
}

#[test]
fn an_option_drop_into_a_flex_frame_leaves_a_plain_layer_in_its_flow() {
    let d = drawn();
    let rect = |name: &str, color: &str, x: i32| DraftOp::CreateDraft {
        kind: DraftKind::Rect,
        name: name.to_owned(),
        x,
        y: 400,
        classes: vec![
            "w-[100px]".to_owned(),
            "h-[100px]".to_owned(),
            format!("bg-[{color}]"),
        ],
        text: None,
    };
    // Frame 2, and a yellow rectangle dragged into it while it's free.
    let _made = d
        .edit(vec![
            DraftOp::CreateDraft {
                kind: DraftKind::Frame,
                name: "Frame 2".to_owned(),
                x: 0,
                y: 0,
                classes: vec![
                    "w-[600px]".to_owned(),
                    "h-[300px]".to_owned(),
                    "bg-[#ffffff]".to_owned(),
                ],
                text: None,
            },
            rect("Yellow", "#ffd600", 0),
        ])
        .unwrap();
    let _moved = d
        .edit(vec![DraftOp::Move {
            node: "n2".to_owned(),
            parent: Some("n1".to_owned()),
            index: None,
            x: 50,
            y: 50,
        }])
        .unwrap();
    // Flex (a row), centred both ways, a 48px gap across: as the inspector writes them.
    for add in [
        vec!["flex"],
        vec!["justify-center", "items-center"],
        vec!["gap-x-[48px]"],
    ] {
        let _set = d
            .edit(vec![DraftOp::SetClasses {
                node: "n1".to_owned(),
                add: add.into_iter().map(str::to_owned).collect(),
                remove: Vec::new(),
            }])
            .unwrap();
    }
    // A red rectangle ⌥-dropped in after the yellow one.
    let _made = d.edit(vec![rect("Red", "#ff0000", 300)]).unwrap();
    let _moved = d
        .edit(vec![DraftOp::Move {
            node: "n3".to_owned(),
            parent: Some("n1".to_owned()),
            index: Some(1),
            x: 0,
            y: 0,
        }])
        .unwrap();
    let file = d.read("n1");
    assert!(file.contains(r#"<div className="relative w-[600px] h-[300px] bg-[#ffffff] flex justify-center items-center gap-x-[48px]" data-mt-node="n1""#), "{file}");
    // Both are plain layers in the flow: their own size and fill, nothing placing them.
    assert!(
        file.contains(r#"<div className="w-[100px] h-[100px] bg-[#ffd600]" data-mt-node="n2""#),
        "{file}"
    );
    assert!(
        file.contains(r#"<div className="w-[100px] h-[100px] bg-[#ff0000]" data-mt-node="n3""#),
        "{file}"
    );
    assert!(
        !file.contains("absolute") && !file.contains("left-[") && !file.contains("grow"),
        "{file}"
    );
}

#[test]
fn an_id_attribute_without_a_value_gets_one_in_its_place() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    // Pasted with a bare `data-mt-node`: it's given an id where the bare one was.
    let created = d
        .edit(vec![paste(
            None,
            None,
            40,
            0,
            r#"<div className="w-[1px]" data-mt-node data-mt-name="Box" data-mt-kind="rect" />"#,
        )])
        .unwrap();
    let pasted = d.read(&created[0]);
    assert_eq!(pasted.matches("data-mt-node").count(), 1, "{pasted}");
    assert!(
        pasted.contains(&format!(
            r#"data-mt-node="{}" data-mt-name="Box""#,
            created[0]
        )),
        "{pasted}"
    );
    // An agent's element with one is listed without an id, and stamped the same way.
    let theirs = d.read("n1").replace(
        "data-mt-kind=\"frame\" />",
        "data-mt-kind=\"frame\">\n      <span data-mt-node className=\"text-[12px]\">New</span>\n    </div>",
    );
    std::fs::write(d.file("n1"), &theirs).unwrap();
    assert_eq!(
        d.h.core.sketch_board(d.stream, d.sketch).unwrap().unstamped,
        1
    );
    let ActionOutcome::DraftEdited { board, .. } =
        d.h.dispatch(Action::StampDraftIds {
            stream_id: d.stream,
            sketch_id: d.sketch,
        })
        .unwrap()
    else {
        panic!("expected the board");
    };
    assert_eq!(board.unstamped, 0);
    let stamped = &board.drafts[0].root.children[0].id;
    assert!(
        d.read("n1").contains(&format!(
            r#"<span data-mt-node="{stamped}" className="text-[12px]">New</span>"#
        )),
        "{}",
        d.read("n1")
    );
}

/// A frame `n1` holding a converted card `n9`, as Convert leaves an instance.
fn holding_an_instance(d: &Drawn) -> &'static str {
    let import = "import { PricingCard } from \"../../../src/components/ui/pricing-card\";\n";
    let held = d.read("n1").replace(
        "data-mt-kind=\"frame\" />",
        "data-mt-kind=\"frame\">\n      <PricingCard className=\"absolute left-[8px] top-[8px]\" data-mt-node=\"n9\" data-mt-name=\"Pricing card\" data-mt-kind=\"instance\" />\n    </div>",
    );
    std::fs::write(d.file("n1"), format!("{import}\n{held}")).unwrap();
    import
}

fn moved(node: &str, parent: Option<&str>, x: i32, y: i32) -> DraftOp {
    DraftOp::Move {
        node: node.to_owned(),
        parent: parent.map(str::to_owned),
        index: None,
        x,
        y,
    }
}

#[test]
fn an_instance_isnt_moved_where_its_name_is_another_component() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _made = d.edit(vec![frame("Other", 400, 0)]).unwrap();
    let _import = holding_an_instance(&d);
    // The other frame's draft has a PricingCard of its own, from another folder.
    let other = format!(
        "import {{ PricingCard }} from \"../../../src/components/b/pricing-card\";\n\n{}",
        d.read("n2")
    );
    std::fs::write(d.file("n2"), &other).unwrap();
    let held = d.read("n1");
    let message = d
        .edit(vec![moved("n9", Some("n2"), 10, 10)])
        .unwrap_err()
        .to_string();
    assert!(message.contains("PricingCard"), "{message}");
    // Nothing changed.
    assert_eq!(d.read("n1"), held);
    assert_eq!(d.read("n2"), other);
    // The same module written with other quotes is the same component.
    std::fs::write(
        d.file("n2"),
        other.replace(
            "\"../../../src/components/b/pricing-card\"",
            "'../../../src/components/ui/pricing-card'",
        ),
    )
    .unwrap();
    let _moved = d.edit(vec![moved("n9", Some("n2"), 10, 10)]).unwrap();
    assert_eq!(
        d.read("n2").matches("import { PricingCard }").count(),
        1,
        "{}",
        d.read("n2")
    );
}

#[test]
fn an_instance_moved_to_another_draft_takes_its_import() {
    let d = drawn();
    let _made = d
        .edit(vec![frame("Card", 0, 0), frame("Holder", 400, 0)])
        .unwrap();
    let import = holding_an_instance(&d);
    // Into another frame: that frame's draft imports it, once.
    let _moved = d.edit(vec![moved("n9", Some("n2"), 10, 10)]).unwrap();
    let holder = d.read("n2");
    assert_eq!(holder.matches(import).count(), 1, "{holder}");
    assert!(holder.contains("<PricingCard"), "{holder}");
    // Out onto the board: a draft of its own, importing it.
    let _moved = d.edit(vec![moved("n9", None, 0, 300)]).unwrap();
    let alone = d.read("n9");
    assert!(alone.starts_with(import), "{alone}");
    // And a frame holding it, moved into another, brings it along.
    let _moved = d
        .edit(vec![
            moved("n9", Some("n1"), 8, 8),
            moved("n1", Some("n2"), 0, 0),
        ])
        .unwrap();
    assert!(!d.file("n1").exists());
    let holder = d.read("n2");
    assert_eq!(holder.matches(import).count(), 1, "{holder}");
}

#[test]
fn converting_a_frame_holding_an_instance_imports_it_from_the_component() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let _import = holding_an_instance(&d);
    library(&d);
    let _converted =
        d.h.dispatch(Action::ConvertDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            node: "n1".to_owned(),
            name: "Plan box".to_owned(),
            folder: "ui".to_owned(),
            props: Vec::new(),
        })
        .unwrap();
    let component = std::fs::read_to_string(d.root.join("src/components/ui/plan-box.tsx")).unwrap();
    assert!(
        component.contains("import { PricingCard } from \"./pricing-card\";\n"),
        "{component}"
    );
    assert!(component.contains("<PricingCard className="), "{component}");
}

#[test]
fn a_write_or_undo_that_cant_be_saved_home_changes_nothing() {
    let d = drawn();
    let _made = d.edit(vec![frame("Card", 0, 0)]).unwrap();
    let drawn_card = d.read("n1");
    // Its home can't be written.
    let home =
        d.h.worktrees
            .path()
            .join("sketches")
            .join(d.fixture.repository.to_string())
            .join(d.sketch.to_string());
    std::fs::remove_dir_all(&home).unwrap();
    std::fs::write(&home, "in the way").unwrap();
    let edited = d.edit(vec![DraftOp::SetClasses {
        node: "n1".to_owned(),
        add: vec!["h-[90px]".to_owned()],
        remove: Vec::new(),
    }]);
    assert!(edited.is_err());
    assert_eq!(d.read("n1"), drawn_card);
    let undo = |redo| {
        d.h.dispatch(Action::UndoDraft {
            stream_id: d.stream,
            sketch_id: d.sketch,
            redo,
        })
    };
    assert!(undo(false).is_err());
    assert_eq!(d.read("n1"), drawn_card);
    // Once it can be, the step that failed is still there to take back.
    std::fs::remove_file(&home).unwrap();
    let _undone = undo(false).unwrap();
    assert!(!d.file("n1").exists());
}

#[test]
fn pasted_attribute_text_stays_inside_its_attribute() {
    let d = drawn();
    let source = r#"<div className="w-4&quot; title={globalThis.probe()} lang=&quot;x" data-mt-node="n9" data-mt-name="Box&quot; title={globalThis.probe()} lang=&quot; 2" data-mt-kind="frame" />"#;
    let created = d.edit(vec![paste(None, None, 0, 0, source)]).unwrap();
    let written = d.read(&created[0]);
    // Still the three attributes it came with, and no others: the class text
    // has a double quote, so it's written between single ones.
    assert!(
        written.contains(r#"className='w-4" title={globalThis.probe()} lang="x'"#),
        "{written}"
    );
    let board = d.h.core.sketch_board(d.stream, d.sketch).unwrap();
    let root = &board.drafts[0].root;
    assert_eq!(root.name, "Box\" title={globalThis.probe()} lang=\" 1");
    assert!(
        root.classes
            .iter()
            .flatten()
            .any(|class| class == "title={globalThis.probe()}"),
        "{:?}",
        root.classes
    );
}

#[test]
fn every_pasted_element_gets_an_id_of_its_own() {
    let d = drawn();
    // Its child's old id is the one the root is given.
    let created = d
        .edit(vec![paste(
            None,
            None,
            0,
            0,
            r#"<div data-mt-node="n3" data-mt-kind="frame"><p data-mt-node="n1" data-mt-kind="text">Hi</p></div>"#,
        )])
        .unwrap();
    assert_eq!(created, ["n1"]);
    let written = d.read("n1");
    assert_eq!(
        written.matches("data-mt-node=\"n1\"").count(),
        1,
        "{written}"
    );
    assert_eq!(
        written.matches("data-mt-node=\"n2\"").count(),
        1,
        "{written}"
    );
    assert!(!written.contains("\"n3\""), "{written}");
}
