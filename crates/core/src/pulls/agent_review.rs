//! The agent's local review, posted to the stream's pull request as a real
//! GitHub review. A re-review after a push posts again, and resolves the
//! threads its earlier review posted that are now fixed.

use std::fmt::Write as _;

use rusqlite::{Connection, params};

use super::{PullRequestSnapshot, PullRequestState, store};
use crate::actions::{ActionOutcome, Actor};
use crate::code_reviews::{self, CodeReview, ReviewKind, ReviewStatus};
use crate::db;
use crate::domain::RepoRef;
use crate::error::CoreError;
use crate::events::{Event, EventPayload};
use crate::ids::{ActionId, CodeReviewId, EventId, PullRequestId, ReviewCommentId, StreamId};
use crate::review_comments::{
    CodeComment, CommentAuthor, CommentSeverity, CommentSide, CommentStatus,
};
use crate::service::Core;
use crate::tools::github::{NewReview, NewReviewComment, ReviewEvent};

use super::actions::SyncReport;

/// An agent review posted to the pull request.
pub(crate) struct Posted {
    pub review_id: CodeReviewId,
    /// The head it was posted at, which retries keep to. A review of fixes
    /// pushed after it started is posted at a later head than it started at.
    pub head_sha: String,
    /// The comments it posted inline.
    pub comment_ids: Vec<ReviewCommentId>,
}

/// The stream's agent reviews already posted, oldest first.
pub(crate) fn posted(conn: &Connection, stream_id: StreamId) -> Result<Vec<Posted>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT payload_json FROM events WHERE stream_id = ?1 AND kind = 'agent_review_posted'
         ORDER BY occurred_at, recorded_sequence",
    )?;
    let rows = statement.query_map([stream_id], |row| db::json_column(row, 0))?;
    let mut posted = Vec::new();
    for row in rows {
        if let EventPayload::AgentReviewPosted {
            review_id,
            head_sha,
            comment_ids,
            ..
        } = row?
        {
            posted.push(Posted {
                review_id,
                head_sha,
                comment_ids,
            });
        }
    }
    Ok(posted)
}

/// The stream's latest finished agent review, unless its comments were
/// cleared.
fn latest(conn: &Connection, stream_id: StreamId) -> Result<Option<CodeReview>, CoreError> {
    Ok(code_reviews::list(conn, stream_id)?
        .into_iter()
        .rev()
        .find(|review| {
            review.kind == ReviewKind::Review
                && review.status == ReviewStatus::Completed
                && review.comments_cleared_at.is_none()
        }))
}

/// How a finding reads on GitHub.
fn comment_body(comment: &CodeComment) -> String {
    let severity = match comment.severity {
        Some(CommentSeverity::Blocking) => "**Blocking:** ",
        Some(CommentSeverity::Suggestion) => "**Suggestion:** ",
        Some(CommentSeverity::Nit) => "**Nit:** ",
        None => "",
    };
    format!("{severity}{}", comment.body)
}

/// Stable across line moves and edits to a finding's wording. Unmarked
/// legacy threads cannot be matched safely and remain for manual resolution.
fn comment_marker(id: ReviewCommentId) -> String {
    format!("<!-- mergetray-review-comment:{id} -->")
}

