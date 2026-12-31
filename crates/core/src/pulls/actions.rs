//! Pull request actions and the background sync that feeds them.

use std::collections::{HashMap, HashSet};

use rusqlite::params;

use super::{
    ListedPullRequest, MergeMethod, MergeMethods, PullRequest, PullRequestSnapshot,
    PullRequestState, PullRequestText, Viewer, diff, parse, schedule, store, tasks,
};
use crate::actions::{Action, ActionOutcome, Actor, AttentionChange};
use crate::db;
use crate::domain::{Attention, ParentRelation, RepoRef, Repository, Stream, StreamOrigin};
use crate::error::{ApiError, CoreError};
use crate::events::EventPayload;
use crate::ids::{ActionId, PullRequestId, RepositoryId, ReviewCommentId, StreamId};
use crate::readiness;
use crate::service::{Core, CoreObservation, MAX_TITLE_CHARS, validate_title};
use crate::time::Timestamp;
use crate::tools::github::{EditableText, OPEN_PULL_REQUEST_LIMIT};

/// What a sync pass will check.
struct SyncPlan {
    /// Repositories whose open pull requests to list.
    repositories: Vec<Repository>,
    pull_requests: Vec<PullRequest>,
    branches: Vec<(StreamId, RepoRef, String)>,
}

impl SyncPlan {
    /// Adds a pull request to fetch in full this pass, once.
    fn fetch(&mut self, pull_request: &PullRequest) {
        if !self
            .pull_requests
            .iter()
            .any(|planned| planned.id == pull_request.id)
        {
            self.pull_requests.push(pull_request.clone());
        }
    }
}

/// Polling bookkeeping kept in memory for this app run.
#[derive(Debug, Default)]
pub(crate) struct SyncSchedule {
    pub mentioned: HashMap<String, Vec<u32>>,
    pub mention_checked: HashMap<String, Timestamp>,
    pub last_mention_search: Option<Timestamp>,
    pub focused: Option<StreamId>,
    /// Additive per-connection focus from connected remote clients.
    pub remote_focused: HashMap<u64, StreamId>,
    /// Streams just brought into view: check them on the next pass.
    pub focus_pending: HashSet<StreamId>,
    /// When someone last acted on each stream's pull request, so sync
    /// follows up while GitHub settles what the action changed.
    pub acted: HashMap<StreamId, Timestamp>,
    pub pull_request_checked: HashMap<PullRequestId, Timestamp>,
    pub discovery_checked: HashMap<StreamId, Timestamp>,
    pub repository_listed: HashMap<RepositoryId, Timestamp>,
    /// When each linked issue was last checked, changed or not.
    pub issue_checked: HashMap<crate::ids::LinkId, Timestamp>,
    /// Last issue probe verified against a full fetch, so an issue whose
    /// comment `updatedAt` permanently sits 1s after `issue.updatedAt` still
    /// skips steady-state full fetches after its first verification.
    pub issue_probes: HashMap<crate::ids::LinkId, crate::tools::github::IssueProbe>,
    /// Unposted local reviews already verified not to match their PR's current
    /// `head_sha` tree (`(review_id, review_snapshot, head_sha)`), so steady-state
    /// sync ticks do not re-run `git` until the PR head or latest review changes.
    pub review_tree_mismatches: HashMap<StreamId, (crate::ids::CodeReviewId, String, String)>,
}

impl SyncSchedule {
    pub(crate) fn focused_streams(&self) -> HashSet<StreamId> {
        let mut streams =
            HashSet::with_capacity(self.remote_focused.len() + usize::from(self.focused.is_some()));
        if let Some(local) = self.focused {
            let _inserted = streams.insert(local);
        }
        streams.extend(self.remote_focused.values().copied());
        streams
    }

    /// The streams whose pull requests are still being followed up after an
    /// action, forgetting the rest.
    fn followed_up(&mut self, now: Timestamp) -> HashMap<StreamId, Timestamp> {
        self.acted
            .retain(|_stream, acted| schedule::following_up(*acted, now));
        self.acted.clone()
    }
}

/// When each open pull request last changed, from recorded events.
fn last_pull_request_changes(
    conn: &rusqlite::Connection,
    stream_ids: &[StreamId],
) -> Result<HashMap<PullRequestId, Timestamp>, CoreError> {
    if stream_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT json_extract(payload_json, '$.pullRequestId'), MAX(occurred_at)
         FROM events
         WHERE stream_id IN (SELECT value FROM json_each(?1))
           AND kind IN ('pull_request_attached', 'pull_request_changed')
         GROUP BY 1",
    )?;
    let rows = statement.query_map([serde_json::to_string(stream_ids)?], |row| {
        Ok((row.get::<_, PullRequestId>(0)?, row.get::<_, Timestamp>(1)?))
    })?;
    Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
}

/// When each discoverable stream's sessions last did something (an agent may open a PR).
fn last_session_activity(
    conn: &rusqlite::Connection,
    stream_ids: &[StreamId],
) -> Result<HashMap<StreamId, Timestamp>, CoreError> {
    if stream_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT stream_id, MAX(updated_at)
         FROM sessions
         WHERE stream_id IN (SELECT value FROM json_each(?1))
         GROUP BY stream_id",
    )?;
    let rows = statement.query_map([serde_json::to_string(stream_ids)?], |row| {
        Ok((row.get::<_, StreamId>(0)?, row.get::<_, Timestamp>(1)?))
    })?;
    Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
}

/// When each discoverable stream's sessions last finished a turn, since
/// `since`. Only streams branch discovery would check, and only recent turns,
/// so ordinary sync passes don't aggregate all session history.
fn last_turn_completions(
    conn: &rusqlite::Connection,
    since: Timestamp,
) -> Result<HashMap<StreamId, Timestamp>, CoreError> {
    // CROSS JOIN walks discoverable streams, their sessions, then each
    // session's turns by index, rather than every turn ever recorded.
    let mut statement = conn.prepare(
        "SELECT st.id, MAX(t.completed_at)
         FROM streams st
         CROSS JOIN sessions s
         CROSS JOIN session_turns t
         WHERE s.stream_id = st.id AND t.session_id = s.id
           AND st.attention != 'done'
           AND EXISTS (
               SELECT 1 FROM environments e
               JOIN repositories p ON p.id = e.repository_id
               WHERE e.stream_id = st.id AND p.github_owner IS NOT NULL
           )
           AND NOT EXISTS (
               SELECT 1 FROM pull_requests pr WHERE pr.stream_id = st.id AND pr.state != 'closed'
           )
           AND s.updated_at >= ?1
           AND t.completed_at >= ?1
         GROUP BY st.id",
    )?;
    let rows = statement.query_map([since], |row| {
        Ok((row.get::<_, StreamId>(0)?, row.get::<_, Timestamp>(1)?))
    })?;
    Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
}

/// What a sync pass did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub checked: u32,
    pub updated: u32,
    pub discovered: u32,
    /// Streams marked done, or woken, because of what their pull request did.
    pub attention_changed: u32,
    pub errors: Vec<String>,
}

