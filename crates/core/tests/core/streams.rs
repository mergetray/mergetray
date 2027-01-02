//! Repositories, streams, sources, and attention.

use mergetray_core::actions::CommentChange;
use mergetray_core::domain::LinkedSource;
use mergetray_core::ids::LinkId;
use mergetray_core::readiness::{CallToAction, ReadinessCategory, ReadinessTarget, RuleId};

use super::*;

fn create_untitled(
    h: &Harness,
    actor: Actor,
    intent: &str,
    repository_id: Option<RepositoryId>,
) -> Result<Stream, CoreError> {
    match h.core.dispatch(
        actor,
        Action::CreateStream {
            title: String::new(),
            intent: intent.to_owned(),
            repository_id,
            parent_id: None,
            source: None,
            local_checkout: false,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        },
    )? {
        ActionOutcome::StreamCreated { stream } => Ok(stream),
        other => panic!("expected stream, got {other:?}"),
    }
}

#[test]
fn unnamed_stream_is_created_at_once_and_named_afterwards() {
    let mut h = harness();
    let repository_id = h.register("git@github.com:acme/widgets.git");
    let stream = create_untitled(
        &h,
        Actor::Human,
        "reply Investigate checkout\nMore detail",
        Some(repository_id),
    )
    .unwrap();
    // Creation never waits on a model: the intent's first line comes first.
    assert_eq!(stream.title, "reply Investigate checkout");
    assert_eq!(h.core.action_log(1).unwrap()[0].kind, "create_stream");

    assert_eq!(h.core.name_pending(), 1);
    let detail = h.detail(stream.id);
    assert_eq!(detail.summary.stream.title, "Investigate checkout");
    assert!(detail.events.iter().any(|event| matches!(
        &event.payload,
        EventPayload::StreamNamed { title } if title == "Investigate checkout"
    )));
    let action = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(action.kind, "name_stream");
    assert_eq!(action.actor, ActorKind::Sync);
    assert_eq!(action.status, ActionStatus::Succeeded);
    assert_eq!(h.core.name_pending(), 0);
}

#[test]
fn registers_a_github_clone_with_log_and_event() {
    let mut h = harness();
    let id = h.register("git@github.com:acme/widgets.git");
    let repositories = h.core.list_repositories().unwrap();
    assert_eq!(repositories.len(), 1);
    let view = &repositories[0];
    assert_eq!(view.repository.id, id);
    assert_eq!(view.repository.to_string(), "acme/widgets");
    assert_eq!(view.repository.default_branch, "main");
    assert_eq!(view.health, RepositoryHealth::Ok);
    let inspection = h
        .core
        .inspect_repository(&view.repository.clone_path)
        .unwrap();
    assert!(inspection.has_origin_remote);
    assert_eq!(inspection.repo, view.repository.repo);

    let log = h.core.action_log(10).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].kind, "register_repository");
    assert_eq!(log[0].actor, ActorKind::Human);
    assert_eq!(log[0].status, ActionStatus::Succeeded);
    assert_eq!(log[0].repository_id, Some(id));
}

#[test]
fn rejects_folders_that_are_not_registrable_clones() {
    let h = harness();
    let plain = tempfile::tempdir().unwrap();
    let detached = make_repo(None, false);
    git(detached.path(), &["checkout", "--detach", "-q"]);
    let detached_non_github = make_repo(Some("https://gitlab.com/acme/widgets.git"), false);
    git(detached_non_github.path(), &["checkout", "--detach", "-q"]);
    let main = make_repo(Some("https://github.com/acme/widgets.git"), true);
    let worktree_parent = tempfile::tempdir().unwrap();
    let worktree = worktree_parent.path().join("wt");
    git(
        main.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            worktree.to_str().unwrap(),
        ],
    );

    for (path, expected) in [
        (path_of(&plain), "not a git repository"),
        (path_of(&detached), "checked-out branch"),
        (path_of(&detached_non_github), "checked-out branch"),
        (worktree.to_str().unwrap().to_owned(), "linked git worktree"),
        ("relative/path".to_owned(), "full path"),
        ("/definitely/not/here".to_owned(), "no folder"),
    ] {
        let error = h.core.inspect_repository(&path).unwrap_err().to_string();
        assert!(error.contains(expected), "{path}: {error}");
    }
}

#[test]
fn creates_ideas_and_cross_repository_children() {
    let mut h = harness();
    let widgets = h.register("https://github.com/acme/widgets");
    let gadgets = h.register("https://github.com/acme/gadgets");

    let parent = h.create("Launch v2", None, None);
    let child_a = h.create("Widgets part", Some(widgets), Some(parent));
    let _child_b = h.create("Gadgets part", Some(gadgets), Some(parent));
    let grandchild = h.create("Widgets detail", Some(widgets), Some(child_a));

    let detail = h.core.stream_detail(grandchild).unwrap();
    let ancestry: Vec<_> = detail
        .ancestors
        .iter()
        .map(|s| s.stream.title.as_str())
        .collect();
    assert_eq!(ancestry, ["Launch v2", "Widgets part"]);
    assert_eq!(detail.summary.stream.origin, StreamOrigin::User);

    let parent_detail = h.core.stream_detail(parent).unwrap();
    let children = parent_detail
        .descendants
        .iter()
        .filter(|descendant| descendant.depth == 1)
        .count();
    assert_eq!(children, 2);
    assert!(parent_detail.repository.is_none());
    assert!(matches!(
        parent_detail.events.last().map(|e| &e.payload),
        Some(EventPayload::StreamCreated { .. })
    ));
}

