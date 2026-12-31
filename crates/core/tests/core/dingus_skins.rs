use mergetray_core::actions::{Action, ActionOutcome, Actor};
use mergetray_core::dingus_skins::{DingusSkin, DingusSkinDraft};
use mergetray_core::ids::DingusSkinId;
use mergetray_core::request::{Request, Response};

use super::*;

const SOURCE: &str = "export default function skin(context) {\n  return { setMood() {}, whirl() {}, bounce() {}, resize() {}, setReducedMotion() {}, setFocused() {}, setAccent() {}, dispose() {} };\n}\n";
const PICTURE: &str = "data:image/png;base64,iVBORw0KGgo=";

fn save(h: &Harness, skin_id: Option<DingusSkinId>, name: &str) -> Result<DingusSkin, CoreError> {
    match h.dispatch(Action::SaveDingusSkin {
        skin_id,
        name: name.to_owned(),
        description: "A calm orb that pulses while it thinks".to_owned(),
        source: SOURCE.to_owned(),
        picture: PICTURE.to_owned(),
    })? {
        ActionOutcome::DingusSkinSaved { skin } => Ok(skin),
        other => panic!("expected DingusSkinSaved, got {other:?}"),
    }
}

fn listed(h: &Harness) -> mergetray_core::dingus_skins::DingusSkins {
    match h.core.handle(Request::DingusSkins).unwrap() {
        Response::DingusSkins(skins) => skins,
        other => panic!("expected DingusSkins, got {other:?}"),
    }
}

#[test]
fn skins_are_saved_chosen_renamed_and_deleted() {
    let h = harness();
    assert!(listed(&h).skins.is_empty());
    assert_eq!(listed(&h).active, None);

    let orb = save(&h, None, "  Orb  ").unwrap();
    assert_eq!(orb.name, "Orb");
    assert_eq!(orb.source, SOURCE);
    let cat = save(&h, None, "Cat").unwrap();
    let skins = listed(&h);
    assert_eq!(
        skins
            .skins
            .iter()
            .map(|skin| skin.name.as_str())
            .collect::<Vec<_>>(),
        ["Cat", "Orb"],
        "newest first"
    );
    // Saving doesn't put a skin on.
    assert_eq!(skins.active, None);

    let chosen = h
        .dispatch(Action::UseDingusSkin {
            skin_id: Some(orb.id),
        })
        .unwrap();
    assert!(
        matches!(chosen, ActionOutcome::DingusSkinChosen { skin_id: Some(id) } if id == orb.id)
    );
    assert_eq!(listed(&h).active, Some(orb.id));
    let _cat_on = h
        .dispatch(Action::UseDingusSkin {
            skin_id: Some(cat.id),
        })
        .unwrap();
    assert_eq!(listed(&h).active, Some(cat.id), "only one in use");

    // Refining a saved skin replaces it in place.
    let refined = save(&h, Some(cat.id), "Cat, louder").unwrap();
    assert_eq!(refined.id, cat.id);
    assert_eq!(refined.created_at, cat.created_at);
    assert_eq!(listed(&h).skins.len(), 2);
    assert_eq!(
        listed(&h).active,
        Some(cat.id),
        "still in use after a refine"
    );

    let renamed = h
        .dispatch(Action::RenameDingusSkin {
            skin_id: orb.id,
            name: "Moon".to_owned(),
        })
        .unwrap();
    assert!(matches!(renamed, ActionOutcome::DingusSkinSaved { ref skin } if skin.name == "Moon"));

    // Deleting the one in use goes back to the wizard.
    let deleted = h
        .dispatch(Action::DeleteDingusSkin { skin_id: cat.id })
        .unwrap();
    assert!(matches!(deleted, ActionOutcome::DingusSkinDeleted { skin_id } if skin_id == cat.id));
    let skins = listed(&h);
    assert_eq!(skins.active, None);
    assert_eq!(skins.skins.len(), 1);

    let wizard = h.dispatch(Action::UseDingusSkin { skin_id: None }).unwrap();
    assert!(matches!(
        wizard,
        ActionOutcome::DingusSkinChosen { skin_id: None }
    ));

    // The log keeps sizes, not the module or the picture.
    let log = h.core.action_log(50).unwrap();
    let saved = log
        .iter()
        .find(|entry| entry.kind == "save_dingus_skin")
        .unwrap();
    let arguments = saved.arguments.to_string();
    assert!(!arguments.contains("export default"), "{arguments}");
    assert!(!arguments.contains("base64"), "{arguments}");
    assert!(arguments.contains("sourceBytes"), "{arguments}");
}