impl Core {
    fn record_initial_mention(
        &self,
        tx: &rusqlite::Connection,
        id: ActionId,
        stream: &Stream,
        pull_request: &PullRequest,
    ) -> Result<(), CoreError> {
        if pull_request.snapshot.viewer_mentioned {
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::PullRequestChanged {
                        pull_request_id: pull_request.id,
                        number: pull_request.snapshot.number,
                        changes: vec![super::PullRequestChange::ViewerMentioned],
                    },
                ),
            )?;
        }
        Ok(())
    }

    /// The signed-in GitHub user, fetched once and remembered. `None` if it
    /// can't be determined right now (then "yours" and "requested from you"
    /// facts are simply false).
    fn viewer(&self) -> Option<Viewer> {
        let mut cached = self.viewer.lock().ok()?;
        if cached.is_none() {
            match self.deps.github.viewer_login() {
                Ok(login) => {
                    *cached = Some(Viewer { login });
                }
                Err(error) => tracing::warn!(%error, "couldn't determine the GitHub user"),
            }
        }
        cached.clone()
    }

    pub(crate) fn fetch_snapshot(
        &self,
        repo: &RepoRef,
        number: u32,
    ) -> Result<PullRequestSnapshot, CoreError> {
        let viewer = self.viewer();
        if self.is_stopping() {
            return Err(CoreError::invalid("The engine is stopping."));
        }
        let mut snapshot = self
            .deps
            .github
            .fetch_pull_request(repo, number, viewer.as_ref())?;
        let repository = {
            let conn = self.lock()?;
            db::find_repository_by_repo(&conn, repo)?.ok_or_else(|| {
                CoreError::invalid(format!("Repository {repo} is not registered."))
            })?
        };
        let mentioned = self.sync_schedule.lock().is_ok_and(|schedule| {
            schedule
                .mentioned
                .get(&repo.key())
                .is_some_and(|numbers| numbers.contains(&number))
        });
        let previously_mentioned = store::by_number(&*self.lock()?, repo, number)?
            .is_some_and(|pull| pull.snapshot.viewer_mentioned);
        snapshot.viewer_mentioned |= mentioned || previously_mentioned;
        if !repository.excluded_files.is_empty() {
            super::apply_file_exclusions(&mut snapshot, &repository.excluded_files)?;
        }
        Ok(snapshot)
    }

    /// Records a newly attached pull request with its first snapshot, in place
    /// of the stream's pull request if that one was closed without merging.
    fn record_attached(
        &self,
        id: ActionId,
        stream: &Stream,
        repo: &RepoRef,
        snapshot: PullRequestSnapshot,
    ) -> Result<ActionOutcome, CoreError> {
        self.record_attached_then(id, stream, repo, snapshot, |_tx| Ok(()))
    }

    fn record_attached_then(
        &self,
        id: ActionId,
        stream: &Stream,
        repo: &RepoRef,
        snapshot: PullRequestSnapshot,
        also: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), CoreError>,
    ) -> Result<ActionOutcome, CoreError> {
        let now = self.now();
        let pull_request = PullRequest {
            id: PullRequestId::generate(),
            stream_id: stream.id,
            repo: repo.clone(),
            snapshot,
            fetched_at: now,
            created_at: now,
        };
        let mut reopened = false;
        let outcome = self.commit(id, |tx| {
            if let Some(existing) = store::by_number(tx, repo, pull_request.snapshot.number)? {
                return Err(already_attached(&existing));
            }
            if let Some(own) = store::for_stream(tx, stream.id)? {
                if !replaces(&own, &pull_request.snapshot) {
                    return Err(has_pull_request(stream, &own));
                }
                store::delete(tx, &own)?;
            }
            also(tx)?;
            // Its work ships, so the stream delivers it.
            let mut stream = db::require_stream(tx, stream.id)?;
            self.make_delivery(tx, id, &mut stream)?;
            store::insert(tx, &pull_request)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::PullRequestAttached {
                        pull_request_id: pull_request.id,
                        number: pull_request.snapshot.number,
                        url: pull_request.snapshot.url.clone(),
                    },
                ),
            )?;
            self.record_initial_mention(tx, id, &stream, &pull_request)?;
            reopened = crate::workflows::attached::attach_for_pull_request(
                tx,
                Some(id),
                &stream,
                &pull_request.snapshot,
                true,
                now,
            )?;
            Ok(ActionOutcome::PullRequestRecorded {
                stream: db::require_stream(tx, stream.id)?,
                pull_request: Box::new(pull_request),
                changes: Vec::new(),
            })
        })?;
        self.after_attached(reopened, &outcome);
        Ok(outcome)
    }

    /// A pull request attached to a stream whose run a Closed port ended
    /// brings that stream back, as reopening the closed one does.
    fn after_attached(&self, reopened: bool, outcome: &ActionOutcome) {
        if !reopened {
            return;
        }
        let mut report = SyncReport::default();
        self.reopen_after_closed_exit(outcome, &mut report);
        for error in report.errors {
            tracing::warn!(%error, "couldn't bring back the stream for its pull request");
        }
    }

    pub(crate) fn link_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        number: u32,
    ) -> Result<ActionOutcome, CoreError> {
        let (stream, repository) = self.stream_and_repository(
            stream_id,
            "This stream has no repository, so it has no pull requests.",
        )?;
        let repo = repository.github_repo()?;
        let existing = store::by_number(&*self.lock()?, repo, number)?;
        let Some(mut pull) = existing else {
            let snapshot = self.fetch_snapshot(repo, number)?;
            return self.record_attached(id, &stream, repo, snapshot);
        };
        let mut reopened = false;
        let outcome = self.commit(id, |tx| {
            let current = store::by_number(tx, repo, number)?
                .ok_or_else(|| CoreError::invalid("Pull request is no longer tracked."))?;
            if current.id != pull.id || current.stream_id != pull.stream_id {
                return Err(CoreError::invalid(
                    "Pull request changed while linking. Try again.",
                ));
            }
            if pull.stream_id != stream_id {
                if let Some(own) = store::for_stream(tx, stream_id)? {
                    if !replaces(&own, &pull.snapshot) {
                        return Err(has_pull_request(&stream, &own));
                    }
                    store::delete(tx, &own)?;
                }
                store::move_to_stream(tx, pull.id, stream_id)?;
                pull.stream_id = stream_id;
                // Its work ships, so the stream delivers it.
                let mut stream = db::require_stream(tx, stream_id)?;
                self.make_delivery(tx, id, &mut stream)?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream_id),
                        stream.repository_id,
                        EventPayload::PullRequestAttached {
                            pull_request_id: pull.id,
                            number,
                            url: pull.snapshot.url.clone(),
                        },
                    ),
                )?;
                reopened = crate::workflows::attached::attach_for_pull_request(
                    tx,
                    Some(id),
                    &stream,
                    &pull.snapshot,
                    true,
                    self.now(),
                )?;
            }
            Ok(ActionOutcome::PullRequestRecorded {
                stream: db::require_stream(tx, stream_id)?,
                pull_request: Box::new(pull),
                changes: Vec::new(),
            })
        })?;
        self.after_attached(reopened, &outcome);
        Ok(outcome)
    }

    /// Pushes the stream's branch, opens a pull request from it into the
    /// worktree's base branch, and attaches it.
    pub(crate) fn create_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        title: &str,
        body: &str,
        draft: bool,
        commit_remaining: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CoreError::invalid("Give the pull request a title."));
        }
        let (_stream, repository) = self.stream_and_repository(
            stream_id,
            "This stream has no repository to open a pull request in.",
        )?;
        let repo = repository.github_repo()?;
        let _preparing = self.begin_preparing(stream_id)?;
        let existing = {
            let conn = self.lock()?;
            store::for_stream(&conn, stream_id)?
        };
        if let Some(existing) =
            existing.filter(|pull| pull.snapshot.state != PullRequestState::Closed)
        {
            return Err(CoreError::invalid(format!(
                "This stream already has pull request #{}.",
                existing.snapshot.number
            )));
        }
        let environment = self.code_checkout(stream_id)?.ok_or_else(|| {
            CoreError::invalid("This stream has no worktree branch to open a pull request from.")
        })?;
        let _claim = self.claim_environment(&environment, None)?;
        let path = std::path::Path::new(&environment.path);
        let git = self.git()?;
        if git.current_branch(path)?.as_deref() != Some(environment.branch.as_str()) {
            return Err(CoreError::invalid(
                "The worktree is on a different branch. Restore the stream's branch first.",
            ));
        }
        let has_commits = self.local_commit_exists(&environment)?;
        for found in self
            .deps
            .github
            .find_pull_requests_with_state(repo, &environment.branch)?
        {
            if found.state != PullRequestState::Closed {
                return Err(CoreError::invalid(format!(
                    "This branch already has pull request #{}. Link it to the stream.",
                    found.number
                )));
            }
        }
        let committed = if commit_remaining {
            self.commit_remaining(&environment, title, "")?
        } else {
            None
        };
        if !has_commits && !self.local_commit_exists(&environment)? {
            return Err(CoreError::invalid(
                "Commit something first: a pull request needs a commit.",
            ));
        }
        git.push(path, &environment.branch, true)?;
        let base = environment
            .base_ref
            .strip_prefix("origin/")
            .unwrap_or(&environment.base_ref);
        let number = self.deps.github.create_pull_request(
            repo,
            &crate::tools::github::NewPullRequest {
                head: &environment.branch,
                base,
                title,
                body: body.trim(),
                draft,
            },
        )?;
        let outcome = self.attach_pull_request_then(id, stream_id, Some(number), None, |tx| {
            if let Some(committed) = &committed {
                let _stream = self.record_commit(
                    tx,
                    id,
                    stream_id,
                    &committed.sha,
                    &committed.title,
                    committed.files,
                )?;
            }
            // Opening the pull request acts on the agent's answers.
            self.review_stream_answers(tx, id, stream_id)
        })?;
        if let ActionOutcome::PullRequestRecorded { pull_request, .. } = &outcome {
            self.remember_opened(pull_request)?;
        }
        // The stream page reads the last git check, which was before the push.
        if let Err(error) = self.local_change_probe(stream_id, false) {
            tracing::warn!(%stream_id, %error, "couldn't check the worktree after opening");
        }
        Ok(outcome)
    }

    /// Remembers a just-opened pull request's head as pushed, so it waits for
    /// its checks while GitHub queues them, if the latest pull requests into
    /// the same base branch have had checks. GitHub opens a pull request
    /// before it queues them, and its first snapshot has none.
    fn remember_opened(&self, pull_request: &PullRequest) -> Result<(), CoreError> {
        let snapshot = &pull_request.snapshot;
        if super::has_checks(&snapshot.checks) {
            return Ok(());
        }
        let now = self.now();
        let expects_checks = store::base_branch_runs_checks(
            &*self.lock()?,
            &pull_request.repo,
            &snapshot.base_branch,
            snapshot.number,
            now,
        )?;
        if !expects_checks {
            return Ok(());
        }
        let push = super::PushedHead {
            superseded: Vec::new(),
            pushed: snapshot.head_sha.clone(),
            pushed_at: now,
            expects_checks,
            announced: now,
        };
        let _previous = self
            .pushed_heads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .insert(pull_request.stream_id, push);
        Ok(())
    }

    pub(crate) fn attach_pull_request_with(
        &self,
        id: ActionId,
        stream_id: StreamId,
        number: Option<u32>,
        observation: Option<CoreObservation>,
    ) -> Result<ActionOutcome, CoreError> {
        let observed = match observation {
            Some(CoreObservation::PullRequest { snapshot, .. }) => Some(*snapshot),
            _ => None,
        };
        self.attach_pull_request_then(id, stream_id, number, observed, |_tx| Ok(()))
    }

    fn attach_pull_request_then(
        &self,
        id: ActionId,
        stream_id: StreamId,
        number: Option<u32>,
        observed: Option<PullRequestSnapshot>,
        also: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), CoreError>,
    ) -> Result<ActionOutcome, CoreError> {
        let (stream, repository) = self.stream_and_repository(
            stream_id,
            "This stream has no repository, so it has no pull requests.",
        )?;
        let repo = repository.github_repo()?;
        let number = if let Some(number) = number {
            number
        } else {
            let environment =
                db::environment_for_stream(&*self.lock()?, stream_id)?.ok_or_else(|| {
                    CoreError::invalid(
                        "This stream has no worktree branch to look for a pull request on.",
                    )
                })?;
            let numbers = self
                .deps
                .github
                .find_pull_requests(repo, &environment.branch)?;
            *numbers.first().ok_or_else(|| {
                CoreError::invalid(format!(
                    "No pull request has {} as its branch yet.",
                    environment.branch
                ))
            })?
        };
        let existing = store::by_number(&*self.lock()?, repo, number)?;
        if let Some(existing) = existing {
            if existing.stream_id == stream_id {
                return self.commit(id, |tx| {
                    also(tx)?;
                    Ok(ActionOutcome::PullRequestRecorded {
                        stream: db::require_stream(tx, stream_id)?,
                        pull_request: Box::new(existing),
                        changes: Vec::new(),
                    })
                });
            }
            return Err(already_attached(&existing));
        }
        let snapshot = match observed {
            Some(snapshot) if snapshot.number == number => snapshot,
            _ => self.fetch_snapshot(repo, number)?,
        };
        self.record_attached_then(id, &stream, repo, snapshot, also)
    }

    pub(crate) fn track_pull_request(
        &self,
        id: ActionId,
        repository_id: RepositoryId,
        number: u32,
    ) -> Result<ActionOutcome, CoreError> {
        let repository = self.repository(repository_id)?;
        let repo = repository.github_repo()?;
        let existing = store::by_number(&*self.lock()?, repo, number)?;
        if let Some(existing) = existing {
            return Err(already_attached(&existing));
        }
        let snapshot = self.fetch_snapshot(repo, number)?;
        // Opened from a stream's branch, or by one of its sessions: it's that
        // stream's pull request, unless that stream has one it can't replace.
        // Otherwise it gets a stream of its own. Stacks are nested by the sync
        // afterwards (`nest_stacks`).
        {
            let conn = self.lock()?;
            let owner = match stream_on_branch(&conn, repository_id, &snapshot.head_branch)? {
                Some(stream_id) => Some(stream_id),
                None => opened_by_sessions(&conn, None)?
                    .into_iter()
                    .find(|opened| opened.number == number && opened.repo.key() == repo.key())
                    .map(|opened| opened.stream_id),
            };
            if let Some(stream_id) = owner
                && store::for_stream(&conn, stream_id)?.is_none_or(|own| replaces(&own, &snapshot))
            {
                let stream = db::require_stream(&conn, stream_id)?;
                drop(conn);
                return self.record_attached(id, &stream, repo, snapshot);
            }
        }

        let now = self.now();
        let title = pull_request_title(&snapshot);
        let pull_request = PullRequest {
            id: PullRequestId::generate(),
            stream_id: StreamId::generate(),
            repo: repo.clone(),
            snapshot,
            fetched_at: now,
            created_at: now,
        };
        self.commit(id, |tx| {
            if let Some(existing) = store::by_number(tx, repo, number)? {
                return Err(already_attached(&existing));
            }
            let stream = tracked_stream(
                pull_request.stream_id,
                repository_id,
                title.clone(),
                self.device_id,
                now,
            );
            db::insert_stream(tx, &stream)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::StreamCreated {
                        origin: stream.origin,
                        parent_id: stream.parent_id,
                        repository_id: stream.repository_id,
                    },
                ),
            )?;
            store::insert(tx, &pull_request)?;
            db::insert_event(
                tx,
                &self.event(
                    id,
                    Some(stream.id),
                    stream.repository_id,
                    EventPayload::PullRequestAttached {
                        pull_request_id: pull_request.id,
                        number: pull_request.snapshot.number,
                        url: pull_request.snapshot.url.clone(),
                    },
                ),
            )?;
            self.record_initial_mention(tx, id, &stream, &pull_request)?;
            let _resumed = crate::workflows::attached::attach_for_pull_request(
                tx,
                Some(id),
                &stream,
                &pull_request.snapshot,
                true,
                now,
            )?;
            Ok(ActionOutcome::PullRequestRecorded {
                stream,
                pull_request: Box::new(pull_request),
                changes: Vec::new(),
            })
        })
    }

    /// The stream's open pull request, or a plain error saying there isn't one.
    pub(crate) fn open_pull_request(&self, stream_id: StreamId) -> Result<PullRequest, CoreError> {
        let pull_request = store::for_stream(&*self.lock()?, stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no pull request."))?;
        if pull_request.snapshot.state != PullRequestState::Open {
            return Err(CoreError::invalid(format!(
                "#{} isn't open.",
                pull_request.snapshot.number
            )));
        }
        Ok(pull_request)
    }

    pub(crate) fn comment_on_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        if body.trim().is_empty() {
            return Err(CoreError::invalid("Write a comment."));
        }
        let pull = self.open_pull_request(stream_id)?;
        self.deps
            .github
            .comment_on_pull_request(&pull.repo, pull.snapshot.number, body)?;
        self.refresh_pull_request(id, pull.id)
    }

    /// The stream's pull request in any state, or a plain error saying there isn't one.
    fn stream_pull_request(&self, stream_id: StreamId) -> Result<PullRequest, CoreError> {
        store::for_stream(&*self.lock()?, stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no pull request."))
    }

    /// Replaces the title and description, unless GitHub's changed since
    /// `from` was read: then someone else's edit would be lost.
    pub(crate) fn edit_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        number: u32,
        edit: &PullRequestText<'_>,
        from: &PullRequestText<'_>,
    ) -> Result<ActionOutcome, CoreError> {
        let title = edit.title.trim();
        if title.is_empty() {
            return Err(CoreError::invalid("Give the pull request a title."));
        }
        let pull = self.stream_pull_request(stream_id)?;
        if pull.snapshot.number != number {
            return Err(CoreError::invalid(format!(
                "This stream's pull request is #{}, not #{number}. Refresh before editing.",
                pull.snapshot.number
            )));
        }
        if self.is_stopping() {
            return Err(CoreError::invalid("The engine is stopping."));
        }
        let fresh = self
            .deps
            .github
            .fetch_pull_request_text(&pull.repo, number)?;
        let changed = match (fresh.title != from.title, fresh.body != from.body) {
            (true, true) => Some("title and description"),
            (true, false) => Some("title"),
            (false, true) => Some("description"),
            (false, false) => None,
        };
        if let Some(changed) = changed {
            return Err(CoreError::invalid(format!(
                "The {changed} changed on GitHub since you started editing, so your edit wasn't saved. Refresh to see GitHub's version, then edit again."
            )));
        }
        if fresh.title != title || fresh.body != edit.body {
            self.deps
                .github
                .edit_pull_request(&pull.repo, number, title, edit.body)?;
        }
        self.refresh_pull_request(id, pull.id)
    }

    /// Ticks or unticks a task box in the description or one of the pull
    /// request's comments on GitHub, as ticking it there does. `index` counts
    /// boxes in `from_body`, the text the person saw. GitHub's text is read
    /// again first: the box is changed only if it's still the same task in
    /// the same place, so a bot's own edit is neither undone nor misapplied.
    pub(crate) fn set_pull_request_task(
        &self,
        id: ActionId,
        stream_id: StreamId,
        comment_id: Option<&str>,
        index: u32,
        checked: bool,
        from_body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let pull = self.stream_pull_request(stream_id)?;
        let number = pull.snapshot.number;
        let text = match comment_id {
            None => EditableText::Description { number },
            Some(comment_id) => editable_comment(&pull.snapshot, comment_id).ok_or_else(|| {
                CoreError::invalid(format!(
                    "#{number} has no comment {comment_id}. Refresh and try again."
                ))
            })?,
        };
        let seen = tasks::task_boxes(from_body);
        let seen_box = usize::try_from(index)
            .ok()
            .and_then(|index| seen.get(index).map(|found| (index, found)));
        let Some((index, seen_box)) = seen_box else {
            return Err(CoreError::invalid(
                "That task box isn't there. Refresh and try again.",
            ));
        };
        if self.is_stopping() {
            return Err(CoreError::invalid("The engine is stopping."));
        }
        let fresh = self.deps.github.fetch_editable_body(&pull.repo, text)?;
        if !fresh.access.allowed {
            return Err(CoreError::invalid(
                fresh
                    .access
                    .reason
                    .unwrap_or_else(|| "GitHub doesn't let you edit it.".to_owned()),
            ));
        }
        let current = tasks::task_boxes(&fresh.body);
        let found = current
            .get(index)
            .filter(|found| {
                current.len() == seen.len() && found.task(&fresh.body) == seen_box.task(from_body)
            })
            .ok_or_else(|| {
                CoreError::invalid(
                    "That checklist changed on GitHub since it loaded, so the box wasn't changed. Try again on the latest version.",
                )
            })?;
        if found.checked(&fresh.body) != checked {
            self.deps.github.update_body(
                &pull.repo,
                text,
                &tasks::set_task(&fresh.body, found, checked),
            )?;
        }
        self.refresh_pull_request(id, pull.id)
    }

    pub(crate) fn mark_pull_request_ready(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let pull = self.open_pull_request(stream_id)?;
        if !pull.snapshot.is_draft {
            return Err(CoreError::invalid(format!(
                "#{} isn't a draft.",
                pull.snapshot.number
            )));
        }
        self.deps
            .github
            .mark_pull_request_ready(&pull.repo, pull.snapshot.number)?;
        self.refresh_pull_request(id, pull.id)
    }

    pub(crate) fn close_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let pull = self.open_pull_request(stream_id)?;
        self.deps
            .github
            .close_pull_request(&pull.repo, pull.snapshot.number)?;
        self.refresh_pull_request(id, pull.id)
    }

    pub(crate) fn reopen_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let pull = self.stream_pull_request(stream_id)?;
        if pull.snapshot.state != PullRequestState::Closed {
            return Err(CoreError::invalid(format!(
                "#{} isn't closed.",
                pull.snapshot.number
            )));
        }
        self.deps
            .github
            .reopen_pull_request(&pull.repo, pull.snapshot.number)?;
        self.refresh_pull_request(id, pull.id)
    }

    /// Pushes the stream's worktree branch to its open pull request. Git
    /// refuses anything but a fast-forward, and its error is shown as it is.
    pub(crate) fn push_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        self.push_pull_request_then(id, stream_id, |_tx| Ok(()))
    }

    fn push_pull_request_then(
        &self,
        id: ActionId,
        stream_id: StreamId,
        also: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), CoreError>,
    ) -> Result<ActionOutcome, CoreError> {
        let pull = self.open_pull_request(stream_id)?;
        let number = pull.snapshot.number;
        let environment = self
            .code_checkout(stream_id)?
            .ok_or_else(|| CoreError::invalid("This stream has no worktree to push from."))?;
        if environment.branch != pull.snapshot.head_branch {
            return Err(CoreError::invalid(format!(
                "The worktree is on {}, but #{number} is from {}.",
                environment.branch, pull.snapshot.head_branch
            )));
        }
        let _claim = self.claim_environment(&environment, None)?;
        let path = std::path::Path::new(&environment.path);
        let git = self.git()?;
        if git.current_branch(path)?.as_deref() != Some(environment.branch.as_str()) {
            return Err(CoreError::invalid(
                "The worktree is on a different branch. Restore the stream's branch first.",
            ));
        }
        let head = git.resolve_commit(path, "HEAD")?;
        if head.as_deref() == Some(pull.snapshot.head_sha.as_str()) {
            return Err(CoreError::invalid(format!(
                "Nothing to push: #{number} already has your latest commit."
            )));
        }
        git.push(path, &environment.branch, false)?;
        if let Some(pushed) = head {
            self.remember_push(
                stream_id,
                pull.snapshot.head_sha,
                &pull.snapshot.checks,
                pushed,
            )?;
        }
        let outcome = self.refresh_pull_request_then(id, pull.id, also)?;
        // The stream page reads the last git check, which was before the push.
        if let Err(error) = self.local_change_probe(stream_id, false) {
            tracing::warn!(%stream_id, %error, "couldn't check the worktree after pushing");
        }
        Ok(outcome)
    }

    /// Remembers a push made while GitHub reported `reported` with
    /// `reported_checks`. See [`super::PushedHead::after`].
    fn remember_push(
        &self,
        stream_id: StreamId,
        reported: String,
        reported_checks: &super::ChecksSummary,
        pushed: String,
    ) -> Result<(), CoreError> {
        let now = self.now();
        let mut by_stream = self
            .pushed_heads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?;
        let earlier = by_stream.remove(&stream_id);
        let push = super::PushedHead::after(earlier, reported, reported_checks, pushed, now);
        let _previous = by_stream.insert(stream_id, push);
        Ok(())
    }

    /// Forgets the push once GitHub reports it with its checks, or a head it
    /// doesn't know, so a branch later reset to an older commit isn't taken
    /// for GitHub lagging.
    fn settle_push(&self, stream_id: StreamId, snapshot: &PullRequestSnapshot) {
        let now = self.now();
        if let Ok(mut pushes) = self.pushed_heads.lock()
            && pushes.get(&stream_id).is_some_and(|push| {
                !push.supersedes(&snapshot.head_sha)
                    && !push.awaiting_checks(&snapshot.head_sha, &snapshot.checks, now)
            })
        {
            let _settled = pushes.remove(&stream_id);
        }
    }

    /// The last push here, while it's still remembered.
    pub(crate) fn recorded_push(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<super::PushedHead>, CoreError> {
        Ok(self
            .pushed_heads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .get(&stream_id)
            .cloned())
    }

    /// Snapshot of remembered pushes, for callers that read them before taking the database lock.
    pub(crate) fn recorded_pushes(
        &self,
    ) -> Result<HashMap<StreamId, super::PushedHead>, CoreError> {
        Ok(self
            .pushed_heads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .clone())
    }

    /// Whether GitHub reports the last push here, as `snapshot`, before
    /// queuing the checks it should run.
    pub(crate) fn awaiting_checks(
        &self,
        stream_id: StreamId,
        snapshot: &PullRequestSnapshot,
    ) -> Result<bool, CoreError> {
        let now = self.now();
        Ok(self
            .pushed_heads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .get(&stream_id)
            .is_some_and(|push| push.awaiting_checks(&snapshot.head_sha, &snapshot.checks, now)))
    }

    /// The commit this run pushed, while GitHub still reports `reported`, a
    /// head from before that push.
    pub(crate) fn pushed_head(
        &self,
        stream_id: StreamId,
        reported: &str,
    ) -> Result<Option<String>, CoreError> {
        let now = self.now();
        Ok(self
            .pushed_heads
            .lock()
            .map_err(|_poisoned| CoreError::LockPoisoned)?
            .get(&stream_id)
            .filter(|push| push.awaited(reported, now))
            .map(|push| push.pushed.clone()))
    }

    /// Commits what's uncommitted in the stream's worktree, then pushes it to
    /// the open pull request. A message is needed only when there's
    /// something to commit; with nothing to push either, it's refused. Then
    /// it posts the review replies the person confirmed with it, as their own
    /// logged action: the push stands whether or not that works.
    pub(crate) fn update_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        title: &str,
        body: &str,
        reply_comment_ids: &[ReviewCommentId],
    ) -> Result<ActionOutcome, CoreError> {
        let pull = self.open_pull_request(stream_id)?;
        let dirty = self
            .local_change_facts(stream_id)?
            .is_some_and(|code| code.dirty);
        let committed = if dirty {
            if title.trim().is_empty() {
                return Err(CoreError::invalid("Give the commit a message."));
            }
            let _preparing = self.begin_preparing(stream_id)?;
            let environment = self
                .code_checkout(stream_id)?
                .ok_or_else(|| CoreError::invalid("This stream has no worktree to push from."))?;
            if environment.branch != pull.snapshot.head_branch {
                return Err(CoreError::invalid(format!(
                    "The worktree is on {}, but #{} is from {}.",
                    environment.branch, pull.snapshot.number, pull.snapshot.head_branch
                )));
            }
            let _claim = self.claim_environment(&environment, None)?;
            self.commit_remaining(&environment, title, body)?
        } else {
            None
        };
        let pushed = self.push_pull_request_then(id, stream_id, |tx| {
            if let Some(committed) = &committed {
                let _stream = self.record_commit(
                    tx,
                    id,
                    stream_id,
                    &committed.sha,
                    &committed.title,
                    committed.files,
                )?;
            }
            // Pushing to the pull request acts on the agent's answers.
            self.review_stream_answers(tx, id, stream_id)?;
            crate::workflows::attached::leave_update_step(tx, id, stream_id, self.now())
        })?;
        let (posted, replies_error) =
            match self.post_confirmed_replies(stream_id, reply_comment_ids) {
                Ok(posted) => (posted, None),
                Err(error) => (None, Some(Box::new(ApiError::from(error)))),
            };
        let ActionOutcome::PullRequestRecorded {
            stream,
            pull_request,
            ..
        } = posted.unwrap_or(pushed)
        else {
            return Err(CoreError::invalid(
                "Unexpected result after updating the pull request.",
            ));
        };
        Ok(ActionOutcome::PullRequestUpdated {
            stream,
            pull_request,
            replies_error,
        })
    }

    /// Posts what's still pending on these threads, if anything is.
    fn post_confirmed_replies(
        &self,
        stream_id: StreamId,
        comment_ids: &[ReviewCommentId],
    ) -> Result<Option<ActionOutcome>, CoreError> {
        if comment_ids.is_empty() {
            return Ok(None);
        }
        let comment_ids = self.pending_github_comments(stream_id, comment_ids)?;
        if comment_ids.is_empty() {
            return Ok(None);
        }
        // Update PR is a person's action, and they confirmed these with it.
        self.dispatch(
            Actor::Human,
            Action::SyncReviewCommentsToGithub {
                stream_id,
                comment_ids,
            },
        )
        .map(Some)
    }

    pub(crate) fn request_review(
        &self,
        id: ActionId,
        stream_id: StreamId,
        number: u32,
        reviewers: &[String],
    ) -> Result<ActionOutcome, CoreError> {
        let reviewers: Vec<String> = reviewers
            .iter()
            .map(|login| login.trim().trim_start_matches('@').to_owned())
            .filter(|login| !login.is_empty())
            .collect();
        if reviewers.is_empty() {
            return Err(CoreError::invalid("Choose someone to review."));
        }
        let pull_request = self.open_pull_request(stream_id)?;
        if pull_request.snapshot.number != number {
            return Err(CoreError::invalid(format!(
                "This stream's open pull request is #{}, not #{number}. Refresh before requesting a review.",
                pull_request.snapshot.number
            )));
        }
        self.deps.github.request_reviewers(
            &pull_request.repo,
            pull_request.snapshot.number,
            &reviewers,
        )?;
        self.refresh_pull_request(id, pull_request.id)
    }

    /// The merge methods the stream's repository allows, and the one Merge
    /// uses unless you pick another.
    pub fn merge_methods(&self, stream_id: StreamId) -> Result<MergeMethods, CoreError> {
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "This stream has no repository.")?;
        let settings = self.deps.github.merge_settings(repository.github_repo()?)?;
        Ok(MergeMethods::new(settings, repository.merge_method))
    }

    pub(crate) fn merge_pull_request(
        &self,
        id: ActionId,
        stream_id: StreamId,
        method: Option<MergeMethod>,
        leave_local_work: bool,
        when_ready: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let pull_request = self.open_pull_request(stream_id)?;
        // Merging lands GitHub's head; work only here would be left behind.
        if !leave_local_work
            && let Some(code) = self.local_change_facts(stream_id)?
            && let Some(left) = readiness::local_work_left_behind(code)
        {
            return Err(CoreError::invalid(format!(
                "#{} doesn't have your {left}. Update the pull request first, or merge without them.",
                pull_request.snapshot.number
            )));
        }
        // A push GitHub didn't report at the last refresh. Its checks and
        // approvals were about the commit before it then; ask again below.
        let awaited = self.pushed_head(stream_id, &pull_request.snapshot.head_sha)?;
        let (_stream, repository) =
            self.stream_and_repository(stream_id, "This stream has no repository.")?;
        let methods = self.merge_methods(stream_id)?;
        let method = match method {
            Some(method) if methods.allowed.contains(&method) => method,
            Some(method) => {
                return Err(CoreError::invalid(format!(
                    "{} doesn't allow {} merges.",
                    pull_request.repo,
                    method.name()
                )));
            }
            None => methods.preferred.ok_or_else(|| {
                CoreError::invalid(format!(
                    "No merge method is enabled for {}.",
                    pull_request.repo
                ))
            })?,
        };
        if pull_request.snapshot.head_sha.is_empty() {
            return Err(CoreError::invalid(format!(
                "Refresh #{} before merging: its head commit is unknown.",
                pull_request.snapshot.number
            )));
        }
        let fresh = self.fetch_snapshot(&pull_request.repo, pull_request.snapshot.number)?;
        let pulls = store::all(&*self.lock()?)?;
        match awaited {
            // GitHub has caught up with the push, so what it says is current.
            Some(pushed) if fresh.head_sha == pushed => {}
            Some(_) if fresh.head_sha == pull_request.snapshot.head_sha => {
                return Err(CoreError::invalid(format!(
                    "GitHub doesn't show your latest push to #{} yet. Try again in a moment.",
                    pull_request.snapshot.number
                )));
            }
            _ if fresh.head_sha != pull_request.snapshot.head_sha => {
                return Err(CoreError::invalid(
                    "The pull request head changed. Refresh before merging.",
                ));
            }
            _ => {}
        }
        let current = PullRequest {
            snapshot: fresh,
            ..pull_request
        };
        let base = crate::status::base_pull_request(&current, pulls.iter());
        if let Some(base) = base.filter(|base| base.snapshot.state != PullRequestState::Merged) {
            return Err(CoreError::invalid(format!(
                "Base PR #{} has not merged.",
                base.snapshot.number
            )));
        }
        let github = &self.deps.github;
        let (repo, number, head) = (
            &current.repo,
            current.snapshot.number,
            current.snapshot.head_sha.as_str(),
        );
        if readiness::can_merge(&current.snapshot) {
            github.merge_pull_request(repo, number, head, method)?;
        } else if when_ready && readiness::can_merge_when_ready(&current.snapshot) {
            if !methods.auto_merge {
                return Err(CoreError::invalid(format!(
                    "{repo} doesn't allow auto-merge. Turn it on in the repository's settings, or merge once checks pass."
                )));
            }
            github.enable_auto_merge(repo, number, head, method)?;
        } else {
            return Err(CoreError::invalid(format!(
                "GitHub says #{number} can't be merged right now."
            )));
        }
        self.refresh_pull_request_then(id, pull_request.id, |tx| {
            if repository.merge_method == Some(method) {
                return Ok(());
            }
            db::update_repository_merge_method(tx, repository.id, method)
        })
    }

    /// Who can be asked to review the stream's pull request, without the person.
    pub fn reviewers(&self, stream_id: StreamId) -> Result<Vec<String>, CoreError> {
        let pull_request = self.open_pull_request(stream_id)?;
        let viewer = self.viewer().map(|viewer| viewer.login.to_lowercase());
        let mut logins = self.deps.github.assignable_users(&pull_request.repo)?;
        logins.retain(|login| Some(login.to_lowercase()) != viewer);
        logins.sort_by_key(|login| login.to_lowercase());
        Ok(logins)
    }

    /// The open threads picked on the stream's pull request, or a plain
    /// error naming one that isn't there or isn't open.
    pub(crate) fn picked_threads(
        pull_request: &PullRequest,
        thread_ids: &[String],
    ) -> Result<Vec<super::ReviewThread>, CoreError> {
        if thread_ids.is_empty() {
            return Err(CoreError::invalid("Pick at least one review thread."));
        }
        let number = pull_request.snapshot.number;
        thread_ids
            .iter()
            .map(|id| {
                let thread = pull_request
                    .snapshot
                    .review_threads
                    .iter()
                    .find(|thread| thread.id.as_deref() == Some(id.as_str()))
                    .ok_or_else(|| {
                        CoreError::invalid(format!(
                            "#{number} has no review thread {id}. Refresh and try again."
                        ))
                    })?;
                if thread.resolved {
                    return Err(CoreError::invalid(format!(
                        "That review thread on #{number} is already resolved."
                    )));
                }
                Ok(thread.clone())
            })
            .collect()
    }

    pub(crate) fn resolve_review_threads(
        &self,
        id: ActionId,
        stream_id: StreamId,
        thread_ids: &[String],
    ) -> Result<ActionOutcome, CoreError> {
        let pull_request = self.open_pull_request(stream_id)?;
        for thread in Self::picked_threads(&pull_request, thread_ids)? {
            if let Some(thread_id) = thread.id {
                self.deps
                    .github
                    .resolve_review_thread(&pull_request.repo, &thread_id)?;
            }
        }
        self.refresh_pull_request(id, pull_request.id)
    }

    pub(crate) fn dismiss_review_threads(
        &self,
        id: ActionId,
        stream_id: StreamId,
    ) -> Result<ActionOutcome, CoreError> {
        let pull_request = self.open_pull_request(stream_id)?;
        let open: Vec<&str> = pull_request
            .snapshot
            .review_threads
            .iter()
            .filter(|thread| !thread.resolved)
            .filter_map(|thread| thread.id.as_deref())
            .collect();
        if open.is_empty() {
            return Err(CoreError::invalid(format!(
                "#{} has no open review comments.",
                pull_request.snapshot.number
            )));
        }
        for thread in open {
            self.deps
                .github
                .resolve_review_thread(&pull_request.repo, thread)?;
        }
        self.refresh_pull_request(id, pull_request.id)
    }

    pub(crate) fn refresh_pull_request(
        &self,
        id: ActionId,
        pull_request_id: PullRequestId,
    ) -> Result<ActionOutcome, CoreError> {
        self.refresh_pull_request_then_with(id, pull_request_id, None, |_tx| Ok(()))
    }

    pub(crate) fn refresh_pull_request_with(
        &self,
        id: ActionId,
        pull_request_id: PullRequestId,
        observation: Option<CoreObservation>,
    ) -> Result<ActionOutcome, CoreError> {
        let observed = match observation {
            Some(CoreObservation::PullRequest { snapshot, ticket }) => Some((*snapshot, ticket)),
            _ => None,
        };
        self.refresh_pull_request_then_with(id, pull_request_id, observed, |_tx| Ok(()))
    }

    /// Fetches the pull request again and records it, writing `also` in the
    /// same transaction: what an action changed besides the pull request.
    pub(crate) fn refresh_pull_request_then(
        &self,
        id: ActionId,
        pull_request_id: PullRequestId,
        also: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), CoreError>,
    ) -> Result<ActionOutcome, CoreError> {
        self.refresh_pull_request_then_with(id, pull_request_id, None, also)
    }

    fn refresh_pull_request_then_with(
        &self,
        id: ActionId,
        pull_request_id: PullRequestId,
        observed: Option<(PullRequestSnapshot, u64)>,
        also: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), CoreError>,
    ) -> Result<ActionOutcome, CoreError> {
        let current = store::load(&*self.lock()?, pull_request_id)?
            .ok_or_else(|| CoreError::not_found("Pull request", &pull_request_id))?;
        // An observation fetched elsewhere keeps the ticket taken before its
        // fetch: a refresh saved since then is newer than it.
        let (snapshot, ticket) = match observed {
            Some((snapshot, ticket)) if snapshot.number == current.snapshot.number => {
                (snapshot, ticket)
            }
            _ => {
                let ticket = self.pull_observations.begin();
                (
                    self.fetch_snapshot(&current.repo, current.snapshot.number)?,
                    ticket,
                )
            }
        };
        let changes = diff(&current.snapshot, &snapshot);
        let mut reopened = false;
        let outcome = self.commit(id, |tx| {
            let mut pull_request = store::load(tx, pull_request_id)?
                .ok_or_else(|| CoreError::not_found("Pull request", &pull_request_id))?;
            if !self.pull_observations.accept(pull_request_id, ticket)? {
                // A refresh that started later already saved what GitHub has
                // now; this older answer would undo it.
                also(tx)?;
                let stream = db::require_stream(tx, pull_request.stream_id)?;
                return Ok(ActionOutcome::PullRequestRecorded {
                    stream,
                    pull_request: Box::new(pull_request),
                    changes: Vec::new(),
                });
            }
            let mut snapshot = snapshot;
            snapshot.viewer_mentioned |= pull_request.snapshot.viewer_mentioned;
            // GitHub briefly reports Unknown while recomputing mergeability after
            // the base branch moves; keep a known conflict so returning to
            // Conflicting doesn't look like new conflicts appeared.
            if pull_request.snapshot.mergeable == super::Mergeability::Conflicting
                && snapshot.mergeable == super::Mergeability::Unknown
                && snapshot.head_sha == pull_request.snapshot.head_sha
                && snapshot.base_branch == pull_request.snapshot.base_branch
            {
                snapshot.mergeable = super::Mergeability::Conflicting;
            }
            let changes = if pull_request.snapshot == current.snapshot {
                changes
            } else {
                // Something else recorded a newer snapshot meanwhile; diff against that.
                diff(&pull_request.snapshot, &snapshot)
            };
            let was_open = pull_request.snapshot.state == PullRequestState::Open;
            pull_request.snapshot = snapshot;
            pull_request.fetched_at = self.now();
            store::save_snapshot(tx, &pull_request)?;
            also(tx)?;
            let stream = db::require_stream(tx, pull_request.stream_id)?;
            if !changes.is_empty() {
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(stream.id),
                        stream.repository_id,
                        EventPayload::PullRequestChanged {
                            pull_request_id,
                            number: pull_request.snapshot.number,
                            changes: changes.clone(),
                        },
                    ),
                )?;
            }
            // Only the reopening itself brings the stream and its run back.
            // Refreshing a pull request that's still open leaves a stream
            // someone archived since then alone.
            reopened = crate::workflows::attached::attach_for_pull_request(
                tx,
                Some(id),
                &stream,
                &pull_request.snapshot,
                !was_open,
                pull_request.fetched_at,
            )?;
            Ok(ActionOutcome::PullRequestRecorded {
                stream,
                pull_request: Box::new(pull_request),
                changes,
            })
        })?;
        if let ActionOutcome::PullRequestRecorded { pull_request, .. } = &outcome {
            self.settle_push(pull_request.stream_id, &pull_request.snapshot);
        }
        let mut report = SyncReport::default();
        if reopened {
            self.reopen_after_closed_exit(&outcome, &mut report);
        }
        self.finish_team_transition(&current.snapshot, &outcome, &mut report);
        for error in report.errors {
            tracing::warn!(%error, "couldn't follow pull request transition");
        }
        Ok(outcome)
    }

    /// Checks every open pull request and every stream branch now.
    pub fn sync_pull_requests(&self) -> SyncReport {
        self.sync(false)
    }

    /// Checks only what's due by the polling schedule: often for the stream
    /// being looked at, running checks, and recent changes; rarely for idle
    /// pull requests. Call it every few seconds.
    pub fn sync_due(&self) -> SyncReport {
        let mut report = self.sync(true);
        if !self.is_stopping() {
            self.sync_linked_issues(&mut report);
            self.nest_stacks(&mut report);
            self.announce_ended_waits();
        }
        report
    }

    /// Tells views when a push stops waiting for GitHub or for its checks.
    /// Readiness reads the clock, so it changes then with nothing new from
    /// GitHub, and a sync that finds nothing tells no one.
    fn announce_ended_waits(&self) {
        let now = self.now();
        let Ok(mut pushes) = self.pushed_heads.lock() else {
            return;
        };
        let mut ended = false;
        for push in pushes.values_mut() {
            if push.wait_ended(now) {
                push.announced = now;
                ended = true;
            }
        }
        pushes.retain(|_stream, push| !push.spent(now));
        drop(pushes);
        if ended {
            self.notify_change();
        }
    }

    /// Waits for a stream focus or session change, or `timeout`, whichever
    /// comes first. Waits no longer than a follow-up while one is due.
    pub fn wait_for_sync_work(&self, timeout: std::time::Duration) {
        let now = self.now();
        let following_up = self.sync_schedule.lock().is_ok_and(|schedule| {
            schedule
                .acted
                .values()
                .any(|acted| schedule::following_up(*acted, now))
        });
        let timeout = if following_up {
            timeout.min(std::time::Duration::from_millis(
                schedule::FOLLOW_UP.unsigned_abs(),
            ))
        } else {
            timeout
        };
        self.sync_signal.wait(timeout);
    }

    /// Follows up on the stream's pull request for a little while after an
    /// action on it: GitHub queues checks, requests reviewers, and settles
    /// auto-merge and the merge queue a moment after it answers.
    /// The action has just refreshed it, so the first follow-up waits.
    pub(crate) fn follow_up_pull_request(&self, pull_request: &PullRequest) {
        let now = self.now();
        if let Ok(mut schedule) = self.sync_schedule.lock() {
            let _previous = schedule.acted.insert(pull_request.stream_id, now);
            let _previous = schedule.pull_request_checked.insert(pull_request.id, now);
        }
        self.sync_signal.notify();
    }

    /// Nests stacked pull requests: a stream whose pull request is based on
    /// another stream's pull request branch becomes that stream's sub-stream,
    /// so a stack reads as one chain. Only a stream at the top level, or
    /// beside the stream it builds on, is moved, so nesting a person chose is
    /// kept. When its predecessor merges or closes and its base moves on,
    /// it moves up beside that stream. Each move goes through
    /// `set_parent` as actor `sync`.
    fn nest_stacks(&self, report: &mut SyncReport) {
        if self.is_stopping() {
            return;
        }
        let moves = match self.lock().and_then(|conn| stack_moves(&conn)) {
            Ok(moves) => moves,
            Err(error) => {
                report.errors.push(error.to_string());
                return;
            }
        };
        for (stream_id, parent_id) in moves {
            match self.dispatch(
                Actor::Sync,
                Action::SetParent {
                    stream_ids: vec![stream_id],
                    parent_id,
                },
            ) {
                Ok(_) => report.updated += 1,
                Err(error) => report.errors.push(error.to_string()),
            }
        }
    }

    /// Fetches the GitHub issues linked to active streams again when they're
    /// due (often for the stream in view, rarely otherwise), so new comments
    /// and replies reach the stream without anyone opening it. Only changes
    /// are recorded, through `refresh_source` as actor `sync`.
    fn sync_linked_issues(&self, report: &mut SyncReport) {
        let now = self.now();
        let (focused, checked) = match self.sync_schedule.lock() {
            Ok(schedule) => (schedule.focused_streams(), schedule.issue_checked.clone()),
            Err(_poisoned) => return,
        };
        let due = match self
            .lock()
            .and_then(|conn| due_linked_issues(&conn, now, &focused, &checked))
        {
            Ok(due) => due,
            Err(error) => {
                report.errors.push(error.to_string());
                return;
            }
        };
        let mut repo_order: Vec<String> = Vec::new();
        let mut by_repo: HashMap<
            String,
            Vec<(
                crate::ids::LinkId,
                StreamId,
                crate::domain::IssueRef,
                crate::domain::IssueSnapshot,
            )>,
        > = HashMap::new();
        for item in due {
            let key = item.2.repo.key();
            if !by_repo.contains_key(&key) {
                repo_order.push(key.clone());
            }
            by_repo.entry(key).or_default().push(item);
        }
        for repo_key in repo_order {
            if self.is_stopping() {
                break;
            }
            let Some(group) = by_repo.remove(&repo_key) else {
                continue;
            };
            self.sync_linked_issue_group(group, now, report);
        }
    }

    fn sync_linked_issue_group(
        &self,
        group: Vec<(
            crate::ids::LinkId,
            StreamId,
            crate::domain::IssueRef,
            crate::domain::IssueSnapshot,
        )>,
        now: Timestamp,
        report: &mut SyncReport,
    ) {
        let Some(first) = group.first() else {
            return;
        };
        let repo = first.2.repo.clone();
        let numbers: Vec<u32> = group.iter().map(|item| item.2.number).collect();
        let probes = match self.deps.github.probe_issues(&repo, &numbers) {
            Ok(probes) => probes,
            Err(error) => {
                for (link_id, _stream_id, issue, _snapshot) in group {
                    if self.is_stopping() {
                        break;
                    }
                    report.checked += 1;
                    if let Ok(mut schedule) = self.sync_schedule.lock() {
                        let _previous = schedule.issue_checked.insert(link_id, now);
                    }
                    report.errors.push(format!("{issue}: {error}"));
                }
                return;
            }
        };
        for (link_id, stream_id, issue, snapshot) in group {
            if self.is_stopping() {
                break;
            }
            report.checked += 1;
            if let Ok(mut schedule) = self.sync_schedule.lock() {
                let _previous = schedule.issue_checked.insert(link_id, now);
            }
            let probe = probes.as_ref().and_then(|map| map.get(&issue.number));
            let last_probe = self
                .sync_schedule
                .lock()
                .ok()
                .and_then(|schedule| schedule.issue_probes.get(&link_id).cloned());
            if let Some(probe) = probe
                && probe.comments_total_count <= 100
                && (probe.matches(&snapshot) || last_probe.as_ref() == Some(probe))
            {
                continue;
            }
            let fresh = match self.deps.github.fetch_issue(&issue, now) {
                Ok(fresh) => fresh,
                Err(error) => {
                    report.errors.push(format!("{issue}: {error}"));
                    continue;
                }
            };
            let unchanged = fresh.title == snapshot.title
                && fresh.body == snapshot.body
                && fresh.state == snapshot.state
                && fresh.comments == snapshot.comments
                && fresh.reactions == snapshot.reactions;
            let cache_probe = |fresh: &crate::domain::IssueSnapshot| {
                if let Some(probe) = probe
                    && probe.comments_total_count <= 100
                    && probe.state == fresh.state
                    && probe.updated_at == fresh.updated_at
                    && let Ok(mut schedule) = self.sync_schedule.lock()
                {
                    let _previous = schedule.issue_probes.insert(link_id, probe.clone());
                }
            };
            if unchanged {
                cache_probe(&fresh);
                continue;
            }
            let fresh_for_cache = fresh.clone();
            match self.dispatch_with_observation(
                Actor::Sync,
                Action::RefreshSource { stream_id, link_id },
                Some(CoreObservation::Issue(Box::new(fresh))),
            ) {
                Ok(_) => {
                    cache_probe(&fresh_for_cache);
                    report.updated += 1;
                }
                Err(error) => report.errors.push(error.to_string()),
            }
        }
    }

    /// Records which stream the local person is looking at, so its pull requests
    /// are polled most often, and checks it on the next pass.
    pub fn focus_stream(&self, stream_id: Option<StreamId>) {
        let Ok(mut schedule) = self.sync_schedule.lock() else {
            return;
        };
        schedule.focused = stream_id;
        if let Some(stream_id) = stream_id {
            let _forgotten = schedule.discovery_checked.remove(&stream_id);
            let _inserted = schedule.focus_pending.insert(stream_id);
        }
        drop(schedule);
        if let Some(stream_id) = stream_id {
            self.sync_signal.notify();
            if let Err(error) = self.queue_planning_activity(stream_id) {
                tracing::warn!(%error, %stream_id, "Could not queue Workflow session activity");
            }
        }
    }

    /// Sets or clears one remote connection's focused stream additively alongside
    /// the local focus and other remote connections.
    pub fn set_remote_focus(&self, connection_id: u64, stream_id: Option<StreamId>) {
        let Ok(mut schedule) = self.sync_schedule.lock() else {
            return;
        };
        if let Some(stream_id) = stream_id {
            let _previous = schedule.remote_focused.insert(connection_id, stream_id);
            let _forgotten = schedule.discovery_checked.remove(&stream_id);
            let _inserted = schedule.focus_pending.insert(stream_id);
        } else {
            let _removed = schedule.remote_focused.remove(&connection_id);
        }
        drop(schedule);
        if let Some(stream_id) = stream_id {
            self.sync_signal.notify();
            if let Err(error) = self.queue_planning_activity(stream_id) {
                tracing::warn!(%error, %stream_id, "Could not queue Workflow session activity");
            }
        }
    }

    /// Removes a disconnected remote client's focus slot without affecting local
    /// or other remote clients' focused streams.
    pub fn clear_remote_focus(&self, connection_id: u64) {
        self.set_remote_focus(connection_id, None);
    }

    /// All streams currently focused locally or by any connected remote client.
    pub fn focused_streams(&self) -> HashSet<StreamId> {
        self.sync_schedule
            .lock()
            .map_or_default(|schedule| schedule.focused_streams())
    }

    /// One sync pass: list each repository's open pull requests and give new
    /// ones a stream, refresh known ones that changed, and attach pull requests
    /// found for streams' branches. Each change goes through the action
    /// interface as actor `sync`; passes with nothing new record nothing.
    fn sync(&self, only_due: bool) -> SyncReport {
        let mut report = SyncReport::default();
        if self.is_stopping() {
            return report;
        }
        let now = self.now();
        let mut plan = match self.sync_plan(only_due, now) {
            Ok(plan) => plan,
            Err(error) => {
                report.errors.push(error.to_string());
                return report;
            }
        };
        // Give repositories never searched, then the oldest searches, first
        // access to the global mention-search slot. Alphabetical order can
        // otherwise starve later repositories as earlier caches expire.
        if let Ok(schedule) = self.sync_schedule.lock() {
            plan.repositories.sort_by_key(|repository| {
                repository
                    .repo
                    .as_ref()
                    .and_then(|repo| schedule.mention_checked.get(&repo.key()).copied())
            });
        }
        // Before listing, so a pull request a session opened joins its stream
        // rather than getting a stream of its own.
        self.attach_opened_by_sessions(now, &mut report);
        for repository in std::mem::take(&mut plan.repositories) {
            if self.is_stopping() {
                break;
            }
            self.sync_repository(&repository, &mut plan, &mut report, now);
        }
        let mut pr_repo_order: Vec<String> = Vec::new();
        let mut prs_by_repo: HashMap<String, Vec<PullRequest>> = HashMap::new();
        for pull_request in plan.pull_requests {
            let key = pull_request.repo.key();
            if !prs_by_repo.contains_key(&key) {
                pr_repo_order.push(key.clone());
            }
            prs_by_repo.entry(key).or_default().push(pull_request);
        }
        for repo_key in pr_repo_order {
            if self.is_stopping() {
                break;
            }
            let Some(prs) = prs_by_repo.remove(&repo_key) else {
                continue;
            };
            self.sync_pull_request_group(&repo_key, prs, now, &mut report);
        }
        for (stream_id, repo, branch) in plan.branches {
            if self.is_stopping() {
                break;
            }
            self.mark_checked(None, Some(stream_id), now);
            let candidates = match self
                .deps
                .github
                .find_pull_requests_with_state(&repo, &branch)
            {
                Ok(candidates) => candidates,
                Err(error) => {
                    report.errors.push(format!("{branch}: {error}"));
                    continue;
                }
            };
            let own_closed = self.stream_has_closed_pull_request(stream_id);
            for found in candidates {
                if self.is_stopping() {
                    break;
                }
                let known = self
                    .lock()
                    .and_then(|conn| store::by_number(&conn, &repo, found.number));
                if matches!(known, Ok(None))
                    && !(own_closed && found.state == PullRequestState::Closed)
                {
                    match self.dispatch(
                        Actor::Sync,
                        Action::AttachPullRequest {
                            stream_id,
                            number: Some(found.number),
                        },
                    ) {
                        Ok(_) => report.discovered += 1,
                        Err(error) => report.errors.push(error.to_string()),
                    }
                }
            }
        }
        if !self.is_stopping() {
            self.post_agent_reviews(&mut report);
        }
        report
    }

    fn sync_pull_request_group(
        &self,
        repo_key: &str,
        prs: Vec<PullRequest>,
        now: Timestamp,
        report: &mut SyncReport,
    ) {
        let Some(first) = prs.first() else {
            return;
        };
        let repo = first.repo.clone();
        let numbers: Vec<u32> = prs.iter().map(|pr| pr.snapshot.number).collect();
        let viewer = self.viewer();
        // Taken before the probe, so a refresh saved after it wins.
        let probe_ticket = self.pull_observations.begin();
        let probes = match self
            .deps
            .github
            .probe_pull_requests(&repo, &numbers, viewer.as_ref())
        {
            Ok(probes) => probes,
            Err(error) => {
                for pull_request in prs {
                    if self.is_stopping() {
                        break;
                    }
                    report.checked += 1;
                    self.mark_checked(Some(pull_request.id), None, now);
                    report
                        .errors
                        .push(format!("#{}: {error}", pull_request.snapshot.number));
                }
                return;
            }
        };
        for pull_request in prs {
            if self.is_stopping() {
                break;
            }
            report.checked += 1;
            self.mark_checked(Some(pull_request.id), None, now);
            let change = if let Some(probe) = probes
                .as_ref()
                .and_then(|map| map.get(&pull_request.snapshot.number))
            {
                let mentioned = self.sync_schedule.lock().is_ok_and(|schedule| {
                    schedule
                        .mentioned
                        .get(repo_key)
                        .is_some_and(|nums| nums.contains(&pull_request.snapshot.number))
                });
                match parse::classify_probe(&pull_request.snapshot, probe, mentioned) {
                    parse::ProbeOutcome::Unchanged => Ok(None),
                    parse::ProbeOutcome::Patchable(patched) => Ok(Some((*patched, probe_ticket))),
                    parse::ProbeOutcome::NeedsFullFetch => {
                        self.fetch_changed_snapshot(&pull_request)
                    }
                }
            } else {
                self.fetch_changed_snapshot(&pull_request)
            };
            match change {
                Ok(None) => {}
                Ok(Some((snapshot, ticket))) => match self.dispatch_with_observation(
                    Actor::Sync,
                    Action::RefreshPullRequest {
                        pull_request_id: pull_request.id,
                    },
                    Some(CoreObservation::PullRequest {
                        snapshot: Box::new(snapshot),
                        ticket,
                    }),
                ) {
                    Ok(outcome) => {
                        report.updated += 1;
                        self.follow_pull_request(&pull_request.snapshot, &outcome, report);
                    }
                    Err(error) => report.errors.push(error.to_string()),
                },
                Err(error) => report
                    .errors
                    .push(format!("#{}: {error}", pull_request.snapshot.number)),
            }
        }
    }

    /// The pull request's snapshot if it changed, with the observation ticket
    /// taken before fetching it.
    fn fetch_changed_snapshot(
        &self,
        pull_request: &PullRequest,
    ) -> Result<Option<(PullRequestSnapshot, u64)>, CoreError> {
        let ticket = self.pull_observations.begin();
        let snapshot = self.fetch_snapshot(&pull_request.repo, pull_request.snapshot.number)?;
        Ok((snapshot != pull_request.snapshot).then_some((snapshot, ticket)))
    }

    /// Whether `stream_id`'s currently attached pull request is closed without merging.
    fn stream_has_closed_pull_request(&self, stream_id: StreamId) -> bool {
        self.lock()
            .and_then(|conn| store::for_stream(&conn, stream_id))
            .is_ok_and(|own| own.is_some_and(|own| own.snapshot.state == PullRequestState::Closed))
    }

    /// Attaches pull requests that recently active sessions opened to their
    /// streams. Older ones are found by the repositories' listings.
    fn attach_opened_by_sessions(&self, now: Timestamp, report: &mut SyncReport) {
        let since = Timestamp::from_millis(now.as_millis() - schedule::SESSION_EVIDENCE);
        let opened = match self
            .lock()
            .and_then(|conn| opened_by_sessions(&conn, Some(since)))
        {
            Ok(opened) => opened,
            Err(error) => {
                report.errors.push(error.to_string());
                return;
            }
        };
        let mut attached = HashSet::new();
        for opened in opened {
            if self.is_stopping() {
                break;
            }
            if attached.contains(&opened.stream_id) {
                continue;
            }
            let known = self
                .lock()
                .and_then(|conn| store::by_number(&conn, &opened.repo, opened.number));
            if !matches!(known, Ok(None)) {
                continue;
            }
            let observation = if self.stream_has_closed_pull_request(opened.stream_id) {
                let ticket = self.pull_observations.begin();
                match self.fetch_snapshot(&opened.repo, opened.number) {
                    Ok(snapshot) if snapshot.state == PullRequestState::Closed => continue,
                    Ok(snapshot) => Some(CoreObservation::PullRequest {
                        snapshot: Box::new(snapshot),
                        ticket,
                    }),
                    Err(error) => {
                        report.errors.push(error.to_string());
                        continue;
                    }
                }
            } else {
                None
            };
            match self.dispatch_with_observation(
                Actor::Sync,
                Action::AttachPullRequest {
                    stream_id: opened.stream_id,
                    number: Some(opened.number),
                },
                observation,
            ) {
                Ok(_) => {
                    report.discovered += 1;
                    let _new = attached.insert(opened.stream_id);
                }
                Err(error) => report.errors.push(error.to_string()),
            }
        }
    }

    /// Bound searches globally and cache each repository for five minutes.
    fn sync_mentions(&self, repo: &RepoRef, report: &mut SyncReport) {
        if self.is_stopping() {
            return;
        }
        let now = self.now();
        if let Ok(mut schedule) = self.sync_schedule.lock() {
            if schedule
                .last_mention_search
                .is_some_and(|last| now < last.plus_millis(3_000))
                || schedule
                    .mention_checked
                    .get(&repo.key())
                    .is_some_and(|last| now < last.plus_millis(300_000))
            {
                return;
            }
            schedule.last_mention_search = Some(now);
            let _previous = schedule.mention_checked.insert(repo.key(), now);
        }
        match self.deps.github.mentioned_pull_requests(repo) {
            Ok(numbers) => {
                if let Ok(mut schedule) = self.sync_schedule.lock() {
                    let _previous = schedule.mentioned.insert(repo.key(), numbers);
                }
            }
            Err(error) => report.errors.push(format!("{repo} mentions: {error}")),
        }
    }

    /// Lists open PRs and fetches changed or newly discovered ones.
    fn sync_repository(
        &self,
        repository: &Repository,
        plan: &mut SyncPlan,
        report: &mut SyncReport,
        now: Timestamp,
    ) {
        let Some(repo) = &repository.repo else {
            return;
        };
        if let Ok(mut schedule) = self.sync_schedule.lock() {
            let _previous = schedule.repository_listed.insert(repository.id, now);
        }
        let listed = match self.deps.github.list_open_pull_requests(repo) {
            Ok(listed) => listed,
            Err(error) => {
                report.errors.push(format!("{repo}: {error}"));
                return;
            }
        };
        self.sync_mentions(repo, report);
        let known = match self.lock().and_then(|conn| store::open(&conn)) {
            Ok(open) => open
                .into_iter()
                .filter(|pull_request| pull_request.repo.key() == repo.key())
                .collect::<Vec<_>>(),
            Err(error) => {
                report.errors.push(error.to_string());
                return;
            }
        };
        let complete =
            listed.len() < usize::try_from(OPEN_PULL_REQUEST_LIMIT).unwrap_or(usize::MAX);
        for pull_request in &known {
            let listing = listed
                .iter()
                .find(|listing| listing.number == pull_request.snapshot.number);
            match listing {
                Some(listing)
                    if listing.matches(&pull_request.snapshot)
                        && !self.sync_schedule.lock().is_ok_and(|schedule| {
                            !pull_request.snapshot.viewer_mentioned
                                && schedule.mentioned.get(&repo.key()).is_some_and(|numbers| {
                                    numbers.contains(&pull_request.snapshot.number)
                                })
                        }) =>
                {
                    if !pull_request.snapshot.is_yours()
                        && !pull_request.snapshot.review_requested_from_viewer
                    {
                        plan.pull_requests
                            .retain(|planned| planned.id != pull_request.id);
                        report.checked += 1;
                        self.mark_checked(Some(pull_request.id), None, now);
                    }
                }
                Some(_) => plan.fetch(pull_request),
                // Gone from a complete list of open ones: merged or closed.
                None if complete => plan.fetch(pull_request),
                None => {}
            }
        }
        let mut new: Vec<ListedPullRequest> = listed
            .into_iter()
            .filter(|listing| {
                !known
                    .iter()
                    .any(|pull_request| pull_request.snapshot.number == listing.number)
            })
            .collect();
        new.sort_by_key(|listing| listing.number);
        for listing in new.into_iter().take_while(|_| !self.is_stopping()) {
            // Known but not open (for example a reopened one): refresh finds it.
            let recorded = self
                .lock()
                .and_then(|conn| store::by_number(&conn, repo, listing.number));
            match recorded {
                Ok(Some(pull_request)) => {
                    plan.fetch(&pull_request);
                    continue;
                }
                Ok(None) => {}
                Err(error) => {
                    report.errors.push(error.to_string());
                    continue;
                }
            }
            match self.dispatch(
                Actor::Sync,
                Action::TrackPullRequest {
                    repository_id: repository.id,
                    number: listing.number,
                },
            ) {
                Ok(outcome) => {
                    report.discovered += 1;
                    // In place of a closed one, it wakes the stream like a reopened one.
                    if let ActionOutcome::PullRequestRecorded { pull_request, .. } = &outcome {
                        let closed = PullRequestSnapshot {
                            state: PullRequestState::Closed,
                            ..pull_request.snapshot.clone()
                        };
                        self.follow_pull_request(&closed, &outcome, report);
                    }
                }
                Err(error) => report.errors.push(error.to_string()),
            }
        }
    }

    /// What a pull request's change means for its stream when sync made the
    /// stream: merged or closed marks it done, reopening makes it active, and a
    /// done stream wakes when the change makes it need you. Streams people
    /// made are left alone; they decide when those are done.
    fn finish_team_transition(
        &self,
        before: &PullRequestSnapshot,
        outcome: &ActionOutcome,
        report: &mut SyncReport,
    ) {
        let ActionOutcome::PullRequestRecorded {
            stream,
            pull_request,
            ..
        } = outcome
        else {
            return;
        };
        if before.state == PullRequestState::Open
            && pull_request.snapshot.state != PullRequestState::Open
            && stream.attention != Attention::Done
            && self
                .lock()
                .and_then(|conn| {
                    crate::status::involvement(&conn, stream, Some(&pull_request.snapshot))
                })
                .is_ok_and(|(involvement, _)| involvement == crate::status::Involvement::Team)
        {
            match self.dispatch(
                Actor::Sync,
                Action::SetAttention {
                    stream_id: stream.id,
                    change: AttentionChange::Done,
                },
            ) {
                Ok(_) => report.attention_changed += 1,
                Err(error) => report.errors.push(error.to_string()),
            }
        }
    }

    /// A reopened pull request brings back the stream its workflow archived
    /// when the pull request closed.
    fn reopen_after_closed_exit(&self, outcome: &ActionOutcome, report: &mut SyncReport) {
        let ActionOutcome::PullRequestRecorded { stream, .. } = outcome else {
            return;
        };
        if stream.attention != Attention::Done {
            return;
        }
        match self.dispatch(
            Actor::Sync,
            Action::SetAttention {
                stream_id: stream.id,
                change: AttentionChange::Active,
            },
        ) {
            Ok(_) => report.attention_changed += 1,
            Err(error) => report.errors.push(error.to_string()),
        }
    }

    fn follow_pull_request(
        &self,
        before: &PullRequestSnapshot,
        outcome: &ActionOutcome,
        report: &mut SyncReport,
    ) {
        let ActionOutcome::PullRequestRecorded {
            stream,
            pull_request,
            ..
        } = outcome
        else {
            return;
        };
        if stream.origin != StreamOrigin::PullRequestSync {
            return;
        }
        // A merged or closed PR doesn't finish the stream's work, so sync never
        // closes it. New qualifying activity reopens one marked done.
        let after = &pull_request.snapshot;
        let reopened = before.state != PullRequestState::Open;
        let newly_needed =
            readiness::pull_request_needs_you(after) && !readiness::pull_request_needs_you(before);
        if after.state == PullRequestState::Open
            && stream.attention == Attention::Done
            && (reopened || newly_needed)
        {
            match self.dispatch(
                Actor::Sync,
                Action::SetAttention {
                    stream_id: stream.id,
                    change: AttentionChange::Active,
                },
            ) {
                Ok(_) => report.attention_changed += 1,
                Err(error) => report.errors.push(error.to_string()),
            }
        }
    }

    fn mark_checked(
        &self,
        pull_request: Option<PullRequestId>,
        stream: Option<StreamId>,
        now: Timestamp,
    ) {
        if let Ok(mut schedule) = self.sync_schedule.lock() {
            if let Some(id) = pull_request {
                let _previous = schedule.pull_request_checked.insert(id, now);
            }
            if let Some(id) = stream {
                let _previous = schedule.discovery_checked.insert(id, now);
            }
        }
    }

    /// What to check this pass: everything, or only what the schedule says is due.
    fn sync_plan(&self, only_due: bool, now: Timestamp) -> Result<SyncPlan, CoreError> {
        if !only_due {
            let conn = self.lock()?;
            return Ok(SyncPlan {
                repositories: db::all_repositories(&conn)?,
                pull_requests: store::open(&conn)?,
                branches: discoverable_branches(&conn)?,
            });
        }
        let inputs = load_due_sync_plan_inputs(&*self.lock()?, now)?;
        let (focused, focus_pending, acted, pr_checked, discovery_checked, repository_listed) = {
            let mut schedule = self
                .sync_schedule
                .lock()
                .map_err(|_poisoned| CoreError::LockPoisoned)?;
            let focus_pending = std::mem::take(&mut schedule.focus_pending);
            (
                schedule.focused_streams(),
                focus_pending,
                schedule.followed_up(now),
                schedule.pull_request_checked.clone(),
                schedule.discovery_checked.clone(),
                schedule.repository_listed.clone(),
            )
        };
        let is_due = |last: Option<&Timestamp>, interval: i64| {
            last.is_none_or(|last| now.as_millis() - last.as_millis() >= interval)
        };
        // Only ask for the budget when something might be due; it's a subprocess.
        let mut budget: Option<Option<(u64, u64)>> = None;
        let mut budget_for = |interval: i64| {
            let remaining =
                *budget.get_or_insert_with(|| self.deps.github.rate_limit().ok().flatten());
            schedule::with_budget(interval, remaining)
        };
        let mut due_repositories = Vec::new();
        for repository in inputs.repositories {
            if is_due(repository_listed.get(&repository.id), schedule::LISTING) {
                let interval = budget_for(schedule::LISTING);
                if is_due(repository_listed.get(&repository.id), interval) {
                    due_repositories.push(repository);
                }
            }
        }
        let mut due_pull_request_ids = Vec::new();
        for pull_request in inputs.open {
            let heat = schedule::Heat {
                focused: focused.contains(&pull_request.stream_id),
                last_change: inputs.pr_changes.get(&pull_request.id).copied(),
                acted: acted.get(&pull_request.stream_id).copied(),
            };
            let interval = schedule::pull_request_interval(
                pull_request.checks_state,
                pull_request.mergeable,
                heat,
                now,
            );
            let just_focused = focus_pending.contains(&pull_request.stream_id);
            if just_focused || is_due(pr_checked.get(&pull_request.id), interval) {
                let interval = budget_for(interval);
                if just_focused || is_due(pr_checked.get(&pull_request.id), interval) {
                    due_pull_request_ids.push(pull_request.id);
                }
            }
        }
        let pull_requests = if due_pull_request_ids.is_empty() {
            Vec::new()
        } else {
            store::by_ids(&*self.lock()?, &due_pull_request_ids)?
        };
        let mut due_branches = Vec::new();
        for (stream_id, repo, branch) in inputs.branches {
            let last_session = inputs.session_activity.get(&stream_id).copied();
            let last_checked = discovery_checked.get(&stream_id);
            let turn_completed_since = inputs
                .turn_completions
                .get(&stream_id)
                .is_some_and(|completed| last_checked.is_some_and(|checked| completed > checked));
            let heat = schedule::Heat {
                focused: focused.contains(&stream_id),
                last_change: last_session,
                acted: None,
            };
            let base = schedule::discovery_interval(heat, now);
            let interval = if turn_completed_since { 0 } else { base };
            if is_due(last_checked, interval) {
                let budgeted = if turn_completed_since {
                    budget_for(base).saturating_sub(base)
                } else {
                    budget_for(base)
                };
                if is_due(last_checked, budgeted) {
                    due_branches.push((stream_id, repo, branch));
                }
            }
        }
        Ok(SyncPlan {
            repositories: due_repositories,
            pull_requests,
            branches: due_branches,
        })
    }
}