fn create_from_issue(
    h: &Harness,
    title: &str,
    repository: Option<RepositoryId>,
    number: u32,
) -> Stream {
    match h
        .dispatch(Action::CreateStream {
            title: title.to_owned(),
            intent: String::new(),
            repository_id: repository,
            parent_id: None,
            source: Some(SourceInput::GithubIssue {
                issue: issue(number),
            }),
            local_checkout: false,
            kind: Some(mergetray_core::domain::StreamKind::Delivery),
        })
        .unwrap()
    {
        ActionOutcome::StreamCreated { stream } => stream,
        other => panic!("unexpected outcome {other:?}"),
    }
}

#[test]
fn a_stream_can_link_several_issues_but_each_only_once() {
    let mut h = harness();
    let repository = h.register("https://github.com/acme/widgets");
    h.github.add_issue(&issue(12), "Checkout crashes");
    h.github.add_issue(&issue(13), "Coupon total is wrong");
    let stream = create_from_issue(&h, "Fix coupons", Some(repository), 12);

    let link = |number| {
        h.dispatch(Action::LinkSource {
            stream_id: stream.id,
            source: SourceInput::GithubIssue {
                issue: issue(number),
            },
        })
    };
    let ActionOutcome::SourceLinked { link: linked, .. } = link(13).unwrap() else {
        panic!("expected a link");
    };
    assert_eq!(linked.role, LinkRole::Related);

    let duplicate = ApiError::from(link(12).unwrap_err());
    assert_eq!(duplicate.kind, ApiErrorKind::Conflict);
    let missing = link(404);
    assert!(matches!(missing, Err(CoreError::Source(_))));

    let detail = h.core.stream_detail(stream.id).unwrap();
    let references: Vec<_> = detail.links.iter().map(|l| l.source.reference()).collect();
    assert_eq!(references, ["acme/widgets#12", "acme/widgets#13"]);
    // The origin reference stays the issue the stream started from.
    assert_eq!(
        detail.summary.origin_reference.as_deref(),
        Some("acme/widgets#12")
    );
    let linked_events = detail
        .events
        .iter()
        .filter(|event| matches!(event.payload, EventPayload::SourceLinked { .. }))
        .count();
    assert_eq!(linked_events, 2);

    let removed = h
        .dispatch(Action::UnlinkSource {
            stream_id: stream.id,
            link_id: linked.id,
        })
        .unwrap();
    assert!(matches!(removed, ActionOutcome::SourceUnlinked { .. }));
    assert_eq!(h.core.stream_detail(stream.id).unwrap().links.len(), 1);
    assert!(
        h.core
            .stream_detail(stream.id)
            .unwrap()
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::SourceUnlinked { .. }))
    );
    let error = h
        .dispatch(Action::UnlinkSource {
            stream_id: stream.id,
            link_id: linked.id,
        })
        .unwrap_err();
    assert_eq!(ApiError::from(error).kind, ApiErrorKind::NotFound);
    assert_eq!(
        h.core.action_log(2).unwrap()[0].status,
        ActionStatus::Failed
    );
}

fn link_issue(h: &Harness, actor: Actor, stream_id: StreamId, issue: IssueRef) -> Stream {
    let source = SourceInput::GithubIssue { issue };
    match h
        .core
        .dispatch(actor, Action::LinkSource { stream_id, source })
        .unwrap()
    {
        ActionOutcome::SourceLinked { stream, .. } => stream,
        other => panic!("unexpected outcome {other:?}"),
    }
}

