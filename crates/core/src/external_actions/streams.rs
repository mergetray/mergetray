//! Stream inspection, Git/worktree status, and tracked GitHub pull request tools.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::actions::{Action, ActionOutcome, Actor};
use crate::domain::{Attention, EnvironmentKind};
use crate::environments::EnvironmentHealth;
use crate::error::CoreError;
use crate::ids::{RepositoryId, SessionId, StreamId};
use crate::pulls::PullRequest;
use crate::queries::StreamSummary;
use crate::readiness;
use crate::service::Core;
use crate::time::Timestamp;

use super::SessionToolScope;

#[derive(Deserialize)]
#[serde(
    tag = "tool",
    content = "arguments",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum ToolCall {
    ListStreams {
        repository_id: Option<RepositoryId>,
        parent_stream_id: Option<StreamId>,
        #[serde(default)]
        top_level_only: bool,
        attention: Option<Attention>,
        #[serde(default)]
        include_closed: bool,
        #[serde(default = "default_stream_limit")]
        limit: u32,
    },
    GetStream {
        stream_id: Option<StreamId>,
    },
    GetStreamGitStatus {
        stream_id: Option<StreamId>,
    },
    GetPullRequest {
        stream_id: Option<StreamId>,
        #[serde(default = "default_true")]
        include_resolved_threads: bool,
        #[serde(default)]
        include_timeline: bool,
    },
    RefreshPullRequest {
        stream_id: Option<StreamId>,
    },
    ListPendingApprovals {
        stream_id: Option<StreamId>,
    },
}

const fn default_true() -> bool {
    true
}

const fn default_stream_limit() -> u32 {
    50
}

pub(super) fn call(
    core: &Core,
    session_id: SessionId,
    root_id: StreamId,
    scope: SessionToolScope,
    name: &str,
    args: &Value,
) -> Result<Value, CoreError> {
    let request: ToolCall = super::parse_request(name, args)?;
    match request {
        ToolCall::ListStreams {
            repository_id,
            parent_stream_id,
            top_level_only,
            attention,
            include_closed,
            limit,
        } => list_streams(
            core,
            root_id,
            scope,
            repository_id,
            parent_stream_id,
            top_level_only,
            attention,
            include_closed,
            limit,
        ),
        ToolCall::GetStream { stream_id } => {
            let target_id = super::resolve_read_stream(core, root_id, scope, stream_id)?;
            get_stream(core, target_id)
        }
        ToolCall::GetStreamGitStatus { stream_id } => {
            let target_id = super::resolve_read_stream(core, root_id, scope, stream_id)?;
            get_stream_git_status(core, target_id)
        }
        ToolCall::GetPullRequest {
            stream_id,
            include_resolved_threads,
            include_timeline,
        } => {
            let target_id = super::resolve_read_stream(core, root_id, scope, stream_id)?;
            get_pull_request(core, target_id, include_resolved_threads, include_timeline)
        }
        ToolCall::RefreshPullRequest { stream_id } => {
            let target_id = super::resolve_read_stream(core, root_id, scope, stream_id)?;
            refresh_pull_request(core, session_id, target_id)
        }
        ToolCall::ListPendingApprovals { stream_id } => {
            list_pending_approvals(core, root_id, scope, stream_id)
        }
    }
}