struct DueSyncPlanInputs {
    repositories: Vec<Repository>,
    open: Vec<store::OpenPullSchedule>,
    branches: Vec<(StreamId, RepoRef, String)>,
    pr_changes: HashMap<PullRequestId, Timestamp>,
    session_activity: HashMap<StreamId, Timestamp>,
    turn_completions: HashMap<StreamId, Timestamp>,
}

fn load_due_sync_plan_inputs(
    conn: &rusqlite::Connection,
    now: Timestamp,
) -> Result<DueSyncPlanInputs, CoreError> {
    let repositories = db::all_repositories(conn)?;
    let open = store::open_schedule_info(conn)?;
    let branches = discoverable_branches(conn)?;
    let open_streams: Vec<StreamId> = open.iter().map(|pr| pr.stream_id).collect();
    let branch_streams: Vec<StreamId> = branches.iter().map(|(id, _, _)| *id).collect();
    let pr_changes = last_pull_request_changes(conn, &open_streams)?;
    let session_activity = last_session_activity(conn, &branch_streams)?;
    let turn_completions = if branch_streams.is_empty() {
        HashMap::new()
    } else {
        last_turn_completions(
            conn,
            Timestamp::from_millis(now.as_millis() - schedule::SESSION_EVIDENCE),
        )?
    };
    Ok(DueSyncPlanInputs {
        repositories,
        open,
        branches,
        pr_changes,
        session_activity,
        turn_completions,
    })
}