#[test]
fn skins_that_break_the_contract_are_refused() {
    let h = harness();
    let attempt = |name: &str, source: &str, picture: &str| {
        h.dispatch(Action::SaveDingusSkin {
            skin_id: None,
            name: name.to_owned(),
            description: String::new(),
            source: source.to_owned(),
            picture: picture.to_owned(),
        })
    };
    assert!(attempt(" ", SOURCE, PICTURE).is_err(), "no name");
    assert!(
        attempt(&"n".repeat(61), SOURCE, PICTURE).is_err(),
        "long name"
    );
    assert!(attempt("Orb", "", PICTURE).is_err(), "no module");
    assert!(
        attempt("Orb", "function skin() {}", PICTURE).is_err(),
        "no default export"
    );
    for smuggled in [
        "import * as x from 'https://example.com/x.js';\nexport default function skin() {}",
        "export default async function skin() { await import('https://example.com'); }",
        "export default function skin() { importScripts('x.js'); }",
        "export default function skin() { require('fs'); }",
    ] {
        assert!(attempt("Orb", smuggled, PICTURE).is_err(), "{smuggled}");
    }
    // Words that merely contain "import" are fine.
    assert!(
        attempt(
            "Orb",
            "export default function skin() { const important = 1; return important; }",
            PICTURE
        )
        .is_ok()
    );
    assert!(attempt("Orb", SOURCE, "").is_err(), "no picture");
    assert!(
        attempt("Orb", SOURCE, "https://example.com/orb.png").is_err(),
        "a picture from elsewhere"
    );
    assert!(
        attempt("Orb", &"x".repeat(300 * 1024), PICTURE).is_err(),
        "a huge module"
    );

    let missing = DingusSkinId::generate();
    assert!(matches!(
        h.dispatch(Action::UseDingusSkin {
            skin_id: Some(missing)
        }),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        h.dispatch(Action::DeleteDingusSkin { skin_id: missing }),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        h.dispatch(Action::RenameDingusSkin {
            skin_id: missing,
            name: "Moon".to_owned()
        }),
        Err(CoreError::NotFound { .. })
    ));
    assert!(matches!(
        save(&h, Some(missing), "Ghost"),
        Err(CoreError::NotFound { .. })
    ));
}

#[test]
fn only_a_person_changes_skins() {
    let h = harness();
    let orb = save(&h, None, "Orb").unwrap();
    for actor in [Actor::Automation, Actor::Sync, Actor::Hook] {
        assert!(
            h.core
                .dispatch(
                    actor,
                    Action::UseDingusSkin {
                        skin_id: Some(orb.id)
                    }
                )
                .is_err()
        );
        assert!(
            h.core
                .dispatch(actor, Action::DeleteDingusSkin { skin_id: orb.id })
                .is_err()
        );
    }
    assert_eq!(listed(&h).active, None);
}

#[test]
fn skins_export_to_a_file_and_import_back() {
    let h = harness();
    let orb = save(&h, None, "Orb").unwrap();
    let file = match h
        .core
        .handle(Request::ExportDingusSkin { skin_id: orb.id })
        .unwrap()
    {
        Response::DingusSkinFile(file) => file,
        other => panic!("expected DingusSkinFile, got {other:?}"),
    };
    assert_eq!(file.file_name, "Orb.dingus-skin.json");
    let parsed: serde_json::Value = serde_json::from_str(&file.contents).unwrap();
    assert_eq!(parsed["format"], "mergetray-dingus-skin");
    assert_eq!(parsed["version"], 1);
    assert_eq!(parsed["source"], SOURCE);

    let imported = match h
        .dispatch(Action::ImportDingusSkin {
            contents: file.contents.clone(),
        })
        .unwrap()
    {
        ActionOutcome::DingusSkinSaved { skin } => skin,
        other => panic!("expected DingusSkinSaved, got {other:?}"),
    };
    assert_ne!(imported.id, orb.id, "an import is a new skin");
    assert_eq!(imported.name, "Orb");
    assert_eq!(imported.source, SOURCE);
    assert_eq!(listed(&h).skins.len(), 2);

    // Files that aren't skins, or skins that break the contract, are refused.
    assert!(
        h.dispatch(Action::ImportDingusSkin {
            contents: "{\"name\": \"Orb\"}".to_owned()
        })
        .is_err()
    );
    let mut smuggled = parsed.clone();
    smuggled["source"] = "import x from 'https://example.com';\nexport default x;".into();
    assert!(
        h.dispatch(Action::ImportDingusSkin {
            contents: smuggled.to_string()
        })
        .is_err()
    );
    let mut later = parsed;
    later["version"] = 2.into();
    assert!(
        h.dispatch(Action::ImportDingusSkin {
            contents: later.to_string()
        })
        .is_err()
    );
    // The log doesn't keep the file.
    let log = h.core.action_log(50).unwrap();
    let import = log
        .iter()
        .find(|entry| entry.kind == "import_dingus_skin")
        .unwrap();
    assert!(!import.arguments.to_string().contains("export default"));

    assert!(matches!(
        h.core.handle(Request::ExportDingusSkin {
            skin_id: DingusSkinId::generate()
        }),
        Err(CoreError::NotFound { .. })
    ));
}