/// Compute the caller's stream tree (`root_id` and every descendant) directly
/// from one summary snapshot so membership and metadata never diverge across locks.
pub(super) fn stream_tree_ids(streams: &[StreamSummary], root_id: StreamId) -> HashSet<StreamId> {
    let mut children: HashMap<StreamId, Vec<StreamId>> = HashMap::new();
    for summary in streams {
        if let Some(parent_id) = summary.stream.parent_id {
            children
                .entry(parent_id)
                .or_default()
                .push(summary.stream.id);
        }
    }
    let mut allowed = HashSet::from([root_id]);
    let mut stack = vec![root_id];
    while let Some(current) = stack.pop() {
        if let Some(kids) = children.get(&current) {
            for &kid in kids {
                if allowed.insert(kid) {
                    stack.push(kid);
                }
            }
        }
    }
    allowed
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the filter parameters of the list_streams MCP tool"
)]
fn list_streams(
    core: &Core,
    root_id: StreamId,
    scope: SessionToolScope,
    repository_id: Option<RepositoryId>,
    parent_stream_id: Option<StreamId>,
    top_level_only: bool,
    attention: Option<Attention>,
    include_closed: bool,
    limit: u32,
) -> Result<Value, CoreError> {
    if parent_stream_id.is_some() && top_level_only {
        return Err(CoreError::invalid(
            "Pass either parentStreamId or topLevelOnly, not both.",
        ));
    }
    let all_streams = core.list_streams()?;
    let allowed_tree = (!scope.cross_stream_reads).then(|| stream_tree_ids(&all_streams, root_id));
    if let Some(parent_id) = parent_stream_id {
        if !all_streams.iter().any(|s| s.stream.id == parent_id) {
            return Err(CoreError::not_found("Stream", &parent_id));
        }
        if let Some(allowed) = &allowed_tree
            && !allowed.contains(&parent_id)
        {
            return Err(CoreError::invalid(
                "This session can only read streams in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
            ));
        }
    }
    let filtered: Vec<_> = all_streams
        .into_iter()
        .filter(|summary| {
            allowed_tree
                .as_ref()
                .is_none_or(|ids| ids.contains(&summary.stream.id))
        })
        .filter(|summary| repository_id.is_none_or(|id| summary.stream.repository_id == Some(id)))
        .filter(|summary| parent_stream_id.is_none_or(|id| summary.stream.parent_id == Some(id)))
        .filter(|summary| !top_level_only || summary.stream.parent_id.is_none())
        .filter(|summary| match attention {
            Some(expected) => summary.effective_attention == expected,
            None => include_closed || summary.effective_attention != Attention::Done,
        })
        .collect();
    let total = filtered.len();
    let limit = usize::try_from(limit).unwrap_or(50).clamp(1, 200);
    let truncated = total > limit;
    let streams: Vec<Value> = filtered
        .into_iter()
        .take(limit)
        .map(|summary| {
            json!({
                "id": summary.stream.id,
                "title": summary.stream.title,
                "intent": summary.stream.intent,
                "repositoryId": summary.stream.repository_id,
                "parentId": summary.stream.parent_id,
                "workType": summary.stream.work_type,
                "kind": summary.stream.kind,
                "attention": summary.effective_attention,
                "closure": summary.stream.closure,
                "readiness": summary.readiness,
                "status": summary.status,
                "workingSessions": summary.working_sessions,
                "pendingApprovals": summary.pending_approvals,
                "lastActivityAt": summary.last_activity_at,
                "originReference": summary.origin_reference,
            })
        })
        .collect();
    Ok(json!({
        "streams": streams,
        "total": total,
        "truncated": truncated,
    }))
}

