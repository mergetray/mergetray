use super::*;
use mergetray_core::sessions::{ApprovalLevel, SessionProvider};
use mergetray_core::settings::{
    AgentApprovalLevel, AgentPreference, AlphaFeature, ColorVision, HiddenModel, LaunchTelemetry,
    ModelSelection, Settings, ThemeMode, UpdateChannel,
};

#[test]
fn agent_mcp_access_and_automatic_full_access_start_on() {
    let h = harness();
    let settings = h.core.settings().unwrap();
    assert!(settings.allow_cross_stream_reads_mcp);
    assert!(settings.allow_cross_stream_orchestration_mcp);
    assert!(settings.allow_workflow_runs_mcp);
    assert!(settings.allow_workflow_configuration_mcp);
    assert!(settings.allow_automatic_full_access);
}

#[test]
fn saving_settings_keeps_the_current_agent_preferences() {
    let h = harness();
    let stale = h.core.settings().unwrap();
    let _saved = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::DefaultAgent {
                provider: SessionProvider::Pi,
            },
        })
        .unwrap();
    let _saved = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ModelSelection {
                provider: SessionProvider::Codex,
                models: Some(vec!["fake-fast".to_owned()]),
            },
        })
        .unwrap();
    let _saved = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    let agents = h.core.settings().unwrap();

    let outcome = h
        .dispatch(Action::SetSettings {
            settings: Settings {
                theme: ThemeMode::Light,
                hidden_models: vec![HiddenModel {
                    provider: SessionProvider::ClaudeCode,
                    model: "opus".to_owned(),
                }],
                ..stale
            },
        })
        .unwrap();

    let expected = Settings {
        theme: ThemeMode::Light,
        ..agents
    };
    assert_eq!(h.core.settings().unwrap(), expected);
    assert_eq!(outcome, ActionOutcome::SettingsSaved { settings: expected });
}

#[test]
fn settings_survive_reopening_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(0)));
    let saved = Settings {
        default_agent: Some(SessionProvider::Pi),
        model_selections: vec![ModelSelection {
            provider: SessionProvider::Pi,
            models: vec!["openai/gpt-6".to_owned()],
        }],
        approval_levels: vec![AgentApprovalLevel {
            provider: SessionProvider::Antigravity,
            level: ApprovalLevel::AntigravityFullAccess,
        }],
        session_reuse: vec![mergetray_core::settings::SessionReuse {
            repository_id: None,
            action: mergetray_core::settings::SessionAction::AddressReview,
        }],
        theme: ThemeMode::Light,
        color_vision: ColorVision::RedGreen,
        notifications_enabled: true,
        launch_telemetry: LaunchTelemetry::Disabled,
        update_channel: UpdateChannel::Preview,
        notification_sound: false,
        notify_when_focused: true,
        automatic_step_limit: 2,
        allow_cross_stream_reads_mcp: true,
        allow_cross_stream_orchestration_mcp: true,
        allow_workflow_runs_mcp: false,
        allow_workflow_configuration_mcp: true,
        allow_automatic_full_access: true,
        activity_snooze_days: 30,
        snooze_morning_hour: 10,
        alpha_features: vec![
            AlphaFeature::ExpandBuildPreview,
            AlphaFeature::SplitAttentionByPhase,
        ],
        hidden_models: vec![HiddenModel {
            provider: SessionProvider::ClaudeCode,
            model: "opus".to_owned(),
        }],
        workflow_classifier: Some(mergetray_core::settings::WorkflowClassifier {
            provider: SessionProvider::Pi,
            model: Some("openai/gpt-6-luna".to_owned()),
            effort: None,
        }),
        oracle: None,
    };
    {
        let core = Core::open(&path, deps(github.clone(), clock.clone(), dir.path())).unwrap();
        let _outcome = core
            .dispatch(
                Actor::Human,
                Action::SetSettings {
                    settings: saved.clone(),
                },
            )
            .unwrap();
        for preference in [
            AgentPreference::DefaultAgent {
                provider: SessionProvider::Pi,
            },
            AgentPreference::ModelSelection {
                provider: SessionProvider::Pi,
                models: Some(vec!["openai/gpt-6".to_owned()]),
            },
            AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        ] {
            let _outcome = core
                .dispatch(Actor::Human, Action::SetAgentPreference { preference })
                .unwrap();
        }
        core.shutdown();
    }
    // Hidden models predate model selections; no action writes them anymore.
    let _rows = rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE settings SET hidden_models = ?1 WHERE id = 1",
            [serde_json::to_string(&saved.hidden_models).unwrap()],
        )
        .unwrap();
    let core = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    assert_eq!(core.settings().unwrap(), saved);

    let _outcome = core
        .dispatch(
            Actor::Human,
            Action::SetAgentPreference {
                preference: AgentPreference::ModelSelection {
                    provider: SessionProvider::ClaudeCode,
                    models: None,
                },
            },
        )
        .unwrap();
    assert_eq!(core.settings().unwrap().hidden_models, vec![]);
    core.shutdown();
}

