//! App-wide preferences, saved through the action interface.

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::domain::text_enum;
use crate::error::CoreError;
use crate::ids::{ActionId, RepositoryId};
use crate::sessions::SessionProvider;

text_enum!(
    /// How the interface chooses its colors.
    ThemeMode {
        System => "system",
        Light => "light",
        Dark => "dark",
    }
);

text_enum!(
    /// Colors chosen for how someone sees them.
    ColorVision {
        Standard => "standard",
        /// Protanopia and deuteranopia: red and green look alike, so they're
        /// told apart by blue and orange instead.
        RedGreen => "red_green",
    }
);

text_enum!(
    /// Whether the person shares app launch counts when the build supports it.
    #[derive(Default)]
    LaunchTelemetry {
        #[default]
        Enabled => "enabled",
        Disabled => "disabled",
    }
);

text_enum!(
    /// Which builds the app offers as updates.
    #[derive(Default)]
    UpdateChannel {
        #[default]
        Stable => "stable",
        /// Builds of main, made before the next release.
        Preview => "preview",
    }
);

text_enum!(
    /// An agent button whose session behavior can be chosen per repository.
    SessionAction {
        StreamWork => "stream_work",
        IssueWork => "issue_work",
        LocalReview => "local_review",
        UpdateBranch => "update_branch",
        ResolveMergeConflicts => "resolve_merge_conflicts",
        AddressReview => "address_review",
        FixFailingChecks => "fix_failing_checks",
        ReviewPullRequest => "review_pull_request",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionReuse {
    pub repository_id: Option<RepositoryId>,
    pub action: SessionAction,
}

const fn default_automatic_steps() -> u32 {
    2
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "user preferences are independent boolean toggles persisted in the settings table"
)]
pub struct Settings {
    #[serde(default)]
    pub default_agent: Option<SessionProvider>,
    pub theme: ThemeMode,
    pub color_vision: ColorVision,
    pub notifications_enabled: bool,
    pub notification_sound: bool,
    pub notify_when_focused: bool,
    pub activity_snooze_days: u32,
    pub snooze_morning_hour: u32,
    /// How many automatic steps can run at once. Steps a person starts don't
    /// count, or wait.
    #[serde(default = "default_automatic_steps")]
    pub automatic_step_limit: u32,
    /// Whether ordinary agent sessions may read streams, sessions, workflow runs,
    /// and events outside their own stream tree via MergeTray's MCP server.
    #[serde(default)]
    pub allow_cross_stream_reads_mcp: bool,
    /// Whether ordinary agent sessions may orchestrate streams outside their own
    /// stream tree (creating child streams and starting or stopping stream workflows
    /// on other streams) via MergeTray's MCP server.
    #[serde(default)]
    pub allow_cross_stream_orchestration_mcp: bool,
    /// Whether ordinary agent sessions may start eligible routines and stream workflows,
    /// inspect run progress, and retry or cancel runs via MergeTray's MCP server.
    #[serde(default)]
    pub allow_workflow_runs_mcp: bool,
    /// Whether ordinary agent sessions may inspect and configure workflows and
    /// triggers via MergeTray's MCP server.
    #[serde(default)]
    pub allow_workflow_configuration_mcp: bool,
    /// Whether automatic (`WorktreeOnly`) workflow steps and routines without an
    /// explicit per-step approval level may run with Full access (Antigravity
    /// `--dangerously-skip-permissions`).
    #[serde(default)]
    pub allow_automatic_full_access: bool,
    /// Alpha features the person turned on. Each is off until then.
    #[serde(default)]
    pub alpha_features: Vec<AlphaFeature>,
    #[serde(default)]
    pub workflow_classifier: Option<WorkflowClassifier>,
    #[serde(default)]
    pub oracle: Option<OracleConfig>,
    #[serde(default)]
    pub hidden_models: Vec<HiddenModel>,
    #[serde(default)]
    pub model_selections: Vec<ModelSelection>,
    #[serde(default)]
    pub approval_levels: Vec<AgentApprovalLevel>,
    #[serde(default)]
    pub session_reuse: Vec<SessionReuse>,
    #[serde(default)]
    pub launch_telemetry: LaunchTelemetry,
    #[serde(default)]
    pub update_channel: UpdateChannel,
}

/// The model used to interpret completed Workflow session turns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkflowClassifier {
    pub provider: SessionProvider,
    pub model: Option<String>,
    pub effort: Option<String>,
}

pub(crate) fn workflow_classifier(
    conn: &rusqlite::Connection,
) -> Result<Option<WorkflowClassifier>, CoreError> {
    Ok(conn.query_row(
        "SELECT workflow_classifier FROM settings WHERE id = 1",
        [],
        |row| crate::db::optional_json_column(row, 0),
    )?)
}

