//! GitHub sources: reads through `gh api` and turns GitHub objects into
//! items, each with a stable identity and a body in the shape of GitHub's
//! own webhook payload for that event (`{action, issue, label,
//! repository}` and so on), so its paths read the same as in GitHub's
//! documentation.
//!
//! Each poll reads the newest page only (up to 100 issue events, 10
//! deployments, 50 workflow runs, or 30 releases), so a source polled about
//! once a minute sees everything but the busiest repositories.

use serde_json::{Value, json};

use super::{GithubWatch, WorkflowConclusion};
use crate::domain::RepoRef;
use crate::time::Timestamp;
use crate::tools::github::{GitHub, SourceError};
use crate::triggers::TriggerVariable;

/// Deployments whose statuses are read on every poll, newest first.
const ALWAYS_READ_DEPLOYMENTS: usize = 3;

/// One new thing a source saw.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Item {
    /// Unique per GitHub object and event, so a repeat is delivered once.
    pub external_id: String,
    /// When it happened on GitHub; the cursor moves to the newest.
    pub at: Timestamp,
    pub body: Value,
}

/// Items from `cursor` on (all of the first page without one), oldest first.
pub(crate) fn poll(
    github: &dyn GitHub,
    repo: &RepoRef,
    watch: &GithubWatch,
    cursor: Option<Timestamp>,
) -> Result<Vec<Item>, SourceError> {
    let mut items = match watch {
        GithubWatch::IssueLabeled { label } => labeled_issues(github, repo, label)?,
        GithubWatch::DeploymentStatus { environment } => {
            deployment_statuses(github, repo, environment, cursor)?
        }
        GithubWatch::WorkflowRun {
            workflow,
            conclusion,
        } => workflow_runs(github, repo, workflow, *conclusion)?,
        GithubWatch::ReleasePublished => releases(github, repo)?,
    };
    items.retain(|item| cursor.is_none_or(|cursor| item.at >= cursor));
    items.sort_by(|a, b| {
        a.at.cmp(&b.at)
            .then_with(|| a.external_id.cmp(&b.external_id))
    });
    Ok(items)
}

fn array<'a>(value: &'a Value, what: &str) -> Result<&'a Vec<Value>, SourceError> {
    value.as_array().ok_or_else(|| SourceError::Parse {
        detail: format!("expected a list of {what}"),
    })
}

fn time(value: &Value, field: &str) -> Option<Timestamp> {
    value
        .get(field)?
        .as_str()?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|time| Timestamp::from_millis(time.as_millisecond()))
}

fn required_id(value: &Value, field: &str) -> Result<u64, SourceError> {
    value
        .get(field)
        .and_then(Value::as_u64)
        .ok_or_else(|| SourceError::Parse {
            detail: format!("missing GitHub {field}"),
        })
}

fn required_text<'a>(value: &'a Value, field: &str) -> Result<&'a str, SourceError> {
    value
        .get(field)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| SourceError::Parse {
            detail: format!("missing or invalid GitHub {field}"),
        })
}

fn required_time(value: &Value, field: &str) -> Result<Timestamp, SourceError> {
    time(value, field).ok_or_else(|| SourceError::Parse {
        detail: format!("missing GitHub {field}"),
    })
}

/// Percent-encodes a query value.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// The repository, as webhook payloads name it.
fn repository(repo: &RepoRef) -> Value {
    json!({ "full_name": repo.to_string(), "name": repo.name, "owner": { "login": repo.owner } })
}

/// What a source watching `watch` provides, by variable name: the
/// fields people reach for, at their place in the body.
pub(crate) fn variables(watch: &GithubWatch) -> Vec<TriggerVariable> {
    let fields: &[(&str, &str)] = match watch {
        GithubWatch::IssueLabeled { .. } => &[
            ("issue_title", "issue.title"),
            ("issue_number", "issue.number"),
            ("issue_url", "issue.html_url"),
            ("issue_body", "issue.body"),
            ("issue_author", "issue.user.login"),
            ("label", "label.name"),
        ],
        GithubWatch::DeploymentStatus { .. } => &[
            ("environment", "deployment.environment"),
            ("deployment_ref", "deployment.ref"),
            ("deployment_sha", "deployment.sha"),
            ("deployment_state", "deployment_status.state"),
            ("deployment_description", "deployment_status.description"),
            ("environment_url", "deployment_status.environment_url"),
        ],
        GithubWatch::WorkflowRun { .. } => &[
            ("workflow", "workflow_run.name"),
            ("run_conclusion", "workflow_run.conclusion"),
            ("run_url", "workflow_run.html_url"),
            ("run_branch", "workflow_run.head_branch"),
            ("run_sha", "workflow_run.head_sha"),
            ("run_number", "workflow_run.run_number"),
        ],
        GithubWatch::ReleasePublished => &[
            ("release_name", "release.name"),
            ("release_tag", "release.tag_name"),
            ("release_url", "release.html_url"),
            ("release_notes", "release.body"),
        ],
    };
    fields
        .iter()
        .chain(&[("repository", "repository.full_name")])
        .map(|(name, path)| TriggerVariable {
            name: (*name).to_owned(),
            path: (*path).to_owned(),
        })
        .collect()
}

/// What a source watches, in a phrase.
pub(crate) fn describe(watch: &GithubWatch) -> String {
    match watch {
        GithubWatch::IssueLabeled { label } => format!("issues labeled {label}"),
        GithubWatch::DeploymentStatus { environment } => {
            format!("deployment statuses in {environment}")
        }
        GithubWatch::WorkflowRun {
            workflow,
            conclusion: None,
        } => format!("{workflow} runs"),
        GithubWatch::WorkflowRun {
            workflow,
            conclusion: Some(conclusion),
        } => format!(
            "{workflow} runs that end in {}",
            conclusion.as_str().replace('_', " ")
        ),
        GithubWatch::ReleasePublished => "published releases".to_owned(),
    }
}