fn start_codex(h: &Harness, stream_id: StreamId) -> mergetray_core::sessions::Session {
    match h
        .dispatch(Action::StartSession {
            approval_level: None,
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            provider: mergetray_core::sessions::SessionProvider::Codex,
            stream_id,
            prompt: "reply hello".to_owned(),
            spoken: false,
            files: Vec::new(),
            model: None,
            effort: None,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("unexpected outcome {other:?}"),
    }
}

#[test]
fn linking_the_first_issue_moves_an_unstarted_stream_to_its_repository() {
    let mut h = harness();
    let widgets = h.register("https://github.com/acme/widgets");
    let gadgets = h.register("https://github.com/acme/gadgets");
    let other = |name: &str| IssueRef {
        repo: RepoRef::new("acme", name).unwrap(),
        number: 7,
    };
    h.github.add_issue(&issue(12), "Checkout crashes");
    h.github.add_issue(&other("gadgets"), "Gadget jams");
    h.github.add_issue(&other("unregistered"), "Elsewhere");

    // From another repository, or from none.
    for from in [Some(gadgets), None] {
        let id = h.create("Untitled", from, None);
        let stream = link_issue(&h, Actor::Human, id, issue(12));
        assert_eq!(stream.repository_id, Some(widgets));
        let detail = h.detail(id);
        assert_eq!(detail.summary.stream.repository_id, Some(widgets));
        assert!(detail.attached_workflow.run.is_some());
        assert!(detail.events.iter().any(|event| matches!(
            event.payload,
            EventPayload::StreamMoved { from: was, to } if was == from && to == Some(widgets)
        )));

        // A second issue leaves the repository alone.
        let stream = link_issue(&h, Actor::Human, id, other("gadgets"));
        assert_eq!(stream.repository_id, Some(widgets));
    }

    // Already there: nothing moves.
    let there = h.create("There", Some(widgets), None);
    let _stream = link_issue(&h, Actor::Human, there, issue(12));
    assert!(
        !h.detail(there)
            .events
            .iter()
            .any(|event| matches!(event.payload, EventPayload::StreamMoved { .. }))
    );

    // MergeTray doesn't have the issue's repository.
    let unmatched = h.create("Unmatched", Some(gadgets), None);
    let stream = link_issue(&h, Actor::Human, unmatched, other("unregistered"));
    assert_eq!(stream.repository_id, Some(gadgets));

    // An agent chooses repositories itself, with its own move.
    let root = h.create("Agent", None, None);
    let session = start_codex(&h, root);
    let child = h.create("Child", Some(gadgets), Some(root));
    let actor = Actor::Agent {
        session_id: session.id,
    };
    let stream = link_issue(&h, actor, child, issue(12));
    assert_eq!(stream.repository_id, Some(gadgets));
}

#[test]
fn linking_an_issue_leaves_a_started_stream_in_its_repository() {
    let mut h = harness();
    let _widgets = h.register("https://github.com/acme/widgets");
    let fixture = h.register_clone("started");
    let started = fixture.repository;
    h.github.add_issue(&issue(12), "Checkout crashes");
    let id = h.create("Started", Some(started), None);
    let _environment = h
        .dispatch(Action::EnsureEnvironment { stream_id: id })
        .unwrap();

    let stream = link_issue(&h, Actor::Human, id, issue(12));
    assert_eq!(stream.repository_id, Some(started));
    assert_eq!(h.detail(id).links.len(), 1);

    // A session without a repository has started too.
    let idea = h.create("Idea", None, None);
    let _session = start_codex(&h, idea);
    let stream = link_issue(&h, Actor::Human, idea, issue(12));
    assert_eq!(stream.repository_id, None);
}

#[test]
fn a_comment_after_linking_needs_you_until_answered_done_or_snoozed() {
    let mut h = harness();
    let repository = h.register("https://github.com/acme/widgets");
    h.github.add_issue(&issue(12), "Checkout crashes");
    let stream = create_from_issue(&h, "Fix coupons", Some(repository), 12);
    let link = h.detail(stream.id).links[0].clone();
    let readiness = |h: &Harness| h.detail(stream.id).summary.readiness;
    let comment = |id: &str, by_me: bool, at: &str| IssueComment {
        id: Some(id.to_owned()),
        url: Some(format!("https://github.com/acme/widgets/issues/12#{id}")),
        author: Some(if by_me { "me" } else { "mona" }.to_owned()),
        body: "Why not keep the price?".to_owned(),
        created_at: at.to_owned(),
        viewer_did_author: by_me,
        reactions: Vec::new(),
    };
    let post = |h: &Harness, c: IssueComment| {
        if let Some(snapshot) = h
            .github
            .issues
            .lock()
            .unwrap()
            .get_mut(&issue(12).external_id())
        {
            snapshot.comments.push(c);
        }
        let _outcome = h
            .dispatch(Action::RefreshSource {
                stream_id: stream.id,
                link_id: link.id,
            })
            .unwrap();
    };

    // The comment that came with the issue is context, not something owed.
    assert_ne!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);

    post(&h, comment("IC_q", false, "2027-02-01T00:00:00Z"));
    let waiting = readiness(&h);
    assert_eq!(waiting.rule, RuleId::IssueCommentAwaitsYou);
    assert_eq!(waiting.category, ReadinessCategory::NeedsYou);
    assert_eq!(waiting.next_action, "Reply or start a session");
    assert!(matches!(
        waiting.buttons().as_slice(),
        [
            CallToAction::OpenIssueComment { number: 12, .. },
            CallToAction::RunAction { name: start_name, action: start_action },
            CallToAction::RunAction { .. },
            // Still planning, so Build it stays beside them.
            CallToAction::RunAction { name, .. }
        ] if start_name == "Start a session"
            && matches!(
                start_action.as_ref(),
                Action::RespondToIssueComment {
                    stream_id: sid,
                    link_id: lid,
                    comment_id,
                    provider: Some(mergetray_core::sessions::SessionProvider::Codex),
                    approval_level: None,
                } if *sid == stream.id && *lid == link.id && comment_id == "IC_q"
            )
            && name == "Build it"
    ));

    // Snoozing until a newer comment hides it; marking done clears it.
    let set = |change: CommentChange| {
        h.dispatch(Action::SetCommentState {
            stream_id: stream.id,
            link_id: link.id,
            comment_id: "IC_q".to_owned(),
            change,
        })
        .unwrap()
    };
    let _snoozed = set(CommentChange::Snoozed { until: None });
    assert_ne!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
    let _active = set(CommentChange::Active);
    assert_eq!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
    let _done = set(CommentChange::Done);
    assert_ne!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
    // Marking a comment done here doesn't answer it on another link to the issue.
    let other = create_from_issue(&h, "Another effort", Some(repository), 12);
    assert_eq!(awaited_comment(&h, other.id).as_deref(), Some("IC_q"));
    let _active = set(CommentChange::Active);

    // A timed snooze tells the interface when to look again, and then it's back
    // without anything else happening.
    let until = Timestamp::from_millis(
        mergetray_core::time::Clock::now(&*h.clock).as_millis() + 60 * 60_000,
    );
    let _snoozed = set(CommentChange::Snoozed { until: Some(until) });
    assert_ne!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
    let summary = h.core.list_streams().unwrap();
    assert_eq!(summary[0].comment_wakes_at, Some(until));
    h.clock.advance_millis(61 * 60_000);
    assert_eq!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
    assert_eq!(h.core.list_streams().unwrap()[0].comment_wakes_at, None);
    let _active = set(CommentChange::Active);

    // Replying on GitHub answers it.
    post(&h, comment("IC_mine", true, "2027-02-02T00:00:00Z"));
    assert_ne!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);

    // Starting work in a sub-stream also answers the comment.
    post(&h, comment("IC_more", false, "2027-02-03T00:00:00Z"));
    assert_eq!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
    h.clock.advance_millis(30 * 24 * 60 * 60 * 1000);
    let _sub = h.create("Do it", Some(repository), Some(stream.id));
    assert_ne!(readiness(&h).rule, RuleId::IssueCommentAwaitsYou);
}