text_enum!(
    /// How two-way voice interacts with the Oracle (reserved for the upcoming voice transport).
    #[derive(Default)]
    OracleVoiceMode {
        #[default]
        Off => "off",
        PushToTalk => "push_to_talk",
        HandsFree => "hands_free",
    }
);

text_enum!(
    /// How long Dingus waits in silence before ending a spoken turn.
    #[derive(Default)]
    OracleVoicePause {
        Quick => "quick",
        #[default]
        Balanced => "balanced",
        Patient => "patient",
    }
);

/// Voice settings for the Oracle, persisted alongside its agent config so
/// two-way voice plugs in cleanly without another settings schema rewrite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct OracleVoiceConfig {
    pub mode: OracleVoiceMode,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub voice: Option<String>,
    pub speed_percent: u8,
    pub volume_percent: u8,
    pub pause: OracleVoicePause,
}

impl Default for OracleVoiceConfig {
    fn default() -> Self {
        Self {
            mode: OracleVoiceMode::Off,
            provider: None,
            model: None,
            voice: None,
            speed_percent: 100,
            volume_percent: 50,
            pause: OracleVoicePause::Balanced,
        }
    }
}

/// Agent and voice configuration for the Oracle orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OracleConfig {
    pub provider: SessionProvider,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub approval_level: Option<crate::sessions::ApprovalLevel>,
    #[serde(default)]
    pub voice: Option<OracleVoiceConfig>,
}

/// An early feature a person opts into from Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AlphaFeature {
    /// Expand Design and temporarily hide the sidebar.
    ExpandBuildPreview,
    /// Split sidebar streams into Planning and Delivery sections.
    SplitAttentionByPhase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HiddenModel {
    pub provider: SessionProvider,
    pub model: String,
}

/// An explicit picker shortlist. Providers without an entry retain legacy visibility.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModelSelection {
    pub provider: SessionProvider,
    pub models: Vec<String>,
}

/// A provider's default approval level for new sessions and workflow steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AgentApprovalLevel {
    pub provider: SessionProvider,
    pub level: crate::sessions::ApprovalLevel,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum AgentPreference {
    DefaultAgent {
        provider: SessionProvider,
    },
    ModelSelection {
        provider: SessionProvider,
        /// None shows all models. An empty list is an explicit empty shortlist.
        models: Option<Vec<String>>,
    },
    ApprovalLevel {
        provider: SessionProvider,
        /// None resets to the provider's built-in default.
        level: Option<crate::sessions::ApprovalLevel>,
    },
}

pub(crate) fn ensure_telemetry_install_id(conn: &rusqlite::Connection) -> Result<(), CoreError> {
    let _rows = conn.execute(
        "UPDATE settings
         SET telemetry_install_id = ?1
         WHERE id = 1
           AND launch_telemetry = 'enabled'
           AND (telemetry_install_id IS NULL OR trim(telemetry_install_id) = '')",
        [uuid::Uuid::new_v4().to_string()],
    )?;
    Ok(())
}

impl Core {
    pub fn settings(&self) -> Result<Settings, CoreError> {
        let conn = self.lock()?;
        Self::read_settings(&conn)
    }

    /// Returns the random anonymous installation ID used for telemetry pings,
    /// or `None` when telemetry is disabled.
    pub fn telemetry_install_id(&self) -> Result<Option<String>, CoreError> {
        let conn = self.lock()?;
        Ok(conn.query_row(
            "SELECT telemetry_install_id FROM settings WHERE id = 1 AND launch_telemetry = 'enabled'",
            [],
            |row| row.get::<_, Option<String>>(0),
        ).optional()?.flatten().filter(|id| !id.trim().is_empty()))
    }

    fn read_settings(conn: &rusqlite::Connection) -> Result<Settings, CoreError> {
        Ok(conn.query_row(
            "SELECT theme, notifications_enabled, notification_sound, notify_when_focused,
                    activity_snooze_days, hidden_models, snooze_morning_hour, session_reuse, model_selections,
                    color_vision, alpha_features, workflow_classifier, launch_telemetry, default_agent,
                    automatic_step_limit, approval_levels,
                    allow_cross_stream_reads_mcp, allow_cross_stream_orchestration_mcp,
                    allow_workflow_runs_mcp, allow_workflow_configuration_mcp,
                    allow_automatic_full_access, oracle, update_channel
             FROM settings WHERE id = 1",
            [],
            |row| {
                Ok(Settings {
                    default_agent: row.get(13)?,
                    theme: row.get(0)?,
                    color_vision: row.get(9)?,
                    notifications_enabled: row.get(1)?,
                    launch_telemetry: row.get(12)?,
                    update_channel: row.get(22)?,
                    notification_sound: row.get(2)?,
                    notify_when_focused: row.get(3)?,
                    activity_snooze_days: row.get(4)?,
                    snooze_morning_hour: row.get(6)?,
                    automatic_step_limit: row.get(14)?,
                    allow_cross_stream_reads_mcp: row.get(16)?,
                    allow_cross_stream_orchestration_mcp: row.get(17)?,
                    allow_workflow_runs_mcp: row.get(18)?,
                    allow_workflow_configuration_mcp: row.get(19)?,
                    allow_automatic_full_access: row.get(20)?,
                    alpha_features: crate::db::json_column(row, 10)?,
                    workflow_classifier: crate::db::optional_json_column(row, 11)?,
                    oracle: crate::db::optional_json_column(row, 21)?,
                    hidden_models: crate::db::json_column(row, 5)?,
                    session_reuse: crate::db::json_column(row, 7)?,
                    model_selections: crate::db::json_column(row, 8)?,
                    approval_levels: crate::db::json_column(row, 15)?,
                })
            },
        )?)
    }