/// Issues given the label, opened with it or later. GitHub records a
/// `labeled` event in both cases.
fn labeled_issues(
    github: &dyn GitHub,
    repo: &RepoRef,
    label: &str,
) -> Result<Vec<Item>, SourceError> {
    let events = github.api_get(&format!("repos/{repo}/issues/events?per_page=100"))?;
    let mut items = Vec::new();
    for event in array(&events, "issue events")? {
        if required_text(event, "event")? == "labeled" {
            let name = event
                .pointer("/label/name")
                .and_then(Value::as_str)
                .ok_or_else(|| SourceError::Parse {
                    detail: "missing GitHub label name".to_owned(),
                })?;
            if !name.eq_ignore_ascii_case(label) {
                continue;
            }
            let issue = event.get("issue").ok_or_else(|| SourceError::Parse {
                detail: "missing GitHub issue".to_owned(),
            })?;
            if issue
                .get("pull_request")
                .is_some_and(|pull| !pull.is_null())
            {
                continue;
            }
            // Issue numbers repeat across repositories, and sources in
            // different repositories can feed one trigger.
            items.push(Item {
                external_id: format!(
                    "issue:{repo}#{}:labeled:{}",
                    required_id(issue, "number")?,
                    name.to_lowercase()
                ),
                at: required_time(event, "created_at")?,
                body: json!({
                    "action": "labeled",
                    "issue": issue,
                    "label": event.get("label"),
                    "repository": repository(repo),
                }),
            });
        }
    }
    Ok(items)
}

/// New statuses of recent deployments to the environment. The newest few
/// are always read; an older one whose last change is before the cursor
/// isn't, in case GitHub doesn't move a deployment's `updated_at` when a
/// status is added. The body is GitHub's `deployment_status` payload:
/// the status, its deployment, and the repository.
fn deployment_statuses(
    github: &dyn GitHub,
    repo: &RepoRef,
    environment: &str,
    cursor: Option<Timestamp>,
) -> Result<Vec<Item>, SourceError> {
    let deployments = github.api_get(&format!(
        "repos/{repo}/deployments?environment={}&per_page=10",
        encode(environment)
    ))?;
    let mut items = Vec::new();
    for (index, deployment) in array(&deployments, "deployments")?.iter().enumerate() {
        let deployment_id = required_id(deployment, "id")?;
        let changed = required_time(deployment, "updated_at")?;
        if index >= ALWAYS_READ_DEPLOYMENTS && cursor.is_some_and(|cursor| changed < cursor) {
            continue;
        }
        let statuses = github.api_get(&format!(
            "repos/{repo}/deployments/{deployment_id}/statuses?per_page=30"
        ))?;
        for status in array(&statuses, "deployment statuses")? {
            let status_id = required_id(status, "id")?;
            let at = required_time(status, "created_at")?;
            items.push(Item {
                external_id: format!("deployment:{deployment_id}:status:{status_id}"),
                at,
                body: json!({
                    "action": "created",
                    "deployment_status": status,
                    "deployment": deployment,
                    "repository": repository(repo),
                }),
            });
        }
    }
    Ok(items)
}

/// Finished runs of the workflow, matched by its name or its file name.
fn workflow_runs(
    github: &dyn GitHub,
    repo: &RepoRef,
    workflow: &str,
    conclusion: Option<WorkflowConclusion>,
) -> Result<Vec<Item>, SourceError> {
    let runs = github.api_get(&format!(
        "repos/{repo}/actions/runs?status=completed&per_page=50"
    ))?;
    let runs = runs
        .get("workflow_runs")
        .ok_or_else(|| SourceError::Parse {
            detail: "missing GitHub workflow_runs".to_owned(),
        })?;
    let mut items = Vec::new();
    for run in array(runs, "workflow runs")? {
        let named = run.get("name").and_then(Value::as_str) == Some(workflow);
        let file = run
            .get("path")
            .and_then(Value::as_str)
            .and_then(|path| path.rsplit('/').next())
            == Some(workflow);
        if !named && !file {
            continue;
        }
        let ended = required_text(run, "conclusion")?;
        if conclusion.is_some_and(|conclusion| ended != conclusion.as_str()) {
            continue;
        }
        let attempt = required_id(run, "run_attempt")?;
        items.push(Item {
            external_id: format!("workflow_run:{}:{attempt}", required_id(run, "id")?),
            at: required_time(run, "updated_at")?,
            body: json!({
                "action": "completed",
                "workflow_run": run,
                "repository": repository(repo),
            }),
        });
    }
    Ok(items)
}

/// Published releases; drafts have no publish time and are left out.
fn releases(github: &dyn GitHub, repo: &RepoRef) -> Result<Vec<Item>, SourceError> {
    let releases = github.api_get(&format!("repos/{repo}/releases?per_page=30"))?;
    let mut items = Vec::new();
    for release in array(&releases, "releases")? {
        let draft = release
            .get("draft")
            .and_then(Value::as_bool)
            .ok_or_else(|| SourceError::Parse {
                detail: "missing or invalid GitHub draft".to_owned(),
            })?;
        if !draft {
            items.push(Item {
                external_id: format!("release:{}", required_id(release, "id")?),
                at: required_time(release, "published_at")?,
                body: json!({
                    "action": "published",
                    "release": release,
                    "repository": repository(repo),
                }),
            });
        }
    }
    Ok(items)
}