fn post_issue_comment(h: &Harness, stream: StreamId, link: LinkId, id: &str, at: &str) {
    if let Some(snapshot) = h
        .github
        .issues
        .lock()
        .unwrap()
        .get_mut(&issue(12).external_id())
    {
        snapshot.comments.push(IssueComment {
            id: Some(id.to_owned()),
            url: Some(format!("https://github.com/acme/widgets/issues/12#{id}")),
            author: Some("mona".to_owned()),
            body: "Why not keep the price?".to_owned(),
            created_at: at.to_owned(),
            viewer_did_author: false,
            reactions: Vec::new(),
        });
    }
    let _outcome = h
        .dispatch(Action::RefreshSource {
            stream_id: stream,
            link_id: link,
        })
        .unwrap();
}

fn awaited_comment(h: &Harness, stream: StreamId) -> Option<String> {
    match h.detail(stream).summary.readiness.target {
        ReadinessTarget::IssueComment { comment_id, .. } => Some(comment_id),
        _ => None,
    }
}

#[test]
fn responding_to_an_issue_comment_builds_the_prompt_in_core_and_follows_default_agent() {
    let h = harness();
    let _set = h
        .dispatch(Action::SetAgentPreference {
            preference: mergetray_core::settings::AgentPreference::DefaultAgent {
                provider: mergetray_core::sessions::SessionProvider::ClaudeCode,
            },
        })
        .unwrap();
    h.github.add_issue(&issue(12), "Checkout crashes");
    let stream = create_from_issue(&h, "Fix coupons", None, 12);
    let link = h.detail(stream.id).links[0].id;
    post_issue_comment(&h, stream.id, link, "IC_q", "2027-02-01T00:00:00Z");

    let waiting = h.detail(stream.id).summary.readiness;
    let action = waiting
        .buttons()
        .into_iter()
        .find_map(|button| match button {
            CallToAction::RunAction { name, action } if name == "Start a session" => Some(*action),
            _ => None,
        })
        .expect("Start a session action");
    assert_eq!(
        action,
        Action::RespondToIssueComment {
            stream_id: stream.id,
            link_id: link,
            comment_id: "IC_q".to_owned(),
            provider: Some(mergetray_core::sessions::SessionProvider::ClaudeCode),
            approval_level: None,
        }
    );

    // Omitting provider falls back to the saved default agent in Core.
    let started = h
        .dispatch(Action::RespondToIssueComment {
            stream_id: stream.id,
            link_id: link,
            comment_id: "IC_q".to_owned(),
            provider: None,
            approval_level: None,
        })
        .unwrap();
    let ActionOutcome::SessionStarted { session, .. } = started else {
        panic!("expected a session, got {started:?}");
    };
    assert_eq!(
        session.provider,
        mergetray_core::sessions::SessionProvider::ClaudeCode
    );
    let detail = h.wait_for_state(session.id, mergetray_core::sessions::SessionState::Idle);
    let prompt = detail
        .items
        .iter()
        .find_map(|record| match &record.item {
            mergetray_core::sessions::SessionItem::UserMessage { text } => Some(text.clone()),
            _ => None,
        })
        .expect("user message prompt");
    assert_eq!(
        prompt,
        "Respond to @mona's comment on acme/widgets#12. Draft a reply or make any requested changes locally; don't post to GitHub unless asked.\n\nWhy not keep the price?\n\nComment: https://github.com/acme/widgets/issues/12#IC_q"
    );
    let entry = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(
        (entry.kind.as_str(), entry.status),
        ("respond_to_issue_comment", ActionStatus::Succeeded)
    );

    // Unknown comment or link is refused and logged as failed.
    for (bad_link, bad_comment) in [(link, "IC_missing"), (LinkId::generate(), "IC_q")] {
        assert!(
            h.dispatch(Action::RespondToIssueComment {
                stream_id: stream.id,
                link_id: bad_link,
                comment_id: bad_comment.to_owned(),
                provider: None,
                approval_level: None,
            })
            .is_err()
        );
        let entry = h.core.action_log(1).unwrap().remove(0);
        assert_eq!(
            (entry.kind.as_str(), entry.status),
            ("respond_to_issue_comment", ActionStatus::Failed)
        );
    }
}