fn plural(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

/// The review's summary line: its verdict and what's still open.
fn summary(short: &str, open: &[&CodeComment], blocking: usize) -> String {
    let mut body = format!(
        "**Agent review** of `{short}`: {}. ",
        if blocking == 0 {
            "Approved"
        } else {
            "Changes requested"
        }
    );
    if open.is_empty() {
        body.push_str("No open comments.");
    } else {
        body.push_str(&plural(open.len(), "open comment"));
        if blocking > 0 {
            let _written = write!(body, " ({blocking} blocking)");
        }
        body.push('.');
    }
    body
}

/// Lists comments in a review's body, for those that can't go inline.
fn list(body: &mut String, comments: &[&CodeComment]) {
    for comment in comments {
        let _written = write!(
            body,
            "\n- `{}:{}` {}",
            comment.path,
            comment.line,
            comment_body(comment)
        );
    }
}

/// GitHub's open threads for comments an earlier review posted that are
/// no longer open here: the re-review verified them as fixed.
fn fixed_threads(
    snapshot: &PullRequestSnapshot,
    agents: &[&CodeComment],
    earlier: &[ReviewCommentId],
) -> Vec<String> {
    agents
        .iter()
        .filter(|comment| comment.status != CommentStatus::Open && earlier.contains(&comment.id))
        .flat_map(|comment| {
            let marker = comment_marker(comment.id);
            snapshot
                .review_threads
                .iter()
                .filter(move |thread| !thread.resolved && thread.body.ends_with(&marker))
                .filter_map(|thread| thread.id.clone())
        })
        .collect()
}

/// The local comment a thread's marker names, if MergeTray posted it.
pub(crate) fn marked_comment(body: &str) -> Option<&str> {
    let (_, rest) = body.rsplit_once("<!-- mergetray-review-comment:")?;
    rest.strip_suffix(" -->")
}

/// GitHub's open threads for comments already closed here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FixedHere {
    /// Agent findings awaiting re-review and threads ready to resolve on GitHub.
    pub closed: u32,
    /// The ones for agent findings, which posting a re-review resolves.
    pub by_rereview: u32,
}

/// Counts each stream's open pull request threads for comments already closed
/// here in batched queries instead of per-thread lookups.
///
/// When `posting_enabled` is `Some`, only streams in that set count agent
/// review markers as resolvable by re-review (avoiding an extra SQL join when
/// the caller already loaded streams and repositories). When `None`, the SQL
/// query filters by `repositories.post_agent_reviews_to_github = 1`.
pub(crate) fn fixed_here_by_stream(
    conn: &Connection,
    pull_requests: &std::collections::HashMap<StreamId, Vec<super::PullRequest>>,
    scope: Option<&[StreamId]>,
    posting_enabled: Option<&std::collections::HashSet<StreamId>>,
) -> Result<std::collections::HashMap<StreamId, FixedHere>, CoreError> {
    let mut candidates = Vec::new();
    let mut marker_streams = std::collections::HashSet::new();
    let mut thread_streams = std::collections::HashSet::new();
    for (&stream_id, pulls) in pull_requests {
        let can_rereview = posting_enabled.is_none_or(|enabled| enabled.contains(&stream_id));
        for pull in pulls
            .iter()
            .filter(|pull| pull.snapshot.state == PullRequestState::Open)
        {
            for thread in pull
                .snapshot
                .review_threads
                .iter()
                .filter(|thread| !thread.resolved)
            {
                let marker_id = can_rereview.then(|| marked_comment(&thread.body)).flatten();
                let thread_id = thread.id.as_deref();
                if marker_id.is_none() && thread_id.is_none() {
                    continue;
                }
                if marker_id.is_some() {
                    let _inserted = marker_streams.insert(stream_id);
                }
                if thread_id.is_some() {
                    let _inserted = thread_streams.insert(stream_id);
                }
                candidates.push((stream_id, marker_id, thread_id));
            }
        }
    }
    if candidates.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let closed_by_marker =
        load_closed_agent_markers(conn, &marker_streams, scope, posting_enabled.is_none())?;
    let closed_by_thread = load_closed_github_threads(conn, &thread_streams, scope)?;
    let mut counts: std::collections::HashMap<StreamId, FixedHere> =
        std::collections::HashMap::new();
    for (stream_id, marker_id, thread_id) in candidates {
        let by_rereview =
            marker_id.is_some_and(|id| closed_by_marker.contains(&(stream_id, id.to_owned())));
        let closed = by_rereview
            || thread_id.is_some_and(|id| closed_by_thread.contains(&(stream_id, id.to_owned())));
        if closed || by_rereview {
            let entry = counts.entry(stream_id).or_default();
            if closed {
                entry.closed = entry.closed.saturating_add(1);
            }
            if by_rereview {
                entry.by_rereview = entry.by_rereview.saturating_add(1);
            }
        }
    }
    Ok(counts)
}

fn stream_filter_json(
    streams: &std::collections::HashSet<StreamId>,
    scope: Option<&[StreamId]>,
) -> Result<Option<String>, CoreError> {
    if scope.is_some() || streams.len() <= 32 {
        let ids: Vec<StreamId> = streams.iter().copied().collect();
        Ok(Some(serde_json::to_string(&ids)?))
    } else {
        Ok(None)
    }
}

