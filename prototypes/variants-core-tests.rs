//! Design variants: several takes side by side in one worktree, until a
//! person picks one and the rest leave the code.

use mergetray_core::events::EventPayload;
use mergetray_core::readiness::RuleId;
use mergetray_core::sessions::{Session, SessionItem, SessionState};
use mergetray_core::variants::{VariantInput, VariantSet, VariantSetState};

use super::*;

const SWITCH: &str = "// mergetray-variant: switch\n";

struct Takes {
    h: Harness,
    _fixture: CloneFixture,
    stream: StreamId,
    session: Session,
}

fn takes(name: &str) -> Takes {
    let h = harness();
    let fixture = h.register_clone(name);
    let stream = h.create("Design it", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply Ready").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    Takes {
        h,
        _fixture: fixture,
        stream,
        session,
    }
}

fn input(name: &str) -> VariantInput {
    VariantInput {
        name: name.to_owned(),
        description: format!("The {name} take"),
    }
}

impl Takes {
    fn agent(&self, action: Action) -> Result<ActionOutcome, CoreError> {
        self.h.core.dispatch(
            Actor::Agent {
                session_id: self.session.id,
            },
            action,
        )
    }

    fn person(&self, action: Action) -> Result<ActionOutcome, CoreError> {
        self.h.dispatch(action)
    }

    fn path(&self) -> PathBuf {
        self.h
            .detail(self.stream)
            .environment
            .unwrap()
            .environment
            .path
            .into()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.path().join(file), text).unwrap();
    }

    fn remove(&self, file: &str) {
        std::fs::remove_file(self.path().join(file)).unwrap();
    }

    fn start(&self, count: u8) -> Result<ActionOutcome, CoreError> {
        self.agent(Action::StartVariants {
            stream_id: self.stream,
            request: "Takes on the header".to_owned(),
            count,
        })
    }

    fn show(&self, names: &[&str]) -> Result<ActionOutcome, CoreError> {
        self.agent(Action::ShowVariants {
            stream_id: self.stream,
            route: "/settings?tab=team".to_owned(),
            variants: names.iter().map(|name| input(name)).collect(),
        })
    }

    fn pick(&self, variant: &str) -> Action {
        Action::PickVariant {
            stream_id: self.stream,
            variant: variant.to_owned(),
            note: None,
        }
    }

    fn finish(&self) -> Result<ActionOutcome, CoreError> {
        self.agent(Action::FinishVariants {
            stream_id: self.stream,
        })
    }

    fn confirm(&self) -> Action {
        Action::ConfirmVariants {
            stream_id: self.stream,
        }
    }

    fn discard(&self) -> Action {
        Action::DiscardVariants {
            stream_id: self.stream,
        }
    }

    /// Three takes, built and shown.
    fn ready(&self) {
        let _started = self.start(3).unwrap();
        self.write("variants.ts", SWITCH);
        let _shown = self.show(&["Split", "Editorial", "Dense"]).unwrap();
    }

    fn open(&self) -> Option<VariantSet> {
        self.h.detail(self.stream).variants
    }

    fn state(&self) -> Option<VariantSetState> {
        self.open().map(|set| set.state)
    }

    fn git(&self, args: &[&str]) -> String {
        git_output(&self.path(), args)
    }
}

fn set_of(outcome: ActionOutcome) -> VariantSet {
    match outcome {
        ActionOutcome::VariantsChanged { set, .. } => *set,
        other => panic!("unexpected outcome {other:?}"),
    }
}