#[test]
fn several_streams_can_become_sub_streams_and_never_contain_themselves() {
    let h = harness();
    let parent = h.create("Parent", None, None);
    let a = h.create("A", None, None);
    let b = h.create("B", None, None);
    let parent_of = |id: StreamId| h.detail(id).summary.stream.parent_id;
    let set = |stream_ids: Vec<StreamId>, parent_id: Option<StreamId>| {
        h.dispatch(Action::SetParent {
            stream_ids,
            parent_id,
        })
    };

    let moved = set(vec![a, b], Some(parent)).unwrap();
    let ActionOutcome::ParentSet { streams } = &moved else {
        panic!("expected moved streams");
    };
    assert_eq!(streams.iter().map(|s| s.id).collect::<Vec<_>>(), vec![a, b]);
    let log = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(log.kind, "set_parent");
    assert_eq!(log.status, ActionStatus::Succeeded);
    assert_eq!(log.actor, ActorKind::Human);
    assert_eq!(log.outcome, Some(serde_json::to_value(&moved).unwrap()));
    assert_eq!(parent_of(a), Some(parent));
    assert_eq!(parent_of(b), Some(parent));
    for stream in [a, b] {
        let events = h.detail(stream).events;
        let event = events
            .iter()
            .find(|event| {
                matches!(
                    event.payload,
                    EventPayload::ParentChanged { from: None, to: Some(to) } if to == parent
                )
            })
            .unwrap();
        assert_eq!(event.action_id, Some(log.id));
    }
    let before = h.detail(a).events.len();
    let _same = set(vec![a], Some(parent)).unwrap();
    assert_eq!(h.detail(a).events.len(), before);

    // A stream can't go inside itself, or inside one of its own sub-streams.
    for (streams, into) in [(vec![parent], a), (vec![a], a)] {
        let refused = ApiError::from(set(streams, Some(into)).unwrap_err());
        assert_eq!(refused.kind, ApiErrorKind::Invalid);
        assert_eq!(
            h.core.action_log(1).unwrap()[0].status,
            ActionStatus::Failed
        );
    }
    assert_eq!(parent_of(parent), None);

    // A missing member rolls back an earlier move and its event.
    assert!(matches!(
        set(vec![a, StreamId::generate()], None),
        Err(CoreError::NotFound { .. })
    ));
    assert_eq!(parent_of(a), Some(parent));
    assert_eq!(h.detail(a).events.len(), before);
    assert!(matches!(
        set(vec![b], Some(StreamId::generate())),
        Err(CoreError::NotFound { .. })
    ));
    assert_eq!(parent_of(b), Some(parent));

    let _top = set(vec![b], None).unwrap();
    assert_eq!(parent_of(b), None);
    assert!(h.detail(b).events.iter().any(|event| matches!(
        event.payload,
        EventPayload::ParentChanged { from: Some(from), to: None } if from == parent
    )));
    let nothing = ApiError::from(set(Vec::new(), Some(parent)).unwrap_err());
    assert_eq!(nothing.kind, ApiErrorKind::Invalid);
}

#[test]
fn context_images_are_copied_for_the_stream_and_read_back() {
    let h = harness();
    let stream = h.create("Mockups", None, None);
    let other = h.create("Elsewhere", None, None);
    let picked = tempfile::tempdir().unwrap();
    let shot = picked.path().join("Screen Shot.PNG");
    std::fs::write(&shot, b"png").unwrap();
    let add = |stream_id: StreamId, path: &Path| {
        h.dispatch(Action::AddContextImage {
            stream_id,
            path: path.to_str().unwrap().to_owned(),
        })
    };

    let stored = match add(stream, &shot).unwrap() {
        ActionOutcome::ContextImageAdded {
            stream: added,
            path,
        } => {
            assert_eq!(added.id, stream);
            path
        }
        other => panic!("unexpected outcome {other:?}"),
    };
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "add_context_image");
    assert_eq!(record.status, ActionStatus::Succeeded);
    // A copy MergeTray keeps, outside any worktree, so agents can open it.
    let stored_path = Path::new(&stored);
    assert!(stored_path.is_absolute());
    assert_ne!(stored_path, shot);
    assert_eq!(
        stored_path.extension().and_then(|value| value.to_str()),
        Some("png")
    );
    assert!(!stored_path.starts_with(picked.path()));
    assert_eq!(std::fs::read(stored_path).unwrap(), b"png");
    std::fs::remove_file(&shot).unwrap();
    assert_eq!(
        h.core.context_image(stream, &stored).unwrap(),
        "data:image/png;base64,cG5n"
    );

    // Only this stream's own images are readable through it.
    assert!(h.core.context_image(other, &stored).is_err());
    let private = picked.path().join("private.png");
    std::fs::write(&private, b"private").unwrap();
    assert!(
        h.core
            .context_image(stream, private.to_str().unwrap())
            .is_err()
    );

    // Failures are reported and logged.
    let notes = picked.path().join("notes.txt");
    std::fs::write(&notes, b"text").unwrap();
    let unsupported = ApiError::from(add(stream, &notes).unwrap_err());
    assert_eq!(unsupported.kind, ApiErrorKind::Invalid);
    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "add_context_image");
    assert_eq!(record.status, ActionStatus::Failed);
    assert!(add(stream, &picked.path().join("missing.png")).is_err());
    let huge = picked.path().join("huge.png");
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(30 * 1024 * 1024)
        .unwrap();
    let too_big = ApiError::from(add(stream, &huge).unwrap_err());
    assert_eq!(too_big.kind, ApiErrorKind::Invalid);
    assert!(matches!(
        add(StreamId::generate(), &private),
        Err(CoreError::NotFound { .. })
    ));
}