fn load_closed_agent_markers(
    conn: &Connection,
    streams: &std::collections::HashSet<StreamId>,
    scope: Option<&[StreamId]>,
    filter_repo_setting: bool,
) -> Result<std::collections::HashSet<(StreamId, String)>, CoreError> {
    if streams.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let streams_json = stream_filter_json(streams, scope)?;
    let filter = if streams_json.is_some() {
        "AND c.stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let sql = if filter_repo_setting {
        format!(
            "SELECT c.id, c.stream_id
             FROM review_comments c
             JOIN streams s ON s.id = c.stream_id
             JOIN repositories repo ON repo.id = s.repository_id
             WHERE c.status != 'open'
               AND c.author_session_id IS NOT NULL
               AND repo.post_agent_reviews_to_github = 1
               {filter}"
        )
    } else {
        // Covering scan over the `review_comments_closed_agent` partial index.
        format!(
            "SELECT c.id, c.stream_id
             FROM review_comments c
             WHERE c.status != 'open'
               AND c.author_session_id IS NOT NULL
               {filter}"
        )
    };
    let mut statement = conn.prepare_cached(&sql)?;
    let mut closed = std::collections::HashSet::new();
    for row in statement.query_map(rusqlite::params_from_iter(&streams_json), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, StreamId>(1)?))
    })? {
        let (id, stream_id) = row?;
        let _inserted = closed.insert((stream_id, id));
    }
    Ok(closed)
}

fn load_closed_github_threads(
    conn: &Connection,
    streams: &std::collections::HashSet<StreamId>,
    scope: Option<&[StreamId]>,
) -> Result<std::collections::HashSet<(StreamId, String)>, CoreError> {
    if streams.is_empty() {
        return Ok(std::collections::HashSet::new());
    }
    let streams_json = stream_filter_json(streams, scope)?;
    let filter = if streams_json.is_some() {
        "AND c.stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    // Uses `idx_review_comments_stream_github_thread` (`WHERE github_thread_id IS NOT NULL`).
    let mut statement = conn.prepare_cached(&format!(
        "SELECT c.github_thread_id, c.stream_id FROM review_comments c
         WHERE c.github_thread_id IS NOT NULL AND c.status != 'open' {filter}
           AND ({})",
        crate::review_comments::HAS_REQUIRED_EXPLANATION
    ))?;
    let mut closed = std::collections::HashSet::new();
    for row in statement.query_map(rusqlite::params_from_iter(&streams_json), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, StreamId>(1)?))
    })? {
        let (thread_id, stream_id) = row?;
        let _inserted = closed.insert((stream_id, thread_id));
    }
    Ok(closed)
}