fn get_stream(core: &Core, target_id: StreamId) -> Result<Value, CoreError> {
    let detail = core.stream_detail(target_id)?;
    let summary = &detail.summary;
    let stream = &summary.stream;

    let open_context_comments = detail
        .context_threads
        .iter()
        .filter(|thread| thread.resolved_at.is_none())
        .count();

    let repository = detail.repository.as_ref().map(|repo| {
        json!({
            "id": repo.repository.id,
            "repo": repo.repository.repo,
            "clonePath": repo.repository.clone_path,
            "defaultBranch": repo.repository.default_branch,
            "health": repo.health,
        })
    });

    let ancestors: Vec<Value> = detail
        .ancestors
        .iter()
        .map(|ancestor| {
            json!({
                "id": ancestor.stream.id,
                "title": ancestor.stream.title,
                "parentId": ancestor.stream.parent_id,
                "attention": ancestor.effective_attention,
            })
        })
        .collect();

    let descendants: Vec<Value> = detail
        .descendants
        .iter()
        .map(|descendant| {
            json!({
                "id": descendant.summary.stream.id,
                "title": descendant.summary.stream.title,
                "depth": descendant.depth,
                "attention": descendant.summary.effective_attention,
                "readiness": descendant.summary.readiness,
                "status": descendant.summary.status,
                "pullRequest": descendant.pull_request.as_ref().map(|pr| pull_request_summary_json(pr, None)),
            })
        })
        .collect();

    let mut sessions = serde_json::to_value(&detail.sessions)?;
    // The brief is long and repeated per session; read_session has it.
    if let Value::Array(items) = &mut sessions {
        for item in items {
            if let Some(Value::Object(session)) = item.get_mut("session") {
                let _brief = session.remove("brief");
            }
        }
    }

    let workflow = workflow_progress_json(&detail);

    let pull_request = detail
        .pull_request
        .as_ref()
        .map(|pr| pull_request_summary_json(pr, Some(detail.fixed_review_threads)));

    Ok(json!({
        "stream": {
            "id": stream.id,
            "title": stream.title,
            "intent": stream.intent,
            "repositoryId": stream.repository_id,
            "parentId": stream.parent_id,
            "origin": stream.origin,
            "attention": stream.attention,
            "effectiveAttention": summary.effective_attention,
            "parentRelation": stream.parent_relation,
            "closure": stream.closure,
            "snoozedUntil": stream.snoozed_until,
            "note": stream.note,
            "workType": stream.work_type,
            "kind": stream.kind,
            "originReference": summary.origin_reference,
            "sourceLabel": summary.source_label,
            "lastActivityAt": summary.last_activity_at,
            "workingSessions": summary.working_sessions,
            "pendingApprovals": summary.pending_approvals,
            "readiness": summary.readiness,
            "status": summary.status,
            "descendantCounts": summary.descendant_counts,
            "createdAt": stream.created_at,
            "updatedAt": stream.updated_at,
        },
        "context": {
            "revision": detail.context.revision,
            "unreviewedEdits": detail.context.proposals.len(),
            "openComments": open_context_comments,
        },
        "repository": repository,
        "ancestors": ancestors,
        "descendants": descendants,
        "links": detail.links,
        "workflow": workflow,
        "sessions": sessions,
        "environment": detail.environment,
        "pullRequest": pull_request,
    }))
}

fn workflow_progress_json(detail: &crate::queries::StreamDetail) -> Value {
    let attached = detail.attached_workflow.run.as_ref().map(|run| {
        let steps: Vec<Value> = run
            .steps
            .iter()
            .map(|step| {
                let label = run
                    .definition
                    .all_nodes()
                    .find(|node| node.id == step.node_id)
                    .map(|node| node.label.as_str());
                json!({
                    "nodeId": step.node_id,
                    "label": label,
                    "visit": step.visit,
                    "status": step.status,
                    "automatic": step.automatic,
                    "sessionId": step.session_id,
                    "port": step.port,
                    "detail": step.detail,
                    "startedAt": step.started_at,
                    "finishedAt": step.finished_at,
                })
            })
            .collect();
        json!({
            "runId": run.id,
            "workflowId": run.workflow_id,
            "workflowName": run.definition.name,
            "revision": run.revision,
            "newerVersion": detail.attached_workflow.newer_version,
            "state": run.state(),
            "cursor": run.cursor,
            "currentStep": detail.attached_workflow.now,
            "activeStateAction": run.active_state_action(),
            "detail": run.detail(),
            "held": run.held(),
            "stopsNext": detail.attached_workflow.stops_next,
            "steps": steps,
            "startedAt": run.started_at,
            "finishedAt": run.finished_at(),
        })
    });
    json!({
        "stage": detail.stream_workflow.current,
        "instance": detail.stream_workflow.instance,
        "sessionActivity": detail.stream_workflow.session_activity,
        "sessionActivityError": detail.stream_workflow.session_activity_error,
        "attached": attached,
    })
}