#[test]
fn context_images_refuse_symlinks_on_copy_and_read() {
    let h = harness();
    let stream = h.create("Symlink checks", None, None);
    let picked = tempfile::tempdir().unwrap();
    let real = picked.path().join("real.png");
    std::fs::write(&real, b"png").unwrap();

    // Symlink source files are refused on add.
    let source_link = picked.path().join("source-link.png");
    std::os::unix::fs::symlink(&real, &source_link).unwrap();
    let err = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: source_link.to_str().unwrap().to_owned(),
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Invalid(_)), "{err}");

    // Intermediate symlinked parent directories are also refused on add.
    let outside_dir = tempfile::tempdir().unwrap();
    let outside_img = outside_dir.path().join("secret.png");
    std::fs::write(&outside_img, b"secret").unwrap();
    let linked_parent = picked.path().join("linked-dir");
    std::os::unix::fs::symlink(outside_dir.path(), &linked_parent).unwrap();
    let err = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: linked_parent
                .join("secret.png")
                .to_str()
                .unwrap()
                .to_owned(),
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Invalid(_)), "{err}");
    let traversal = picked.path().join("linked-dir/../real.png");
    let err = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: traversal.to_str().unwrap().to_owned(),
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Invalid(_)), "{err}");

    // Add a real image, then place symlinks inside the stream's image folder.
    let ActionOutcome::ContextImageAdded { path: stored, .. } = h
        .dispatch(Action::AddContextImage {
            stream_id: stream,
            path: real.to_str().unwrap().to_owned(),
        })
        .unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    let stored_path = Path::new(&stored);
    let stream_dir = stored_path.parent().unwrap();

    let outside_link = stream_dir.join("outside.png");
    std::os::unix::fs::symlink(&real, &outside_link).unwrap();
    assert!(
        h.core
            .context_image(stream, outside_link.to_str().unwrap())
            .is_err()
    );

    let same_dir_link = stream_dir.join("alias.png");
    std::os::unix::fs::symlink(stored_path, &same_dir_link).unwrap();
    assert!(
        h.core
            .context_image(stream, same_dir_link.to_str().unwrap())
            .is_err()
    );

    // A symlinked stream context-images folder is refused on both add and read.
    let other = h.create("Symlinked folder", None, None);
    let images_root = stream_dir.parent().unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    let target_img = target_dir.path().join("secret.png");
    std::fs::write(&target_img, b"secret").unwrap();
    let linked_stream_dir = images_root.join(other.to_string());
    std::os::unix::fs::symlink(target_dir.path(), &linked_stream_dir).unwrap();
    assert!(
        h.dispatch(Action::AddContextImage {
            stream_id: other,
            path: real.to_str().unwrap().to_owned(),
        })
        .is_err()
    );
    assert!(
        h.core
            .context_image(
                other,
                linked_stream_dir.join("secret.png").to_str().unwrap()
            )
            .is_err()
    );
}

#[test]
fn background_issue_sync_probes_unchanged_and_fetches_changed_once() {
    use std::sync::atomic::Ordering;

    const MINUTE: i64 = 60_000;
    let mut h = harness();
    h.github.issue_probes_enabled.store(true, Ordering::SeqCst);
    let repository = h.register("https://github.com/acme/widgets");
    h.github.add_issue(&issue(12), "Checkout crashes");
    let stream = create_from_issue(&h, "Fix coupons", Some(repository), 12);

    // Unchanged due issue: 1 probe call, 0 full fetch_issue calls.
    h.github.probe_issues_calls.store(0, Ordering::SeqCst);
    h.github.fetch_issue_calls.store(0, Ordering::SeqCst);
    h.clock.advance_millis(11 * MINUTE);
    let report = h.core.sync_due();
    assert_eq!(report.updated, 0, "{report:?}");
    assert_eq!(h.github.probe_issues_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        h.github.fetch_issue_calls.load(Ordering::SeqCst),
        0,
        "unchanged probed issue must not trigger fetch_issue"
    );

    // Changed issue (new comment): 1 probe call + 1 fetch_issue call (NOT 2 via RefreshSource!).
    if let Some(snapshot) = h
        .github
        .issues
        .lock()
        .unwrap()
        .get_mut(&issue(12).external_id())
    {
        snapshot.updated_at = "2026-09-02T00:00:00Z".to_owned();
        snapshot.comments.push(IssueComment {
            id: Some("IC_new".to_owned()),
            url: None,
            author: Some("mona".to_owned()),
            body: "New comment".to_owned(),
            created_at: "2026-09-02T00:00:00Z".to_owned(),
            viewer_did_author: false,
            reactions: Vec::new(),
        });
    }
    h.github.probe_issues_calls.store(0, Ordering::SeqCst);
    h.github.fetch_issue_calls.store(0, Ordering::SeqCst);
    h.clock.advance_millis(11 * MINUTE);
    let report = h.core.sync_due();
    assert_eq!(report.updated, 1, "{report:?}");
    assert_eq!(h.github.probe_issues_calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        h.github.fetch_issue_calls.load(Ordering::SeqCst),
        1,
        "changed issue must fetch once and reuse observation in RefreshSource"
    );
    let LinkedSource::GithubIssue { snapshot, .. } = &h.detail(stream.id).links[0].source else {
        panic!("expected GitHub issue");
    };
    assert_eq!(snapshot.comments.len(), 2);
}

