//! Stored task templates and readiness mappings. No expressions or caller-supplied context.
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::ActionOutcome;
use crate::domain::{Stream, text_enum};
use crate::error::CoreError;
use crate::ids::{ActionId, TaskDefinitionId};
use crate::prompts::AgentTask;
use crate::pulls::PullRequestSnapshot;
use crate::readiness::RuleId;
use crate::{Core, db};

text_enum!(TaskParameter {
    PrNumber => "pr_number",
    PrUrl => "pr_url",
    PrTitle => "pr_title",
    HeadBranch => "head_branch",
    BaseBranch => "base_branch",
    StreamTitle => "stream_title",
    StreamIntent => "stream_intent",
});
impl TaskParameter {
    pub const ALL: [Self; 7] = [
        Self::PrNumber,
        Self::PrUrl,
        Self::PrTitle,
        Self::HeadBranch,
        Self::BaseBranch,
        Self::StreamTitle,
        Self::StreamIntent,
    ];
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaskDefinition {
    #[serde(default)]
    pub execution_policy: crate::sessions::ExecutionPolicy,
    pub id: TaskDefinitionId,
    pub revision: u32,
    pub name: String,
    pub template: String,
    /// Literal instructions, including arbitrary braces. Trigger bindings resolve at admission.
    #[serde(default)]
    pub plain_text: bool,
    pub parameters: Vec<TaskParameter>,
    #[serde(default)]
    pub result_schema: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaskSnapshot {
    pub definition: TaskDefinition,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaskMapping {
    pub rule: RuleId,
    pub definition_id: Option<TaskDefinitionId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCatalog {
    pub definitions: Vec<TaskDefinition>,
    pub mappings: Vec<TaskMapping>,
    pub parameters: Vec<TaskParameter>,
    #[serde(skip)]
    pub(crate) workflows: Vec<crate::workflows::Workflow>,
    // Used only to interpret old task selectors, including the PR card's Review locally.
    pub built_ins: Vec<(crate::prompts::AgentTaskKind, TaskDefinitionId)>,
}

pub(crate) fn load_definitions(conn: &Connection) -> Result<Vec<TaskDefinition>, CoreError> {
    let mut statement =
        conn.prepare("SELECT definition_json FROM task_definitions ORDER BY rowid")?;
    Ok(statement
        .query_map([], |row| db::json_column(row, 0))?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn load(conn: &Connection) -> Result<TaskCatalog, CoreError> {
    let definitions = load_definitions(conn)?;
    let workflows = crate::workflows::store::all(conn)?;
    let mut mapped_rules = std::collections::HashSet::new();
    let mappings = workflows
        .iter()
        .filter_map(|workflow| {
            let crate::workflows::WorkflowTriggerSource::PersonStarted { rule } =
                crate::workflows::runs::source(workflow)?
            else {
                return None;
            };
            if !crate::readiness::PR_CONDITIONS.contains(rule) || !mapped_rules.insert(*rule) {
                return None;
            }
            Some(TaskMapping {
                rule: *rule,
                definition_id: workflow.definition.nodes.iter().find_map(|node| {
                    if let crate::workflows::NodeBody::AgentTask {
                        task_definition_id, ..
                    } = node.body
                    {
                        task_definition_id
                    } else {
                        None
                    }
                }),
            })
        })
        .collect();
    let mut statement =
        conn.prepare("SELECT built_in, id FROM task_definitions WHERE built_in IS NOT NULL")?;
    let built_ins = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(TaskCatalog {
        definitions,
        mappings,
        workflows,
        parameters: TaskParameter::ALL.to_vec(),
        built_ins,
    })
}

impl TaskCatalog {
    pub(crate) fn definition_for(&self, task: &AgentTask) -> Result<&TaskDefinition, CoreError> {
        let id = match task {
            AgentTask::Definition { definition_id, .. } => *definition_id,
            AgentTask::LocalReview { snapshot, .. }
            | AgentTask::PreparePullRequest { snapshot }
            | AgentTask::AutomationTask { snapshot, .. }
            | AgentTask::AddressComments { snapshot, .. } => snapshot.definition.id,
            AgentTask::MergeBaseBranch { .. }
            | AgentTask::RebaseBranch { .. }
            | AgentTask::ResolveMergeConflicts { .. }
            | AgentTask::AddressReview { .. }
            | AgentTask::FixFailingChecks { .. }
            | AgentTask::ReviewPullRequest { .. } => self
                .built_ins
                .iter()
                .find(|(kind, _)| *kind == task.kind())
                .map(|(_, id)| *id)
                .ok_or_else(|| CoreError::invalid("The built-in task definition is missing."))?,
        };
        self.definitions
            .iter()
            .find(|definition| definition.id == id)
            .ok_or_else(|| CoreError::invalid("The task definition no longer exists."))
    }
}

/// Parse once, then substitute once. Braces in bound context are literal data.
fn render(
    template: &str,
    parameters: &[TaskParameter],
    mut value: impl FnMut(TaskParameter) -> Result<String, CoreError>,
) -> Result<String, CoreError> {
    let mut rest = template;
    let mut output = String::new();
    let mut used = Vec::new();
    while let Some((before, after)) = rest.split_once("{{") {
        if before.contains("}}") {
            return Err(CoreError::invalid("Unexpected }} in the prompt template."));
        }
        output.push_str(before);
        let (key, tail) = after
            .split_once("}}")
            .ok_or_else(|| CoreError::invalid("Unclosed {{ parameter in the prompt template."))?;
        let parameter = TaskParameter::parse(key)
            .ok_or_else(|| CoreError::invalid(format!("Unknown template parameter: {key}.")))?;
        if !parameters.contains(&parameter) {
            return Err(CoreError::invalid(format!(
                "Declare the {key} parameter before using it."
            )));
        }
        used.push(parameter);
        output.push_str(&value(parameter)?);
        rest = tail;
    }
    if rest.contains("}}") {
        return Err(CoreError::invalid("Unexpected }} in the prompt template."));
    }
    if parameters.iter().any(|parameter| !used.contains(parameter)) {
        return Err(CoreError::invalid(
            "Every declared parameter must appear in the template.",
        ));
    }
    output.push_str(rest);
    Ok(output)
}

pub(crate) fn resolve(
    definition: &TaskDefinition,
    stream: &Stream,
    pr: Option<&PullRequestSnapshot>,
) -> Result<String, CoreError> {
    if definition.plain_text {
        return Ok(definition.template.clone());
    }
    render(
        &definition.template,
        &definition.parameters,
        |parameter| match (parameter, pr) {
            (TaskParameter::StreamTitle, _) => Ok(stream.title.clone()),
            (TaskParameter::StreamIntent, _) => Ok(stream.intent.clone()),
            (TaskParameter::PrNumber, Some(pr)) => Ok(pr.number.to_string()),
            (TaskParameter::PrUrl, Some(pr)) => Ok(pr.url.clone()),
            (TaskParameter::PrTitle, Some(pr)) => Ok(pr.title.clone()),
            (TaskParameter::HeadBranch, Some(pr)) => Ok(pr.head_branch.clone()),
            (TaskParameter::BaseBranch, Some(pr)) => Ok(pr.base_branch.clone()),
            (parameter, None) => Err(CoreError::invalid(format!(
                "Task parameter {} requires this stream's recorded pull request.",
                parameter.as_str()
            ))),
        },
    )
    .map(|prompt| prompt.trim().to_owned())
}

/// Automation instructions with a webhook delivery's bound values. Only
/// `{{ name }}` with an ASCII identifier is a placeholder, and it must be one
/// of `variables`; other braces, such as JSON examples, are literal text.
/// Bound values are inserted once and never parsed again.
pub(crate) fn render_variables(
    template: &str,
    variables: &[String],
    mut value: impl FnMut(&str) -> Result<String, CoreError>,
) -> Result<String, CoreError> {
    let mut output = String::new();
    let mut offset = 0;
    for (span, key) in crate::workflows::template::placeholders(template) {
        if !variables.iter().any(|variable| variable == key) {
            return Err(CoreError::invalid(format!(
                "Unknown template variable: {key}. Bind it before this step."
            )));
        }
        output.push_str(template.get(offset..span.start).unwrap_or_default());
        output.push_str(&value(key)?);
        offset = span.end;
    }
    output.push_str(template.get(offset..).unwrap_or_default());
    Ok(output)
}

impl Core {
    pub fn task_catalog(&self) -> Result<TaskCatalog, CoreError> {
        let conn = self.lock()?;
        load(&conn)
    }

    pub(crate) fn save_task_definition(
        &self,
        action_id: ActionId,
        identity: (Option<TaskDefinitionId>, Option<u32>),
        name: &str,
        template: String,
        parameters: Vec<TaskParameter>,
        output: (Option<serde_json::Value>, crate::sessions::ExecutionPolicy),
    ) -> Result<ActionOutcome, CoreError> {
        let (result_schema, execution_policy) = output;
        crate::sessions::policy::validate(
            &execution_policy,
            crate::sessions::SessionProvider::Codex,
        )?;
        let (id, expected_revision) = identity;
        if name.trim().is_empty() || template.trim().is_empty() {
            return Err(CoreError::invalid(
                "Give the task a name and a prompt template.",
            ));
        }
        for (index, parameter) in parameters.iter().enumerate() {
            if parameters
                .iter()
                .take(index)
                .any(|previous| previous == parameter)
            {
                return Err(CoreError::invalid("Declare each parameter only once."));
            }
        }
        if let Some(schema) = &result_schema {
            crate::sessions::results::validate_schema(schema)?;
        }

        self.commit(action_id, |tx| {
            let mut plain_text = false;
            let revision = if let Some(id) = id {
                let catalog = load(tx)?;
                let existing = catalog
                    .definitions
                    .iter()
                    .find(|definition| definition.id == id)
                    .ok_or_else(|| CoreError::invalid("The task definition no longer exists."))?;
                if expected_revision != Some(existing.revision) {
                    return Err(CoreError::invalid(
                        "This task changed. Reload it before saving.",
                    ));
                }
                plain_text = existing.plain_text;
                existing
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| CoreError::invalid("Task revision limit reached."))?
            } else {
                1
            };
            if plain_text && !parameters.is_empty() {
                return Err(CoreError::invalid("Literal instructions have no declared parameters. Create a task with inputs instead."));
            }
            if !plain_text {
                let _validated = render(&template, &parameters, |_| Ok(String::new()))?;
            }
            let definition = TaskDefinition {
                id: id.unwrap_or_else(TaskDefinitionId::generate),
                revision,
                name: name.trim().to_owned(),
                template,
                plain_text,
                parameters,
                result_schema,
                execution_policy,
            };
            let _rows = tx.execute(
                "INSERT INTO task_definitions (id, definition_json) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET definition_json = excluded.definition_json",
                params![definition.id, serde_json::to_string(&definition)?],
            )?;
            for workflow in crate::workflows::store::all(tx)?.into_iter().filter(|workflow| workflow.state == crate::workflows::WorkflowState::Enabled && workflow.definition.uses_task(definition.id)) {
                crate::workflows::actions::runnable(tx, &workflow.definition)?;
            }
            Ok(ActionOutcome::TaskDefinitionSaved { definition })
        })
    }

    pub(crate) fn delete_task_definition(
        &self,
        id: ActionId,
        definition_id: TaskDefinitionId,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(id, |tx| {
            let catalog = load(tx)?;
            if !catalog
                .definitions
                .iter()
                .any(|task| task.id == definition_id)
            {
                return Err(CoreError::not_found("Task", &definition_id));
            }
            if crate::workflows::store::all(tx)?.iter().any(|workflow| {
                workflow.state != crate::workflows::WorkflowState::Archived
                    && workflow.definition.uses_task(definition_id)
            }) {
                return Err(CoreError::invalid(
                    "A workflow uses this task. Archive it before deleting the task.",
                ));
            }
            if catalog.built_ins.iter().any(|(_, id)| *id == definition_id)
                || catalog
                    .mappings
                    .iter()
                    .any(|mapping| mapping.definition_id == Some(definition_id))
            {
                return Err(CoreError::invalid("This task is still in use."));
            }
            let _rows = tx.execute(
                "DELETE FROM task_definitions WHERE id = ?1",
                [definition_id],
            )?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    None,
                    None,
                    crate::events::EventPayload::TaskDefinitionDeleted { definition_id },
                ),
            )?;
            Ok(ActionOutcome::TaskDefinitionDeleted { definition_id })
        })
    }

    pub(crate) fn set_task_mapping(
        &self,
        action_id: ActionId,
        rule: RuleId,
        definition_id: Option<TaskDefinitionId>,
    ) -> Result<ActionOutcome, CoreError> {
        self.commit(action_id, |tx| {
            let catalog = load(tx)?;
            if !catalog.mappings.iter().any(|mapping| mapping.rule == rule) {
                return Err(CoreError::invalid(
                    "This readiness rule has no configurable task button.",
                ));
            }
            if let Some(definition_id) = definition_id
                && !catalog
                    .definitions
                    .iter()
                    .any(|definition| definition.id == definition_id)
            {
                return Err(CoreError::invalid("The task definition no longer exists."));
            }
            let mut workflow = catalog.workflows.into_iter().find(|workflow| matches!(crate::workflows::runs::source(workflow), Some(crate::workflows::WorkflowTriggerSource::PersonStarted { rule: candidate }) if *candidate == rule)).ok_or_else(|| CoreError::invalid("This readiness rule has no configurable task button."))?;
            for node in &mut workflow.definition.nodes {
                if let crate::workflows::NodeBody::AgentTask { task_definition_id, prompt, instructions, .. } = &mut node.body {
                    // A chosen task replaces the prompt, so this is a workflow-only copy.
                    node.shared = None;
                    *task_definition_id = definition_id;
                    *prompt = None;
                    instructions.clear();
                }
            }
            if let Some(definition) = catalog.definitions.iter().find(|definition| Some(definition.id) == definition_id) {
                workflow.definition.name.clone_from(&definition.name);
            }
            workflow.state = if definition_id.is_some() { crate::workflows::WorkflowState::Enabled } else { crate::workflows::WorkflowState::Archived };
            workflow.revision += 1;
            workflow.updated_at = self.now();
            crate::workflows::store::update(tx, &workflow)?;
            db::insert_event(tx, &self.event(action_id, None, None, crate::events::EventPayload::WorkflowSaved { workflow_id: workflow.definition.id, name: workflow.definition.name }))?;
            Ok(ActionOutcome::TaskMappingSaved {
                mapping: TaskMapping {
                    rule,
                    definition_id,
                },
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_context_is_literal_and_legacy_task_history_still_decodes() {
        let rendered = render(
            "Read {{pr_title}} for {{stream_title}}",
            &[TaskParameter::PrTitle, TaskParameter::StreamTitle],
            |parameter| {
                Ok(match parameter {
                    TaskParameter::PrTitle => "Fix {{stream_title}}".to_owned(),
                    TaskParameter::PrNumber
                    | TaskParameter::PrUrl
                    | TaskParameter::HeadBranch
                    | TaskParameter::BaseBranch
                    | TaskParameter::StreamTitle
                    | TaskParameter::StreamIntent => "Widgets }}".to_owned(),
                })
            },
        )
        .unwrap();
        assert_eq!(rendered, "Read Fix {{stream_title}} for Widgets }}");
        let variables = ["alert".to_owned()];
        let rendered = render_variables(
            r#"Check {{alert}} in {"a":{"b":1}} and {{ "x": 2 }} {{"#,
            &variables,
            |_| Ok("{{alert}}".to_owned()),
        )
        .unwrap();
        assert_eq!(
            rendered,
            r#"Check {{alert}} in {"a":{"b":1}} and {{ "x": 2 }} {{"#
        );
        assert!(render_variables("{{alert_title}}", &variables, |_| Ok(String::new())).is_err());
        let legacy: AgentTask =
            serde_json::from_str(r#"{"kind":"address_review","number":42}"#).unwrap();
        assert_eq!(
            legacy,
            AgentTask::AddressReview {
                number: 42,
                comment_ids: Vec::new()
            }
        );
        let legacy: TaskDefinition = serde_json::from_value(serde_json::json!({
            "id": TaskDefinitionId::generate(), "revision": 1, "name": "Old task", "template": "reply old", "parameters": []
        })).unwrap();
        assert_eq!(
            legacy.execution_policy,
            crate::sessions::ExecutionPolicy::Ordinary
        );
    }
}