fn get_stream_git_status(core: &Core, target_id: StreamId) -> Result<Value, CoreError> {
    let checked_at = core.now();
    let Some(inspection) = core.inspect_environment(target_id)? else {
        return Ok(json!({
            "streamId": target_id,
            "environment": Value::Null,
            "checkedAt": checked_at,
        }));
    };

    let standalone = inspection.environment.kind == EnvironmentKind::Standalone;
    let ready_git = !standalone && inspection.health == EnvironmentHealth::Ready;

    let (head, worktree_status, operation_in_progress, current_branch) = if ready_git {
        let git = core.git()?;
        let path = Path::new(&inspection.environment.path);
        let head = git.resolve_commit(path, "HEAD")?;
        let status = git.worktree_status(path)?;
        let operation = git.has_operation_in_progress(path)?;
        let branch = git.current_branch(path)?;
        (head, Some(status), Some(operation), branch)
    } else {
        (None, None, None, None)
    };

    let (local_review_state, local_review_error) = match core.local_change_probe(target_id, false) {
        Ok(probe) => (probe.facts.map(|facts| facts.review), None),
        Err(error) => (None, Some(error.to_string())),
    };

    let branch = if ready_git {
        current_branch
    } else if standalone {
        None
    } else {
        Some(inspection.environment.branch.clone())
    };
    let dirty = worktree_status
        .as_ref()
        .map(crate::tools::git::WorktreeStatus::is_dirty);

    Ok(json!({
        "streamId": target_id,
        "environment": inspection.environment,
        "health": inspection.health,
        "branch": branch,
        "recordedBranch": (!standalone).then_some(&inspection.environment.branch),
        "unexpectedBranch": inspection.unexpected_branch,
        "baseRef": (!standalone).then_some(&inspection.environment.base_ref),
        "baseCommit": (!standalone).then_some(&inspection.environment.base_commit),
        "head": head,
        "dirty": dirty,
        "changedPaths": inspection.changed_paths,
        "staged": worktree_status.as_ref().map(|s| &s.staged),
        "unstaged": worktree_status.as_ref().map(|s| &s.unstaged),
        "untracked": worktree_status.as_ref().map(|s| &s.untracked),
        "conflicted": worktree_status.as_ref().map(|s| &s.conflicted),
        "commitsAheadOfBase": inspection.commits_ahead_of_base,
        "unpushedCommits": inspection.unpushed_commits,
        "operationInProgress": operation_in_progress,
        "localReviewState": local_review_state,
        "localReviewError": local_review_error,
        "runningTerminals": inspection.running_terminals,
        "checkedAt": checked_at,
    }))
}

fn get_pull_request(
    core: &Core,
    target_id: StreamId,
    include_resolved_threads: bool,
    include_timeline: bool,
) -> Result<Value, CoreError> {
    let (pull, fixed_review_threads) = {
        let conn = core.lock()?;
        let Some(pull) = crate::pulls::store::for_stream(&conn, target_id)? else {
            return Ok(json!({
                "streamId": target_id,
                "pullRequest": Value::Null,
            }));
        };
        let fixed = fixed_threads_count(&conn, target_id, &pull)?;
        (pull, fixed)
    };
    let last_checked_at = last_pull_request_check(core, pull.id);
    Ok(json!({
        "streamId": target_id,
        "pullRequest": pull_request_detail_json(
            &pull,
            fixed_review_threads,
            last_checked_at,
            include_resolved_threads,
            include_timeline,
        )?,
    }))
}

fn refresh_pull_request(
    core: &Core,
    session_id: SessionId,
    target_id: StreamId,
) -> Result<Value, CoreError> {
    let pull = crate::pulls::store::for_stream(&*core.lock()?, target_id)?
        .ok_or_else(|| CoreError::invalid("This stream has no pull request."))?;
    let outcome = core.dispatch(
        Actor::Agent { session_id },
        Action::RefreshPullRequest {
            pull_request_id: pull.id,
        },
    )?;
    let ActionOutcome::PullRequestRecorded {
        pull_request,
        changes,
        ..
    } = outcome
    else {
        return Err(CoreError::invalid(
            "Unexpected pull request refresh result.",
        ));
    };
    let fixed_review_threads = {
        let conn = core.lock()?;
        fixed_threads_count(&conn, target_id, &pull_request)?
    };
    let last_checked_at = last_pull_request_check(core, pull_request.id);
    Ok(json!({
        "streamId": target_id,
        "pullRequest": pull_request_detail_json(
            &pull_request,
            fixed_review_threads,
            last_checked_at,
            true,
            false,
        )?,
        "changes": changes,
    }))
}