#[test]
fn an_agents_variants_go_from_building_to_picked() {
    let t = takes("variants-flow");
    assert_eq!(t.open(), None);

    let started = set_of(t.start(3).unwrap());
    assert_eq!(started.state, VariantSetState::Building);
    assert_eq!(started.session_id, t.session.id);
    assert_eq!(t.state(), Some(VariantSetState::Building));

    t.write("variants.ts", SWITCH);
    let shown = set_of(t.show(&["Split", "Editorial", "Dense"]).unwrap());
    assert_eq!(shown.state, VariantSetState::Ready);
    assert_eq!(shown.route, "/settings?tab=team");
    let keys: Vec<_> = shown.variants.iter().map(|v| v.key.as_str()).collect();
    assert_eq!(keys, ["a", "b", "c"]);
    assert_eq!(shown.variants[1].name, "Editorial");

    // Showing again replaces the list, for changes asked for along the way.
    let again = set_of(t.show(&["Split", "Editorial"]).unwrap());
    assert_eq!(again.id, started.id);
    assert_eq!(again.variants.len(), 2);

    // "Go with B" in chat is enough: no approval.
    let picked = set_of(t.agent(t.pick("b")).unwrap());
    assert_eq!(picked.state, VariantSetState::CleaningUp);
    assert_eq!(picked.pick.as_deref(), Some("b"));

    t.remove("variants.ts");
    let finished = set_of(t.finish().unwrap());
    assert_eq!(finished.state, VariantSetState::Confirming);

    let confirmed = set_of(t.person(t.confirm()).unwrap());
    assert_eq!(confirmed.state, VariantSetState::Picked);
    assert_eq!(t.open(), None);

    let pick_record = t.h.log("pick_variant").remove(0);
    assert_eq!(pick_record.status, ActionStatus::Succeeded);
    assert_eq!(pick_record.actor_session_id, Some(t.session.id));
    assert_eq!(pick_record.stream_id, Some(t.stream));
    assert!(t.h.detail(t.stream).events.iter().any(|event| {
        event.action_id == Some(pick_record.id)
            && matches!(
                &event.payload,
                EventPayload::VariantsChanged { state: VariantSetState::CleaningUp, variant, .. }
                    if variant.as_deref() == Some("Editorial")
            )
    }));

    // Closed sets stay out of the way of a new one.
    assert_eq!(
        set_of(t.start(2).unwrap()).state,
        VariantSetState::Building
    );
}

#[test]
fn snapshots_hold_everything_and_leave_the_worktree_alone() {
    let t = takes("variants-snapshot");
    t.write("staged.txt", "staged\n");
    let _added = t.git(&["add", "staged.txt"]);
    let _started = t.start(3).unwrap();
    let before = t.open().unwrap();

    t.write("variants.ts", SWITCH);
    t.write("staged.txt", "staged, then edited\n");
    let _shown = t.show(&["Split", "Editorial"]).unwrap();
    let status = t.git(&["status", "--porcelain"]);
    let picked = set_of(t.agent(t.pick("a")).unwrap());

    assert_eq!(t.git(&["status", "--porcelain"]), status);
    let head = t.git(&["rev-parse", "HEAD"]);
    for (name, file, text) in [
        ("before", "staged.txt", "staged"),
        ("picked", "staged.txt", "staged, then edited"),
        ("picked", "variants.ts", SWITCH.trim()),
    ] {
        let reference = format!("refs/mergetray/variants/{}/{name}", picked.id);
        assert_eq!(
            t.git(&["show", &format!("{reference}:{file}")]).trim(),
            text
        );
        assert_eq!(
            t.git(&["rev-parse", &format!("{reference}^")]).trim(),
            head.trim()
        );
    }
    let files = t.git(&["ls-tree", "--name-only", &before.before]);
    assert!(!files.contains("variants.ts"), "{files}");
}

#[test]
fn a_snapshot_records_deleted_files() {
    let t = takes("variants-deleted");
    t.write("gone.txt", "here\n");
    let _added = t.git(&["add", "gone.txt"]);
    let _committed = t.git(&["commit", "-q", "-m", "Add a file"]);
    t.remove("gone.txt");
    let set = set_of(t.start(2).unwrap());
    let files = t.git(&["ls-tree", "--name-only", &set.before]);
    assert!(!files.contains("gone.txt"), "{files}");
}

