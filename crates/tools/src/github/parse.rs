//! Parsing GitHub GraphQL pull request responses into a [`PullRequestSnapshot`].

use std::collections::BTreeMap;

use serde_json::Value;

use mergetray_types::domain::{CommentSide, RepoRef};
use mergetray_types::pulls::{
    CheckRun, ChecksState, ChecksSummary, Deployment, DeploymentState, EditAccess,
    ListedPullRequest, Mergeability, ProbeThreadState, PullRequestFile, PullRequestProbe,
    PullRequestSnapshot, PullRequestState, PullRequestTimelineItem, ReviewDecision, ReviewState,
    ReviewThread, ReviewThreadComment, TimelineKind, Viewer,
};

/// Unified single-query pull request fetch (replaces `gh pr view` + separate
/// review GraphQL query). Variables: `owner`, `name`, `number`.
pub(super) const PULL_REQUEST_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){number title body viewerCanUpdate viewerCannotUpdateReasons url state isDraft headRefName headRefOid baseRefName author{login avatarUrl(size:64)}reviewDecision mergeable mergeStateStatus mergedAt closedAt updatedAt autoMergeRequest{enabledAt}isInMergeQueue isMergeQueueEnabled additions deletions changedFiles files(first:100){nodes{path additions deletions}}latestReviews(first:100){nodes{author{__typename login avatarUrl(size:64)}state submittedAt commit{oid}}}latestOpinionatedReviews(first:100){nodes{author{__typename login}state submittedAt commit{oid}}}reviewRequests(first:100){nodes{requestedReviewer{__typename ...on User{login avatarUrl(size:64)}...on Bot{login avatarUrl(size:64)}...on Mannequin{login}...on Team{slug}...on EnterpriseTeam{slug}}}}headCommit:commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{__typename ...on CheckRun{name status conclusion detailsUrl checkSuite{workflowRun{workflow{name}}}}...on StatusContext{context state targetUrl}}}}}}}reviewThreads(first:100){nodes{id isResolved isOutdated path diffSide line originalLine comments(first:100){totalCount nodes{id state author{__typename login avatarUrl(size:64)}body url createdAt updatedAt viewerDidAuthor viewerCanUpdate viewerCannotUpdateReasons diffHunk pullRequestReview{id}}pageInfo{hasNextPage endCursor}}}pageInfo{hasNextPage endCursor}}timelineItems(last:40,itemTypes:[ISSUE_COMMENT,PULL_REQUEST_REVIEW,PULL_REQUEST_COMMIT,MERGED_EVENT,CLOSED_EVENT,REOPENED_EVENT,READY_FOR_REVIEW_EVENT,CONVERT_TO_DRAFT_EVENT,REVIEW_REQUESTED_EVENT,DEPLOYED_EVENT,REMOVED_FROM_MERGE_QUEUE_EVENT]){nodes{__typename ...on IssueComment{id createdAt lastEditedAt body author{__typename login avatarUrl(size:64)}url viewerDidAuthor viewerCanUpdate viewerCannotUpdateReasons}...on PullRequestReview{id submittedAt state body author{__typename login avatarUrl(size:64)}url viewerDidAuthor viewerCanUpdate viewerCannotUpdateReasons}...on PullRequestCommit{commit{committedDate messageHeadline abbreviatedOid author{name user{login avatarUrl(size:64)}}}}...on MergedEvent{createdAt actor{login avatarUrl(size:64)}commit{abbreviatedOid}}...on DeployedEvent{createdAt actor{login avatarUrl(size:64)}deployment{environment latestStatus{environmentUrl}}}...on RemovedFromMergeQueueEvent{id createdAt reason actor{__typename login avatarUrl(size:64)}}...on ClosedEvent{createdAt actor{login avatarUrl(size:64)}}...on ReopenedEvent{createdAt actor{login avatarUrl(size:64)}}...on ReadyForReviewEvent{createdAt actor{login avatarUrl(size:64)}}...on ConvertToDraftEvent{createdAt actor{login avatarUrl(size:64)}}...on ReviewRequestedEvent{createdAt actor{login avatarUrl(size:64)}requestedReviewer{__typename ...on User{login avatarUrl(size:64)}...on Bot{login avatarUrl(size:64)}...on Mannequin{login}...on Team{name}...on EnterpriseTeam{name}}}}}commits(last:3){nodes{commit{oid deployments(last:10){nodes{environment state createdAt creator{login}latestStatus{state environmentUrl createdAt}}}}}}}}rateLimit{remaining limit}}";

/// Continuation query for pull requests with more than 100 review threads.
/// Only fetches the next page of `reviewThreads` without re-fetching the PR body,
/// files, timeline, deployments, or reviews. Variables: `owner`, `name`, `number`, `endCursor`.
pub(super) const REVIEW_THREADS_PAGE_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$endCursor:String!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100,after:$endCursor){nodes{id isResolved isOutdated path diffSide line originalLine comments(first:100){totalCount nodes{id state author{__typename login avatarUrl(size:64)}body url createdAt updatedAt viewerDidAuthor viewerCanUpdate viewerCannotUpdateReasons diffHunk pullRequestReview{id}}pageInfo{hasNextPage endCursor}}}pageInfo{hasNextPage endCursor}}}}rateLimit{remaining limit}}";

/// Continuation query for review threads with more than 100 comments.
/// Variables: `id` (the thread's node id), `endCursor`.
pub(super) const THREAD_COMMENTS_PAGE_QUERY: &str = "query($id:ID!,$endCursor:String!){node(id:$id){...on PullRequestReviewThread{comments(first:100,after:$endCursor){nodes{id state author{__typename login avatarUrl(size:64)}body url createdAt updatedAt viewerDidAuthor viewerCanUpdate viewerCannotUpdateReasons diffHunk pullRequestReview{id}}pageInfo{hasNextPage endCursor}}}}rateLimit{remaining limit}}";

/// Check every page before delegating merging to GitHub: it only waits for
/// required checks. Keep the head in the same response as the checks.
pub(super) const AUTO_MERGE_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$endCursor:String){repository(owner:$owner,name:$name){pullRequest(number:$number){id headRefOid commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100,after:$endCursor){nodes{__typename ...on CheckRun{name status conclusion isRequired(pullRequestNumber:$number)}...on StatusContext{context state isRequired(pullRequestNumber:$number)}}pageInfo{hasNextPage endCursor}}}}}}}}rateLimit{remaining limit}}";

/// Lightweight probe fragment for batched pull request polling.
pub(super) const PULL_REQUEST_PROBE_FRAGMENT: &str = "fragment P on PullRequest{updatedAt state isDraft headRefOid baseRefName mergeable mergeStateStatus isInMergeQueue isMergeQueueEnabled reviewDecision autoMergeRequest{enabledAt} additions deletions changedFiles reviewRequests(first:100){nodes{requestedReviewer{__typename ...on User{login}...on Bot{login}...on Mannequin{login}...on Team{slug}...on EnterpriseTeam{slug}}}}headCommit:commits(last:1){nodes{commit{statusCheckRollup{contexts(first:100){nodes{__typename ...on CheckRun{name status conclusion detailsUrl checkSuite{workflowRun{workflow{name}}}}...on StatusContext{context state targetUrl}}}}}}}reviewThreads(first:100){totalCount nodes{id isResolved isOutdated comments{totalCount}}}queueRemovals:timelineItems(last:1,itemTypes:[REMOVED_FROM_MERGE_QUEUE_EVENT]){nodes{...on RemovedFromMergeQueueEvent{id}}}commits(last:3){nodes{commit{oid deployments(last:10){nodes{environment state createdAt creator{login}latestStatus{state environmentUrl createdAt}}}}}}}";

/// Outcome of comparing a lightweight probe against the stored snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    Unchanged,
    Patchable(Box<PullRequestSnapshot>),
    NeedsFullFetch,
}

/// Parses one aliased pull request node returned by [`PULL_REQUEST_PROBE_FRAGMENT`].
pub(super) fn probe(value: &Value, viewer: Option<&Viewer>) -> Result<PullRequestProbe, String> {
    let requests = parse_requests(required_nodes(value, "reviewRequests")?, viewer)?;
    let (review_threads_total_count, review_threads) = parse_probe_review_threads(value)?;
    let last_queue_removal_id = required_nodes(value, "queueRemovals")?
        .iter()
        .rev()
        .find(|node| !node.is_null())
        .map(|node| required_text(node, "id"))
        .transpose()?;
    Ok(PullRequestProbe {
        updated_at: required_text(value, "updatedAt")?,
        state: pull_request_state(value)?,
        is_draft: required_bool(value, "isDraft")?,
        head_sha: required_text(value, "headRefOid")?,
        base_branch: required_text(value, "baseRefName")?,
        mergeable: mergeability(value)?,
        merge_state: merge_state(value)?,
        in_merge_queue: required_bool(value, "isInMergeQueue")?,
        merge_queue_enabled: required_bool(value, "isMergeQueueEnabled")?,
        review_decision: review_decision(value)?,
        auto_merge: auto_merge(value)?,
        additions: required_count(value, "additions")?,
        deletions: required_count(value, "deletions")?,
        changed_files: required_count(value, "changedFiles")?,
        review_requested_from: requests.from,
        review_requested_from_bots: requests.from_bots,
        review_requested_from_viewer: requests.from_viewer,
        checks: summarize_checks(value.get("headCommit"))?,
        review_threads_total_count,
        review_threads,
        last_queue_removal_id,
        deployments: deployments(value)?,
    })
}

