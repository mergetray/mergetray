//! The Oracle's window navigation: `open_stream` and `open_view` show a
//! place in the person's window through the opener `mergetray://` links use
//! ([`Core::open_target`]). Showing a view changes no state, so these never
//! dispatch.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::error::CoreError;
use crate::ids::{SessionId, StreamId, WorkflowId};
use crate::links::{AutomationsTab, OpenTarget, OverviewMode, SettingsSection, StreamTab};
use crate::service::Core;

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    OpenStream {
        stream_id: StreamId,
        tab: Option<StreamTab>,
        session_id: Option<SessionId>,
    },
    OpenView {
        destination: Destination,
        workflow_id: Option<WorkflowId>,
    },
}

#[derive(Clone, Copy, Deserialize)]
enum Destination {
    #[serde(rename = "overview")]
    Overview,
    #[serde(rename = "overview/pull-requests")]
    OverviewPullRequests,
    #[serde(rename = "overview/team")]
    OverviewTeam,
    #[serde(rename = "overview/snoozed")]
    OverviewSnoozed,
    #[serde(rename = "overview/done")]
    OverviewDone,
    #[serde(rename = "metrics")]
    Metrics,
    #[serde(rename = "automations")]
    Automations,
    #[serde(rename = "automations/workflows")]
    AutomationsWorkflows,
    #[serde(rename = "automations/routines")]
    AutomationsRoutines,
    #[serde(rename = "automations/triggers")]
    AutomationsTriggers,
    #[serde(rename = "workflow")]
    Workflow,
    #[serde(rename = "settings")]
    Settings,
    #[serde(rename = "settings/general")]
    SettingsGeneral,
    #[serde(rename = "settings/agents")]
    SettingsAgents,
    #[serde(rename = "settings/dingus")]
    SettingsDingus,
    #[serde(rename = "settings/repositories")]
    SettingsRepositories,
    #[serde(rename = "settings/worktrees")]
    SettingsWorktrees,
    #[serde(rename = "settings/terminals")]
    SettingsTerminals,
    #[serde(rename = "settings/action-log")]
    SettingsActionLog,
}

fn view_target(
    destination: Destination,
    workflow_id: Option<WorkflowId>,
) -> Result<OpenTarget, CoreError> {
    if workflow_id.is_some() && !matches!(destination, Destination::Workflow) {
        return Err(CoreError::invalid(
            "workflowId goes with destination workflow only.",
        ));
    }
    let overview = |mode| OpenTarget::Overview { mode };
    let automations = |tab| OpenTarget::Automations { tab };
    let settings = |section| OpenTarget::Settings { section };
    Ok(match destination {
        Destination::Overview => overview(None),
        Destination::OverviewPullRequests => overview(Some(OverviewMode::PullRequests)),
        Destination::OverviewTeam => overview(Some(OverviewMode::Team)),
        Destination::OverviewSnoozed => overview(Some(OverviewMode::Snoozed)),
        Destination::OverviewDone => overview(Some(OverviewMode::Done)),
        Destination::Metrics => OpenTarget::Metrics,
        Destination::Automations => automations(None),
        Destination::AutomationsWorkflows => automations(Some(AutomationsTab::Workflows)),
        Destination::AutomationsRoutines => automations(Some(AutomationsTab::Routines)),
        Destination::AutomationsTriggers => automations(Some(AutomationsTab::Triggers)),
        Destination::Workflow => OpenTarget::Workflow {
            workflow_id: workflow_id.ok_or_else(|| {
                CoreError::invalid(
                    "Name the workflow to open with workflowId (from list_workflows).",
                )
            })?,
        },
        Destination::Settings => settings(None),
        Destination::SettingsGeneral => settings(Some(SettingsSection::General)),
        Destination::SettingsAgents => settings(Some(SettingsSection::Agents)),
        Destination::SettingsDingus => settings(Some(SettingsSection::Dingus)),
        Destination::SettingsRepositories => settings(Some(SettingsSection::Repositories)),
        Destination::SettingsWorktrees => settings(Some(SettingsSection::Worktrees)),
        Destination::SettingsTerminals => settings(Some(SettingsSection::Terminals)),
        Destination::SettingsActionLog => settings(Some(SettingsSection::ActionLog)),
    })
}

pub(super) fn call(core: &Core, name: &str, args: &Value) -> Result<Value, CoreError> {
    let target = match super::parse_request(name, args)? {
        Request::OpenStream {
            stream_id,
            tab,
            session_id,
        } => {
            // The Oracle's own stream lives in its panel, not the window.
            // Only this tool refuses it; links keep opening any stream.
            let stream = crate::db::require_stream(&*core.lock()?, stream_id)?;
            if stream.origin == crate::domain::StreamOrigin::Oracle {
                return Err(CoreError::invalid(
                    "The Oracle's stream isn't shown in the window.",
                ));
            }
            OpenTarget::Stream {
                stream_id,
                // A session shows in Sessions.
                tab: tab.or(session_id.map(|_| StreamTab::Sessions)),
                session_id,
                file: None,
            }
        }
        Request::OpenView {
            destination,
            workflow_id,
        } => view_target(destination, workflow_id)?,
    };
    let opened = core.open_target(&target)?;
    Ok(json!({ "opened": opened }))
}