/// Open pull request metadata needed to compute stack nesting moves.
struct OpenStackEntry {
    stream_id: StreamId,
    repo_owner: String,
    repo_name: String,
    base_branch: String,
    parent_id: Option<StreamId>,
    parent_relation: ParentRelation,
}

type DueLinkedIssue = (
    crate::ids::LinkId,
    StreamId,
    crate::domain::IssueRef,
    crate::domain::IssueSnapshot,
);

type StackBaseCandidates = Vec<(StreamId, Option<StreamId>)>;
type StackBaseCache = HashMap<(String, String, String), StackBaseCandidates>;

fn open_stack_entries(conn: &rusqlite::Connection) -> Result<Vec<OpenStackEntry>, CoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT pr.stream_id, pr.repo_owner, pr.repo_name,
                json_extract(pr.snapshot_json, '$.baseBranch'),
                s.parent_id, s.parent_relation
         FROM pull_requests pr
         JOIN streams s ON s.id = pr.stream_id
         WHERE pr.state = 'open'
         ORDER BY pr.created_at, pr.id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(OpenStackEntry {
            stream_id: row.get(0)?,
            repo_owner: row.get(1)?,
            repo_name: row.get(2)?,
            base_branch: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
            parent_id: row.get(4)?,
            parent_relation: row.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn stack_predecessors(
    conn: &rusqlite::Connection,
    open: &[OpenStackEntry],
) -> Result<HashMap<StreamId, (String, Option<StreamId>)>, CoreError> {
    let mut parent_ids: Vec<StreamId> = Vec::new();
    for pr in open {
        if let Some(parent_id) = pr.parent_id
            && !parent_ids.contains(&parent_id)
        {
            parent_ids.push(parent_id);
        }
    }
    if parent_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT pr.stream_id, json_extract(pr.snapshot_json, '$.headBranch'), s.parent_id
         FROM pull_requests pr
         JOIN streams s ON s.id = pr.stream_id
         WHERE pr.stream_id IN (SELECT value FROM json_each(?1))
           AND pr.state != 'open'",
    )?;
    let rows = statement.query_map([serde_json::to_string(&parent_ids)?], |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            (
                row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                row.get::<_, Option<StreamId>>(2)?,
            ),
        ))
    })?;
    Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
}