fn parse_probe_review_threads(value: &Value) -> Result<(u32, Vec<ProbeThreadState>), String> {
    let connection = value
        .get("reviewThreads")
        .ok_or("missing pull request reviewThreads")?;
    let total_count = required_count(connection, "totalCount")?;
    let nodes = connection
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or("missing pull request reviewThreads")?;
    let threads = nodes
        .iter()
        .map(|node| {
            Ok(ProbeThreadState {
                id: required_text(node, "id")?,
                resolved: node
                    .get("isResolved")
                    .and_then(Value::as_bool)
                    .ok_or("missing review thread isResolved")?,
                outdated: node
                    .get("isOutdated")
                    .and_then(Value::as_bool)
                    .ok_or("missing review thread isOutdated")?,
                comments: node
                    .pointer("/comments/totalCount")
                    .and_then(Value::as_u64)
                    .and_then(|count| u32::try_from(count).ok())
                    .ok_or("missing review thread comment count")?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok((total_count, threads))
}

/// Classifies whether `probe` matches `current`, can patch `current` in memory,
/// or requires a full pull request fetch.
pub fn classify_probe(
    current: &PullRequestSnapshot,
    probe: &PullRequestProbe,
    viewer_mentioned: bool,
) -> ProbeOutcome {
    if !current.review_threads_complete
        || probe.review_threads_total_count > 100
        || probe.review_threads.len() != current.review_threads.len()
        || probe.updated_at != current.updated_at
        || probe.state != current.state
        || probe.is_draft != current.is_draft
        || probe.head_sha != current.head_sha
        || probe.base_branch != current.base_branch
        || probe.additions != current.additions
        || probe.deletions != current.deletions
        || probe.changed_files != current.changed_files
        || (current.in_merge_queue && !probe.in_merge_queue)
    {
        return ProbeOutcome::NeedsFullFetch;
    }

    let current_last_removal = current
        .timeline
        .iter()
        .rev()
        .find(|item| item.kind == TimelineKind::RemovedFromMergeQueue)
        .and_then(|item| item.id.as_deref());
    if probe.last_queue_removal_id.as_deref() != current_last_removal {
        return ProbeOutcome::NeedsFullFetch;
    }

    let mut thread_flags_changed = false;
    for (stored, probed) in current.review_threads.iter().zip(&probe.review_threads) {
        if stored.id.as_deref() != Some(probed.id.as_str())
            || stored.comments != probed.comments
            || (stored.comments > 0 && stored.thread_comments.is_empty())
        {
            return ProbeOutcome::NeedsFullFetch;
        }
        if stored.resolved != probed.resolved || stored.outdated != probed.outdated {
            thread_flags_changed = true;
        }
    }

    let target_viewer_mentioned = current.viewer_mentioned || viewer_mentioned;
    let unresolved_threads = u32::try_from(
        probe
            .review_threads
            .iter()
            .filter(|thread| !thread.resolved)
            .count(),
    )
    .unwrap_or(u32::MAX);

    let volatile_changed = probe.checks != current.checks
        || probe.mergeable != current.mergeable
        || probe.merge_state != current.merge_state
        || probe.auto_merge != current.auto_merge
        || probe.in_merge_queue != current.in_merge_queue
        || probe.merge_queue_enabled != current.merge_queue_enabled
        || probe.deployments != current.deployments
        || probe.review_decision != current.review_decision
        || probe.review_requested_from != current.review_requested_from
        || probe.review_requested_from_bots != current.review_requested_from_bots
        || probe.review_requested_from_viewer != current.review_requested_from_viewer
        || target_viewer_mentioned != current.viewer_mentioned
        || thread_flags_changed
        || unresolved_threads != current.unresolved_threads;

    if !volatile_changed {
        return ProbeOutcome::Unchanged;
    }

    let mut patched = current.clone();
    patched.checks = probe.checks.clone();
    patched.mergeable = probe.mergeable;
    patched.merge_state.clone_from(&probe.merge_state);
    patched.auto_merge = probe.auto_merge;
    patched.in_merge_queue = probe.in_merge_queue;
    patched.merge_queue_enabled = probe.merge_queue_enabled;
    patched.deployments.clone_from(&probe.deployments);
    patched.review_decision = probe.review_decision;
    patched
        .review_requested_from
        .clone_from(&probe.review_requested_from);
    patched
        .review_requested_from_bots
        .clone_from(&probe.review_requested_from_bots);
    patched.review_requested_from_viewer = probe.review_requested_from_viewer;
    patched.viewer_mentioned = target_viewer_mentioned;
    for (stored, probed) in patched.review_threads.iter_mut().zip(&probe.review_threads) {
        stored.resolved = probed.resolved;
        stored.outdated = probed.outdated;
    }
    patched.unresolved_threads = unresolved_threads;
    ProbeOutcome::Patchable(Box::new(patched))
}

/// The node ID to enable auto-merge on, after checking its head and checks.
pub(super) fn auto_merge_id(pages: &[Value], head_sha: &str) -> Result<String, String> {
    let mut id = None;
    for page in pages {
        let pull = page
            .pointer("/data/repository/pullRequest")
            .ok_or("missing pull request in the auto-merge answer")?;
        if required_text(pull, "headRefOid")? != head_sha {
            return Err("The pull request head changed. Refresh before merging.".to_owned());
        }
        id = Some(required_text(pull, "id")?);
        let checks = pull
            .pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
            .and_then(Value::as_array)
            .ok_or("missing checks in the auto-merge answer")?;
        for check in checks {
            let required = check
                .get("isRequired")
                .and_then(Value::as_bool)
                .ok_or("missing check isRequired")?;
            let run = check_run(check)?;
            if run.state == ChecksState::Failing {
                return Err(format!(
                    "{} is failing. Wait for checks to pass before merging.",
                    run.name
                ));
            }
            if !required && run.state == ChecksState::Pending {
                return Err(format!(
                    "Wait for {} to finish before merging. GitHub's auto-merge won't wait for this optional check.",
                    run.name
                ));
            }
        }
    }
    id.ok_or_else(|| "no pages in the auto-merge answer".to_owned())
}

fn parse_review_comment_author(comment: &Value) -> Result<(Option<String>, bool), String> {
    match comment.get("author") {
        Some(Value::Null) => Ok((None, false)),
        Some(author) => Ok((
            Some(required_text(author, "login")?),
            author.get("__typename").and_then(Value::as_str) == Some("Bot"),
        )),
        None => Err("missing review comment author".to_owned()),
    }
}

fn parse_thread_comments(
    thread_id: &str,
    comment_nodes: &[Value],
) -> Result<Vec<ReviewThreadComment>, String> {
    let mut thread_comments = Vec::with_capacity(comment_nodes.len());
    for (index, comment) in comment_nodes.iter().enumerate() {
        if comment.get("state").and_then(Value::as_str) == Some("PENDING") {
            continue;
        }
        let (author, author_is_bot) = parse_review_comment_author(comment)?;
        let id = optional_text(comment, "id").unwrap_or_else(|| format!("{thread_id}#{index}"));
        let body = comment
            .get("body")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .ok_or("missing review comment body")?;
        let created_at = required_text(comment, "createdAt")?;
        let url = optional_text(comment, "url");
        let updated_at = optional_text(comment, "updatedAt");
        thread_comments.push(ReviewThreadComment {
            id,
            author,
            author_is_bot,
            body,
            url,
            created_at,
            updated_at,
            viewer_did_author: comment.get("viewerDidAuthor").and_then(Value::as_bool),
            viewer_edit: edit_access(comment),
        });
    }
    Ok(thread_comments)
}

/// One review thread: where it is, whether it's settled, and its comments.
fn review_thread(thread: &Value) -> Result<ReviewThread, String> {
    let thread_id = required_text(thread, "id")?;
    let comment_nodes = thread
        .pointer("/comments/nodes")
        .and_then(Value::as_array)
        .ok_or("missing review thread comments")?;
    let first = comment_nodes.first();
    let text = |path: &str| {
        first
            .and_then(|comment| comment.pointer(path))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    };
    let line = |key: &str| match thread.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|line| u32::try_from(line).ok())
            .filter(|line| *line > 0)
            .map(Some)
            .ok_or_else(|| format!("invalid review thread {key}")),
    };
    let side = match thread.get("diffSide").and_then(Value::as_str) {
        Some("LEFT") => Some(CommentSide::Old),
        Some("RIGHT") => Some(CommentSide::New),
        _ => None,
    };
    let thread_comments = parse_thread_comments(&thread_id, comment_nodes)?;
    let (body, created_at) = if first.is_some() {
        (
            text("/body").ok_or("missing review comment body")?,
            text("/createdAt")
                .filter(|at| !at.is_empty())
                .ok_or("missing review comment createdAt")?,
        )
    } else {
        (String::new(), String::new())
    };
    let first_url = first
        .map(|comment| required_text(comment, "url"))
        .transpose()?;
    let author = match first {
        None => None,
        Some(comment) => parse_review_comment_author(comment)?.0,
    };
    Ok(ReviewThread {
        id: Some(thread_id),
        resolved: thread
            .get("isResolved")
            .and_then(Value::as_bool)
            .ok_or("missing review thread isResolved")?,
        outdated: thread
            .get("isOutdated")
            .and_then(Value::as_bool)
            .ok_or("missing review thread isOutdated")?,
        path: Some(required_text(thread, "path")?),
        line: line("line")?.or(line("originalLine")?),
        side,
        author,
        body,
        url: first_url,
        created_at,
        comments: thread
            .pointer("/comments/totalCount")
            .and_then(Value::as_u64)
            .and_then(|count| u32::try_from(count).ok())
            .ok_or("missing review thread comment count")?,
        thread_comments,
        comments_complete: comments_page(thread)? == CommentsPage::Last,
        review_id: text("/pullRequestReview/id"),
        diff_hunk: text("/diffHunk").map_or_default(|hunk| last_lines(&hunk, 3)),
    })
}

/// The last `count` lines of a diff hunk, without its `@@` header.
fn last_lines(hunk: &str, count: usize) -> String {
    let lines: Vec<&str> = hunk
        .lines()
        .filter(|line| !line.starts_with("@@"))
        .collect();
    let start = lines.len().saturating_sub(count);
    lines.get(start..).unwrap_or_default().join("\n")
}

/// GitHub's deployment states, in MergeTray's four.
fn deployment_state(state: &str) -> Result<DeploymentState, String> {
    match state {
        "ACTIVE" | "SUCCESS" => Ok(DeploymentState::Active),
        "IN_PROGRESS" | "PENDING" | "QUEUED" | "WAITING" => Ok(DeploymentState::Building),
        "ERROR" | "FAILURE" => Ok(DeploymentState::Failed),
        "INACTIVE" | "DESTROYED" | "ABANDONED" => Ok(DeploymentState::Inactive),
        other => Err(format!("unknown deployment state {other}")),
    }
}

/// Deployments of the latest commits, newest commit first. Older answers
/// without commits have none.
fn deployments(pull_request: &Value) -> Result<Vec<Deployment>, String> {
    let Some(commits) = pull_request
        .pointer("/commits/nodes")
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for node in commits.iter().rev() {
        let commit = node.get("commit").ok_or("missing deployment commit")?;
        let sha = required_text(commit, "oid")?;
        let nodes = commit
            .pointer("/deployments/nodes")
            .and_then(Value::as_array)
            .ok_or("missing commit deployments")?;
        for deployment in nodes.iter().filter(|node| !node.is_null()) {
            let status = deployment
                .get("latestStatus")
                .filter(|status| !status.is_null());
            let state = status
                .and_then(|status| status.get("state"))
                .or_else(|| deployment.get("state"))
                .and_then(Value::as_str)
                .ok_or("missing deployment state")?;
            found.push(Deployment {
                environment: optional_text(deployment, "environment")
                    .unwrap_or_else(|| "default".to_owned()),
                state: deployment_state(state)?,
                url: status
                    .and_then(|status| optional_text(status, "environmentUrl"))
                    .filter(|url| !url.is_empty()),
                sha: sha.clone(),
                creator: deployment
                    .pointer("/creator/login")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned),
                updated_at: match status {
                    Some(status) => required_text(status, "createdAt")?,
                    None => required_text(deployment, "createdAt")?,
                },
            });
        }
    }
    Ok(found)
}

fn parse_review_threads(pull_request: &Value) -> Result<Vec<ReviewThread>, String> {
    let threads = required_nodes(pull_request, "reviewThreads")?;
    let mut review_threads = Vec::new();
    for thread in threads {
        let review = review_thread(thread)?;
        let comments = thread
            .pointer("/comments/nodes")
            .and_then(Value::as_array)
            .ok_or("missing review thread comments")?;
        if review.comments > 0 && comments.is_empty() {
            return Err("missing first review thread comment".to_owned());
        }
        if let Some(first) = comments.first() {
            match first.get("state").and_then(Value::as_str) {
                Some("PENDING") => continue,
                Some("SUBMITTED") => {}
                _ => return Err("missing or invalid review comment state".to_owned()),
            }
        }
        review_threads.push(review);
    }
    Ok(review_threads)
}

/// Returns the cursor for the next page of review threads, if another page exists.
pub(super) fn review_threads_next_cursor(pull_request: &Value) -> Result<Option<String>, String> {
    let page_info = pull_request
        .pointer("/reviewThreads/pageInfo")
        .ok_or("missing reviewThreads pageInfo")?;
    let has_next_page = page_info
        .get("hasNextPage")
        .and_then(Value::as_bool)
        .ok_or("missing reviewThreads pageInfo.hasNextPage")?;
    if !has_next_page {
        return Ok(None);
    }
    let end_cursor = page_info
        .get("endCursor")
        .and_then(Value::as_str)
        .filter(|cursor| !cursor.is_empty())
        .map(ToOwned::to_owned)
        .ok_or("missing reviewThreads pageInfo.endCursor")?;
    Ok(Some(end_cursor))
}

/// Where a page of a thread's comments leaves off.
#[derive(Debug, PartialEq, Eq)]
enum CommentsPage {
    /// The answer has no page info, so whether comments are missing is unknown.
    Unknown,
    Last,
    Next(String),
}

fn comments_page(thread: &Value) -> Result<CommentsPage, String> {
    let Some(page_info) = thread.pointer("/comments/pageInfo") else {
        return Ok(CommentsPage::Unknown);
    };
    let has_next_page = page_info
        .get("hasNextPage")
        .and_then(Value::as_bool)
        .ok_or("missing comments pageInfo.hasNextPage")?;
    if !has_next_page {
        return Ok(CommentsPage::Last);
    }
    page_info
        .get("endCursor")
        .and_then(Value::as_str)
        .filter(|cursor| !cursor.is_empty())
        .map(|cursor| CommentsPage::Next(cursor.to_owned()))
        .ok_or_else(|| "missing comments pageInfo.endCursor".to_owned())
}

/// Threads on this page of review threads with more comments to fetch, as
/// (thread id, cursor).
pub(super) fn thread_comment_cursors(
    pull_request: &Value,
) -> Result<Vec<(String, String)>, String> {
    let mut cursors = Vec::new();
    for thread in required_nodes(pull_request, "reviewThreads")? {
        if let CommentsPage::Next(cursor) = comments_page(thread)? {
            cursors.push((required_text(thread, "id")?, cursor));
        }
    }
    Ok(cursors)
}

/// Appends a page of one thread's comments, from the `node` of
/// [`THREAD_COMMENTS_PAGE_QUERY`], and returns the cursor for the next page.
pub(super) fn append_thread_comments(
    snapshot: &mut PullRequestSnapshot,
    thread_id: &str,
    node: &Value,
) -> Result<Option<String>, String> {
    let nodes = node
        .pointer("/comments/nodes")
        .and_then(Value::as_array)
        .ok_or("missing review thread comments")?;
    let more = parse_thread_comments(thread_id, nodes)?;
    let next = match comments_page(node)? {
        CommentsPage::Unknown => return Err("missing comments pageInfo".to_owned()),
        CommentsPage::Last => None,
        CommentsPage::Next(cursor) => Some(cursor),
    };
    let thread = snapshot
        .review_threads
        .iter_mut()
        .find(|thread| thread.id.as_deref() == Some(thread_id))
        .ok_or_else(|| format!("no review thread {thread_id} to add comments to"))?;
    thread.thread_comments.extend(more);
    thread.comments_complete = next.is_none();
    Ok(next)
}

/// Appends one continuation page of review threads to `snapshot`.
pub(super) fn append_review_threads(
    snapshot: &mut PullRequestSnapshot,
    pull_request: &Value,
) -> Result<(), String> {
    let more = parse_review_threads(pull_request)?;
    let added_unresolved =
        u32::try_from(more.iter().filter(|thread| !thread.resolved).count()).unwrap_or(u32::MAX);
    snapshot.review_threads.extend(more);
    snapshot.unresolved_threads = snapshot.unresolved_threads.saturating_add(added_unresolved);
    Ok(())
}

fn timeline_actor<'a>(value: &'a Value, kind: &str) -> Result<&'a str, String> {
    if kind == "PullRequestCommit" {
        return Ok("");
    }
    let field = if matches!(kind, "IssueComment" | "PullRequestReview") {
        "author"
    } else {
        "actor"
    };
    let author = value
        .get(field)
        .ok_or_else(|| format!("missing timeline {field}"))?;
    if author.is_null() {
        Ok("Someone")
    } else {
        author
            .get("login")
            .and_then(Value::as_str)
            .filter(|login| !login.is_empty())
            .ok_or_else(|| format!("missing timeline {field} login"))
    }
}