impl Core {
    pub(crate) fn post_agent_review(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let (_stream, repository) = self.stream_and_repository(
            stream_id,
            "This stream has no repository, so it has no pull requests.",
        )?;
        if !repository.post_agent_reviews_to_github {
            return Err(CoreError::invalid(
                "Posting local agent reviews to GitHub is turned off for this repository.",
            ));
        }
        let mut pull = self.open_pull_request(stream_id)?;
        // Review what GitHub has now: its head, author and threads.
        pull.snapshot = self.fetch_snapshot(&pull.repo, pull.snapshot.number)?;
        let number = pull.snapshot.number;
        let head = pull.snapshot.head_sha.clone();
        let (review, posted, comments) = {
            let conn = self.lock()?;
            (
                latest(&conn, stream_id)?,
                posted(&conn, stream_id)?,
                crate::review_comments::stream_comments(&conn, stream_id)?,
            )
        };
        let short: String = head.chars().take(7).collect();
        let (review, already_posted) =
            self.review_of_head(stream_id, review, &posted, number, &head)?;
        let earlier: Vec<ReviewCommentId> = posted
            .into_iter()
            .filter(|earlier| earlier.review_id != review.id)
            .flat_map(|earlier| earlier.comment_ids)
            .collect();
        let agents: Vec<&CodeComment> = comments
            .iter()
            .filter(|comment| matches!(comment.author, CommentAuthor::Agent { .. }))
            .collect();
        let open: Vec<&CodeComment> = agents
            .iter()
            .copied()
            .filter(|comment| comment.status == CommentStatus::Open)
            .collect();
        let blocking = open
            .iter()
            .filter(|comment| comment.severity == Some(CommentSeverity::Blocking))
            .count();
        let approved = blocking == 0;
        let fresh: Vec<&CodeComment> = open
            .iter()
            .copied()
            .filter(|comment| !earlier.contains(&comment.id))
            .collect();
        // GitHub only takes inline comments on files the pull request changes.
        let in_diff = |comment: &CodeComment| {
            pull.snapshot.files.is_empty()
                || pull
                    .snapshot
                    .files
                    .iter()
                    .any(|file| file.path == comment.path)
        };
        let (inline, elsewhere): (Vec<&CodeComment>, Vec<&CodeComment>) =
            fresh.iter().copied().partition(|comment| in_diff(comment));
        let mut body = summary(&short, &open, blocking);
        list(&mut body, &elsewhere);
        let event = if pull.snapshot.viewer_is_author {
            ReviewEvent::Comment
        } else if approved {
            ReviewEvent::Approve
        } else {
            ReviewEvent::RequestChanges
        };
        if !already_posted {
            self.send_review(&pull.repo, number, &head, body, event, &inline)?;
            // Posting succeeded externally. Keep that fact even if a later step fails.
            let mut conn = self.lock()?;
            let tx = conn.transaction()?;
            let stream = db::require_stream(&tx, stream_id)?;
            db::insert_event(
                &tx,
                &Event {
                    id: EventId::generate(),
                    stream_id: Some(stream_id),
                    repository_id: stream.repository_id,
                    action_id: Some(id),
                    payload: EventPayload::AgentReviewPosted {
                        review_id: review.id,
                        number,
                        head_sha: head.clone(),
                        approved,
                        comment_ids: fresh.iter().map(|comment| comment.id).collect(),
                    },
                    occurred_at: self.now(),
                },
            )?;
            tx.commit()?;
        }
        // Retries only finish thread resolution and refresh; never repost the review.
        for thread in &fixed_threads(&pull.snapshot, &agents, &earlier) {
            self.deps.github.resolve_review_thread(&pull.repo, thread)?;
        }
        self.refresh_pull_request(id, pull.id)
    }

    /// The review that counts for `head`, and whether it was posted already.
    /// An unposted review counts for the head that has the code it reviewed:
    /// the commit it started from, or fixes it reviewed that were pushed
    /// since. A posted one stays with the head it was posted at.
    fn review_of_head(
        &self,
        stream_id: StreamId,
        review: Option<CodeReview>,
        posted: &[Posted],
        number: u32,
        head: &str,
    ) -> Result<(CodeReview, bool), CoreError> {
        let short: String = head.chars().take(7).collect();
        let none = || {
            CoreError::invalid(format!(
                "No finished agent review of #{number} at {short}. Run an agent review first."
            ))
        };
        let review = review.ok_or_else(none)?;
        let started_here = review.head.as_deref() == Some(head);
        if let Some(earlier) = posted.iter().find(|earlier| earlier.review_id == review.id) {
            return if earlier.head_sha == head {
                Ok((review, true))
            } else {
                Err(none())
            };
        }
        if self.reviewed_tree_is(stream_id, &review, head)? {
            return Ok((review, false));
        }
        Err(if started_here {
            CoreError::invalid(
                "The agent review snapshot differs from the pull request's code. Commit and push the reviewed changes, then run an agent review again.",
            )
        } else {
            none()
        })
    }

    /// Whether the review's snapshot is the code at `head`. A local snapshot
    /// may include fixes that have not reached GitHub yet.
    fn reviewed_tree_is(
        &self,
        stream_id: StreamId,
        review: &CodeReview,
        head: &str,
    ) -> Result<bool, CoreError> {
        self.reviewed_snapshot_is(stream_id, review.snapshot.as_deref(), head)
    }