#[test]
fn upload_context_image_stores_bytes_reads_back_and_enforces_limits() {
    use base64::Engine as _;
    use std::os::unix::fs::PermissionsExt as _;

    let h = harness();
    let stream = h.create("Uploaded mockups", None, None);
    let encoded = base64::engine::general_purpose::STANDARD.encode(b"png-bytes");
    let upload = |stream_id: StreamId, file_name: &str, data_base64: String| {
        h.dispatch(Action::UploadContextImage {
            stream_id,
            file_name: file_name.to_owned(),
            data_base64,
        })
    };

    let ActionOutcome::ContextImageAdded {
        stream: added,
        path: stored,
    } = upload(stream, "Screen Shot.PNG", encoded.clone()).unwrap()
    else {
        panic!("expected ContextImageAdded");
    };
    assert_eq!(added.id, stream);
    let stored_path = Path::new(&stored);
    assert!(stored_path.is_absolute());
    assert_eq!(
        stored_path.extension().and_then(|v| v.to_str()),
        Some("png")
    );
    assert_eq!(std::fs::read(stored_path).unwrap(), b"png-bytes");
    assert_eq!(
        std::fs::symlink_metadata(stored_path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        h.core.context_image(stream, &stored).unwrap(),
        format!("data:image/png;base64,{encoded}")
    );

    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "upload_context_image");
    assert_eq!(record.status, ActionStatus::Succeeded);
    assert!(record.arguments.get("dataBase64").is_none());
    assert_eq!(record.arguments["fileName"], "Screen Shot.PNG");
    assert_eq!(record.arguments["dataBase64Bytes"], encoded.len());

    let oversized =
        base64::engine::general_purpose::STANDARD.encode(vec![0_u8; 10 * 1024 * 1024 + 1]);
    for (name, data) in [
        ("notes.txt", encoded.clone()),
        ("empty.png", String::new()),
        ("bad.png", "%%%not-base64%%%".to_owned()),
        ("huge.png", oversized),
    ] {
        assert_eq!(
            ApiError::from(upload(stream, name, data).unwrap_err()).kind,
            ApiErrorKind::Invalid,
            "expected invalid for {name}"
        );
    }
    assert!(matches!(
        upload(StreamId::generate(), "shot.png", encoded.clone()),
        Err(CoreError::NotFound { .. })
    ));
    assert!(
        h.core
            .dispatch(
                Actor::Automation,
                Action::UploadContextImage {
                    stream_id: stream,
                    file_name: "shot.png".to_owned(),
                    data_base64: encoded,
                },
            )
            .is_err()
    );
}