fn timeline_reviewer(value: &Value) -> Result<&str, String> {
    let requested = value
        .get("requestedReviewer")
        .ok_or("missing timeline requestedReviewer")?;
    if requested.is_null() {
        return Ok("a reviewer");
    }
    let field = match requested.get("__typename").and_then(Value::as_str) {
        Some("User" | "Bot" | "Mannequin") => "login",
        Some("Team" | "EnterpriseTeam") => "name",
        _ => return Err("unknown timeline reviewer type".to_owned()),
    };
    requested
        .get(field)
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .ok_or("missing timeline reviewer name".to_owned())
}

/// A submitted review's verb and verdict; `None` for a review still pending.
fn review_verdict(value: &Value) -> Result<Option<(&'static str, Option<ReviewState>)>, String> {
    Ok(Some(match value.get("state").and_then(Value::as_str) {
        Some("APPROVED") => ("approved", Some(ReviewState::Approved)),
        Some("CHANGES_REQUESTED") => ("requested changes", Some(ReviewState::ChangesRequested)),
        Some("PENDING") if value.get("submittedAt") == Some(&Value::Null) => return Ok(None),
        Some("COMMENTED") => ("reviewed", Some(ReviewState::Commented)),
        Some("DISMISSED" | "PENDING") => ("reviewed", None),
        _ => return Err("invalid timeline review state".to_owned()),
    }))
}

/// A deployed event's environment and where to see it.
fn deployed(value: &Value) -> (Option<String>, Option<String>) {
    let deployment = value.get("deployment").filter(|node| !node.is_null());
    (
        deployment.and_then(|node| optional_text(node, "environment")),
        deployment
            .and_then(|node| node.pointer("/latestStatus/environmentUrl"))
            .and_then(Value::as_str)
            .filter(|url| !url.is_empty())
            .map(ToOwned::to_owned),
    )
}

fn queue_removal(value: &Value) -> Result<PullRequestTimelineItem, String> {
    let reason = optional_text(value, "reason").filter(|reason| !reason.is_empty());
    Ok(PullRequestTimelineItem {
        kind: TimelineKind::RemovedFromMergeQueue,
        id: Some(required_text(value, "id")?),
        occurred_at: required_text(value, "createdAt")?,
        text: reason.as_ref().map_or_else(
            || "Removed from the merge queue".to_owned(),
            |reason| {
                format!(
                    "Removed from the merge queue ({})",
                    reason.replace('_', " ")
                )
            },
        ),
        merge_queue_removal_reason: reason,
        ..PullRequestTimelineItem::default()
    })
}

fn timeline_item(value: &Value) -> Result<Option<PullRequestTimelineItem>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let kind = value
        .get("__typename")
        .and_then(Value::as_str)
        .ok_or("missing timeline item type")?;
    if kind == "PullRequestCommit" {
        return commit_item(value).map(Some);
    }
    let actor = timeline_actor(value, kind)?;
    let event = |kind: TimelineKind, verb: &str| -> Result<_, String> {
        Ok(PullRequestTimelineItem {
            kind,
            text: format!("{actor} {verb}"),
            occurred_at: required_text(value, "createdAt")?,
            ..PullRequestTimelineItem::default()
        })
    };
    let body = optional_text(value, "body").unwrap_or_default();
    let mut item = match kind {
        "IssueComment" => PullRequestTimelineItem {
            id: optional_text(value, "id"),
            url: Some(required_text(value, "url")?),
            body,
            edited_at: optional_text(value, "lastEditedAt"),
            ..event(TimelineKind::Comment, "commented")?
        },
        "PullRequestReview" => {
            let url = required_text(value, "url")?;
            let Some((action, review_state)) = review_verdict(value)? else {
                return Ok(None);
            };
            PullRequestTimelineItem {
                kind: TimelineKind::Review,
                id: optional_text(value, "id"),
                is_review: true,
                text: format!("{actor} {action}"),
                occurred_at: required_text(value, "submittedAt")?,
                url: Some(url),
                body,
                review_state,
                ..PullRequestTimelineItem::default()
            }
        }
        "MergedEvent" => PullRequestTimelineItem {
            sha: value
                .pointer("/commit/abbreviatedOid")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
            ..event(TimelineKind::Merged, "merged")?
        },
        "RemovedFromMergeQueueEvent" => queue_removal(value)?,
        "ClosedEvent" => event(TimelineKind::Closed, "closed")?,
        "ReopenedEvent" => event(TimelineKind::Reopened, "reopened")?,
        "ReadyForReviewEvent" => event(TimelineKind::ReadyForReview, "marked ready for review")?,
        "ConvertToDraftEvent" => event(TimelineKind::ConvertedToDraft, "converted to draft")?,
        "ReviewRequestedEvent" => {
            let reviewer = timeline_reviewer(value)?;
            event(
                TimelineKind::ReviewRequested,
                &format!("requested review from {reviewer}"),
            )?
        }
        "DeployedEvent" => {
            let (environment, url) = deployed(value);
            let verb = format!(
                "deployed to {}",
                environment.as_deref().unwrap_or("an environment")
            );
            PullRequestTimelineItem {
                url,
                environment,
                ..event(TimelineKind::Deployed, &verb)?
            }
        }
        _ => return Err(format!("unknown timeline item type {kind}")),
    };
    let field = if value.get("author").is_some() {
        "author"
    } else {
        "actor"
    };
    if value.get(field).is_some_and(|who| !who.is_null()) {
        item.actor = Some(actor.to_owned());
        item.actor_is_bot = value
            .pointer(&format!("/{field}/__typename"))
            .and_then(Value::as_str)
            == Some("Bot");
    }
    item.viewer_did_author = value.get("viewerDidAuthor").and_then(Value::as_bool);
    item.viewer_edit = edit_access(value);
    Ok(Some(item))
}

/// A commit on the branch: its message, short sha, and who wrote it.
fn commit_item(value: &Value) -> Result<PullRequestTimelineItem, String> {
    let commit = value.get("commit").ok_or("missing timeline commit")?;
    let title = commit
        .get("messageHeadline")
        .and_then(Value::as_str)
        .ok_or("missing timeline commit messageHeadline")?;
    Ok(PullRequestTimelineItem {
        kind: TimelineKind::Commit,
        text: format!("Commit: {title}"),
        occurred_at: required_text(commit, "committedDate")?,
        actor: commit
            .pointer("/author/user/login")
            .or_else(|| commit.pointer("/author/name"))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(ToOwned::to_owned),
        sha: optional_text(commit, "abbreviatedOid"),
        ..PullRequestTimelineItem::default()
    })
}

/// Parses one entry of a GraphQL open pull request listing.
pub(super) fn listing(value: &Value) -> Result<ListedPullRequest, String> {
    Ok(ListedPullRequest {
        number: required_number(value)?,
        head_branch: required_text(value, "headRefName")?,
        head_sha: required_text(value, "headRefOid")?,
        base_branch: required_text(value, "baseRefName")?,
        is_draft: required_bool(value, "isDraft")?,
        updated_at: required_text(value, "updatedAt")?,
    })
}