    fn reviewed_snapshot_is(
        &self,
        stream_id: StreamId,
        snapshot: Option<&str>,
        head: &str,
    ) -> Result<bool, CoreError> {
        let snapshot = snapshot.ok_or_else(|| {
            CoreError::invalid("The agent review has no code snapshot. Run an agent review first.")
        })?;
        let environment = self.code_checkout(stream_id)?.ok_or_else(|| {
            CoreError::invalid("The agent review needs a worktree to verify its snapshot.")
        })?;
        let head = crate::tools::git::check_ref_arg(head, "commit")?;
        let tree = self
            .git()?
            .command(std::path::Path::new(&environment.path))
            .args([
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{head}^{{tree}}"),
            ])
            .run()?
            .stdout;
        Ok(snapshot == tree.trim())
    }

    /// Posts a review with `inline` as line comments. A line outside the
    /// diff makes GitHub refuse the whole review and post nothing, so then
    /// they're listed in its body instead.
    fn send_review(
        &self,
        repo: &RepoRef,
        number: u32,
        head: &str,
        mut body: String,
        event: ReviewEvent,
        inline: &[&CodeComment],
    ) -> Result<(), CoreError> {
        let mut request = NewReview {
            commit_id: head.to_owned(),
            body: body.clone(),
            event,
            comments: inline
                .iter()
                .map(|comment| NewReviewComment {
                    path: comment.path.clone(),
                    line: comment.line,
                    old_side: comment.side == CommentSide::Old,
                    body: format!(
                        "{}\n\n{}",
                        comment_body(comment),
                        comment_marker(comment.id)
                    ),
                })
                .collect(),
        };
        if let Err(error) = self.deps.github.post_review(repo, number, &request) {
            if request.comments.is_empty() {
                return Err(error.into());
            }
            tracing::warn!(%error, "GitHub refused the inline review comments");
            list(&mut body, inline);
            request.body = body;
            request.comments.clear();
            self.deps.github.post_review(repo, number, &request)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct UnpostedReview {
    pub review_id: CodeReviewId,
    pub snapshot: Option<String>,
    pub head_sha: String,
}

pub(super) type DueAgentReview = (StreamId, Option<UnpostedReview>);

/// Closed agent comments from `earlier` on `stream_id`, using the
/// `review_comments_closed_agent` partial index without loading replies.
fn closed_earlier_agent_comments(
    conn: &Connection,
    stream_id: StreamId,
    earlier: &[ReviewCommentId],
) -> Result<Vec<ReviewCommentId>, CoreError> {
    if earlier.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT id FROM review_comments
         WHERE stream_id = ?1
           AND status != 'open'
           AND author_session_id IS NOT NULL
           AND author_github_login IS NULL
           AND id IN (SELECT value FROM json_each(?2))",
    )?;
    let rows = statement.query_map(params![stream_id, serde_json::to_string(earlier)?], |row| {
        row.get(0)
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn has_unresolved_marked_thread(
    snapshot: &PullRequestSnapshot,
    closed_comment_ids: &[ReviewCommentId],
) -> bool {
    closed_comment_ids.iter().any(|comment_id| {
        let marker = comment_marker(*comment_id);
        snapshot
            .review_threads
            .iter()
            .any(|thread| !thread.resolved && thread.id.is_some() && thread.body.ends_with(&marker))
    })
}

pub(super) fn due_agent_reviews(conn: &Connection) -> Result<Vec<DueAgentReview>, CoreError> {
    // Only visit open PRs that actually have a completed, uncleared agent review,
    // avoiding full `snapshot_json` deserialization and N+1 `code_reviews` / `review_comments`
    // queries for all other open PRs.
    let mut statement = conn.prepare_cached(
        "SELECT pr.id,
                pr.stream_id,
                COALESCE(json_extract(pr.snapshot_json, '$.headSha'), ''),
                r.id,
                r.snapshot
         FROM pull_requests pr
         JOIN streams s ON s.id = pr.stream_id
         JOIN repositories repo ON repo.id = s.repository_id
         JOIN code_reviews r ON r.id = (
             SELECT r2.id
             FROM code_reviews r2
             WHERE r2.stream_id = pr.stream_id
               AND r2.kind = 'review'
               AND r2.status = 'completed'
               AND r2.comments_cleared_at IS NULL
             ORDER BY r2.created_at DESC, r2.rowid DESC
             LIMIT 1
         )
         WHERE pr.state = 'open'
           AND repo.post_agent_reviews_to_github = 1
         ORDER BY pr.created_at, pr.id",
    )?;
    let candidates: Vec<(
        PullRequestId,
        StreamId,
        String,
        CodeReviewId,
        Option<String>,
    )> = statement
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut due = Vec::new();
    for (pr_id, stream_id, head_sha, review_id, snapshot) in candidates {
        let posted = posted(conn, stream_id)?;
        let posted_at = posted
            .iter()
            .find(|earlier| earlier.review_id == review_id)
            .map(|earlier| earlier.head_sha.as_str());
        if posted_at.is_none() {
            due.push((
                stream_id,
                Some(UnpostedReview {
                    review_id,
                    snapshot,
                    head_sha,
                }),
            ));
            continue;
        }
        // A posted review only finishes resolving threads at the head it was posted at.
        if posted_at != Some(head_sha.as_str()) {
            continue;
        }
        let earlier: Vec<ReviewCommentId> = posted
            .into_iter()
            .filter(|earlier| earlier.review_id != review_id)
            .flat_map(|earlier| earlier.comment_ids)
            .collect();
        let closed_earlier = closed_earlier_agent_comments(conn, stream_id, &earlier)?;
        if closed_earlier.is_empty() {
            continue;
        }
        if let Some(pull) = store::load(conn, pr_id)?
            && has_unresolved_marked_thread(&pull.snapshot, &closed_earlier)
        {
            due.push((stream_id, None));
        }
    }
    Ok(due)
}

impl Core {
    /// Posts each open pull request's finished agent review of its head,
    /// once, through `post_agent_review` as actor `sync`. Retries unfinished
    /// thread resolution without posting another review.
    pub(super) fn post_agent_reviews(&self, report: &mut SyncReport) {
        let due = self.lock().and_then(|conn| due_agent_reviews(&conn));
        match due {
            Ok(due) => {
                let active_unposted: std::collections::HashSet<StreamId> = due
                    .iter()
                    .filter_map(|(stream_id, unposted)| unposted.as_ref().map(|_| *stream_id))
                    .collect();
                if let Ok(mut schedule) = self.sync_schedule.lock() {
                    schedule
                        .review_tree_mismatches
                        .retain(|stream_id, _| active_unposted.contains(stream_id));
                }
                for (stream_id, unposted) in due {
                    if self.is_stopping() {
                        break;
                    }
                    // A review of fixes not pushed yet waits for them, quietly.
                    if let Some(unposted) = unposted {
                        if let Some(snapshot) = unposted.snapshot.as_deref()
                            && self.sync_schedule.lock().is_ok_and(|schedule| {
                                schedule.review_tree_mismatches.get(&stream_id).is_some_and(
                                    |(cached_review, cached_snapshot, cached_head)| {
                                        *cached_review == unposted.review_id
                                            && cached_snapshot == snapshot
                                            && cached_head == &unposted.head_sha
                                    },
                                )
                            })
                        {
                            continue;
                        }
                        match self.reviewed_snapshot_is(
                            stream_id,
                            unposted.snapshot.as_deref(),
                            &unposted.head_sha,
                        ) {
                            Ok(true) => {
                                if let Ok(mut schedule) = self.sync_schedule.lock() {
                                    let _removed =
                                        schedule.review_tree_mismatches.remove(&stream_id);
                                }
                            }
                            Ok(false) => {
                                if let Some(snapshot) = unposted.snapshot
                                    && let Ok(mut schedule) = self.sync_schedule.lock()
                                {
                                    let _previous = schedule.review_tree_mismatches.insert(
                                        stream_id,
                                        (unposted.review_id, snapshot, unposted.head_sha),
                                    );
                                }
                                continue;
                            }
                            Err(error) => {
                                report.errors.push(error.to_string());
                                continue;
                            }
                        }
                    }
                    match self.dispatch(
                        Actor::Sync,
                        crate::actions::Action::PostAgentReview { stream_id },
                    ) {
                        Ok(_) => report.updated += 1,
                        Err(error) => report.errors.push(error.to_string()),
                    }
                }
            }
            Err(error) => report.errors.push(error.to_string()),
        }
    }
}