#[test]
fn steps_out_of_order_are_refused() {
    let t = takes("variants-order");
    for refused in [
        t.show(&["A", "B"]),
        t.agent(t.pick("a")),
        t.finish(),
        t.person(t.confirm()),
        t.person(t.discard()),
    ] {
        assert!(refused.is_err(), "{refused:?}");
    }

    let _started = t.start(3).unwrap();
    for refused in [t.start(3), t.agent(t.pick("a")), t.finish(), t.person(t.confirm())] {
        assert!(refused.is_err(), "{refused:?}");
    }
    assert_eq!(t.state(), Some(VariantSetState::Building));

    t.write("variants.ts", SWITCH);
    let _shown = t.show(&["A", "B"]).unwrap();
    for refused in [t.finish(), t.person(t.confirm()), t.agent(t.pick("c"))] {
        assert!(refused.is_err(), "{refused:?}");
    }
    assert_eq!(t.state(), Some(VariantSetState::Ready));

    let _picked = t.agent(t.pick("B")).unwrap();
    assert!(t.show(&["A", "B"]).is_err());
}

#[test]
fn a_set_needs_two_to_four_takes_a_marker_and_a_local_route() {
    let t = takes("variants-limits");
    assert!(t.start(1).is_err());
    assert!(t.start(5).is_err());
    let _started = t.start(2).unwrap();

    let unmarked = t.show(&["A", "B"]).unwrap_err();
    assert!(
        unmarked.to_string().contains("mergetray-variant"),
        "{unmarked}"
    );
    t.write("variants.ts", SWITCH);
    assert!(t.show(&["A"]).is_err());
    assert!(t.show(&["A", "B", "C", "D", "E"]).is_err());
    assert!(t.show(&["A", " "]).is_err());
    for route in ["https://example.com/", "//example.com/", "settings"] {
        let refused = t.agent(Action::ShowVariants {
            stream_id: t.stream,
            route: route.to_owned(),
            variants: vec![input("A"), input("B")],
        });
        assert!(refused.is_err(), "{route}");
    }
    assert!(t.show(&["A", "B"]).is_ok());
}