fn fixed_threads_count(
    conn: &rusqlite::Connection,
    stream_id: StreamId,
    pull: &PullRequest,
) -> Result<u32, CoreError> {
    let mut map = HashMap::new();
    let _previous = map.insert(stream_id, vec![pull.clone()]);
    let counts = crate::pulls::agent_review::fixed_here_by_stream(conn, &map, Some(&[stream_id]))?;
    Ok(counts.get(&stream_id).map_or(0, |fixed| fixed.closed))
}

fn last_pull_request_check(
    core: &Core,
    pull_request_id: crate::ids::PullRequestId,
) -> Option<Timestamp> {
    core.sync_schedule
        .lock()
        .ok()
        .and_then(|schedule| schedule.pull_request_checked.get(&pull_request_id).copied())
}

fn pull_request_summary_json(pull: &PullRequest, fixed_review_threads: Option<u32>) -> Value {
    let snapshot = &pull.snapshot;
    let mut value = json!({
        "id": pull.id,
        "repo": pull.repo,
        "number": snapshot.number,
        "title": snapshot.title,
        "url": snapshot.url,
        "state": snapshot.state,
        "isDraft": snapshot.is_draft,
        "headBranch": snapshot.head_branch,
        "headSha": snapshot.head_sha,
        "baseBranch": snapshot.base_branch,
        "author": snapshot.author,
        "viewerIsAuthor": snapshot.viewer_is_author,
        "reviewDecision": snapshot.review_decision,
        "approvedBy": snapshot.approved_by,
        "changesRequestedBy": snapshot.changes_requested_by,
        "reviewRequestedFrom": snapshot.review_requested_from,
        "unresolvedThreads": snapshot.unresolved_threads,
        "checks": {
            "state": snapshot.checks.state,
            "passed": snapshot.checks.passed,
            "failed": snapshot.checks.failed,
            "pending": snapshot.checks.pending,
            "failing": snapshot.checks.failing,
        },
        "mergeable": snapshot.mergeable,
        "mergeState": snapshot.merge_state,
        "autoMerge": snapshot.auto_merge,
        "inMergeQueue": snapshot.in_merge_queue,
        "additions": snapshot.additions,
        "deletions": snapshot.deletions,
        "changedFiles": snapshot.changed_files,
        "needsYou": readiness::pull_request_needs_you(snapshot),
        "updatedAt": snapshot.updated_at,
        "mergedAt": snapshot.merged_at,
        "closedAt": snapshot.closed_at,
        "fetchedAt": pull.fetched_at,
    });
    if let Some(fixed) = fixed_review_threads
        && let Value::Object(object) = &mut value
    {
        let _previous = object.insert("fixedReviewThreads".to_owned(), json!(fixed));
    }
    value
}

fn pull_request_detail_json(
    pull: &PullRequest,
    fixed_review_threads: u32,
    last_checked_at: Option<Timestamp>,
    include_resolved_threads: bool,
    include_timeline: bool,
) -> Result<Value, CoreError> {
    let mut value = serde_json::to_value(&pull.snapshot)?;
    if let Value::Object(object) = &mut value {
        let _avatars = object.remove("avatars");
        if !include_resolved_threads {
            let filtered: Vec<_> = pull
                .snapshot
                .review_threads
                .iter()
                .filter(|thread| !thread.resolved)
                .collect();
            let _previous =
                object.insert("reviewThreads".to_owned(), serde_json::to_value(filtered)?);
        }
        if !include_timeline {
            let _timeline = object.remove("timeline");
        }
        let _previous = object.insert("id".to_owned(), json!(pull.id));
        let _previous = object.insert("streamId".to_owned(), json!(pull.stream_id));
        let _previous = object.insert("repo".to_owned(), json!(pull.repo));
        let _previous = object.insert("fixedReviewThreads".to_owned(), json!(fixed_review_threads));
        let _previous = object.insert(
            "needsYou".to_owned(),
            json!(readiness::pull_request_needs_you(&pull.snapshot)),
        );
        let _previous = object.insert("fetchedAt".to_owned(), json!(pull.fetched_at));
        let _previous = object.insert("lastCheckedAt".to_owned(), json!(last_checked_at));
        let _previous = object.insert("createdAt".to_owned(), json!(pull.created_at));
    }
    Ok(value)
}