    pub(crate) fn set_agent_preference(
        &self,
        action_id: ActionId,
        preference: AgentPreference,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(action_id, |tx| {
            let mut settings = Self::read_settings(tx)?;
            match preference {
                AgentPreference::DefaultAgent { provider } => {
                    let _rows =
                        tx.execute("UPDATE settings SET default_agent = ?1 WHERE id = 1", [provider])?;
                    settings.default_agent = Some(provider);
                }
                AgentPreference::ModelSelection { provider, models } => {
                    settings.hidden_models.retain(|entry| entry.provider != provider);
                    settings.model_selections.retain(|entry| entry.provider != provider);
                    if let Some(models) = models {
                        settings.model_selections.push(ModelSelection { provider, models });
                    }
                    let _rows = tx.execute(
                        "UPDATE settings SET hidden_models = ?1, model_selections = ?2 WHERE id = 1",
                        params![
                            serde_json::to_string(&settings.hidden_models)?,
                            serde_json::to_string(&settings.model_selections)?,
                        ],
                    )?;
                }
                AgentPreference::ApprovalLevel { provider, level } => {
                    crate::sessions::approval_level::validate(
                        level,
                        provider,
                        &crate::sessions::ExecutionPolicy::Ordinary,
                    )?;
                    settings
                        .approval_levels
                        .retain(|entry| entry.provider != provider);
                    if let Some(level) = level {
                        settings
                            .approval_levels
                            .push(AgentApprovalLevel { provider, level });
                    }
                    let _rows = tx.execute(
                        "UPDATE settings SET approval_levels = ?1 WHERE id = 1",
                        [serde_json::to_string(&settings.approval_levels)?],
                    )?;
                }
            }
            Ok(ActionOutcome::SettingsSaved { settings })
        })
    }

    pub(crate) fn set_settings(
        &self,
        action_id: ActionId,
        settings: &Settings,
    ) -> Result<ActionOutcome, CoreError> {
        validate_settings(settings)?;
        let mut channel_changed = false;
        let outcome = self.commit(action_id, |tx| {
            channel_changed = Self::read_settings(tx)?.update_channel != settings.update_channel;
            let _rows = tx.execute(
                "UPDATE settings SET theme = ?1, notifications_enabled = ?2,
                 notification_sound = ?3, notify_when_focused = ?4,
                 activity_snooze_days = ?5,
                 snooze_morning_hour = ?6, session_reuse = ?7,
                 color_vision = ?8, alpha_features = ?9, workflow_classifier = ?10,
                 launch_telemetry = ?11, automatic_step_limit = ?12,
                 allow_cross_stream_reads_mcp = ?13,
                 allow_cross_stream_orchestration_mcp = ?14,
                 allow_workflow_runs_mcp = ?15,
                 allow_workflow_configuration_mcp = ?16,
                 allow_automatic_full_access = ?17,
                 oracle = ?18,
                 telemetry_install_id = CASE
                     WHEN ?11 = 'enabled' THEN COALESCE(NULLIF(telemetry_install_id, ''), ?19)
                     ELSE NULL
                 END,
                 update_channel = ?20
                 WHERE id = 1",
                params![
                    settings.theme,
                    settings.notifications_enabled,
                    settings.notification_sound,
                    settings.notify_when_focused,
                    settings.activity_snooze_days,
                    settings.snooze_morning_hour,
                    serde_json::to_string(&settings.session_reuse)?,
                    settings.color_vision,
                    serde_json::to_string(&settings.alpha_features)?,
                    settings
                        .workflow_classifier
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?,
                    settings.launch_telemetry,
                    settings.automatic_step_limit,
                    settings.allow_cross_stream_reads_mcp,
                    settings.allow_cross_stream_orchestration_mcp,
                    settings.allow_workflow_runs_mcp,
                    settings.allow_workflow_configuration_mcp,
                    settings.allow_automatic_full_access,
                    settings
                        .oracle
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?,
                    uuid::Uuid::new_v4().to_string(),
                    settings.update_channel,
                ],
            )?;
            Ok(ActionOutcome::SettingsSaved {
                settings: Self::read_settings(tx)?,
            })
        })?;
        if channel_changed {
            self.forget_available_update()?;
        }
        Ok(outcome)
    }
}