#[test]
fn a_stream_without_a_repository_cant_have_variants() {
    let h = harness();
    let stream = h.create("Loose folder", None, None);
    let (session, _) = h.start_session(stream, "reply Ready").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let refused = h.core.dispatch(
        Actor::Agent {
            session_id: session.id,
        },
        Action::StartVariants {
            stream_id: stream,
            request: "Takes".to_owned(),
            count: 3,
        },
    );
    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn only_the_streams_own_agent_builds_and_only_a_person_confirms() {
    let t = takes("variants-actors");
    let by_person = t.person(Action::StartVariants {
        stream_id: t.stream,
        request: "Takes".to_owned(),
        count: 3,
    });
    assert!(by_person.is_err());

    t.ready();
    let other = t.h.create("Other", Some(t._fixture.repository), None);
    let (elsewhere, _) = t.h.start_session(other, "reply Elsewhere").unwrap();
    let _idle = t.h.wait_for_state(elsewhere.id, SessionState::Idle);
    let outsider = Actor::Agent {
        session_id: elsewhere.id,
    };
    for action in [t.pick("a"), t.discard()] {
        assert!(t.h.core.dispatch(outsider, action).is_err());
    }

    let _picked = t.agent(t.pick("a")).unwrap();
    t.remove("variants.ts");
    let _finished = t.finish().unwrap();
    assert!(t.agent(t.confirm()).is_err());
    assert_eq!(t.state(), Some(VariantSetState::Confirming));
}

#[test]
fn use_on_the_canvas_asks_the_agent_to_clean_up() {
    let t = takes("variants-use");
    t.ready();
    let outcome = t
        .person(Action::PickVariant {
            stream_id: t.stream,
            variant: "b".to_owned(),
            note: Some("Keep A's header".to_owned()),
        })
        .unwrap();
    assert!(
        matches!(&outcome, ActionOutcome::SessionUpdated { session, .. } if session.id == t.session.id),
        "{outcome:?}"
    );
    let detail = t.h.wait_for_state(t.session.id, SessionState::Idle);
    let prompt = detail
        .items
        .iter()
        .rev()
        .find_map(|record| match &record.item {
            SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .unwrap();
    for part in ["Editorial", "Keep A's header", "finish_variants"] {
        assert!(prompt.contains(part), "{prompt}");
    }
    let set = t.open().unwrap();
    assert_eq!(set.state, VariantSetState::CleaningUp);
    assert!(set.picked.is_some());
}

#[test]
fn use_on_the_canvas_waits_for_the_agent_to_stop() {
    let t = takes("variants-busy");
    t.ready();
    let _working = t.h.follow_up(t.session.id, "hang").unwrap();
    let _state = t.h.wait_for_state(t.session.id, SessionState::Working);
    let refused = t.person(t.pick("b")).unwrap_err();
    assert!(
        matches!(refused, CoreError::Conflict { .. }),
        "{refused:?}"
    );
    let set = t.open().unwrap();
    assert_eq!(set.state, VariantSetState::Ready);
    assert_eq!(set.pick, None);

    // The agent itself can: its own turn is what's running.
    let picked = set_of(t.agent(t.pick("b")).unwrap());
    assert!(picked.picked.is_some());
}

#[test]
fn finishing_names_the_files_that_still_have_markers() {
    let t = takes("variants-leftovers");
    // A project may use the words itself; only what the set added counts.
    t.write("notes.md", "We once used mergetray-variant here.\n");
    t.ready();
    let _picked = t.agent(t.pick("a")).unwrap();
    let refused = t.finish().unwrap_err().to_string();
    assert!(refused.contains("variants.ts"), "{refused}");
    assert!(!refused.contains("notes.md"), "{refused}");
    assert_eq!(t.state(), Some(VariantSetState::CleaningUp));
    t.remove("variants.ts");
    assert_eq!(
        set_of(t.finish().unwrap()).state,
        VariantSetState::Confirming
    );
}

#[test]
fn another_take_can_be_picked_after_cleaning_up() {
    let t = takes("variants-repick");
    t.ready();
    let first = set_of(t.agent(t.pick("a")).unwrap());
    t.remove("variants.ts");
    let _finished = t.finish().unwrap();
    // Every take is gone from the code by now; the snapshot still has them.
    let second = set_of(t.agent(t.pick("c")).unwrap());
    assert_eq!(second.state, VariantSetState::CleaningUp);
    assert_eq!(second.pick.as_deref(), Some("c"));
    assert_eq!(second.picked, first.picked);
}

#[test]
fn discarding_removes_every_take_without_a_confirmation() {
    let t = takes("variants-discard");
    t.ready();
    let discarded = set_of(t.agent(t.discard()).unwrap());
    assert_eq!(discarded.state, VariantSetState::CleaningUp);
    assert_eq!(discarded.pick, None);
    assert!(discarded.picked.is_some());
    assert!(t.finish().is_err());
    t.remove("variants.ts");
    assert_eq!(
        set_of(t.finish().unwrap()).state,
        VariantSetState::Discarded
    );
    assert_eq!(t.open(), None);
}

#[test]
fn a_person_can_close_a_set_whose_cleanup_stalled() {
    let t = takes("variants-stalled");
    t.ready();
    let _picked = t.agent(t.pick("a")).unwrap();
    assert_eq!(
        set_of(t.person(t.confirm()).unwrap()).state,
        VariantSetState::Picked
    );
    assert_eq!(t.open(), None);
}

#[test]
fn nothing_ships_while_a_set_is_open() {
    let t = takes("variants-guard");
    t.ready();
    let create = || Action::CreatePullRequest {
        stream_id: t.stream,
        title: "Ship it".to_owned(),
        body: String::new(),
        draft: false,
        commit_remaining: true,
    };
    let refused = t.person(create()).unwrap_err().to_string();
    assert!(refused.contains("variant"), "{refused}");
    let commit = t
        .person(Action::CommitChanges {
            stream_id: t.stream,
            paths: vec!["variants.ts".to_owned()],
            title: "Commit".to_owned(),
            body: String::new(),
        })
        .unwrap_err()
        .to_string();
    assert!(commit.contains("variant"), "{commit}");
    assert!(t.h.github.created.lock().unwrap().is_empty());

    let _picked = t.agent(t.pick("a")).unwrap();
    t.write("variants.ts", "export {};\n");
    let _finished = t.finish().unwrap();
    assert!(t.person(create()).is_err());
    let _confirmed = t.person(t.confirm()).unwrap();
    let _created = t.person(create()).unwrap();
}

#[test]
fn an_open_pull_request_isnt_pushed_or_merged_while_a_set_is_open() {
    let t = takes("variants-open-pr");
    t.write("feature.txt", "feature\n");
    let _created = t
        .person(Action::CreatePullRequest {
            stream_id: t.stream,
            title: "Feature".to_owned(),
            body: String::new(),
            draft: false,
            commit_remaining: true,
        })
        .unwrap();
    t.ready();
    for action in [
        Action::PushPullRequest {
            stream_id: t.stream,
        },
        Action::UpdatePullRequest {
            stream_id: t.stream,
            title: "More".to_owned(),
            body: String::new(),
        },
        Action::MergePullRequest {
            stream_id: t.stream,
            method: None,
            leave_local_work: true,
            when_ready: false,
        },
    ] {
        let refused = t.person(action).unwrap_err().to_string();
        assert!(refused.contains("variant"), "{refused}");
    }
    assert!(t.h.github.merges.lock().unwrap().is_empty());
}

#[test]
fn the_next_step_follows_the_set() {
    let t = takes("variants-next");
    let rule = || t.h.detail(t.stream).summary.readiness.rule;
    t.ready();
    assert_eq!(rule(), RuleId::VariantsReady);
    let _picked = t.agent(t.pick("a")).unwrap();
    assert_eq!(rule(), RuleId::VariantsCleanup);
    t.write("variants.ts", "export {};\n");
    let _finished = t.finish().unwrap();
    assert_eq!(rule(), RuleId::VariantsConfirm);
    let _confirmed = t.person(t.confirm()).unwrap();
    assert!(!matches!(
        rule(),
        RuleId::VariantsReady | RuleId::VariantsCleanup | RuleId::VariantsConfirm
    ));
}

#[test]
fn an_automatic_workflow_waits_for_the_pick() {
    let h = harness();
    let fixture = h.register_clone("variants-workflow");
    let stream = h.create("Design it", Some(fixture.repository), None);
    h.attach_semi_automatic(stream);
    let outcome = h
        .dispatch(Action::StartStreamWork {
            approval_level: None,
            stream_id: stream,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            rows: 0,
            cols: 0,
            model: None,
            effort: None,
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = outcome else {
        panic!("Build it starts a session");
    };
    let t = Takes {
        h,
        _fixture: fixture,
        stream,
        session: *session,
    };
    t.ready();
    let _idle = t.h.wait_for_state(t.session.id, SessionState::Idle);
    let sessions = || t.h.detail(stream).sessions.len();
    for _ in 0..3 {
        let _pass = t.h.core.run_workflows();
    }
    assert_eq!(sessions(), 1, "a review started on undecided variants");

    let _picked = t.agent(t.pick("a")).unwrap();
    t.write("variants.ts", "export {};\n");
    let _finished = t.finish().unwrap();
    let _confirmed = t.person(t.confirm()).unwrap();
    wait_until("the review to start", || {
        let _pass = t.h.core.run_workflows();
        sessions() == 2
    });
}

#[test]
fn trying_variations_asks_the_streams_agent() {
    let t = takes("variants-try");
    let request = |count| Action::TryVariants {
        stream_id: t.stream,
        request: "The settings header".to_owned(),
        count,
        route: "/settings".to_owned(),
    };
    assert!(t.person(request(9)).is_err());
    let outcome = t.person(request(3)).unwrap();
    assert!(
        matches!(&outcome, ActionOutcome::SessionUpdated { session, .. } if session.id == t.session.id),
        "{outcome:?}"
    );
    let detail = t.h.wait_for_state(t.session.id, SessionState::Idle);
    let asked = detail.items.iter().any(|record| {
        matches!(&record.item, SessionItem::UserMessage { text }
            if text.contains("start_variants")
                && text.contains("The settings header")
                && text.contains("/settings"))
    });
    assert!(asked);

    // Without a session to continue, it starts one.
    let fresh = t.h.create("Fresh", Some(t._fixture.repository), None);
    let outcome = t
        .person(Action::TryVariants {
            stream_id: fresh,
            request: "The header".to_owned(),
            count: 2,
            route: String::new(),
        })
        .unwrap();
    assert!(matches!(outcome, ActionOutcome::SessionStarted { .. }));

    t.ready();
    assert!(t.person(request(3)).is_err(), "a set is already open");
}

#[test]
fn a_set_survives_a_restart() {
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let database = worktrees.path().join("variants.sqlite");
    let open = || {
        Arc::new(
            Core::open(
                &database,
                deps(github.clone(), clock.clone(), worktrees.path()),
            )
            .unwrap(),
        )
    };
    let h = Harness {
        core: open(),
        github: github.clone(),
        clock: clock.clone(),
        dirs: Vec::new(),
        worktrees: tempfile::tempdir().unwrap(),
    };
    let fixture = h.register_clone("variants-restart");
    let stream = h.create("Design it", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "reply Ready").unwrap();
    let _idle = h.wait_for_state(session.id, SessionState::Idle);
    let t = Takes {
        h,
        _fixture: fixture,
        stream,
        session,
    };
    t.ready();
    let _picked = t.agent(t.pick("b")).unwrap();
    let saved = t.open().unwrap();
    drop(t);

    let core = open();
    assert_eq!(core.stream_detail(stream).unwrap().variants, Some(saved));
}

#[test]
fn agents_learn_the_standard_from_the_tools() {
    use super::external_actions::{body, mcp_request, read_thread_token, tool};
    use mergetray_core::external_actions::ControlServer;
    use serde_json::json;

    let h = harness();
    let fixture = h.register_clone("variants-mcp");
    let socket = h.worktrees.path().join("signals.control.sock");
    let _server = ControlServer::start(Arc::clone(&h.core), socket.clone()).unwrap();
    let stream = h.create("Design it", Some(fixture.repository), None);
    let (session, _) = h.start_session(stream, "hang").unwrap();
    assert!(
        session.brief.contains("start_variants"),
        "{}",
        session.brief
    );
    let _working = h.wait_for_state(session.id, SessionState::Working);
    let token = read_thread_token(&sessions::thread_start_params(&session));

    let listed = mcp_request(
        &socket,
        &token,
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .to_string();
    for name in [
        "start_variants",
        "show_variants",
        "pick_variant",
        "discard_variants",
        "finish_variants",
    ] {
        assert!(listed.contains(name), "{name}");
    }
    assert!(!listed.contains("confirm_variants"));

    let call = |name: &str, args: serde_json::Value| body(&tool(&socket, &token, name, &args));
    let started = call(
        "start_variants",
        json!({"request": "Takes on the header", "count": 3}),
    );
    assert!(
        started["instructions"]
            .as_str()
            .unwrap()
            .contains("window.name"),
        "{started}"
    );
    let path = h.detail(stream).environment.unwrap().environment.path;
    let switch = Path::new(&path).join("variants.ts");
    std::fs::write(&switch, SWITCH).unwrap();
    let shown = call(
        "show_variants",
        json!({"route": "/", "variants": [
            {"name": "Split", "description": "Two columns"},
            {"name": "Editorial", "description": "One column"},
        ]}),
    );
    assert_eq!(shown["variants"][1]["key"], "b");
    let picked = call("pick_variant", json!({"variant": "b"}));
    let instructions = picked["instructions"].as_str().unwrap();
    assert!(instructions.contains("finish_variants"), "{picked}");
    assert!(
        instructions.contains("refs/mergetray/variants/"),
        "{picked}"
    );
    std::fs::remove_file(switch).unwrap();
    assert_eq!(call("finish_variants", json!({}))["state"], "confirming");
}