/// Whether the viewer may edit a comment or description, when the response says.
pub(super) fn edit_access(value: &Value) -> Option<EditAccess> {
    let allowed = value.get("viewerCanUpdate").and_then(Value::as_bool)?;
    let reasons: Vec<&str> = value
        .get("viewerCannotUpdateReasons")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |reasons| {
            reasons.iter().filter_map(Value::as_str).collect()
        });
    Some(EditAccess::from_github(allowed, &reasons))
}

fn required_number(value: &Value) -> Result<u32, String> {
    value
        .get("number")
        .and_then(Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
        .ok_or_else(|| "missing pull request number".to_owned())
}

fn required_text(value: &Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing pull request {key}"))
}

fn required_bool(value: &Value, key: &str) -> Result<bool, String> {
    value
        .get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("missing pull request {key}"))
}

/// Deleted accounts have a null author; malformed identities are not deleted accounts.
fn nullable_author(value: &Value) -> Result<Option<String>, String> {
    match value.get("author") {
        Some(Value::Null) => Ok(None),
        Some(author) => required_text(author, "login").map(Some),
        None => Err("missing pull request author".to_owned()),
    }
}

fn required_nodes<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value
        .get(key)
        .and_then(|connection| connection.get("nodes"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing pull request {key}"))
}

fn optional_text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(ToOwned::to_owned)
}

fn required_count(value: &Value, key: &str) -> Result<u32, String> {
    let count = value
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("missing pull request {key}"))?;
    u32::try_from(count).map_err(|_overflow| format!("pull request {key} is out of range"))
}

fn same_login(a: &str, b: Option<&str>) -> bool {
    b.is_some_and(|b| a.eq_ignore_ascii_case(b))
}

fn check_workflow_name(check: &Value) -> Option<&str> {
    check
        .pointer("/checkSuite/workflowRun/workflow/name")
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
}

fn check_run(check: &Value) -> Result<CheckRun, String> {
    let field = |key| {
        check
            .get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| format!("invalid check {key}"))
    };
    let (name, state, url) = match field("__typename")? {
        "StatusContext" => {
            let state = match field("state")? {
                "SUCCESS" => ChecksState::Passing,
                "FAILURE" | "ERROR" => ChecksState::Failing,
                "EXPECTED" | "PENDING" => ChecksState::Pending,
                other => return Err(format!("invalid check state {other:?}")),
            };
            (
                field("context")?.to_owned(),
                state,
                optional_text(check, "targetUrl"),
            )
        }
        "CheckRun" => {
            let state = match field("status")? {
                "COMPLETED" => match field("conclusion")? {
                    "SUCCESS" | "NEUTRAL" | "SKIPPED" => ChecksState::Passing,
                    "ACTION_REQUIRED" | "CANCELLED" | "FAILURE" | "STALE" | "STARTUP_FAILURE"
                    | "TIMED_OUT" => ChecksState::Failing,
                    other => return Err(format!("invalid check conclusion {other:?}")),
                },
                "IN_PROGRESS" | "PENDING" | "QUEUED" | "REQUESTED" | "WAITING" => {
                    ChecksState::Pending
                }
                other => return Err(format!("invalid check status {other:?}")),
            };
            let name = field("name")?;
            let name = check_workflow_name(check).map_or_else(
                || name.to_owned(),
                |workflow| format!("{workflow} / {name}"),
            );
            (name, state, optional_text(check, "detailsUrl"))
        }
        other => return Err(format!("invalid check __typename {other:?}")),
    };
    Ok(CheckRun { name, state, url })
}

fn summarize_checks(head_commit: Option<&Value>) -> Result<ChecksSummary, String> {
    let head_commit = head_commit.ok_or("missing pull request headCommit")?;
    let commit_nodes = head_commit
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or("invalid pull request headCommit")?;
    let checks = if let Some(first) = commit_nodes.first() {
        let commit = first
            .get("commit")
            .filter(|commit| commit.is_object())
            .ok_or("invalid pull request headCommit")?;
        let rollup = commit
            .get("statusCheckRollup")
            .ok_or("missing pull request statusCheckRollup")?;
        if rollup.is_null() {
            &[][..]
        } else {
            rollup
                .pointer("/contexts/nodes")
                .and_then(Value::as_array)
                .ok_or("invalid pull request statusCheckRollup")?
                .as_slice()
        }
    } else {
        &[][..]
    };
    let mut summary = ChecksSummary {
        state: ChecksState::None,
        passed: 0,
        failed: 0,
        pending: 0,
        failing: Vec::new(),
        runs: Vec::new(),
    };
    for check in checks {
        let CheckRun {
            name,
            state: outcome,
            url,
        } = check_run(check)?;
        // A re-run reports the same workflow and name again; show it once, worst first.
        match summary.runs.iter_mut().find(|run| run.name == name) {
            Some(run)
                if outcome == ChecksState::Failing
                    || (outcome == ChecksState::Pending && run.state == ChecksState::Passing) =>
            {
                run.state = outcome;
                run.url = url;
            }
            Some(_) => {}
            None => summary.runs.push(CheckRun {
                name,
                state: outcome,
                url,
            }),
        }
    }
    for run in &summary.runs {
        match run.state {
            ChecksState::Passing => summary.passed += 1,
            ChecksState::Pending => summary.pending += 1,
            ChecksState::Failing | ChecksState::None => {
                summary.failed += 1;
                summary.failing.push(run.name.clone());
            }
        }
    }
    summary.state = if summary.failed > 0 {
        ChecksState::Failing
    } else if summary.pending > 0 {
        ChecksState::Pending
    } else if summary.passed > 0 {
        ChecksState::Passing
    } else {
        ChecksState::None
    };
    Ok(summary)
}

fn review_state(review: &Value) -> Option<ReviewState> {
    match review.get("state").and_then(Value::as_str) {
        Some("APPROVED") => Some(ReviewState::Approved),
        Some("CHANGES_REQUESTED") => Some(ReviewState::ChangesRequested),
        Some("COMMENTED") => Some(ReviewState::Commented),
        _ => None,
    }
}

struct Reviews {
    approved_by: Vec<String>,
    commented_by: Vec<String>,
    changes_requested_by: Vec<String>,
    changes_requested_on: Vec<String>,
    changes_requested_at: Vec<String>,
    bot_reviewers: Vec<String>,
    viewer_review: Option<ReviewState>,
    viewer_reviewed_commit: Option<String>,
}

fn review_commit_oid(review: &Value) -> Option<String> {
    review
        .pointer("/commit/oid")
        .and_then(Value::as_str)
        .filter(|oid| !oid.is_empty())
        .map(ToOwned::to_owned)
}

/// A review's author as `(type, login)`, or `None` for a deleted account.
fn review_author<'a>(review: &'a Value, list: &str) -> Result<Option<(&'a str, &'a str)>, String> {
    let author = review
        .get("author")
        .ok_or_else(|| format!("missing {list} author"))?;
    if author.is_null() {
        return Ok(None);
    }
    let kind = author
        .get("__typename")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing {list} author type"))?;
    let login = author
        .get("login")
        .and_then(Value::as_str)
        .filter(|login| !login.is_empty())
        .ok_or_else(|| format!("missing {list} author login"))?;
    Ok(Some((kind, login)))
}

fn checked_review_state(review: &Value) -> Result<Option<ReviewState>, String> {
    match review.get("state").and_then(Value::as_str) {
        Some("APPROVED" | "CHANGES_REQUESTED" | "COMMENTED" | "PENDING" | "DISMISSED") => {
            Ok(review_state(review))
        }
        _ => Err("invalid review state".to_owned()),
    }
}

/// `latest` is each author's newest review, comment-only ones included; it
/// gives who commented and which reviewers are bots. `opinionated` is each
/// author's newest approval or change request, so a reviewer who requested
/// changes and then only commented still counts as requesting changes.
fn parse_reviews(
    latest: &[Value],
    opinionated: &[Value],
    login: Option<&str>,
) -> Result<Reviews, String> {
    let mut approved_by = Vec::new();
    let mut commented_by = Vec::new();
    let mut changes_requested_by = Vec::new();
    let mut changes_requested_on = Vec::new();
    let mut changes_requested_at = Vec::new();
    let mut bot_reviewers = Vec::new();
    let mut viewer_review = None;
    let mut viewer_reviewed_commit = None;

    for review in opinionated.iter().filter(|review| !review.is_null()) {
        let author = review_author(review, "opinionated review")?;
        let state = checked_review_state(review)?;
        if let Some((_, author_login)) = author {
            match state {
                Some(ReviewState::Approved) => approved_by.push(author_login.to_owned()),
                Some(ReviewState::ChangesRequested) => {
                    changes_requested_by.push(author_login.to_owned());
                }
                Some(ReviewState::Commented) | None => {}
            }
            if viewer_review.is_none()
                && same_login(author_login, login)
                && let Some(verdict @ (ReviewState::Approved | ReviewState::ChangesRequested)) =
                    state
            {
                viewer_review = Some(verdict);
                viewer_reviewed_commit = review_commit_oid(review);
            }
        }
        if state == Some(ReviewState::ChangesRequested) {
            if let Some(oid) = review_commit_oid(review) {
                changes_requested_on.push(oid);
            }
            if let Some(submitted_at) = optional_text(review, "submittedAt") {
                changes_requested_at.push(submitted_at);
            }
        }
    }

    let mut viewer_latest = None;
    for review in latest.iter().filter(|review| !review.is_null()) {
        let author = review_author(review, "latest review")?;
        let state = checked_review_state(review)?;
        let Some((kind, author_login)) = author else {
            continue;
        };
        if kind == "Bot" {
            bot_reviewers.push(author_login.to_owned());
        }
        if same_login(author_login, login) {
            // `latestReviews` holds one review per author.
            viewer_latest = Some((state, review));
        } else if state == Some(ReviewState::Commented) {
            // Agent reviews run with `--comment` post as the viewer, so only
            // other people's comment reviews count as commented-by.
            commented_by.push(author_login.to_owned());
        }
    }
    if let Some((state, review)) = viewer_latest {
        // With no verdict on file, your comment-only review is your review.
        if viewer_review.is_none() && state == Some(ReviewState::Commented) {
            viewer_review = Some(ReviewState::Commented);
        }
        // The reviewed commit is your newest submitted review's, verdict or
        // not, so an agent's comment-only review on the head still means you
        // reviewed it. A pending (draft) or dismissed review reviewed nothing.
        if viewer_review.is_some()
            && state.is_some()
            && let Some(oid) = review_commit_oid(review)
        {
            viewer_reviewed_commit = Some(oid);
        }
    }

    Ok(Reviews {
        approved_by,
        commented_by,
        changes_requested_by,
        changes_requested_on,
        changes_requested_at,
        bot_reviewers,
        viewer_review,
        viewer_reviewed_commit,
    })
}

struct Requests {
    from: Vec<String>,
    from_bots: Vec<String>,
    from_viewer: bool,
}

fn parse_requests(request_values: &[Value], viewer: Option<&Viewer>) -> Result<Requests, String> {
    let login = viewer.map(|viewer| viewer.login.as_str());
    let mut requests = Requests {
        from: Vec::new(),
        from_bots: Vec::new(),
        from_viewer: false,
    };
    for node in request_values {
        let requested = node
            .get("requestedReviewer")
            .ok_or("invalid review request")?;
        if requested.is_null() {
            continue;
        }
        let (team, bot) = match requested.get("__typename").and_then(Value::as_str) {
            Some("User" | "Mannequin") => (false, false),
            Some("Bot") => (false, true),
            Some("Team" | "EnterpriseTeam") => (true, false),
            _ => return Err("invalid review request".to_owned()),
        };
        let name = optional_text(requested, if team { "slug" } else { "login" })
            .ok_or("invalid review request")?;
        if bot {
            requests.from_bots.push(name.clone());
        }
        // Team requests name the team within the repository's organization.
        requests.from_viewer |= !team && same_login(&name, login);
        requests.from.push(name);
    }
    Ok(requests)
}