#[test]
fn agent_approval_level_preference_validates_provider_and_clears() {
    let h = harness();
    let _saved = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::AntigravityFullAccess),
            },
        })
        .unwrap();
    assert_eq!(
        h.core.settings().unwrap().approval_levels,
        vec![AgentApprovalLevel {
            provider: SessionProvider::Antigravity,
            level: ApprovalLevel::AntigravityFullAccess,
        }]
    );

    let mismatched = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: Some(ApprovalLevel::CodexFullAccess),
            },
        })
        .unwrap_err();
    assert!(
        mismatched.to_string().contains("unavailable"),
        "{mismatched}"
    );

    let _cleared = h
        .dispatch(Action::SetAgentPreference {
            preference: AgentPreference::ApprovalLevel {
                provider: SessionProvider::Antigravity,
                level: None,
            },
        })
        .unwrap();
    assert!(h.core.settings().unwrap().approval_levels.is_empty());
}

#[test]
fn telemetry_install_id_persists_clears_on_disable_and_regenerates_on_enable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mergetray.sqlite");
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(0)));

    let first_id = {
        let core = Core::open(&path, deps(github.clone(), clock.clone(), dir.path())).unwrap();
        let id = core
            .telemetry_install_id()
            .unwrap()
            .expect("telemetry enabled by default should have an install id");
        assert!(uuid::Uuid::parse_str(&id).is_ok(), "not a uuid: {id}");
        core.shutdown();
        id
    };

    let settings = {
        let core = Core::open(&path, deps(github.clone(), clock.clone(), dir.path())).unwrap();
        assert_eq!(
            core.telemetry_install_id().unwrap().as_deref(),
            Some(first_id.as_str())
        );

        let settings = core.settings().unwrap();
        let _outcome = core
            .dispatch(
                Actor::Human,
                Action::SetSettings {
                    settings: Settings {
                        launch_telemetry: LaunchTelemetry::Disabled,
                        ..settings.clone()
                    },
                },
            )
            .unwrap();
        assert_eq!(core.telemetry_install_id().unwrap(), None);
        core.shutdown();
        settings
    };

    let core = Core::open(&path, deps(github, clock, dir.path())).unwrap();
    assert_eq!(core.telemetry_install_id().unwrap(), None);

    let _outcome = core
        .dispatch(
            Actor::Human,
            Action::SetSettings {
                settings: Settings {
                    launch_telemetry: LaunchTelemetry::Enabled,
                    ..settings
                },
            },
        )
        .unwrap();
    let second_id = core
        .telemetry_install_id()
        .unwrap()
        .expect("re-enabling telemetry should create a new install id");
    assert!(
        uuid::Uuid::parse_str(&second_id).is_ok(),
        "not a uuid: {second_id}"
    );
    assert_ne!(second_id, first_id);
    core.shutdown();
}