fn validate_settings(settings: &Settings) -> Result<(), CoreError> {
    if settings
        .workflow_classifier
        .as_ref()
        .is_some_and(|choice| choice.provider == SessionProvider::Antigravity)
    {
        return Err(CoreError::invalid(
            "Antigravity runs interactive sessions. Choose another agent for workflow suggestions.",
        ));
    }
    if settings.workflow_classifier.as_ref().is_some_and(|choice| {
        choice
            .model
            .as_deref()
            .is_some_and(|model| model.trim().is_empty())
            || choice
                .effort
                .as_deref()
                .is_some_and(|effort| effort.trim().is_empty())
    }) {
        return Err(CoreError::invalid(
            "Choose a valid Workflow model and effort.",
        ));
    }
    if let Some(choice) = settings.oracle.as_ref() {
        if let Some(voice) = &choice.voice {
            if !(75..=150).contains(&voice.speed_percent) {
                return Err(CoreError::invalid(
                    "Choose a speaking speed between 0.75× and 1.5×.",
                ));
            }
            if voice.volume_percent > 100 {
                return Err(CoreError::invalid(
                    "Choose a voice volume between 0% and 100%.",
                ));
            }
        }
        if choice
            .model
            .as_deref()
            .is_some_and(|model| model.trim().is_empty())
            || choice
                .effort
                .as_deref()
                .is_some_and(|effort| effort.trim().is_empty())
        {
            return Err(CoreError::invalid(
                "Choose a valid Oracle model and effort.",
            ));
        }
        crate::sessions::approval_level::validate(
            choice.approval_level,
            choice.provider,
            &crate::sessions::ExecutionPolicy::Ordinary,
        )?;
    }
    if !(1..=365).contains(&settings.activity_snooze_days) {
        return Err(CoreError::invalid(
            "Choose a snooze expiration from 1 to 365 days.",
        ));
    }
    if !(4..=11).contains(&settings.snooze_morning_hour) {
        return Err(CoreError::invalid(
            "Choose a morning time from 4 AM to 11 AM.",
        ));
    }
    if !(1..=20).contains(&settings.automatic_step_limit) {
        return Err(CoreError::invalid(
            "Choose from 1 to 20 automatic steps at once.",
        ));
    }
    Ok(())
}

pub(crate) fn default_agent(conn: &rusqlite::Connection) -> Result<SessionProvider, CoreError> {
    Ok(conn
        .query_row(
            "SELECT default_agent FROM settings WHERE id = 1",
            [],
            |row| row.get::<_, Option<SessionProvider>>(0),
        )?
        .unwrap_or(SessionProvider::Codex))
}

pub(crate) fn default_approval_level(
    conn: &rusqlite::Connection,
    provider: SessionProvider,
) -> Result<Option<crate::sessions::ApprovalLevel>, CoreError> {
    let entries: Vec<AgentApprovalLevel> = conn.query_row(
        "SELECT approval_levels FROM settings WHERE id = 1",
        [],
        |row| crate::db::json_column(row, 0),
    )?;
    Ok(entries
        .into_iter()
        .find(|entry| entry.provider == provider)
        .map(|entry| entry.level))
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each MCP capability toggle is an independent user permission"
)]
pub(crate) struct McpPermissions {
    pub(crate) cross_stream_reads: bool,
    pub(crate) cross_stream_orchestration: bool,
    pub(crate) workflow_runs: bool,
    pub(crate) workflow_configuration: bool,
    /// Showing places in the person's window (`open_stream`, `open_view`):
    /// the Oracle only, never a setting.
    pub(crate) window_navigation: bool,
}

pub(crate) fn mcp_permissions(conn: &rusqlite::Connection) -> Result<McpPermissions, CoreError> {
    Ok(conn.query_row(
        "SELECT allow_cross_stream_reads_mcp, allow_cross_stream_orchestration_mcp,
                allow_workflow_runs_mcp, allow_workflow_configuration_mcp
         FROM settings WHERE id = 1",
        [],
        |row| {
            Ok(McpPermissions {
                cross_stream_reads: row.get(0)?,
                cross_stream_orchestration: row.get(1)?,
                workflow_runs: row.get(2)?,
                workflow_configuration: row.get(3)?,
                window_navigation: false,
            })
        },
    )?)
}

pub(crate) fn allow_automatic_full_access(conn: &rusqlite::Connection) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT allow_automatic_full_access FROM settings WHERE id = 1",
        [],
        |row| row.get(0),
    )?)
}