fn parse_files(value: &Value) -> Result<Vec<PullRequestFile>, String> {
    let files = value.get("files").ok_or("missing pull request files")?;
    if files.is_null() {
        return Ok(Vec::new());
    }
    let nodes = files
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or("missing pull request files")?;
    nodes
        .iter()
        .filter(|file| !file.is_null())
        .map(|file| {
            Ok(PullRequestFile {
                path: required_text(file, "path")?,
                additions: u32::try_from(
                    file.get("additions")
                        .and_then(Value::as_u64)
                        .ok_or("missing file additions")?,
                )
                .map_err(|error| error.to_string())?,
                deletions: u32::try_from(
                    file.get("deletions")
                        .and_then(Value::as_u64)
                        .ok_or("missing file deletions")?,
                )
                .map_err(|error| error.to_string())?,
            })
        })
        .collect()
}

/// Builds a snapshot of a pull request in `repo` from GraphQL's `pullRequest`
/// object. `viewer` is the signed-in GitHub user, when known.
pub fn snapshot(
    value: &Value,
    _repo: &RepoRef,
    viewer: Option<&Viewer>,
) -> Result<PullRequestSnapshot, String> {
    let login = viewer.map(|viewer| viewer.login.as_str());
    let number = required_number(value)?;
    let state = pull_request_state(value)?;
    let author = nullable_author(value)?;
    let reviews = parse_reviews(
        required_nodes(value, "latestReviews")?,
        required_nodes(value, "latestOpinionatedReviews")?,
        login,
    )?;
    let requests = parse_requests(required_nodes(value, "reviewRequests")?, viewer)?;
    let files = parse_files(value)?;
    let review_threads = parse_review_threads(value)?;
    let unresolved_threads = u32::try_from(
        review_threads
            .iter()
            .filter(|thread| !thread.resolved)
            .count(),
    )
    .unwrap_or(u32::MAX);
    let timeline = required_nodes(value, "timelineItems")?
        .iter()
        .map(timeline_item)
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    let mut avatars = BTreeMap::new();
    collect_avatars(value, &mut avatars);
    Ok(PullRequestSnapshot {
        number,
        title: required_text(value, "title")?,
        body: optional_text(value, "body").unwrap_or_default(),
        url: required_text(value, "url")?,
        state,
        is_draft: required_bool(value, "isDraft")?,
        head_branch: required_text(value, "headRefName")?,
        head_sha: required_text(value, "headRefOid")?,
        base_branch: required_text(value, "baseRefName")?,
        viewer_mentioned: false,
        viewer_is_author: author
            .as_deref()
            .is_some_and(|author| same_login(author, login)),
        viewer_edit: edit_access(value),
        review_requested_from_viewer: requests.from_viewer,
        viewer_review: reviews.viewer_review,
        viewer_reviewed_commit: reviews.viewer_reviewed_commit,
        author,
        review_decision: review_decision(value)?,
        approved_by: reviews.approved_by,
        commented_by: reviews.commented_by,
        changes_requested_by: reviews.changes_requested_by,
        changes_requested_on: reviews.changes_requested_on,
        changes_requested_at: reviews.changes_requested_at,
        review_requested_from: requests.from,
        review_requested_from_bots: requests.from_bots,
        bot_reviewers: reviews.bot_reviewers,
        unresolved_threads,
        review_threads,
        review_threads_complete: review_threads_next_cursor(value)?.is_none(),
        checks: summarize_checks(value.get("headCommit"))?,
        mergeable: mergeability(value)?,
        merge_state: merge_state(value)?,
        auto_merge: auto_merge(value)?,
        in_merge_queue: required_bool(value, "isInMergeQueue")?,
        merge_queue_enabled: required_bool(value, "isMergeQueueEnabled")?,
        additions: required_count(value, "additions")?,
        deletions: required_count(value, "deletions")?,
        changed_files: required_count(value, "changedFiles")?,
        files,
        filtered_additions: None,
        filtered_deletions: None,
        updated_at: required_text(value, "updatedAt")?,
        merged_at: optional_text(value, "mergedAt"),
        closed_at: optional_text(value, "closedAt"),
        timeline,
        deployments: deployments(value)?,
        avatars,
    })
}

