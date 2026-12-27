use super::*;

pub(super) fn result_schema() -> serde_json::Value {
    serde_json::json!({"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"], "additionalProperties": false})
}

pub(super) fn save_typed(
    h: &Harness,
    previous: Option<&mergetray_core::tasks::TaskDefinition>,
    template: String,
    schema: Option<serde_json::Value>,
) -> mergetray_core::tasks::TaskDefinition {
    match h
        .dispatch(Action::SaveTaskDefinition {
            execution_policy: mergetray_core::sessions::ExecutionPolicy::Ordinary,
            id: previous.map(|definition| definition.id),
            expected_revision: previous.map(|definition| definition.revision),
            name: "Typed".to_owned(),
            template,
            parameters: vec![],
            result_schema: schema,
        })
        .unwrap()
    {
        ActionOutcome::TaskDefinitionSaved { definition } => definition,
        other => panic!("{other:?}"),
    }
}

fn start_typed(
    h: &Harness,
    stream: StreamId,
    number: u32,
    definition: &mergetray_core::tasks::TaskDefinition,
) -> mergetray_core::sessions::Session {
    match h
        .dispatch(Action::StartAgentTask {
            stream_id: stream,
            task: mergetray_core::prompts::AgentTask::Definition {
                number,
                definition_id: definition.id,
                purpose: mergetray_core::prompts::AgentTaskKind::AddressReview,
                snapshot: None,
                comment_ids: Vec::new(),
            },
            provider: mergetray_core::sessions::SessionProvider::Codex,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("{other:?}"),
    }
}

pub(super) fn contract(output: &str, status: &str, commentary: bool) -> String {
    let script = serde_json::json!({"schema": result_schema(), "output": output, "status": status, "commentary": commentary, "late": r#"{"ok":true}"#});
    format!(
        "contract {}",
        serde_json::to_string_pretty(&script).unwrap()
    )
}

#[test]
fn typed_results_require_json_schema_valid_final_output_and_a_successful_current_turn() {
    use mergetray_core::sessions::TaskResultStatus;
    let h = harness();
    let fixture = h.register_clone("typed-results");
    let stream = h.create("Typed result", Some(fixture.repository), None);
    let pull = h.open_pr(stream, "Typed result").unwrap();
    for (output, status, commentary, expected) in typed_cases() {
        let definition = save_typed(
            &h,
            None,
            contract(output, status, commentary),
            Some(result_schema()),
        );
        let session = start_typed(&h, stream, pull.snapshot.number, &definition);
        if status == "hang" {
            wait_until("final output before cancellation", || {
                h.core
                    .session_detail(session.id)
                    .unwrap()
                    .task_result
                    .unwrap()
                    .output
                    .is_some()
            });
            assert_eq!(
                h.core
                    .session_detail(session.id)
                    .unwrap()
                    .task_result
                    .unwrap()
                    .status,
                TaskResultStatus::Pending
            );
            let _stopped = h
                .dispatch(Action::InterruptSession {
                    session_id: session.id,
                })
                .unwrap();
        }
        wait_until("typed turn finished", || {
            !h.core
                .session_detail(session.id)
                .unwrap()
                .summary
                .session
                .state
                .is_active()
        });
        let detail = h.core.session_detail(session.id).unwrap();
        let result = detail.task_result.unwrap();
        assert_eq!(result.status, expected, "{result:?}");
        assert_eq!(result.session_id, session.id);
        assert_eq!(
            result.turn_id.as_deref(),
            Some(detail.turns[0].turn_id.as_str())
        );
        assert_eq!(
            result.value,
            if expected == TaskResultStatus::Valid {
                Some(serde_json::json!({"ok": true}))
            } else {
                None
            }
        );
        assert_eq!(result.error.is_some(), expected != TaskResultStatus::Valid);
        let _follow_up = h
            .dispatch(Action::SendFollowUp {
                approval_level: None,
                session_id: session.id,
                text: "reply ordinary".to_owned(),
                spoken: false,
                files: vec![],
                model: None,
                effort: None,
            })
            .unwrap();
        wait_until("ordinary follow-up", || {
            !h.core
                .session_detail(session.id)
                .unwrap()
                .summary
                .session
                .state
                .is_active()
        });
        assert_eq!(
            h.core.session_detail(session.id).unwrap().task_result,
            Some(result)
        );
        assert_eq!(
            h.core
                .session_detail(session.id)
                .unwrap()
                .summary
                .session
                .state,
            mergetray_core::sessions::SessionState::Idle
        );
    }
}

pub(super) fn release(h: &mut Harness) {
    h.core.shutdown();
    let mut placeholder = deps(h.github.clone(), h.clock.clone(), h.worktrees.path());
    placeholder.signals = None;
    let old = std::mem::replace(
        &mut h.core,
        Arc::new(Core::open_in_memory(placeholder).unwrap()),
    );
    drop(old);
}

pub(super) fn reopen(h: &mut Harness, database: &Path) {
    release(h);
    h.core = Arc::new(
        Core::open(
            database,
            deps(h.github.clone(), h.clock.clone(), h.worktrees.path()),
        )
        .unwrap(),
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "exercises typed contract lifecycle and restart persistence in one fixture"
)]
fn task_edits_and_restart_preserve_results_and_interrupt_pending_contracts() {
    use mergetray_core::sessions::{SessionProvider, TaskResultStatus};
    let mut h = harness();
    let database = h.worktrees.path().join("results.sqlite");
    reopen(&mut h, &database);
    let fixture = h.register_clone("persist-results");
    let stream = h.create("Typed result", Some(fixture.repository), None);
    let pull = h.open_pr(stream, "Typed result").unwrap();
    let definition = save_typed(
        &h,
        None,
        contract(r#"{"ok":true}"#, "completed", false),
        Some(result_schema()),
    );
    let pi_definition = save_typed(
        &h,
        None,
        r#"reply {"ok":true}"#.to_owned(),
        Some(result_schema()),
    );
    let pi_session = match h
        .dispatch(Action::StartAgentTask {
            stream_id: stream,
            task: mergetray_core::prompts::AgentTask::Definition {
                number: pull.snapshot.number,
                definition_id: pi_definition.id,
                purpose: mergetray_core::prompts::AgentTaskKind::AddressReview,
                snapshot: None,
                comment_ids: Vec::new(),
            },
            provider: SessionProvider::Pi,
            rows: 24,
            cols: 80,
        })
        .unwrap()
    {
        ActionOutcome::SessionStarted { session, .. } => *session,
        other => panic!("expected SessionStarted, got {other:?}"),
    };
    wait_until("Pi typed result", || {
        h.core
            .session_detail(pi_session.id)
            .unwrap()
            .task_result
            .unwrap()
            .status
            == TaskResultStatus::Valid
    });
    assert_eq!(
        h.core
            .session_detail(pi_session.id)
            .unwrap()
            .task_result
            .unwrap()
            .value,
        Some(serde_json::json!({"ok": true}))
    );
    let session = start_typed(&h, stream, pull.snapshot.number, &definition);
    wait_until("typed result", || {
        h.core
            .session_detail(session.id)
            .unwrap()
            .task_result
            .unwrap()
            .status
            == TaskResultStatus::Valid
    });
    let original = h.core.session_detail(session.id).unwrap();
    let updated = save_typed(
        &h,
        Some(&definition),
        contract(r#"{"ok":true}"#, "hang", false),
        Some(result_schema()),
    );
    let pending = start_typed(&h, stream, pull.snapshot.number, &updated);
    wait_until("pending task output", || {
        h.core
            .session_detail(pending.id)
            .unwrap()
            .task_result
            .unwrap()
            .output
            .is_some()
    });
    let untyped = save_typed(&h, Some(&updated), "reply ordinary".to_owned(), None);
    reopen(&mut h, &database);
    let restored = h.core.session_detail(session.id).unwrap();
    assert_eq!(restored.task_result, original.task_result);
    assert_eq!(restored.summary.session.task, original.summary.session.task);
    assert_eq!(
        h.core
            .session_detail(pending.id)
            .unwrap()
            .task_result
            .unwrap()
            .status,
        TaskResultStatus::Unsuccessful
    );
    let next = start_typed(&h, stream, pull.snapshot.number, &untyped);
    wait_until("new untyped revision", || {
        !h.core
            .session_detail(next.id)
            .unwrap()
            .summary
            .session
            .state
            .is_active()
    });
    assert!(
        h.core
            .session_detail(next.id)
            .unwrap()
            .task_result
            .is_none()
    );
    let unsupported = h.dispatch(Action::StartAgentTask {
        stream_id: stream,
        task: mergetray_core::prompts::AgentTask::Definition {
            number: pull.snapshot.number,
            definition_id: definition.id,
            purpose: mergetray_core::prompts::AgentTaskKind::AddressReview,
            snapshot: None,
            comment_ids: Vec::new(),
        },
        provider: SessionProvider::ClaudeCode,
        rows: 24,
        cols: 80,
    });
    // The current definition is untyped, so Claude is allowed again.
    assert!(unsupported.is_ok(), "{unsupported:?}");
}

pub(super) fn typed_cases() -> [(
    &'static str,
    &'static str,
    bool,
    mergetray_core::sessions::TaskResultStatus,
); 7] {
    use mergetray_core::sessions::TaskResultStatus;
    [
        (
            r#"{"ok":true}"#,
            "completed",
            false,
            TaskResultStatus::Valid,
        ),
        ("not JSON", "completed", false, TaskResultStatus::Invalid),
        (
            r#"{"ok":"yes"}"#,
            "completed",
            false,
            TaskResultStatus::Invalid,
        ),
        (
            r#"{"ok":true}"#,
            "completed",
            true,
            TaskResultStatus::Invalid,
        ),
        (
            r#"{"ok":true}"#,
            "failed",
            false,
            TaskResultStatus::Unsuccessful,
        ),
        (
            r#"{"ok":true}"#,
            "superseded",
            false,
            TaskResultStatus::Unsuccessful,
        ),
        (
            r#"{"ok":true}"#,
            "hang",
            false,
            TaskResultStatus::Unsuccessful,
        ),
    ]
}