fn generate(
    h: &Harness,
    description: &str,
    previous: Option<&str>,
    feedback: Option<&str>,
) -> Result<DingusSkinDraft, CoreError> {
    match h.core.handle(Request::GenerateDingusSkin {
        description: description.to_owned(),
        previous: previous.map(str::to_owned),
        feedback: feedback.map(str::to_owned),
    })? {
        Response::DingusSkinDraft(draft) => Ok(draft),
        other => panic!("expected DingusSkinDraft, got {other:?}"),
    }
}

#[test]
fn the_default_agent_writes_a_skin_from_a_description() {
    let h = harness();
    // The fake Codex answers `reply <text>` with the text.
    let draft = generate(&h, &format!("reply {SOURCE}"), None, None).unwrap();
    assert_eq!(draft.source.trim(), SOURCE.trim());
    assert!(draft.problems.is_empty(), "{:?}", draft.problems);

    // An answer that breaks the contract comes back with what's wrong, so the
    // maker can ask for a fix.
    let broken = generate(&h, "reply import x from 'y';", None, None).unwrap();
    assert!(!broken.problems.is_empty());

    // A revision is allowed without a new description when it says what to change.
    assert!(generate(&h, " ", None, None).is_err(), "nothing to go on");
    assert!(
        generate(&h, "An orb", Some(SOURCE), Some(" ")).is_err(),
        "no change asked"
    );
    assert!(
        generate(&h, "An orb", None, Some("Louder")).is_err(),
        "nothing to revise"
    );
}

#[test]
fn descriptions_and_changes_can_run_to_ten_thousand_characters() {
    let h = harness();
    let attempt = |description: String| {
        h.dispatch(Action::SaveDingusSkin {
            skin_id: None,
            name: "Orb".to_owned(),
            description,
            source: SOURCE.to_owned(),
            picture: PICTURE.to_owned(),
        })
    };
    // Counted in characters, so a long description in any script fits.
    let longest = "é".repeat(10_000);
    let saved = match attempt(longest.clone()).unwrap() {
        ActionOutcome::DingusSkinSaved { skin } => skin,
        other => panic!("expected DingusSkinSaved, got {other:?}"),
    };
    assert_eq!(saved.description, longest);
    assert!(attempt("é".repeat(10_001)).is_err());

    // A skin with the longest description still exports to a file that imports.
    let file = match h
        .core
        .handle(Request::ExportDingusSkin { skin_id: saved.id })
        .unwrap()
    {
        Response::DingusSkinFile(file) => file,
        other => panic!("expected DingusSkinFile, got {other:?}"),
    };
    assert!(
        h.dispatch(Action::ImportDingusSkin {
            contents: file.contents
        })
        .is_ok()
    );

    // Writing and revising take the same lengths; longer is refused before the agent runs.
    assert!(generate(&h, &"a".repeat(10_001), None, None).is_err());
    assert!(generate(&h, "An orb", Some(SOURCE), Some(&"a".repeat(10_001))).is_err());
    let long_ask = format!("reply {SOURCE}{}", " ".repeat(10_000 - 6 - SOURCE.len()));
    assert_eq!(long_ask.chars().count(), 10_000);
    assert!(generate(&h, &long_ask, None, None).is_ok());
    assert!(generate(&h, "An orb", Some(SOURCE), Some(&"a".repeat(10_000))).is_ok());
}

#[test]
fn a_skin_says_what_it_left_out_of_the_description() {
    let h = harness();
    let left_out = "/* Left out:\n - Eyes that follow the cursor: a skin doesn't get the pointer's position. The eyes glance around on their own instead.\n - A paper backdrop: a skin draws only itself.\n*/\n";
    let draft = generate(&h, &format!("reply {left_out}{SOURCE}"), None, None).unwrap();
    assert_eq!(
        draft.left_out,
        [
            "Eyes that follow the cursor: a skin doesn't get the pointer's position. The eyes glance around on their own instead.",
            "A paper backdrop: a skin draws only itself.",
        ]
    );
    assert!(draft.problems.is_empty(), "{:?}", draft.problems);

    // A saved skin keeps saying it.
    let saved = match h
        .dispatch(Action::SaveDingusSkin {
            skin_id: None,
            name: "Clip".to_owned(),
            description: "A paperclip".to_owned(),
            source: draft.source,
            picture: PICTURE.to_owned(),
        })
        .unwrap()
    {
        ActionOutcome::DingusSkinSaved { skin } => skin,
        other => panic!("expected DingusSkinSaved, got {other:?}"),
    };
    assert_eq!(saved.left_out.len(), 2);
    assert!(listed(&h).skins.iter().all(|skin| skin.left_out.len() == 2));

    // Nothing left out, nothing listed.
    assert!(
        generate(&h, &format!("reply {SOURCE}"), None, None)
            .unwrap()
            .left_out
            .is_empty()
    );
}