#[test]
fn upload_stream_file_stores_sanitized_bytes_with_private_permissions_and_enforces_limits() {
    use base64::Engine as _;
    use std::os::unix::fs::PermissionsExt as _;

    let h = harness();
    let stream = h.create("Uploaded attachments", None, None);
    let png_b64 = base64::engine::general_purpose::STANDARD.encode(b"fake-png");
    let txt_b64 = base64::engine::general_purpose::STANDARD.encode(b"hello world");
    let upload = |stream_id: StreamId, file_name: &str, data_base64: String| {
        h.dispatch(Action::UploadStreamFile {
            stream_id,
            file_name: file_name.to_owned(),
            data_base64,
        })
    };
    let expect_path = |outcome: ActionOutcome| match outcome {
        ActionOutcome::StreamFileUploaded { path, .. } => path,
        other => panic!("expected StreamFileUploaded, got {other:?}"),
    };

    let img_path = expect_path(upload(stream, "Screen Shot.PNG", png_b64.clone()).unwrap());
    let img_buf = Path::new(&img_path);
    assert!(img_buf.is_absolute());
    assert_eq!(
        img_buf.file_name().and_then(|v| v.to_str()),
        Some("Screen Shot.PNG")
    );
    assert_eq!(std::fs::read(img_buf).unwrap(), b"fake-png");
    assert_eq!(
        std::fs::symlink_metadata(img_buf)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::symlink_metadata(img_buf.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        h.core.attached_image(&img_path).unwrap(),
        format!("data:image/png;base64,{png_b64}")
    );

    let record = h.core.action_log(1).unwrap().remove(0);
    assert_eq!(record.kind, "upload_stream_file");
    assert_eq!(record.status, ActionStatus::Succeeded);
    assert!(record.arguments.get("dataBase64").is_none());
    assert_eq!(record.arguments["fileName"], "Screen Shot.PNG");
    assert_eq!(record.arguments["dataBase64Bytes"], png_b64.len());

    // Duplicate names do not collide; traversal components are stripped; empty files are allowed.
    let second = expect_path(upload(stream, "Screen Shot.PNG", txt_b64.clone()).unwrap());
    assert_ne!(second, img_path);
    assert_eq!(std::fs::read(&second).unwrap(), b"hello world");

    let stream_dir = img_buf.parent().unwrap().parent().unwrap();
    let traversal = expect_path(upload(stream, "../../etc/passwd", txt_b64.clone()).unwrap());
    assert!(Path::new(&traversal).starts_with(stream_dir));
    assert_eq!(
        Path::new(&traversal).file_name().and_then(|v| v.to_str()),
        Some("passwd")
    );

    let empty = expect_path(upload(stream, ".gitkeep", String::new()).unwrap());
    assert_eq!(std::fs::read(&empty).unwrap(), b"");

    let oversized =
        base64::engine::general_purpose::STANDARD.encode(vec![0_u8; 10 * 1024 * 1024 + 1]);
    for (name, data) in [
        ("   ", txt_b64.clone()),
        ("bad.bin", "%%%".to_owned()),
        ("huge.bin", oversized),
    ] {
        assert_eq!(
            ApiError::from(upload(stream, name, data).unwrap_err()).kind,
            ApiErrorKind::Invalid,
            "expected invalid for {name}"
        );
    }
    assert!(matches!(
        upload(StreamId::generate(), "notes.txt", txt_b64.clone()),
        Err(CoreError::NotFound { .. })
    ));
    assert!(
        h.core
            .dispatch(
                Actor::Automation,
                Action::UploadStreamFile {
                    stream_id: stream,
                    file_name: "notes.txt".to_owned(),
                    data_base64: txt_b64,
                },
            )
            .is_err()
    );
}

#[test]
fn local_upload_readers_validate_paths_symlinks_types_and_limits() {
    use base64::Engine as _;

    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("shot.png");
    let txt = dir.path().join("notes.txt");
    let link = dir.path().join("link.png");
    let huge = dir.path().join("huge.bin");
    std::fs::write(&png, b"png-data").unwrap();
    std::fs::write(&txt, b"text-data").unwrap();
    std::os::unix::fs::symlink(&png, &link).unwrap();
    std::fs::File::create(&huge)
        .unwrap()
        .set_len(10 * 1024 * 1024 + 1)
        .unwrap();

    let (img_name, img_b64) =
        mergetray_core::context_images::read_local_image_upload(png.to_str().unwrap()).unwrap();
    assert_eq!(img_name, "shot.png");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(img_b64)
            .unwrap(),
        b"png-data"
    );

    let (txt_name, txt_b64) =
        mergetray_core::context_images::read_local_file_upload(txt.to_str().unwrap()).unwrap();
    assert_eq!(txt_name, "notes.txt");
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(txt_b64)
            .unwrap(),
        b"text-data"
    );

    // Image reader refuses non-images, symlinks, relative paths, and oversized files.
    assert!(
        mergetray_core::context_images::read_local_image_upload(txt.to_str().unwrap()).is_err()
    );
    assert!(
        mergetray_core::context_images::read_local_image_upload(link.to_str().unwrap()).is_err()
    );
    assert!(mergetray_core::context_images::read_local_image_upload("shot.png").is_err());

    // File reader refuses symlinks, relative paths, missing files, and oversized files.
    assert!(
        mergetray_core::context_images::read_local_file_upload(link.to_str().unwrap()).is_err()
    );
    assert!(mergetray_core::context_images::read_local_file_upload("notes.txt").is_err());
    assert!(
        mergetray_core::context_images::read_local_file_upload(
            dir.path().join("missing.txt").to_str().unwrap()
        )
        .is_err()
    );
    assert!(
        mergetray_core::context_images::read_local_file_upload(huge.to_str().unwrap()).is_err()
    );
}

#[test]
fn stream_detail_reports_stored_context_images_and_uploaded_files_beyond_action_limit() {
    use base64::Engine as _;

    let h = harness();
    let image_stream = h.create("Image stream", None, None);
    let file_stream = h.create("File stream", None, None);

    assert!(!h.core.stream_detail(image_stream).unwrap().has_stored_files);
    assert!(!h.core.stream_detail(file_stream).unwrap().has_stored_files);

    let png_b64 = base64::engine::general_purpose::STANDARD.encode(b"fake-png");
    let _outcome = h
        .dispatch(Action::UploadContextImage {
            stream_id: image_stream,
            file_name: "shot.png".to_owned(),
            data_base64: png_b64,
        })
        .unwrap();

    // Record more than ACTIVITY_LIMIT (200) later actions so the upload drops out of detail.actions.
    for index in 0..205 {
        let _outcome = h
            .dispatch(Action::EditStream {
                stream_id: image_stream,
                title: Some(format!("Image stream {index}")),
                intent: None,
            })
            .unwrap();
    }
    let image_detail = h.core.stream_detail(image_stream).unwrap();
    assert!(
        !image_detail
            .actions
            .iter()
            .any(|action| action.kind == "upload_context_image")
    );
    assert!(image_detail.has_stored_files);

    let txt_b64 = base64::engine::general_purpose::STANDARD.encode(b"notes");
    let _outcome = h
        .dispatch(Action::UploadStreamFile {
            stream_id: file_stream,
            file_name: "notes.txt".to_owned(),
            data_base64: txt_b64,
        })
        .unwrap();
    assert!(h.core.stream_detail(file_stream).unwrap().has_stored_files);
}