/// Computes stack nesting moves from open pull requests and indexed base/predecessor
/// lookups, avoiding full historical PR scans, JSON snapshot deserialization, and
/// N+1 stream queries.
fn stack_moves(
    conn: &rusqlite::Connection,
) -> Result<Vec<(StreamId, Option<StreamId>)>, CoreError> {
    let open = open_stack_entries(conn)?;
    if open.is_empty() {
        return Ok(Vec::new());
    }
    let predecessors = stack_predecessors(conn, &open)?;
    let mut base_stmt = conn.prepare_cached(
        "SELECT pr.stream_id, s.parent_id
         FROM pull_requests pr
         JOIN streams s ON s.id = pr.stream_id
         WHERE pr.repo_owner = ?1
           AND pr.repo_name = ?2
           AND json_extract(pr.snapshot_json, '$.headBranch') = ?3
           AND pr.state != 'closed'
         ORDER BY pr.created_at ASC, pr.id ASC
         LIMIT 2",
    )?;
    let mut base_cache: StackBaseCache = HashMap::new();
    let mut moves = Vec::new();
    for pr in &open {
        // Its predecessor merged or closed and this PR was retargeted:
        // move it up beside that stream.
        if let Some(parent_id) = pr.parent_id
            && let Some((pred_head, pred_parent)) = predecessors.get(&parent_id)
            && pred_head != &pr.base_branch
        {
            moves.push((pr.stream_id, *pred_parent));
            continue;
        }
        let key = (
            pr.repo_owner.clone(),
            pr.repo_name.clone(),
            pr.base_branch.clone(),
        );
        let candidates = match base_cache.entry(key) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let rows = base_stmt
                    .query_map(
                        params![&pr.repo_owner, &pr.repo_name, &pr.base_branch],
                        |row| {
                            Ok((
                                row.get::<_, StreamId>(0)?,
                                row.get::<_, Option<StreamId>>(1)?,
                            ))
                        },
                    )?
                    .collect::<Result<Vec<_>, _>>()?;
                entry.insert(rows)
            }
        };
        let Some(&(below_id, below_parent_id)) = candidates
            .iter()
            .find(|(stream_id, _)| *stream_id != pr.stream_id)
        else {
            continue;
        };
        let beside = pr.parent_id.is_none() || pr.parent_id == below_parent_id;
        // Already under it, perhaps by hand: record that it's stacked.
        let unclassified =
            pr.parent_id == Some(below_id) && pr.parent_relation != ParentRelation::Stack;
        if (pr.parent_id != Some(below_id) && beside) || unclassified {
            moves.push((pr.stream_id, Some(below_id)));
        }
    }
    Ok(moves)
}