#[test]
fn a_skin_name_is_short_one_line_and_never_empty() {
    let h = harness();
    assert_eq!(save(&h, None, "  Hippy  ").unwrap().name, "Hippy");
    assert!(save(&h, None, &"n".repeat(24)).is_ok());
    assert!(save(&h, None, &"n".repeat(25)).is_err());
    assert!(save(&h, None, "Hip\npy").is_err());
    assert!(save(&h, None, "Hip\tpy").is_err());
    assert!(save(&h, None, " \n ").is_err());
    let orb = save(&h, None, "Orb").unwrap();
    assert!(
        h.dispatch(Action::RenameDingusSkin {
            skin_id: orb.id,
            name: "n".repeat(25),
        })
        .is_err()
    );
}

#[test]
fn the_assistant_answers_to_the_skin_name() {
    let h = harness();
    let named = |h: &Harness| {
        h.core
            .dingus_prompt()
            .unwrap()
            .parts
            .into_iter()
            .find(|part| part.title == "Name")
            .map(|part| part.text)
    };
    // In the wizard, he's Dingus, and nothing is added.
    assert_eq!(named(&h), None);
    let hippy = save(&h, None, "Hippy").unwrap();
    assert_eq!(named(&h), None, "saved but not in use");
    let _on = h
        .dispatch(Action::UseDingusSkin {
            skin_id: Some(hippy.id),
        })
        .unwrap();
    assert_eq!(
        named(&h).as_deref(),
        Some("The person has named you Hippy; answer to it.")
    );
    // The persona itself is left as the person wrote it.
    assert!(!h.core.dingus_prompt().unwrap().persona.customized);
    let _renamed = h
        .dispatch(Action::RenameDingusSkin {
            skin_id: hippy.id,
            name: "Clippy".to_owned(),
        })
        .unwrap();
    assert_eq!(
        named(&h).as_deref(),
        Some("The person has named you Clippy; answer to it.")
    );
    let _wizard = h.dispatch(Action::UseDingusSkin { skin_id: None }).unwrap();
    assert_eq!(named(&h), None);
}

#[test]
fn a_description_is_edited_without_touching_the_skin() {
    let h = harness();
    let orb = save(&h, None, "Orb").unwrap();
    h.clock.advance_millis(5000);
    let edited = match h
        .dispatch(Action::DescribeDingusSkin {
            skin_id: orb.id,
            description: "  A paperclip with big eyes  ".to_owned(),
        })
        .unwrap()
    {
        ActionOutcome::DingusSkinSaved { skin } => skin,
        other => panic!("expected DingusSkinSaved, got {other:?}"),
    };
    assert_eq!(edited.description, "A paperclip with big eyes");
    assert_eq!(edited.source, orb.source, "the module is untouched");
    assert_eq!(edited.picture, orb.picture);
    assert_eq!(edited.name, orb.name);
    assert!(edited.updated_at > orb.updated_at);

    // It can be cleared, but not made longer than a description can be.
    assert!(
        h.dispatch(Action::DescribeDingusSkin {
            skin_id: orb.id,
            description: String::new(),
        })
        .is_ok()
    );
    assert!(
        h.dispatch(Action::DescribeDingusSkin {
            skin_id: orb.id,
            description: "a".repeat(10_001),
        })
        .is_err()
    );
    assert!(matches!(
        h.dispatch(Action::DescribeDingusSkin {
            skin_id: DingusSkinId::generate(),
            description: "Ghost".to_owned(),
        }),
        Err(CoreError::NotFound { .. })
    ));
    for actor in [Actor::Automation, Actor::Sync, Actor::Hook] {
        assert!(
            h.core
                .dispatch(
                    actor,
                    Action::DescribeDingusSkin {
                        skin_id: orb.id,
                        description: "Taken over".to_owned(),
                    },
                )
                .is_err()
        );
    }
    let log = h.core.action_log(50).unwrap();
    assert!(log.iter().any(|entry| entry.kind == "describe_dingus_skin"));
}