#[expect(
    clippy::too_many_lines,
    reason = "collects pending session approvals, workflow human-review gates, and waiting stream runs under one connection guard"
)]
fn list_pending_approvals(
    core: &Core,
    root_id: StreamId,
    scope: SessionToolScope,
    stream_id: Option<StreamId>,
) -> Result<Value, CoreError> {
    let conn = core.lock()?;

    // Snapshot stream hierarchy, titles, and origins under the same connection
    // guard as the pending-decision reads so stream moves cannot widen scope.
    let mut stream_stmt = conn.prepare("SELECT id, parent_id, title, origin FROM streams")?;
    let stream_rows = stream_stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, StreamId>(0)?,
                row.get::<_, Option<StreamId>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, crate::domain::StreamOrigin>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stream_stmt);

    let mut parents: HashMap<StreamId, Option<StreamId>> =
        HashMap::with_capacity(stream_rows.len());
    let mut stream_titles: HashMap<StreamId, String> = HashMap::with_capacity(stream_rows.len());
    let mut oracle_streams: HashSet<StreamId> = HashSet::new();
    for (id, parent_id, title, origin) in stream_rows {
        let _prev_parent = parents.insert(id, parent_id);
        let _prev_title = stream_titles.insert(id, title);
        if origin == crate::domain::StreamOrigin::Oracle {
            let _inserted = oracle_streams.insert(id);
        }
    }

    let in_caller_tree = |candidate: StreamId| -> bool {
        let mut cursor = Some(candidate);
        let mut depth = 0_usize;
        while let Some(id) = cursor {
            if id == root_id {
                return true;
            }
            depth += 1;
            if depth > parents.len() {
                return false;
            }
            cursor = parents.get(&id).copied().flatten();
        }
        false
    };

    let target_filter = match stream_id {
        Some(target_id) if target_id == root_id => Some(target_id),
        Some(_) if !scope.ordinary => {
            return Err(CoreError::invalid(
                "An automatic step can only read its own stream.",
            ));
        }
        Some(target_id) if scope.cross_stream_reads => {
            if !parents.contains_key(&target_id) {
                return Err(CoreError::not_found("Stream", &target_id));
            }
            if oracle_streams.contains(&target_id) {
                return Err(CoreError::invalid(
                    "The Oracle system stream cannot be read by another session.",
                ));
            }
            Some(target_id)
        }
        Some(target_id) => {
            if !parents.contains_key(&target_id) {
                return Err(CoreError::not_found("Stream", &target_id));
            }
            if !in_caller_tree(target_id) {
                return Err(CoreError::invalid(
                    "This session can only read streams in its own stream tree. Turn on cross-stream reads MCP access in Settings → Agents to read other streams.",
                ));
            }
            Some(target_id)
        }
        None => None,
    };

    let allowed_tree = (!scope.cross_stream_reads).then(|| {
        parents
            .keys()
            .copied()
            .filter(|&id| in_caller_tree(id))
            .collect::<HashSet<_>>()
    });
    let stream_allowed = |id: StreamId| -> bool {
        !oracle_streams.contains(&id)
            && target_filter.is_none_or(|filter| filter == id)
            && allowed_tree
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&id))
    };

    // 1. Pending session approvals (command, file change, permissions, question, workflow change, context image).
    let session_approvals: Vec<Value> = crate::sessions::store::pending_approvals(&conn)?
        .into_iter()
        .filter(|(sid, _, _)| stream_allowed(*sid))
        .map(|(sid, stream_title, approval)| {
            json!({
                "approvalId": approval.id,
                "sessionId": approval.session_id,
                "streamId": sid,
                "streamTitle": stream_title,
                "turnId": approval.turn_id,
                "kind": approval.kind,
                "command": approval.request.command,
                "cwd": approval.request.cwd,
                "reason": approval.request.reason,
                "path": approval.request.path,
                "questions": approval.request.questions,
                "createdAt": approval.created_at,
                "humanOnly": true,
            })
        })
        .collect();

    // 2. Active workflow runs paused at a HumanReview gate (excluding Oracle-bound runs).
    let mut wf_stmt = conn.prepare(
        "SELECT wr.run_json
         FROM workflow_runs wr
         LEFT JOIN streams st ON st.id = wr.stream_id
         WHERE wr.status = 'review'
           AND (st.origin IS NULL OR st.origin != 'oracle')
         ORDER BY wr.queued_at ASC, wr.id ASC",
    )?;
    let wf_runs = wf_stmt
        .query_map([], |row| {
            crate::db::json_column::<crate::workflows::WorkflowRun>(row, 0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut workflow_reviews = Vec::new();
    for run in wf_runs {
        if let Some(sid) = run.stream_id {
            if !stream_allowed(sid) {
                continue;
            }
        } else if target_filter.is_some()
            || (!scope.cross_stream_reads
                && run.definition.target != crate::workflows::WorkflowTarget::NewStream)
        {
            continue;
        }
        let Some(node) = run
            .definition
            .nodes
            .iter()
            .find(|node| node.id == run.cursor)
        else {
            continue;
        };
        let crate::workflows::NodeBody::HumanReview {
            question,
            choices,
            answer_variable,
        } = &node.body
        else {
            continue;
        };
        let step_index = u32::try_from(run.steps.len().saturating_sub(1)).unwrap_or(u32::MAX);
        workflow_reviews.push(json!({
            "runId": run.id,
            "workflowId": run.workflow_id,
            "workflowName": run.definition.name,
            "streamId": run.stream_id,
            "streamTitle": run.stream_id.and_then(|sid| stream_titles.get(&sid)),
            "nodeId": node.id,
            "label": node.label,
            "stepIndex": step_index,
            "question": question,
            "choices": choices,
            "answerVariable": answer_variable,
            "humanOnly": true,
        }));
    }

    // 3. Active attached stream runs waiting for a person.
    let mut sr_stmt = conn.prepare(
        "SELECT sr.run_json, st.title
         FROM stream_runs sr
         JOIN streams st ON st.id = sr.stream_id
         WHERE sr.active = 1 AND st.origin != 'oracle'
           AND json_extract(sr.run_json, '$.state') = 'needs_you'
         ORDER BY sr.started_at ASC, sr.rowid ASC",
    )?;
    let sr_rows = sr_stmt
        .query_map([], |row| {
            Ok((
                crate::db::json_column::<crate::workflows::attached::StreamRun>(row, 0)?,
                row.get::<_, String>(1)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut stream_run_stops = Vec::new();
    for (run, stream_title) in sr_rows {
        if !stream_allowed(run.stream_id) {
            continue;
        }
        let node = run.cursor_node();
        stream_run_stops.push(json!({
            "runId": run.id,
            "workflowId": run.workflow_id,
            "workflowName": run.definition.name,
            "streamId": run.stream_id,
            "streamTitle": stream_title,
            "nodeId": node.map(|n| n.id.as_str()),
            "stepLabel": node.map(|n| n.label.as_str()),
            "detail": run.detail(),
            "held": run.held(),
            "humanOnly": !run.is_retryable_flow_agent_step(),
        }));
    }

    let total = session_approvals.len() + workflow_reviews.len() + stream_run_stops.len();
    Ok(json!({
        "sessionApprovals": session_approvals,
        "workflowReviews": workflow_reviews,
        "streamRunStops": stream_run_stops,
        "total": total,
    }))
}