/// Returns only the linked GitHub issues that are due for refresh, deferring
/// `source_json` reads and JSON parsing until after the schedule filter.
fn due_linked_issues(
    conn: &rusqlite::Connection,
    now: Timestamp,
    focused: &HashSet<StreamId>,
    checked: &HashMap<crate::ids::LinkId, Timestamp>,
) -> Result<Vec<DueLinkedIssue>, CoreError> {
    let due_ids: Vec<crate::ids::LinkId> = {
        let mut statement = conn.prepare_cached(
            "SELECT l.id, l.stream_id, l.fetched_at
             FROM stream_links l
             JOIN streams s ON s.id = l.stream_id
             WHERE s.attention = 'active' AND l.kind = 'github_issue'",
        )?;
        let rows = statement.query_map([], |row| {
            let link_id: crate::ids::LinkId = row.get(0)?;
            let stream_id: StreamId = row.get(1)?;
            let fetched_at: Timestamp = row.get(2)?;
            let interval = if focused.contains(&stream_id) {
                schedule::WARM
            } else {
                schedule::ISSUE
            };
            let last = checked
                .get(&link_id)
                .copied()
                .unwrap_or(fetched_at)
                .max(fetched_at);
            Ok((now.as_millis() - last.as_millis() >= interval).then_some(link_id))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect()
    };
    if due_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare_cached(
        "SELECT id, stream_id, source_json
         FROM stream_links
         WHERE id IN (SELECT value FROM json_each(?1))",
    )?;
    let mut by_id: HashMap<crate::ids::LinkId, DueLinkedIssue> = HashMap::new();
    let rows = statement.query_map([serde_json::to_string(&due_ids)?], |row| {
        let link_id: crate::ids::LinkId = row.get(0)?;
        let stream_id: StreamId = row.get(1)?;
        let json: String = row.get(2)?;
        match db::parse_json(2, &json) {
            Ok(crate::domain::LinkedSource::GithubIssue { issue, snapshot }) => {
                Ok(Some((link_id, stream_id, issue, snapshot)))
            }
            Ok(crate::domain::LinkedSource::LinearIssue { .. }) | Err(_) => Ok(None),
        }
    })?;
    for row in rows {
        if let Some(item) = row? {
            let _previous = by_id.insert(item.0, item);
        }
    }
    Ok(due_ids
        .into_iter()
        .filter_map(|id| by_id.remove(&id))
        .collect())
}

/// Branches of streams that aren't done and have no pull request yet, where
/// one may appear. A later one from the same branch is found by the listing.
fn discoverable_branches(
    conn: &rusqlite::Connection,
) -> Result<Vec<(StreamId, RepoRef, String)>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT e.stream_id, p.github_owner, p.github_name, e.branch
         FROM environments e
         JOIN streams s ON s.id = e.stream_id
         JOIN repositories p ON p.id = e.repository_id
         WHERE s.attention != 'done' AND p.github_owner IS NOT NULL
           AND NOT EXISTS (
               SELECT 1 FROM pull_requests pr WHERE pr.stream_id = s.id AND pr.state != 'closed'
           )",
    )?;
    let rows = statement
        .query_map(params![], |row| {
            Ok((
                row.get::<_, StreamId>(0)?,
                RepoRef {
                    owner: row.get(1)?,
                    name: row.get(2)?,
                },
                row.get::<_, String>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// A pull request a stream's session opened: `gh pr create` printed its address.
struct OpenedBySession {
    stream_id: StreamId,
    repo: RepoRef,
    number: u32,
}

/// Pull requests that sessions said they opened, oldest first, for streams
/// that aren't done and have no pull request yet. Agents may open one from a
/// branch of their own, which branch discovery can't see. `active_since`
/// limits the search to sessions active since then.
fn opened_by_sessions(
    conn: &rusqlite::Connection,
    active_since: Option<Timestamp>,
) -> Result<Vec<OpenedBySession>, CoreError> {
    // CROSS JOIN keeps SQLite from scanning every transcript item: it walks
    // streams, their sessions, then each session's commands by type index.
    let mut statement = conn.prepare(
        "SELECT st.id, p.github_owner, p.github_name, json_extract(i.item_json, '$.output')
         FROM streams st
         CROSS JOIN sessions s
         CROSS JOIN session_items i
         JOIN repositories p ON p.id = st.repository_id
         WHERE s.stream_id = st.id AND i.session_id = s.id
           AND st.attention != 'done' AND p.github_owner IS NOT NULL
           AND NOT EXISTS (
               SELECT 1 FROM pull_requests pr WHERE pr.stream_id = st.id AND pr.state != 'closed'
           )
           AND (?1 IS NULL OR s.updated_at >= ?1 OR i.completed_at >= ?1)
           AND json_extract(i.item_json, '$.type') = 'command'
           AND json_extract(i.item_json, '$.command') LIKE '%pr create%'
         ORDER BY i.completed_at, i.seq",
    )?;
    let rows = statement.query_map(params![active_since], |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            RepoRef {
                owner: row.get(1)?,
                name: row.get(2)?,
            },
            row.get::<_, Option<String>>(3)?,
        ))
    })?;
    let mut opened = Vec::new();
    for row in rows {
        let (stream_id, repo, output) = row?;
        for number in pull_request_numbers(output.as_deref().unwrap_or_default(), &repo) {
            opened.push(OpenedBySession {
                stream_id,
                repo: repo.clone(),
                number,
            });
        }
    }
    Ok(opened)
}

/// Numbers of `repo`'s pull requests whose addresses appear in `text`.
fn pull_request_numbers(text: &str, repo: &RepoRef) -> Vec<u32> {
    let prefix = format!("{}/pull/", repo.key());
    text.split("github.com/")
        .skip(1)
        .filter_map(|rest| {
            let head = rest.get(..prefix.len())?;
            if !head.eq_ignore_ascii_case(&prefix) {
                return None;
            }
            let digits: String = rest
                .get(prefix.len()..)?
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        })
        .collect()
}

/// The stream in `repository_id` whose worktree is on `branch`, if any. A live
/// worktree wins over a retired one.
fn stream_on_branch(
    conn: &rusqlite::Connection,
    repository_id: RepositoryId,
    branch: &str,
) -> Result<Option<StreamId>, CoreError> {
    use rusqlite::OptionalExtension;
    Ok(conn
        .query_row(
            "SELECT stream_id FROM environments WHERE repository_id = ?1 AND branch = ?2
             ORDER BY state = 'active' DESC, created_at DESC LIMIT 1",
            params![repository_id, branch],
            |row| row.get(0),
        )
        .optional()?)
}

/// A stream title from a pull request's title, within the title limit.
fn pull_request_title(snapshot: &PullRequestSnapshot) -> String {
    let title: String = snapshot.title.chars().take(MAX_TITLE_CHARS).collect();
    validate_title(&title).unwrap_or_else(|_empty| format!("#{}", snapshot.number))
}

/// Whether `new` may take `own`'s place as its stream's pull request: only
/// when `own` was closed without merging, and not by another closed one (a
/// branch's closed pull requests would otherwise take turns).
fn replaces(own: &PullRequest, new: &PullRequestSnapshot) -> bool {
    own.snapshot.state == PullRequestState::Closed && new.state != PullRequestState::Closed
}

fn has_pull_request(stream: &Stream, own: &PullRequest) -> CoreError {
    CoreError::Conflict {
        message: format!(
            "This stream already has #{}; a stream has one pull request. Add a sub-stream for another.",
            own.snapshot.number
        ),
        stream_id: Some(stream.id),
        repository_id: stream.repository_id,
    }
}

fn already_attached(existing: &PullRequest) -> CoreError {
    CoreError::Conflict {
        message: format!(
            "#{} already belongs to another stream; a pull request belongs to exactly one stream.",
            existing.snapshot.number
        ),
        stream_id: Some(existing.stream_id),
        repository_id: None,
    }
}

/// The stream a tracked pull request gets: a Delivery stream, since its work
/// already ships.
fn tracked_stream(
    id: StreamId,
    repository_id: RepositoryId,
    title: String,
    device_id: crate::ids::DeviceId,
    now: Timestamp,
) -> Stream {
    Stream {
        id,
        repository_id: Some(repository_id),
        parent_id: None,
        title,
        intent: String::new(),
        origin: StreamOrigin::PullRequestSync,
        attention: Attention::Active,
        parent_relation: ParentRelation::Work,
        closure: None,
        snoozed_until: None,
        snoozed_at: None,
        snooze_scope: None,
        woken_at: None,
        note: None,
        work_type: None,
        kind: crate::domain::StreamKind::Delivery,
        pinned_at: None,
        device_id: Some(device_id),
        created_at: now,
        updated_at: now,
    }
}

/// A comment on the pull request, by GitHub node id, as text that can be edited.
fn editable_comment<'a>(snapshot: &PullRequestSnapshot, id: &'a str) -> Option<EditableText<'a>> {
    let item = snapshot
        .timeline
        .iter()
        .find(|item| item.id.as_deref() == Some(id))
        .and_then(|item| match item.kind {
            super::TimelineKind::Comment => Some(EditableText::Comment { id }),
            super::TimelineKind::Review => Some(EditableText::Review { id }),
            super::TimelineKind::Commit
            | super::TimelineKind::Merged
            | super::TimelineKind::RemovedFromMergeQueue
            | super::TimelineKind::Closed
            | super::TimelineKind::Reopened
            | super::TimelineKind::ReadyForReview
            | super::TimelineKind::ConvertedToDraft
            | super::TimelineKind::ReviewRequested
            | super::TimelineKind::Deployed
            | super::TimelineKind::Other => None,
        });
    item.or_else(|| {
        snapshot
            .review_threads
            .iter()
            .flat_map(|thread| &thread.thread_comments)
            .any(|comment| comment.id == id)
            .then_some(EditableText::ReviewComment { id })
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::tools::env::ToolPaths;

    fn measure_steps<T>(core: &Core, run: impl FnOnce() -> T) -> (T, u64) {
        let steps = Arc::new(AtomicU64::new(0));
        {
            let mut conn = core.lock().unwrap();
            let counter = Arc::clone(&steps);
            conn.progress_handler(
                1000,
                Some(move || {
                    let _previous = counter.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
        }
        let result = run();
        {
            let mut conn = core.lock().unwrap();
            conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        }
        (result, steps.load(Ordering::Relaxed))
    }

    fn open_memory_core() -> (tempfile::TempDir, Core) {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        (dir, core)
    }

    #[test]
    fn nest_stacks_skips_historical_pull_requests_and_avoids_n_plus_one() {
        let (_dir, core) = open_memory_core();
        {
            let conn = core.lock().unwrap();
            conn.execute_batch(
                r#"
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
                INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                SELECT printf('00000000-0000-7000-8000-%012d', i), 'Stream ' || i, '', 'user',
                       CASE WHEN i >= 1497 THEN 'active' ELSE 'done' END, i, i
                FROM n;
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
                INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                           snapshot_json, fetched_at, created_at)
                SELECT printf('00000000-0000-7000-c000-%012d', i),
                       printf('00000000-0000-7000-8000-%012d', i),
                       'acme', 'widgets', i,
                       CASE WHEN i IN (1498, 1499, 1500) THEN 'open'
                            WHEN i % 2 = 0 THEN 'merged' ELSE 'closed' END,
                       json_set('{"title":"PR","url":"","isDraft":false,"viewerIsAuthor":true,
                                  "reviewRequestedFromViewer":false,"approvedBy":[],"changesRequestedBy":[],
                                  "reviewRequestedFrom":[],"checks":{"state":"none","passed":0,"failed":0,
                                  "pending":0,"failing":[]},"mergeable":"unknown","mergeState":"",
                                  "autoMerge":false,"additions":0,"deletions":0,"changedFiles":0,"updatedAt":""}',
                                '$.number', i,
                                '$.state', CASE WHEN i IN (1498, 1499, 1500) THEN 'open'
                                                WHEN i % 2 = 0 THEN 'merged' ELSE 'closed' END,
                                '$.headBranch', 'branch-' || i,
                                '$.baseBranch', CASE WHEN i = 1499 THEN 'branch-1498' ELSE 'main' END,
                                '$.headSha', 'sha-' || i),
                       1000, i
                FROM n;
                UPDATE streams
                   SET parent_id = '00000000-0000-7000-8000-000000001496',
                       parent_relation = 'stack'
                 WHERE id = '00000000-0000-7000-8000-000000001500';
                "#,
            )
            .unwrap();
        }

        let mut report = SyncReport::default();
        let ((), steps) = measure_steps(&core, || core.nest_stacks(&mut report));
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(report.updated, 2);

        let conn = core.lock().unwrap();
        let stacked_parent: Option<String> = conn
            .query_row(
                "SELECT parent_id FROM streams WHERE id = '00000000-0000-7000-8000-000000001499'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            stacked_parent.as_deref(),
            Some("00000000-0000-7000-8000-000000001498")
        );
        let retargeted_parent: Option<String> = conn
            .query_row(
                "SELECT parent_id FROM streams WHERE id = '00000000-0000-7000-8000-000000001500'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(retargeted_parent, None);
        drop(conn);

        // Steady-state tick with no moves must stay tiny even with 1,500 historical PRs.
        let mut quiet = SyncReport::default();
        let ((), quiet_steps) = measure_steps(&core, || core.nest_stacks(&mut quiet));
        assert!(quiet.errors.is_empty(), "{quiet:?}");
        assert_eq!(quiet.updated, 0);
        assert!(
            steps < 40 && quiet_steps < 10,
            "nest_stacks took {steps}k (moving) / {quiet_steps}k (quiet) VM steps with 1,500 historical PRs"
        );
    }

    #[test]
    fn sync_linked_issues_skips_reading_source_json_when_not_due() {
        let (_dir, core) = open_memory_core();
        let now = core.now();
        {
            let conn = core.lock().unwrap();
            let big_body = "x".repeat(8_000);
            conn.execute_batch(&format!(
                r#"
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 300)
                INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                SELECT printf('00000000-0000-7000-8000-%012d', i), 'Stream ' || i, '', 'user',
                       'active', i, i
                FROM n;
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 300)
                INSERT INTO stream_links (id, stream_id, role, kind, external_id, url, source_json, fetched_at, created_at)
                SELECT printf('00000000-0000-7000-e000-%012d', i),
                       printf('00000000-0000-7000-8000-%012d', i),
                       'origin', 'github_issue', 'acme/widgets#' || i,
                       'https://github.com/acme/widgets/issues/' || i,
                       '{{"kind":"github_issue","issue":{{"repo":{{"owner":"acme","name":"widgets"}},"number":1}},"snapshot":{{"title":"Issue","body":"{big_body}","state":"open","url":"","labels":[],"updatedAt":"","fetchedAt":1,"comments":[]}}}}',
                       {}, i
                FROM n;
                "#,
                now.as_millis()
            ))
            .unwrap();
        }

        let mut report = SyncReport::default();
        let ((), steps) = measure_steps(&core, || core.sync_linked_issues(&mut report));
        assert!(report.errors.is_empty(), "{report:?}");
        assert!(
            steps < 10,
            "sync_linked_issues took {steps}k VM steps when 0 of 300 issues were due"
        );
    }

    #[test]
    fn sync_plan_scopes_pr_change_and_session_activity_queries() {
        let (_dir, core) = open_memory_core();
        let now = core.now();
        {
            let conn = core.lock().unwrap();
            conn.execute_batch(
                r#"
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
                INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                SELECT printf('00000000-0000-7000-8000-%012d', i), 'Stream ' || i, '', 'user',
                       CASE WHEN i = 1500 THEN 'active' ELSE 'done' END, i, i
                FROM n;
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                SELECT printf('00000000-0000-7000-d000-%012d', i),
                       printf('00000000-0000-7000-8000-%012d', i),
                       'standalone', '/nonexistent/' || i, '', '', '', 'active', i
                FROM n;
                INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                           snapshot_json, fetched_at, created_at)
                VALUES ('00000000-0000-7000-c000-000000001500',
                        '00000000-0000-7000-8000-000000001500',
                        'acme', 'widgets', 1500, 'open',
                        '{"number":1500,"state":"open","headBranch":"feat","baseBranch":"main","headSha":"sha",
                          "title":"PR","url":"","isDraft":false,"viewerIsAuthor":true,
                          "reviewRequestedFromViewer":false,"approvedBy":[],"changesRequestedBy":[],
                          "reviewRequestedFrom":[],"checks":{"state":"none","passed":0,"failed":0,
                          "pending":0,"failing":[]},"mergeable":"unknown","mergeState":"",
                          "autoMerge":false,"additions":0,"deletions":0,"changedFiles":0,"updatedAt":""}',
                        1000, 1500);
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
                INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
                SELECT printf('00000000-0000-7000-9000-%012d', i),
                       printf('00000000-0000-7000-8000-%012d', ((i - 1) % 1499) + 1),
                       'pull_request_changed',
                       printf('{"type":"pull_request_changed","pullRequestId":"00000000-0000-7000-c000-%012d","number":%d,"changes":[]}', ((i - 1) % 1499) + 1, i),
                       i, i
                FROM n;
                WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                INSERT INTO sessions (id, stream_id, environment_id, title, brief, provider, provider_thread_id, state, created_at, updated_at, ended_at)
                SELECT printf('00000000-0000-7000-b000-%012d', i),
                       printf('00000000-0000-7000-8000-%012d', i),
                       printf('00000000-0000-7000-d000-%012d', i),
                       'Session ' || i, '', 'codex', 'thread-' || i, 'idle', i, i, i
                FROM n;
                "#,
            )
            .unwrap();
        }

        let (plan, steps) = measure_steps(&core, || core.sync_plan(true, now).unwrap());
        assert_eq!(plan.pull_requests.len(), 1);
        assert!(
            steps < 10,
            "sync_plan took {steps}k VM steps with 2,000 historical PR events and 1,000 historical sessions"
        );
    }

    fn heavy_review_threads(
        number: u32,
        unresolved_marker_comment_id: Option<&str>,
    ) -> Vec<serde_json::Value> {
        (0..10)
            .map(|t| {
                let is_marked = t == 0 && unresolved_marker_comment_id.is_some();
                let body = unresolved_marker_comment_id
                    .filter(|_| is_marked)
                    .map_or_else(
                        || format!("Review thread {t} discussion. {}", "Details. ".repeat(15)),
                        |cid| {
                            format!(
                                "**Blocking:** Fix this.\n\n<!-- mergetray-review-comment:{cid} -->"
                            )
                        },
                    );
                serde_json::json!({
                    "id": format!("thread-{number}-{t}"),
                    "resolved": !is_marked,
                    "outdated": false,
                    "path": format!("src/mod_{t}.rs"),
                    "line": 10 + t,
                    "side": "new",
                    "author": "reviewer",
                    "body": body,
                    "createdAt": "2026-05-01T00:00:00Z",
                    "comments": 2,
                    "threadComments": [{
                        "id": format!("tc-{number}-{t}-1"),
                        "author": "alice",
                        "body": "Follow-up explanation. ".repeat(12),
                        "createdAt": "2026-05-01T00:05:00Z"
                    }],
                    "commentsComplete": true,
                    "diffHunk": "@@ -1,8 +1,8 @@\n-old line\n+new line\n".repeat(12)
                })
            })
            .collect()
    }

    fn heavy_open_pr_snapshot_json(
        number: u32,
        head_sha: &str,
        checks_state: &str,
        mergeable: &str,
        unresolved_marker_comment_id: Option<&str>,
    ) -> String {
        let threads = heavy_review_threads(number, unresolved_marker_comment_id);
        let timeline: Vec<serde_json::Value> = (0..25)
            .map(|i| {
                serde_json::json!({
                    "kind": "comment",
                    "id": format!("tl-{number}-{i}"),
                    "text": format!("Comment {i}"),
                    "occurredAt": "2026-05-01T00:00:00Z",
                    "actor": "alice",
                    "body": "Timeline entry text. ".repeat(15)
                })
            })
            .collect();
        let files: Vec<serde_json::Value> = (0..20)
            .map(|i| {
                serde_json::json!({
                    "path": format!("crates/core/src/module_{i}/handler.rs"),
                    "additions": 25,
                    "deletions": 10
                })
            })
            .collect();
        let runs: Vec<serde_json::Value> = (0..10)
            .map(|i| {
                serde_json::json!({
                    "name": format!("ci-check-{i}"),
                    "state": checks_state,
                    "url": format!("https://example.com/checks/{number}/{i}")
                })
            })
            .collect();
        serde_json::json!({
            "number": number,
            "title": format!("PR #{number}: feature work"),
            "body": "Pull request description paragraph.\n".repeat(120),
            "url": format!("https://github.com/acme/widgets/pull/{number}"),
            "state": "open",
            "isDraft": false,
            "headBranch": format!("branch-{number}"),
            "headSha": head_sha,
            "baseBranch": "main",
            "author": "alice",
            "viewerIsAuthor": true,
            "reviewRequestedFromViewer": false,
            "approvedBy": ["bob"],
            "changesRequestedBy": [],
            "reviewRequestedFrom": [],
            "unresolvedThreads": u32::from(unresolved_marker_comment_id.is_some()),
            "reviewThreads": threads,
            "reviewThreadsComplete": true,
            "checks": {
                "state": checks_state,
                "passed": 10,
                "failed": 0,
                "pending": u32::from(checks_state == "pending"),
                "failing": [],
                "runs": runs
            },
            "mergeable": mergeable,
            "mergeState": "clean",
            "autoMerge": false,
            "additions": 500,
            "deletions": 200,
            "changedFiles": 20,
            "files": files,
            "updatedAt": "2026-05-01T00:00:00Z",
            "timeline": timeline,
            "deployments": [{
                "environment": "preview",
                "state": "active",
                "url": format!("https://preview-{number}.example.com"),
                "sha": head_sha,
                "creator": "bot",
                "updatedAt": "2026-05-01T00:00:00Z"
            }],
            "avatars": {
                "alice": "https://example.com/alice.png",
                "bob": "https://example.com/bob.png"
            }
        })
        .to_string()
    }

    fn seed_posted_review_fixture(
        conn: &rusqlite::Connection,
        idx: u32,
        sid: &str,
        pid: &str,
        head: &str,
        posted_head: &str,
    ) {
        let env_id = format!("00000000-0000-7000-d000-{idx:012}");
        let sess_id = format!("00000000-0000-7000-b000-{idx:012}");
        let rev_id = format!("00000000-0000-7000-a000-{idx:012}");
        let evt_id = format!("00000000-0000-7000-9000-{idx:012}");
        let _r = conn
            .execute(
                "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                 VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', 1)",
                params![env_id, sid, format!("/nonexistent/{idx}")],
            )
            .unwrap();
        let _r = conn
            .execute(
                "INSERT INTO sessions (id, stream_id, environment_id, title, brief, provider, provider_thread_id, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'Review', '', 'codex', ?4, 'idle', 1, 1)",
                params![sess_id, sid, env_id, format!("t-{idx}")],
            )
            .unwrap();
        let _r = conn
            .execute(
                "INSERT INTO code_reviews (id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported, kind)
                 VALUES (?1, ?2, ?3, ?4, 'tree-1', 'completed', 10, 20, 1, 'review')",
                params![rev_id, sid, sess_id, head],
            )
            .unwrap();
        let payload = serde_json::json!({
            "type": "agent_review_posted",
            "pullRequestId": pid,
            "number": idx,
            "reviewId": rev_id,
            "headSha": posted_head,
            "approved": true,
            "inlineComments": 0,
            "resolvedThreads": 0,
            "commentIds": []
        })
        .to_string();
        let _r = conn
            .execute(
                "INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
                 VALUES (?1, ?2, 'agent_review_posted', ?3, 30, ?4)",
                params![evt_id, sid, payload, i64::from(idx)],
            )
            .unwrap();
        for c in 1..=15_u32 {
            let cid = format!("00000000-0000-7000-e{idx:03}-{c:012}");
            let rid = format!("00000000-0000-7000-f{idx:03}-{c:012}");
            let _r = conn
                .execute(
                    "INSERT INTO review_comments (id, stream_id, path, side, line, line_text, author_session_id, body, status, created_at, updated_at, severity, review_id)
                     VALUES (?1, ?2, 'src/lib.rs', 'new', ?3, 'code', ?4, 'Note', 'open', 10, 10, 'nit', ?5)",
                    params![cid, sid, c, sess_id, rev_id],
                )
                .unwrap();
            let _r = conn
                .execute(
                    "INSERT INTO review_comment_replies (id, comment_id, author_session_id, body, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'Reply', 11, 11)",
                    params![rid, cid, sess_id],
                )
                .unwrap();
        }
    }

    #[test]
    fn idle_sync_plan_and_post_agent_reviews_skip_full_open_pr_snapshots() {
        let (_dir, core) = open_memory_core();
        let now = Timestamp::from_millis(1_000_000);
        let open_count = 40_u32;
        let mut pr_ids = Vec::new();
        {
            let conn = core.lock().unwrap();
            conn.execute_batch("BEGIN").unwrap();
            for i in 1..=open_count {
                let sid = format!("00000000-0000-7000-8000-{i:012}");
                let pid = format!("00000000-0000-7000-c000-{i:012}");
                pr_ids.push(PullRequestId::parse(&pid).unwrap());
                let head = format!("sha-{i}");
                let checks = if i == 1 { "pending" } else { "passing" };
                let snap = heavy_open_pr_snapshot_json(i, &head, checks, "mergeable", None);
                let _r = conn
                    .execute(
                        "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                         VALUES (?1, ?2, '', 'user', 'active', ?3, ?3)",
                        params![sid, format!("Stream {i}"), i64::from(i)],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                         VALUES (?1, ?2, 'acme', 'widgets', ?3, 'open', ?4, ?5, ?6)",
                        params![pid, sid, i, snap, now.as_millis(), i64::from(i)],
                    )
                    .unwrap();
                if i <= 10 {
                    let posted_head = if i <= 8 {
                        head.clone()
                    } else {
                        format!("older-sha-{i}")
                    };
                    seed_posted_review_fixture(&conn, i, &sid, &pid, &head, &posted_head);
                }
            }
            conn.execute_batch("COMMIT").unwrap();
        }
        {
            let mut schedule = core.sync_schedule.lock().unwrap();
            let recent = Timestamp::from_millis(now.as_millis() - 5_000);
            for pid in &pr_ids {
                let _prev = schedule.pull_request_checked.insert(*pid, recent);
            }
        }

        let (plan, plan_steps) = measure_steps(&core, || core.sync_plan(true, now).unwrap());
        let mut report = SyncReport::default();
        let ((), review_steps) = measure_steps(&core, || core.post_agent_reviews(&mut report));
        assert!(plan.pull_requests.is_empty());
        assert!(report.errors.is_empty(), "{report:?}");
        assert_eq!(report.updated, 0);

        // A pending-check PR checked 20s ago IS picked up as due (and only that 1 PR).
        {
            let mut schedule = core.sync_schedule.lock().unwrap();
            let _prev = schedule
                .pull_request_checked
                .insert(pr_ids[0], Timestamp::from_millis(now.as_millis() - 20_000));
        }
        let due_plan = core.sync_plan(true, now).unwrap();
        assert_eq!(due_plan.pull_requests.len(), 1);
        assert_eq!(due_plan.pull_requests[0].id, pr_ids[0]);

        // Structural guard: idle `sync_plan(true, ..)` and `post_agent_reviews` must not
        // deserialize full `PullRequestSnapshot` blobs for open PRs that aren't due.
        let minimal_stream_id = "00000000-0000-7000-8000-000000009999";
        let minimal_pull_id = PullRequestId::parse("00000000-0000-7000-c000-000000009999").unwrap();
        {
            let conn = core.lock().unwrap();
            let _r = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, 'Minimal', '', 'user', 'active', 9999, 9999)",
                    [minimal_stream_id],
                )
                .unwrap();
            let _r = conn
                .execute(
                    "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                     VALUES (?1, ?2, 'acme', 'widgets', 9999, 'open', '{\"checks\":{\"state\":\"passing\"},\"mergeable\":\"mergeable\",\"headSha\":\"sha-9999\"}', ?3, 9999)",
                    params![minimal_pull_id, minimal_stream_id, now.as_millis()],
                )
                .unwrap();
        }
        {
            let mut schedule = core.sync_schedule.lock().unwrap();
            let recent = Timestamp::from_millis(now.as_millis() - 5_000);
            let _prev = schedule.pull_request_checked.insert(pr_ids[0], recent);
            let _prev = schedule
                .pull_request_checked
                .insert(minimal_pull_id, recent);
        }
        let idle_plan = core.sync_plan(true, now).unwrap();
        assert!(idle_plan.pull_requests.is_empty());
        let mut idle_report = SyncReport::default();
        core.post_agent_reviews(&mut idle_report);
        assert!(idle_report.errors.is_empty(), "{idle_report:?}");
        assert_eq!(idle_report.updated, 0);
        assert!(
            plan_steps <= 2 && review_steps <= 2,
            "idle 40-open-PR tick took plan={plan_steps}k + reviews={review_steps}k VM steps"
        );
    }

    fn seed_two_round_review(
        conn: &rusqlite::Connection,
        idx: u32,
        sid: StreamId,
        comment_id: &str,
        comment_status: &str,
        seq_base: i64,
    ) {
        let sess_id = format!("00000000-0000-7000-b000-{idx:012}");
        let pid = format!("00000000-0000-7000-c000-{idx:012}");
        let r1 = format!("00000000-0000-7000-a{idx:03}-000000000001");
        let r2 = format!("00000000-0000-7000-a{idx:03}-000000000002");
        let e1 = format!("00000000-0000-7000-9{idx:03}-000000000001");
        let e2 = format!("00000000-0000-7000-9{idx:03}-000000000002");
        let _r = conn
            .execute(
                "INSERT INTO code_reviews (id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported, kind)
                 VALUES (?1, ?3, ?4, 'head-1', 'tree-1', 'completed', 10, 15, 1, 'review'),
                        (?2, ?3, ?4, 'head-2', 'tree-2', 'completed', 20, 25, 1, 'review')",
                params![r1, r2, sid, sess_id],
            )
            .unwrap();
        let _r = conn
            .execute(
                "INSERT INTO review_comments (id, stream_id, path, side, line, line_text, author_session_id, body, status, created_at, updated_at, severity, review_id)
                 VALUES (?1, ?2, 'src/mod_0.rs', 'new', 10, 'code', ?3, 'Fix this.', ?4, 10, 20, 'blocking', ?5)",
                params![comment_id, sid, sess_id, comment_status, r1],
            )
            .unwrap();
        let first_payload = serde_json::json!({
            "type": "agent_review_posted", "pullRequestId": pid, "number": idx,
            "reviewId": r1, "headSha": "head-1", "approved": false,
            "inlineComments": 1, "resolvedThreads": 0, "commentIds": [comment_id]
        })
        .to_string();
        let second_payload = serde_json::json!({
            "type": "agent_review_posted", "pullRequestId": pid, "number": idx,
            "reviewId": r2, "headSha": "head-2", "approved": true,
            "inlineComments": 0, "resolvedThreads": 0, "commentIds": []
        })
        .to_string();
        let _r = conn
            .execute(
                "INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
                 VALUES (?1, ?3, 'agent_review_posted', ?4, 16, ?6),
                        (?2, ?3, 'agent_review_posted', ?5, 26, ?7)",
                params![e1, e2, sid, first_payload, second_payload, seq_base, seq_base + 1],
            )
            .unwrap();
    }

    #[test]
    fn post_agent_reviews_plans_only_unposted_or_closed_earlier_thread_retries() {
        let (_dir, core) = open_memory_core();
        let now = Timestamp::from_millis(1_000_000);
        let closed_comment_id = "00000000-0000-7000-e001-000000000001";
        let open_comment_id = "00000000-0000-7000-e002-000000000001";
        let stream_unposted = StreamId::parse("00000000-0000-7000-8000-000000000001").unwrap();
        let stream_retry = StreamId::parse("00000000-0000-7000-8000-000000000002").unwrap();
        let stream_still_open = StreamId::parse("00000000-0000-7000-8000-000000000003").unwrap();
        let stream_cleared = StreamId::parse("00000000-0000-7000-8000-000000000004").unwrap();
        let stream_repo_disabled = StreamId::parse("00000000-0000-7000-8000-000000000005").unwrap();
        let repo_enabled = "00000000-0000-7000-9000-000000000001";
        let repo_disabled = "00000000-0000-7000-9000-000000000002";
        {
            let conn = core.lock().unwrap();
            let _r = conn
                .execute(
                    "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at, post_agent_reviews_to_github)
                     VALUES (?1, 'acme', 'widgets', '/tmp/widgets', 'main', 1, 1),
                            (?2, 'acme', 'private', '/tmp/private', 'main', 2, 0)",
                    params![repo_enabled, repo_disabled],
                )
                .unwrap();
            for (i, (sid, marker, repo_id)) in [
                (stream_unposted, None, repo_enabled),
                (stream_retry, Some(closed_comment_id), repo_enabled),
                (stream_still_open, Some(open_comment_id), repo_enabled),
                (stream_cleared, None, repo_enabled),
                (stream_repo_disabled, None, repo_disabled),
            ]
            .into_iter()
            .enumerate()
            {
                let idx = u32::try_from(i + 1).unwrap();
                let pid = format!("00000000-0000-7000-c000-{idx:012}");
                let env_id = format!("00000000-0000-7000-d000-{idx:012}");
                let sess_id = format!("00000000-0000-7000-b000-{idx:012}");
                let snap =
                    heavy_open_pr_snapshot_json(idx, "head-2", "passing", "mergeable", marker);
                let _r = conn
                    .execute(
                        "INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
                         VALUES (?1, ?2, ?3, '', 'user', 'active', ?4, ?4)",
                        params![sid, repo_id, format!("S{idx}"), i64::from(idx)],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                         VALUES (?1, ?2, 'acme', 'widgets', ?3, 'open', ?4, ?5, ?6)",
                        params![pid, sid, idx, snap, now.as_millis(), i64::from(idx)],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                         VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', 1)",
                        params![env_id, sid, format!("/nonexistent/{idx}")],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO sessions (id, stream_id, environment_id, title, brief, provider, provider_thread_id, state, created_at, updated_at)
                         VALUES (?1, ?2, ?3, 'Review', '', 'codex', ?4, 'idle', 1, 1)",
                        params![sess_id, sid, env_id, format!("t-{idx}")],
                    )
                    .unwrap();
            }

            // Stream 1: unposted completed review.
            let _r = conn
                .execute(
                    "INSERT INTO code_reviews (id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported, kind)
                     VALUES ('00000000-0000-7000-a001-000000000001', ?1, '00000000-0000-7000-b000-000000000001', 'head-2', 'tree-2', 'completed', 10, 20, 1, 'review')",
                    [stream_unposted],
                )
                .unwrap();
            // Stream 2: earlier comment resolved locally, thread still unresolved on GitHub -> retry!
            seed_two_round_review(&conn, 2, stream_retry, closed_comment_id, "resolved", 1);
            // Stream 3: earlier comment still open locally -> skip!
            seed_two_round_review(&conn, 3, stream_still_open, open_comment_id, "open", 3);
            // Stream 4: completed review whose comments were cleared -> skip!
            let _r = conn
                .execute(
                    "INSERT INTO code_reviews (id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported, kind, comments_cleared_at)
                     VALUES ('00000000-0000-7000-a004-000000000001', ?1, '00000000-0000-7000-b000-000000000004', 'head-2', 'tree-2', 'completed', 10, 20, 1, 'review', 30)",
                    [stream_cleared],
                )
                .unwrap();
            // Stream 5: unposted completed review, but repository has posting turned off -> skip!
            let _r = conn
                .execute(
                    "INSERT INTO code_reviews (id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported, kind)
                     VALUES ('00000000-0000-7000-a005-000000000001', ?1, '00000000-0000-7000-b000-000000000005', 'head-2', 'tree-2', 'completed', 10, 20, 1, 'review')",
                    [stream_repo_disabled],
                )
                .unwrap();
        }

        let conn = core.lock().unwrap();
        let due = super::super::agent_review::due_agent_reviews(&conn).unwrap();
        let summary: Vec<(StreamId, bool)> = due
            .into_iter()
            .map(|(sid, unposted)| (sid, unposted.is_some()))
            .collect();
        assert_eq!(
            summary,
            vec![(stream_unposted, true), (stream_retry, false)]
        );
    }

    #[test]
    fn due_agent_reviews_defaults_missing_head_sha_to_empty_string() {
        let (_dir, core) = open_memory_core();
        let legacy_stream = StreamId::parse("00000000-0000-7000-8000-000000000011").unwrap();
        let normal_stream = StreamId::parse("00000000-0000-7000-8000-000000000012").unwrap();
        let repo_id = "00000000-0000-7000-9000-000000000010";
        {
            let conn = core.lock().unwrap();
            let _r = conn
                .execute(
                    "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at, post_agent_reviews_to_github)
                     VALUES (?1, 'acme', 'widgets', '/tmp/widgets', 'main', 1, 1)",
                    [repo_id],
                )
                .unwrap();
            for (idx, (sid, snap)) in [
                (
                    legacy_stream,
                    r#"{"checks":{"state":"passing"},"mergeable":"mergeable"}"#.to_owned(),
                ),
                (
                    normal_stream,
                    heavy_open_pr_snapshot_json(2, "head-2", "passing", "mergeable", None),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let n = u32::try_from(idx + 1).unwrap();
                let pid = format!("00000000-0000-7000-c000-{n:012}");
                let env_id = format!("00000000-0000-7000-d000-{n:012}");
                let sess_id = format!("00000000-0000-7000-b000-{n:012}");
                let rev_id = format!("00000000-0000-7000-a000-{n:012}");
                let _r = conn
                    .execute(
                        "INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
                         VALUES (?1, ?2, ?3, '', 'user', 'active', ?4, ?4)",
                        params![sid, repo_id, format!("S{n}"), i64::from(n)],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                         VALUES (?1, ?2, 'acme', 'widgets', ?3, 'open', ?4, 1000, ?5)",
                        params![pid, sid, n, snap, i64::from(n)],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                         VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', 1)",
                        params![env_id, sid, format!("/nonexistent/{n}")],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO sessions (id, stream_id, environment_id, title, brief, provider, provider_thread_id, state, created_at, updated_at)
                         VALUES (?1, ?2, ?3, 'Review', '', 'codex', ?4, 'idle', 1, 1)",
                        params![sess_id, sid, env_id, format!("t-{n}")],
                    )
                    .unwrap();
                let _r = conn
                    .execute(
                        "INSERT INTO code_reviews (id, stream_id, session_id, head, snapshot, status, created_at, finished_at, completion_reported, kind)
                         VALUES (?1, ?2, ?3, 'head-2', 'tree-2', 'completed', 10, 20, 1, 'review')",
                        params![rev_id, sid, sess_id],
                    )
                    .unwrap();
            }
        }

        let conn = core.lock().unwrap();
        let due = super::super::agent_review::due_agent_reviews(&conn).unwrap();
        let heads: Vec<(StreamId, String)> = due
            .into_iter()
            .map(|(sid, unposted)| (sid, unposted.unwrap().head_sha))
            .collect();
        assert_eq!(
            heads,
            vec![
                (legacy_stream, String::new()),
                (normal_stream, "head-2".to_owned()),
            ]
        );
    }
}