/// Every login's avatar address wherever the response has one: authors,
/// reviewers, and the people and apps in the timeline. The first one found wins.
fn collect_avatars(value: &Value, avatars: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(fields) => {
            let login = fields.get("login").and_then(Value::as_str);
            let avatar = fields.get("avatarUrl").and_then(Value::as_str);
            if let (Some(login), Some(avatar)) = (login, avatar)
                && !login.is_empty()
                && !avatar.is_empty()
            {
                let _kept = avatars
                    .entry(login.to_owned())
                    .or_insert_with(|| avatar.to_owned());
            }
            for field in fields.values() {
                collect_avatars(field, avatars);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_avatars(item, avatars);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn pull_request_state(value: &Value) -> Result<PullRequestState, String> {
    match value.get("state").and_then(Value::as_str) {
        Some("OPEN") => Ok(PullRequestState::Open),
        Some("MERGED") => Ok(PullRequestState::Merged),
        Some("CLOSED") => Ok(PullRequestState::Closed),
        other => Err(format!("unknown pull request state {other:?}")),
    }
}

fn review_decision(value: &Value) -> Result<Option<ReviewDecision>, String> {
    match value.get("reviewDecision") {
        Some(Value::Null) => Ok(None),
        Some(Value::String(decision)) => match decision.as_str() {
            "APPROVED" => Ok(Some(ReviewDecision::Approved)),
            "CHANGES_REQUESTED" => Ok(Some(ReviewDecision::ChangesRequested)),
            "REVIEW_REQUIRED" => Ok(Some(ReviewDecision::ReviewRequired)),
            "" => Ok(None),
            _ => Err("invalid pull request reviewDecision".to_owned()),
        },
        _ => Err("invalid pull request reviewDecision".to_owned()),
    }
}

fn mergeability(value: &Value) -> Result<Mergeability, String> {
    match value.get("mergeable").and_then(Value::as_str) {
        Some("MERGEABLE") => Ok(Mergeability::Mergeable),
        Some("CONFLICTING") => Ok(Mergeability::Conflicting),
        Some("UNKNOWN") => Ok(Mergeability::Unknown),
        _ => Err("invalid pull request mergeable".to_owned()),
    }
}

fn auto_merge(value: &Value) -> Result<bool, String> {
    match value.get("autoMergeRequest") {
        Some(Value::Null) => Ok(false),
        Some(Value::Object(_)) => Ok(true),
        _ => Err("invalid pull request autoMergeRequest".to_owned()),
    }
}

fn merge_state(value: &Value) -> Result<String, String> {
    match value.get("mergeStateStatus").and_then(Value::as_str) {
        Some(
            state @ ("BEHIND" | "BLOCKED" | "CLEAN" | "DIRTY" | "DRAFT" | "HAS_HOOKS" | "UNKNOWN"
            | "UNSTABLE"),
        ) => Ok(state.to_lowercase()),
        _ => Err("invalid pull request mergeStateStatus".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample() -> Value {
        json!({
            "number": 12,
            "title": "Fix checkout",
            "body": "",
            "url": "https://github.com/acme/widgets/pull/12",
            "state": "OPEN",
            "isDraft": false,
            "headRefName": "mergetray/fix",
            "headRefOid": "c3",
            "baseRefName": "main",
            "author": { "login": "Alice" },
            "reviewDecision": "CHANGES_REQUESTED",
            "latestReviews": {
                "nodes": [
                    {
                        "author": { "__typename": "User", "login": "ana" },
                        "state": "APPROVED",
                        "submittedAt": "2026-10-02T12:00:00Z",
                        "commit": { "oid": "c3" }
                    },
                    {
                        "author": { "__typename": "Bot", "login": "copilot-pull-request-reviewer" },
                        "state": "COMMENTED",
                        "submittedAt": "2026-10-02T11:00:00Z",
                        "commit": { "oid": "c3" }
                    },
                    {
                        "author": { "__typename": "User", "login": "bo" },
                        "state": "CHANGES_REQUESTED",
                        "submittedAt": "2026-10-01T12:00:00Z",
                        "commit": { "oid": "c1" }
                    }
                ]
            },
            "latestOpinionatedReviews": {
                "nodes": [
                    {
                        "author": { "__typename": "User", "login": "ana" },
                        "state": "APPROVED",
                        "submittedAt": "2026-10-02T12:00:00Z",
                        "commit": { "oid": "c3" }
                    },
                    {
                        "author": { "__typename": "User", "login": "bo" },
                        "state": "CHANGES_REQUESTED",
                        "submittedAt": "2026-10-01T12:00:00Z",
                        "commit": { "oid": "c1" }
                    }
                ]
            },
            "reviewRequests": {
                "nodes": [
                    { "requestedReviewer": { "__typename": "User", "login": "cy" } },
                    { "requestedReviewer": { "__typename": "Team", "slug": "web" } }
                ]
            },
            "headCommit": {
                "nodes": [{
                    "commit": {
                        "statusCheckRollup": {
                            "contexts": {
                                "nodes": [
                                    { "__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": null, "checkSuite": { "workflowRun": null } },
                                    { "__typename": "CheckRun", "name": "lint", "status": "COMPLETED", "conclusion": "SKIPPED", "detailsUrl": null, "checkSuite": { "workflowRun": null } },
                                    { "__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": null, "checkSuite": { "workflowRun": null } },
                                    { "__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE", "detailsUrl": null, "checkSuite": { "workflowRun": null } },
                                    { "__typename": "CheckRun", "name": "e2e", "status": "IN_PROGRESS", "conclusion": null, "detailsUrl": null, "checkSuite": { "workflowRun": null } },
                                    { "__typename": "StatusContext", "context": "vercel", "state": "PENDING", "targetUrl": null }
                                ]
                            }
                        }
                    }
                }]
            },
            "mergeable": "CONFLICTING",
            "mergeStateStatus": "DIRTY",
            "autoMergeRequest": null,
            "isInMergeQueue": false,
            "isMergeQueueEnabled": false,
            "additions": 10,
            "deletions": 2,
            "changedFiles": 3,
            "files": {
                "nodes": [
                    { "path": "src/a.rs", "additions": 5, "deletions": 1 },
                    { "path": "tests/a.rs", "additions": 3, "deletions": 1 },
                    { "path": "src/b.rs", "additions": 2, "deletions": 0 }
                ]
            },
            "reviewThreads": {
                "nodes": [],
                "pageInfo": { "hasNextPage": false, "endCursor": null }
            },
            "timelineItems": { "nodes": [] },
            "commits": { "nodes": [] },
            "updatedAt": "2026-09-24T10:00:00Z",
            "mergedAt": null,
            "closedAt": null
        })
    }

    fn set_checks(value: &mut Value, checks: Value) {
        value["headCommit"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"] =
            checks;
    }

    fn repo() -> RepoRef {
        RepoRef::new("acme", "widgets").unwrap()
    }

    fn viewer(login: &str, _teams: &[&str]) -> Viewer {
        Viewer {
            login: login.to_owned(),
        }
    }

    #[test]
    fn parses_reviews_checks_and_mergeability() {
        let snapshot = snapshot(&sample(), &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert!(
            snapshot.viewer_is_author,
            "logins compare case-insensitively"
        );
        assert!(!snapshot.review_requested_from_viewer);
        assert_eq!(snapshot.approved_by, ["ana"]);
        assert_eq!(snapshot.commented_by, ["copilot-pull-request-reviewer"]);
        assert_eq!(snapshot.bot_reviewers, ["copilot-pull-request-reviewer"]);
        assert_eq!(snapshot.changes_requested_by, ["bo"]);
        assert_eq!(snapshot.changes_requested_on, ["c1"]);
        assert_eq!(snapshot.review_requested_from, ["cy", "web"]);
        assert_eq!(
            snapshot.review_decision,
            Some(ReviewDecision::ChangesRequested)
        );
        assert_eq!(
            (
                snapshot.checks.passed,
                snapshot.checks.failed,
                snapshot.checks.pending
            ),
            (2, 1, 2)
        );
        assert_eq!(snapshot.checks.failing, ["test"]);
        assert_eq!(snapshot.checks.state, ChecksState::Failing);
        assert_eq!(snapshot.mergeable, Mergeability::Conflicting);
        assert_eq!(snapshot.merge_state, "dirty");
        assert!(!snapshot.auto_merge);
        assert!(!snapshot.in_merge_queue);
        assert!(!snapshot.merge_queue_enabled);
    }

    #[test]
    fn a_change_request_outlives_the_reviewer_s_later_comments() {
        let mut value = sample();
        // CodeRabbit requested changes on c1, then only commented on c3.
        value["latestReviews"]["nodes"] = json!([{
            "author": { "__typename": "Bot", "login": "coderabbitai" },
            "state": "COMMENTED",
            "submittedAt": "2026-10-03T12:00:00Z",
            "commit": { "oid": "c3" }
        }]);
        value["latestOpinionatedReviews"]["nodes"] = json!([{
            "author": { "__typename": "Bot", "login": "coderabbitai" },
            "state": "CHANGES_REQUESTED",
            "submittedAt": "2026-10-01T12:00:00Z",
            "commit": { "oid": "c1" }
        }]);
        let snapshot = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert_eq!(snapshot.changes_requested_by, ["coderabbitai"]);
        assert_eq!(snapshot.changes_requested_on, ["c1"]);
        assert_eq!(snapshot.changes_requested_at, ["2026-10-01T12:00:00Z"]);
        assert_eq!(snapshot.commented_by, ["coderabbitai"]);
        assert_eq!(snapshot.bot_reviewers, ["coderabbitai"]);
        assert!(snapshot.approved_by.is_empty());
        assert!(PULL_REQUEST_QUERY.contains(
            "latestOpinionatedReviews(first:100){nodes{author{__typename login}state submittedAt commit{oid}}}"
        ));
    }

    #[test]
    fn an_approval_outlives_the_approver_s_later_comments() {
        let mut value = sample();
        value["latestReviews"]["nodes"] = json!([{
            "author": { "__typename": "User", "login": "ana" },
            "state": "COMMENTED",
            "submittedAt": "2026-10-03T12:00:00Z",
            "commit": { "oid": "c3" }
        }]);
        value["latestOpinionatedReviews"]["nodes"] = json!([{
            "author": { "__typename": "User", "login": "ana" },
            "state": "APPROVED",
            "submittedAt": "2026-10-02T12:00:00Z",
            "commit": { "oid": "c2" }
        }]);
        let snapshot = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert_eq!(snapshot.approved_by, ["ana"]);
        assert_eq!(snapshot.commented_by, ["ana"]);
        assert!(snapshot.changes_requested_by.is_empty());
        assert!(snapshot.changes_requested_on.is_empty());
        assert!(snapshot.changes_requested_at.is_empty());
    }

    #[test]
    fn your_verdict_outlives_your_later_comments() {
        let mut value = sample();
        value["latestReviews"]["nodes"] = json!([{
            "author": { "__typename": "User", "login": "Alice" },
            "state": "COMMENTED",
            "submittedAt": "2026-10-03T12:00:00Z",
            "commit": { "oid": "c3" }
        }]);
        value["latestOpinionatedReviews"]["nodes"] = json!([{
            "author": { "__typename": "User", "login": "Alice" },
            "state": "APPROVED",
            "submittedAt": "2026-10-02T12:00:00Z",
            "commit": { "oid": "c2" }
        }]);
        let snapshot = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert_eq!(snapshot.viewer_review, Some(ReviewState::Approved));
        assert_eq!(
            snapshot.viewer_reviewed_commit.as_deref(),
            Some("c3"),
            "the commit is your newest review's, so an agent comment on the head counts as reviewing it"
        );
        assert_eq!(snapshot.approved_by, ["Alice"]);
        assert!(
            snapshot.commented_by.is_empty(),
            "your own comment reviews are agent reviews"
        );
    }

    #[test]
    fn your_reviewed_commit_is_your_newest_review() {
        let mut value = sample();
        let opinionated = json!([{
            "author": { "__typename": "User", "login": "alice" },
            "state": "CHANGES_REQUESTED",
            "submittedAt": "2026-10-02T12:00:00Z",
            "commit": { "oid": "c2" }
        }]);
        value["latestOpinionatedReviews"]["nodes"] = opinionated.clone();
        value["latestReviews"]["nodes"] = opinionated;
        let stale = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert_eq!(stale.viewer_reviewed_commit.as_deref(), Some("c2"));
        assert_ne!(
            stale.viewer_reviewed_commit.as_deref(),
            Some(&*stale.head_sha)
        );

        // An agent review then comments as you on the head.
        value["latestReviews"]["nodes"] = json!([{
            "author": { "__typename": "User", "login": "alice" },
            "state": "COMMENTED",
            "submittedAt": "2026-10-03T12:00:00Z",
            "commit": { "oid": "c3" }
        }]);
        let current = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert_eq!(current.viewer_review, Some(ReviewState::ChangesRequested));
        assert_eq!(
            current.viewer_reviewed_commit.as_deref(),
            Some(&*current.head_sha),
            "reviewed this head on GitHub"
        );
    }

    #[test]
    fn a_pending_or_dismissed_review_doesnt_review_the_head() {
        for state in ["PENDING", "DISMISSED"] {
            let mut value = sample();
            value["latestOpinionatedReviews"]["nodes"] = json!([{
                "author": { "__typename": "User", "login": "alice" },
                "state": "APPROVED",
                "submittedAt": "2026-10-02T12:00:00Z",
                "commit": { "oid": "c2" }
            }]);
            value["latestReviews"]["nodes"] = json!([{
                "author": { "__typename": "User", "login": "alice" },
                "state": state,
                "submittedAt": null,
                "commit": { "oid": "c3" }
            }]);
            let snapshot = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
            assert_eq!(
                snapshot.viewer_review,
                Some(ReviewState::Approved),
                "{state}"
            );
            assert_eq!(
                snapshot.viewer_reviewed_commit.as_deref(),
                Some("c2"),
                "{state}: nothing was submitted on the head"
            );
        }
    }

    #[test]
    fn a_comment_only_review_is_still_your_review() {
        let mut value = sample();
        value["latestReviews"]["nodes"] = json!([{
            "author": { "__typename": "User", "login": "alice" },
            "state": "COMMENTED",
            "submittedAt": "2026-10-03T12:00:00Z",
            "commit": { "oid": "c3" }
        }]);
        value["latestOpinionatedReviews"]["nodes"] = json!([]);
        let snapshot = snapshot(&value, &repo(), Some(&viewer("alice", &[]))).unwrap();
        assert_eq!(snapshot.viewer_review, Some(ReviewState::Commented));
        assert_eq!(snapshot.viewer_reviewed_commit.as_deref(), Some("c3"));
        assert!(snapshot.approved_by.is_empty());
    }

    #[test]
    fn requires_latest_opinionated_reviews() {
        let mut value = sample();
        let _removed = value
            .as_object_mut()
            .unwrap()
            .remove("latestOpinionatedReviews");
        assert!(snapshot(&value, &repo(), None).is_err());
    }

    #[test]
    fn keeps_each_login_s_avatar_from_anywhere_in_the_pull_request() {
        let mut value = sample();
        value["author"]["avatarUrl"] = json!("https://avatars.githubusercontent.com/u/1?s=64");
        value["latestReviews"]["nodes"][0]["author"]["avatarUrl"] =
            json!("https://avatars.githubusercontent.com/u/2?s=64");
        value["timelineItems"]["nodes"] = json!([{
            "__typename": "IssueComment",
            "createdAt": "2026-01-01T00:00:00Z",
            "lastEditedAt": null,
            "body": "Walkthrough",
            "author": {
                "__typename": "Bot",
                "login": "coderabbitai",
                "avatarUrl": "https://avatars.githubusercontent.com/in/347564?s=64&v=4"
            },
            "url": "https://github.com/acme/widgets/pull/12#issuecomment-1"
        }]);
        let snapshot = snapshot(&value, &repo(), None).unwrap();
        assert_eq!(
            snapshot.avatars,
            BTreeMap::from([
                (
                    "Alice".to_owned(),
                    "https://avatars.githubusercontent.com/u/1?s=64".to_owned()
                ),
                (
                    "ana".to_owned(),
                    "https://avatars.githubusercontent.com/u/2?s=64".to_owned()
                ),
                (
                    "coderabbitai".to_owned(),
                    "https://avatars.githubusercontent.com/in/347564?s=64&v=4".to_owned()
                ),
            ])
        );
        assert!(PULL_REQUEST_QUERY.contains("author{__typename login avatarUrl(size:64)}"));
    }

    #[test]
    fn keeps_whether_you_wrote_each_comment_and_review() {
        let mut value = sample();
        value["timelineItems"]["nodes"] = json!([
            {
                "__typename": "IssueComment",
                "createdAt": "2026-01-01T00:00:00Z",
                "lastEditedAt": null,
                "body": "Looks odd",
                "author": { "__typename": "User", "login": "ana" },
                "url": "https://github.com/acme/widgets/pull/12#issuecomment-1",
                "id": "IC_1",
                "viewerDidAuthor": false
            },
            {
                "__typename": "PullRequestReview",
                "id": "PRR_1",
                "submittedAt": "2026-01-01T01:00:00Z",
                "state": "COMMENTED",
                "body": "Answered",
                "author": { "__typename": "User", "login": "alice" },
                "url": "https://github.com/acme/widgets/pull/12#pullrequestreview-1",
                "viewerDidAuthor": true
            }
        ]);
        let parsed = snapshot(&value, &repo(), None).unwrap();
        let marks: Vec<_> = parsed
            .timeline
            .iter()
            .map(|item| (item.id.as_deref(), item.viewer_did_author))
            .collect();
        assert_eq!(
            marks,
            [(Some("IC_1"), Some(false)), (Some("PRR_1"), Some(true))]
        );
        for query in [
            PULL_REQUEST_QUERY,
            REVIEW_THREADS_PAGE_QUERY,
            THREAD_COMMENTS_PAGE_QUERY,
        ] {
            assert!(query.contains("viewerDidAuthor"), "{query}");
        }
    }

    fn allowed() -> EditAccess {
        EditAccess {
            allowed: true,
            reason: None,
        }
    }

    fn refused(reason: &str) -> EditAccess {
        EditAccess {
            allowed: false,
            reason: Some(reason.to_owned()),
        }
    }

    #[test]
    fn reads_whether_you_may_edit_each_text() {
        for (node, expected) in [
            (
                json!({ "viewerCanUpdate": true, "viewerCannotUpdateReasons": [] }),
                Some(allowed()),
            ),
            (
                json!({ "viewerCanUpdate": false, "viewerCannotUpdateReasons": ["LOCKED"] }),
                Some(refused("The conversation is locked.")),
            ),
            (
                json!({
                    "viewerCanUpdate": false,
                    "viewerCannotUpdateReasons": ["INSUFFICIENT_ACCESS", "LOCKED"]
                }),
                Some(refused(
                    "You need write access to the repository to edit it.",
                )),
            ),
            (
                json!({ "viewerCanUpdate": false, "viewerCannotUpdateReasons": [] }),
                Some(refused("GitHub doesn't let you edit it.")),
            ),
            (
                json!({ "viewerCanUpdate": false }),
                Some(refused("GitHub doesn't let you edit it.")),
            ),
            (
                json!({ "viewerCanUpdate": false, "viewerCannotUpdateReasons": ["NEW_REASON"] }),
                Some(refused("GitHub doesn't let you edit it.")),
            ),
            (json!({ "viewerCannotUpdateReasons": ["LOCKED"] }), None),
            (json!({ "viewerCanUpdate": null }), None),
            (json!({}), None),
        ] {
            assert_eq!(edit_access(&node), expected, "{node}");
        }
    }

    #[test]
    fn keeps_whether_you_may_edit_the_description_comments_and_reviews() {
        let mut value = sample();
        value["viewerCanUpdate"] = json!(false);
        value["viewerCannotUpdateReasons"] = json!(["LOCKED"]);
        value["timelineItems"]["nodes"] = json!([
            {
                "__typename": "IssueComment",
                "id": "IC_1",
                "createdAt": "2026-01-01T00:00:00Z",
                "lastEditedAt": null,
                "body": "- [ ] Trigger review",
                "author": { "__typename": "Bot", "login": "coderabbitai" },
                "url": "https://github.com/acme/widgets/pull/12#issuecomment-1",
                "viewerCanUpdate": true,
                "viewerCannotUpdateReasons": []
            },
            {
                "__typename": "PullRequestReview",
                "id": "PRR_1",
                "submittedAt": "2026-01-01T01:00:00Z",
                "state": "COMMENTED",
                "body": "- [ ] Autofix",
                "author": { "__typename": "User", "login": "ana" },
                "url": "https://github.com/acme/widgets/pull/12#pullrequestreview-1",
                "viewerCanUpdate": false,
                "viewerCannotUpdateReasons": ["INSUFFICIENT_ACCESS"]
            },
            {
                "__typename": "IssueComment",
                "id": "IC_old",
                "createdAt": "2026-01-01T02:00:00Z",
                "lastEditedAt": null,
                "body": "Recorded before",
                "author": { "__typename": "User", "login": "ana" },
                "url": "https://github.com/acme/widgets/pull/12#issuecomment-2"
            }
        ]);
        let mut comment = comment_node("PRRC_1");
        comment["viewerCanUpdate"] = json!(true);
        comment["viewerCannotUpdateReasons"] = json!([]);
        value["reviewThreads"]["nodes"] = json!([{
            "id": "PRRT_1", "isResolved": false, "isOutdated": false,
            "path": "a.rs", "line": 1, "originalLine": 1,
            "comments": { "totalCount": 2, "nodes": [comment, comment_node("PRRC_2")] }
        }]);

        let parsed = snapshot(&value, &repo(), None).unwrap();
        assert_eq!(
            parsed.viewer_edit,
            Some(refused("The conversation is locked."))
        );
        let timeline: Vec<_> = parsed
            .timeline
            .iter()
            .map(|item| (item.id.as_deref(), item.viewer_edit.clone()))
            .collect();
        let no_access = refused("You need write access to the repository to edit it.");
        assert_eq!(
            timeline,
            [
                (Some("IC_1"), Some(allowed())),
                (Some("PRR_1"), Some(no_access)),
                (Some("IC_old"), None),
            ]
        );
        let comments = &parsed.review_threads[0].thread_comments;
        assert_eq!(comments[0].viewer_edit, Some(allowed()));
        assert_eq!(comments[1].viewer_edit, None);

        // Every query that reads these texts asks for both fields.
        let fields = "viewerCanUpdate viewerCannotUpdateReasons";
        for needle in [
            format!("body {fields} url"),
            format!("viewerDidAuthor {fields}}}...on PullRequestReview"),
            format!("viewerDidAuthor {fields}}}...on PullRequestCommit"),
        ] {
            assert!(PULL_REQUEST_QUERY.contains(&needle), "{needle}");
        }
        for query in [
            PULL_REQUEST_QUERY,
            REVIEW_THREADS_PAGE_QUERY,
            THREAD_COMMENTS_PAGE_QUERY,
        ] {
            assert!(
                query.contains(&format!("viewerDidAuthor {fields} diffHunk")),
                "{query}"
            );
        }
    }

    #[test]
    fn parses_files_and_handles_null_files() {
        let complete = snapshot(&sample(), &repo(), None).unwrap();
        assert_eq!(complete.files.len(), 3);

        let mut unavailable = sample();
        unavailable["files"] = Value::Null;
        let parsed = snapshot(&unavailable, &repo(), None).unwrap();
        assert!(parsed.files.is_empty());
    }

    #[test]
    fn pending_check_is_visible_even_when_another_run_passed() {
        let passed = json!({ "__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "SUCCESS", "detailsUrl": "https://ci.example/passed" });
        let pending = json!({ "__typename": "CheckRun", "name": "test", "status": "IN_PROGRESS", "detailsUrl": "https://ci.example/pending" });
        for runs in [json!([passed, pending]), json!([pending, passed])] {
            let mut value = sample();
            set_checks(&mut value, runs);
            let checks = snapshot(&value, &repo(), None).unwrap().checks;
            assert_eq!(checks.state, ChecksState::Pending);
            assert_eq!(checks.runs.len(), 1);
            assert_eq!((checks.passed, checks.failed, checks.pending), (0, 0, 1));
            let run = checks.runs.first().unwrap();
            assert_eq!(run.state, ChecksState::Pending);
            assert_eq!(run.url.as_deref(), Some("https://ci.example/pending"));
        }
    }

    #[test]
    fn same_named_jobs_in_different_workflows_are_separate_checks() {
        let run = |workflow: Option<&str>, status, conclusion| {
            let check_suite = workflow.map_or_else(
                || json!({ "workflowRun": null }),
                |name| json!({ "workflowRun": { "workflow": { "name": name } } }),
            );
            json!({
                "__typename": "CheckRun",
                "name": "test",
                "status": status,
                "conclusion": conclusion,
                "checkSuite": check_suite
            })
        };
        let mut value = sample();
        set_checks(
            &mut value,
            json!([
                run(Some("CI"), "COMPLETED", "SUCCESS"),
                run(Some("Deploy"), "COMPLETED", "SUCCESS"),
                run(Some("Deploy"), "IN_PROGRESS", ""),
                run(None, "COMPLETED", "SUCCESS"),
                json!({
                    "__typename": "CheckRun",
                    "name": "app-check",
                    "status": "COMPLETED",
                    "conclusion": "SUCCESS",
                    "checkSuite": { "workflowRun": { "workflow": null } }
                })
            ]),
        );
        let checks = snapshot(&value, &repo(), None).unwrap().checks;
        assert_eq!((checks.passed, checks.failed, checks.pending), (3, 0, 1));
        assert_eq!(checks.runs.len(), 4);
        assert_eq!(checks.runs[0].name, "CI / test");
        assert_eq!(checks.runs[1].name, "Deploy / test");
        assert_eq!(checks.runs[2].name, "test");
        assert_eq!(checks.runs[3].name, "app-check");
    }

    #[test]
    fn review_threads_pagination_cursor_and_append() {
        let mut page1 = sample();
        assert_eq!(review_threads_next_cursor(&page1).unwrap(), None);

        page1["reviewThreads"]["pageInfo"] =
            json!({ "hasNextPage": true, "endCursor": "cursor_1" });
        assert_eq!(
            review_threads_next_cursor(&page1).unwrap().as_deref(),
            Some("cursor_1")
        );

        for bad_page_info in [
            json!({ "hasNextPage": true, "endCursor": null }),
            json!({ "hasNextPage": true, "endCursor": "" }),
            json!({ "hasNextPage": true }),
            json!({ "endCursor": "cursor_1" }),
            Value::Null,
        ] {
            page1["reviewThreads"]["pageInfo"] = bad_page_info;
            assert!(review_threads_next_cursor(&page1).is_err());
        }

        let mut parsed = snapshot(&sample(), &repo(), None).unwrap();
        let next_page = json!({
            "reviewThreads": {
                "nodes": [
                    {
                        "id": "PRRT_draft",
                        "isResolved": false,
                        "isOutdated": false,
                        "path": "src/a.rs",
                        "comments": {
                            "totalCount": 1,
                            "nodes": [{
                                "state": "PENDING",
                                "author": null,
                                "body": "Draft",
                                "url": "https://github.com/acme/widgets/pull/12#discussion_r0",
                                "createdAt": "2026-09-01T00:00:00Z"
                            }]
                        }
                    },
                    {
                        "id": "PRRT_2",
                        "isResolved": false,
                        "isOutdated": true,
                        "path": "src/b.rs",
                        "line": null,
                        "originalLine": 9,
                        "comments": {
                            "totalCount": 1,
                            "nodes": [{
                                "state": "SUBMITTED",
                                "author": { "login": "ana" },
                                "body": "Check this",
                                "url": "https://github.com/acme/widgets/pull/12#discussion_r2",
                                "createdAt": "2026-09-02T00:00:00Z"
                            }]
                        }
                    }
                ],
                "pageInfo": { "hasNextPage": false, "endCursor": null }
            }
        });
        append_review_threads(&mut parsed, &next_page).unwrap();
        assert_eq!(parsed.review_threads.len(), 1);
        assert_eq!(parsed.unresolved_threads, 1);
        assert_eq!(parsed.review_threads[0].id.as_deref(), Some("PRRT_2"));
        assert_eq!(parsed.review_threads[0].line, Some(9));

        // Malformed continuation page leaves snapshot unchanged.
        let before_error = parsed.clone();
        let malformed = json!({ "reviewThreads": { "nodes": [{}] } });
        assert!(append_review_threads(&mut parsed, &malformed).is_err());
        assert_eq!(parsed, before_error);
    }

    fn probe_sample() -> Value {
        json!({
            "updatedAt": "2026-09-24T10:00:00Z",
            "state": "OPEN",
            "isDraft": false,
            "headRefOid": "c3",
            "baseRefName": "main",
            "mergeable": "CONFLICTING",
            "mergeStateStatus": "DIRTY",
            "isInMergeQueue": false,
            "isMergeQueueEnabled": false,
            "reviewDecision": "CHANGES_REQUESTED",
            "autoMergeRequest": null,
            "additions": 10,
            "deletions": 2,
            "changedFiles": 3,
            "reviewRequests": {
                "nodes": [
                    { "requestedReviewer": { "__typename": "User", "login": "cy" } },
                    { "requestedReviewer": { "__typename": "Team", "slug": "web" } }
                ]
            },
            "headCommit": sample()["headCommit"].clone(),
            "reviewThreads": {
                "totalCount": 1,
                "nodes": [
                    {
                        "id": "PRRT_1",
                        "isResolved": false,
                        "isOutdated": false,
                        "comments": { "totalCount": 2 }
                    }
                ]
            },
            "queueRemovals": {
                "nodes": [
                    { "id": "RMQ_1" }
                ]
            },
            "commits": {
                "nodes": [
                    {
                        "commit": {
                            "oid": "c3",
                            "deployments": {
                                "nodes": [
                                    {
                                        "environment": "preview",
                                        "state": "ACTIVE",
                                        "createdAt": "2026-09-24T09:50:00Z",
                                        "creator": { "login": "vercel" },
                                        "latestStatus": {
                                            "state": "SUCCESS",
                                            "environmentUrl": "https://preview.example.com",
                                            "createdAt": "2026-09-24T09:51:00Z"
                                        }
                                    }
                                ]
                            }
                        }
                    }
                ]
            }
        })
    }

    fn snapshot_matching_probe() -> PullRequestSnapshot {
        let mut full = sample();
        full["reviewThreads"]["nodes"] = json!([{
            "id": "PRRT_1",
            "isResolved": false,
            "isOutdated": false,
            "path": "src/a.rs",
            "line": 10,
            "originalLine": 10,
            "comments": {
                "totalCount": 2,
                "nodes": [{
                    "state": "SUBMITTED",
                    "author": { "login": "bo" },
                    "body": "Fix this",
                    "url": "https://github.com/acme/widgets/pull/12#discussion_r1",
                    "createdAt": "2026-09-24T09:00:00Z",
                    "diffHunk": "@@ -1,1 +1,1 @@\n-a\n+b",
                    "pullRequestReview": { "id": "PRR_1" }
                }]
            }
        }]);
        full["timelineItems"]["nodes"] = json!([{
            "__typename": "RemovedFromMergeQueueEvent",
            "id": "RMQ_1",
            "createdAt": "2026-09-24T09:30:00Z",
            "reason": "checks_failed",
            "actor": { "__typename": "Bot", "login": "github-merge-queue" }
        }]);
        full["commits"] = probe_sample()["commits"].clone();
        snapshot(&full, &repo(), Some(&viewer("cy", &[]))).unwrap()
    }

    #[test]
    fn probe_classification_handles_unchanged_and_patchable_cases() {
        let current = snapshot_matching_probe();
        let base_probe = probe(&probe_sample(), Some(&viewer("cy", &[]))).unwrap();

        // Identical probe -> Unchanged.
        assert_eq!(
            classify_probe(&current, &base_probe, false),
            ProbeOutcome::Unchanged
        );

        // Volatile probe-owned changes -> Patchable without full fetch.
        let mut ci_and_thread = base_probe.clone();
        ci_and_thread.checks = ChecksSummary {
            state: ChecksState::Passing,
            passed: 3,
            failed: 0,
            pending: 0,
            failing: Vec::new(),
            runs: vec![CheckRun {
                name: "build".to_owned(),
                state: ChecksState::Passing,
                url: None,
            }],
        };
        ci_and_thread.mergeable = Mergeability::Mergeable;
        ci_and_thread.merge_state = "clean".to_owned();
        ci_and_thread.auto_merge = true;
        ci_and_thread.in_merge_queue = true;
        ci_and_thread.merge_queue_enabled = true;
        ci_and_thread.review_decision = Some(ReviewDecision::Approved);
        ci_and_thread.review_requested_from = vec!["bot-reviewer".to_owned()];
        ci_and_thread.review_requested_from_bots = vec!["bot-reviewer".to_owned()];
        ci_and_thread.review_requested_from_viewer = false;
        ci_and_thread.review_threads[0].resolved = true;
        ci_and_thread.review_threads[0].outdated = true;
        ci_and_thread.deployments.clear();

        let ProbeOutcome::Patchable(patched) = classify_probe(&current, &ci_and_thread, true)
        else {
            panic!("expected Patchable outcome");
        };
        assert_eq!(patched.checks, ci_and_thread.checks);
        assert_eq!(patched.mergeable, Mergeability::Mergeable);
        assert_eq!(patched.merge_state, "clean");
        assert!(patched.auto_merge);
        assert!(patched.in_merge_queue);
        assert!(patched.merge_queue_enabled);
        assert_eq!(patched.review_decision, Some(ReviewDecision::Approved));
        assert_eq!(patched.review_requested_from, ["bot-reviewer"]);
        assert_eq!(patched.review_requested_from_bots, ["bot-reviewer"]);
        assert!(!patched.review_requested_from_viewer);
        assert!(patched.viewer_mentioned);
        assert_eq!(patched.unresolved_threads, 0);
        assert!(patched.review_threads[0].resolved);
        assert!(patched.review_threads[0].outdated);
        assert_eq!(patched.review_threads[0].body, "Fix this");
        assert!(patched.deployments.is_empty());

        // Leaving merge queue (true -> false) requires full fetch to inspect removal event.
        let mut leaving_queue = ci_and_thread;
        leaving_queue.in_merge_queue = false;
        assert_eq!(
            classify_probe(&patched, &leaving_queue, true),
            ProbeOutcome::NeedsFullFetch
        );
    }

    #[test]
    fn probe_classification_requires_full_fetch_for_non_patchable_changes() {
        type ProbeMutator = fn(&mut PullRequestProbe);
        let current = snapshot_matching_probe();
        let base_probe = probe(&probe_sample(), Some(&viewer("cy", &[]))).unwrap();

        let cases: [(&str, ProbeMutator); 12] = [
            ("updatedAt", |p| {
                p.updated_at = "2026-09-24T11:00:00Z".to_owned();
            }),
            ("state", |p| p.state = PullRequestState::Merged),
            ("isDraft", |p| p.is_draft = true),
            ("headRefOid", |p| p.head_sha = "c4".to_owned()),
            ("baseRefName", |p| p.base_branch = "release".to_owned()),
            ("additions", |p| p.additions = 11),
            ("deletions", |p| p.deletions = 3),
            ("changedFiles", |p| p.changed_files = 4),
            ("queueRemovalId", |p| {
                p.last_queue_removal_id = Some("RMQ_2".to_owned());
            }),
            ("threadCommentCount", |p| p.review_threads[0].comments = 3),
            ("newThread", |p| {
                p.review_threads_total_count = 2;
                p.review_threads.push(ProbeThreadState {
                    id: "PRRT_2".to_owned(),
                    resolved: false,
                    outdated: false,
                    comments: 1,
                });
            }),
            ("megaPrThreadsOver100", |p| {
                p.review_threads_total_count = 101;
            }),
        ];
        for (name, mutate) in cases {
            let mut mutated = base_probe.clone();
            mutate(&mut mutated);
            assert_eq!(
                classify_probe(&current, &mutated, false),
                ProbeOutcome::NeedsFullFetch,
                "{name} must trigger full fetch"
            );
        }

        // Legacy snapshots saved before thread_comments existed trigger a full fetch once.
        let mut legacy = current;
        legacy.review_threads[0].thread_comments.clear();
        assert_eq!(
            classify_probe(&legacy, &base_probe, false),
            ProbeOutcome::NeedsFullFetch
        );
    }

    #[test]
    fn review_thread_parses_diff_side_and_replies() {
        let node = json!({
            "id": "PRRT_full",
            "isResolved": false,
            "isOutdated": false,
            "path": "src/lib.rs",
            "diffSide": "LEFT",
            "line": 7,
            "originalLine": 7,
            "comments": {
                "totalCount": 2,
                "nodes": [
                    {
                        "id": "PRRC_1",
                        "state": "SUBMITTED",
                        "author": { "__typename": "User", "login": "mona" },
                        "body": "Why remove this?",
                        "url": "https://github.com/acme/widgets/pull/1#r1",
                        "createdAt": "2026-09-01T10:00:00Z",
                        "updatedAt": "2026-09-01T10:00:00Z",
                        "diffHunk": "@@ -7,1 +7,0 @@\n-old_line()"
                    },
                    {
                        "id": "PRRC_2",
                        "state": "SUBMITTED",
                        "author": { "__typename": "Bot", "login": "coderabbitai" },
                        "body": "Agreed.",
                        "url": "https://github.com/acme/widgets/pull/1#r2",
                        "createdAt": "2026-09-01T10:05:00Z",
                        "updatedAt": null
                    }
                ]
            }
        });
        let parsed = review_thread(&node).unwrap();
        assert_eq!(parsed.side, Some(CommentSide::Old));
        assert_eq!(parsed.thread_comments.len(), 2);
        assert_eq!(parsed.thread_comments[0].id, "PRRC_1");
        assert!(!parsed.thread_comments[0].author_is_bot);
        assert_eq!(parsed.thread_comments[1].id, "PRRC_2");
        assert!(parsed.thread_comments[1].author_is_bot);
        // Without page info, whether every comment arrived is unknown.
        assert!(!parsed.comments_complete);
    }

    fn comment_node(id: &str) -> Value {
        json!({
            "id": id,
            "state": "SUBMITTED",
            "author": { "__typename": "User", "login": "mona" },
            "body": format!("Comment {id}"),
            "url": format!("https://github.com/acme/widgets/pull/12#{id}"),
            "createdAt": "2026-09-01T10:00:00Z",
            "updatedAt": null
        })
    }

    #[test]
    fn thread_comments_page_until_complete() {
        let page = |ids: &[&str], next: Option<&str>| {
            json!({
                "totalCount": 3,
                "nodes": ids.iter().map(|id| comment_node(id)).collect::<Vec<_>>(),
                "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next }
            })
        };
        let pull_request = json!({
            "reviewThreads": {
                "nodes": [
                    {
                        "id": "PRRT_long", "isResolved": false, "isOutdated": false,
                        "path": "a.rs", "line": 1, "originalLine": 1,
                        "comments": page(&["c1"], Some("after_c1"))
                    },
                    {
                        "id": "PRRT_short", "isResolved": false, "isOutdated": false,
                        "path": "a.rs", "line": 2, "originalLine": 2,
                        "comments": page(&["s1"], None)
                    }
                ]
            }
        });
        let mut snapshot = snapshot(&sample(), &repo(), None).unwrap();
        snapshot.review_threads = parse_review_threads(&pull_request).unwrap();
        assert!(!snapshot.review_threads[0].comments_complete);
        assert!(snapshot.review_threads[1].comments_complete);
        assert_eq!(
            thread_comment_cursors(&pull_request).unwrap(),
            vec![("PRRT_long".to_owned(), "after_c1".to_owned())]
        );

        let next = json!({ "comments": page(&["c2"], Some("after_c2")) });
        assert_eq!(
            append_thread_comments(&mut snapshot, "PRRT_long", &next)
                .unwrap()
                .as_deref(),
            Some("after_c2")
        );
        assert!(!snapshot.review_threads[0].comments_complete);
        let last = json!({ "comments": page(&["c3"], None) });
        assert_eq!(
            append_thread_comments(&mut snapshot, "PRRT_long", &last).unwrap(),
            None
        );
        let thread = &snapshot.review_threads[0];
        assert!(thread.comments_complete);
        let ids: Vec<&str> = thread
            .thread_comments
            .iter()
            .map(|c| c.id.as_str())
            .collect();
        assert_eq!(ids, ["c1", "c2", "c3"]);
        assert!(append_thread_comments(&mut snapshot, "PRRT_missing", &last).is_err());
    }
}
