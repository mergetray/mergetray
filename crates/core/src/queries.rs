//! Read-only views over core state. Queries never change state and are not logged.
//! Readiness facts combine current records, event-derived activity, query-time
//! attention, and fresh environment health checks.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::{ActionRecord, SourceInput};
use crate::db::{self, SESSION_WORKING_STATES, WORKFLOW_EXECUTING_STATUSES};
use crate::domain::{
    Attention, Environment, EnvironmentKind, IssueRef, LinkedSource, RepoRef, Repository, Stream,
    StreamLink, StreamOrigin, TerminalSession,
};
use crate::environments::{self, EnvironmentHealth};
use crate::error::CoreError;
use crate::events::Event;
use crate::ids::{DeviceId, RepositoryId, SessionId, StreamId};
use crate::pulls::PullRequest;
use crate::pulls::store as pull_store;
use crate::readiness::{self, Facts, Readiness, ReadinessCounts, SessionFact, StreamRef};
use crate::service::Core;
use crate::sessions::runtime::SessionRuntime;
use crate::sessions::store as session_store;
use crate::sessions::{Approval, Session, SessionItemRecord, SessionTurn};
use crate::sources::parse_reference;
use crate::time::Timestamp;
use crate::tools::env::ToolPaths;
use crate::tools::git::parse_github_remote;
use crate::tools::limits;

/// Whether a repository's registered clone is still usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RepositoryHealth {
    Ok,
    /// Nothing exists at the registered path; the clone was moved or deleted.
    CloneMissing,
    /// Something exists at the path, but it is no longer a git checkout.
    NotARepository,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepositoryView {
    pub repository: Repository,
    pub health: RepositoryHealth,
    /// Whether Codex's own user config (`config.toml`) already marks this
    /// repository path as trusted.
    pub codex_config_trusted: bool,
    /// The commands that serve its web pages in Design, in order.
    pub servers: Vec<crate::previews::RepositoryServer>,
}

/// A stream with the derived facts every list needs.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamSummary {
    /// The device that owns this stream (filled from the local device for older rows).
    pub device_id: DeviceId,
    /// The display name of the device that owns this stream.
    pub device_name: String,
    /// Exact unread sources owned by this stream, including ended sessions.
    pub unread_sources: Vec<crate::reading::ReadSource>,
    /// Independent own facts and distinct descendant signals beside legacy readiness.
    pub status: crate::status::StreamStatus,
    pub stream: Stream,
    /// Attention after applying snooze expiry at query time.
    pub effective_attention: Attention,
    /// Short reference to the origin source, such as `acme/widgets#12`.
    pub origin_reference: Option<String>,
    /// Who owns the attached PR, or how work without a PR started.
    pub source_label: String,
    pub last_activity_at: Timestamp,
    /// Sessions on this stream that are working right now.
    pub working_sessions: u32,
    /// Agent requests on this stream waiting for a person.
    pub pending_approvals: u32,
    /// What needs doing next, from this stream or its active descendants.
    pub readiness: Readiness,
    /// Active descendants that need you, are working, or are waiting.
    pub descendant_counts: ReadinessCounts,
    /// When the earliest timed snooze on one of its issue comments ends, so
    /// the interface can refresh then.
    pub comment_wakes_at: Option<Timestamp>,
}

/// Everything the stream overview shows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamDetail {
    pub stream_workflow: crate::stream_workflow::StreamWorkflowView,
    pub attached_workflow: crate::workflows::AttachedWorkflowView,
    pub read_sources: Vec<crate::reading::ReadSource>,
    pub summary: StreamSummary,
    pub repository: Option<RepositoryView>,
    /// From the root down to the direct parent.
    pub ancestors: Vec<StreamSummary>,
    /// Every stream under this one, depth first, in any attention state, each
    /// with its pull request: where a parent sees its whole effort.
    pub descendants: Vec<DescendantStream>,
    pub links: Vec<StreamLink>,
    /// The context doc's revision and agents' edits waiting for a person.
    pub context: crate::context::ContextState,
    /// Comments on the context doc, by thread, oldest first.
    pub context_threads: Vec<crate::context_comments::ContextThread>,
    /// Whether this stream has stored context images or uploaded files on disk.
    pub has_stored_files: bool,
    /// What the person has done about comments on the linked issues.
    pub comment_states: Vec<crate::domain::CommentState>,
    /// Newest first.
    pub actions: Vec<ActionRecord>,
    /// Newest first.
    pub events: Vec<Event>,
    pub environment: Option<EnvironmentView>,
    /// Most recent first, running or ended.
    pub terminals: Vec<TerminalSummary>,
    /// Most recent first.
    pub sessions: Vec<SessionSummary>,
    /// Oldest first.
    /// A stream has at most one pull request; more work means sub-streams.
    pub pull_request: Option<PullRequest>,
    /// Latest Prepare PR agent session and its drafted title/description, if any.
    pub pull_request_preparation: Option<crate::pulls::PullRequestPreparation>,
    /// The attached PR needs you, independently of sessions and descendant readiness.
    pub pull_request_needs_you: bool,
    /// The pull request's open threads for agent comments already closed
    /// here. GitHub resolves them when the re-review of the fixes is posted.
    pub fixed_review_threads: u32,
    /// Manual local review, built by the same core path as suggested tasks.
    pub review_actions: Vec<readiness::CallToAction>,
    pub local_comment_actions: Vec<readiness::CallToAction>,
    pub local_review_actions: Vec<readiness::CallToAction>,
    /// Manual updates of an open pull request from its base branch.
    pub branch_update_actions: Vec<readiness::CallToAction>,
}

/// A stream under another, with its pull request.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DescendantStream {
    pub summary: StreamSummary,
    /// 1 for a child, 2 for a grandchild, and so on.
    pub depth: u32,
    pub pull_request: Option<PullRequest>,
}

/// A session with what the overview needs to explain it without opening it.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionSummary {
    pub session: Session,
    /// The latest thing the agent said, usually the last turn's answer.
    pub last_message: Option<String>,
    pub changed_files: Vec<String>,
    pub commands_run: u32,
    pub turns: u32,
    pub pending_approvals: u32,
    /// A person marked the latest finished turn as reviewed.
    pub reviewed: bool,
    /// Plan's session: it writes the plan, so its work isn't a build. Missing
    /// from a device running an earlier version.
    #[serde(default)]
    pub planning: bool,
}

/// Everything the session view shows.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionDetail {
    pub refill_resume_at: Option<Timestamp>,
    /// What the session waits for while idle, or why MergeTray stopped waking
    /// it. Missing from a device running an earlier version.
    #[serde(default)]
    pub event_watch: Option<crate::sessions::EventWatch>,
    pub read_sources: Vec<crate::reading::ReadSource>,
    pub unread_sources: Vec<crate::reading::ReadSource>,
    pub summary: SessionSummary,
    /// For an agent that runs in a terminal: the latest terminal it ran in.
    pub terminal: Option<TerminalSummary>,
    pub items: Vec<SessionItemRecord>,
    pub turns: Vec<SessionTurn>,
    pub approvals: Vec<Approval>,
    pub queued_messages: Vec<crate::sessions::QueuedMessage>,
    pub task_result: Option<crate::sessions::TaskResult>,
    /// Harness-provided follow-up suggestion for the latest completed turn, when available.
    pub suggestion: Option<crate::sessions::SessionSuggestion>,
    /// Whether the session's next turn can run commands, and if not, why.
    pub commands: crate::sessions::policy::SessionCommands,
}

/// An environment with a quick health check (no subprocesses).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EnvironmentView {
    pub environment: Environment,
    pub health: EnvironmentHealth,
}

/// A terminal session and the last lines it showed.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TerminalSummary {
    pub session: TerminalSession,
    pub running: bool,
    /// Readable last lines (ANSI removed), oldest first.
    pub tail: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunningTerminal {
    pub terminal: TerminalSession,
    pub stream_title: String,
}

/// A thorough look at an environment, using git. Slower than [`EnvironmentView`].
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EnvironmentInspection {
    pub environment: Environment,
    pub health: EnvironmentHealth,
    /// The branch actually checked out, when it differs from the recorded one.
    pub unexpected_branch: Option<String>,
    /// Changed paths, including untracked files. `None` when not inspectable.
    pub changed_paths: Option<u32>,
    pub commits_ahead_of_base: Option<u32>,
    /// Commits on the branch that are on no remote.
    pub unpushed_commits: Option<u32>,
    pub running_terminals: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DefaultBranchSource {
    /// Read locally from `refs/remotes/origin/HEAD`.
    OriginHead,
    /// Asked GitHub, because the clone does not record `origin/HEAD`.
    Github,
    /// The checked-out local branch, including an unborn branch.
    LocalHead,
}

/// What registering a folder as a repository would record.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RepositoryInspection {
    /// The repository root, which may differ from the folder chosen.
    pub path: String,
    pub repo: Option<RepoRef>,
    /// Whether the clone has an `origin` remote configured (even if not on `github.com`).
    pub has_origin_remote: bool,
    pub default_branch: String,
    pub default_branch_source: DefaultBranchSource,
    pub existing_repository_id: Option<RepositoryId>,
}

/// The result of resolving a pasted source reference.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SourceResolution {
    /// What to pass to `create_stream` or `link_source` for this source.
    pub input: SourceInput,
    /// Facts fetched from the source, ready to populate the creation form.
    pub source: LinkedSource,
    /// The registered repository for a GitHub issue's repository. Linear issues
    /// have no repository, so they never match one.
    pub matched_repository_id: Option<RepositoryId>,
    /// Streams that already link this source. Informational: a source may
    /// belong to several streams.
    pub linked_streams: Vec<StreamSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Diagnostics {
    pub tools: ToolPaths,
    pub database_path: Option<String>,
    pub build: BuildInfo,
    pub tool_activity: Vec<crate::tools::process::ToolActivity>,
    /// The most files each process may have open. Tools inherit MergeTray's.
    pub open_file_limit: Option<u32>,
    /// Files, pipes, and sockets MergeTray has open.
    pub open_files: Option<u32>,
    /// The Codex App Server, while it runs.
    pub codex: Option<CodexProcess>,
}

/// The one Codex process every Codex session shares.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodexProcess {
    pub pid: u32,
    /// Files, pipes, and sockets it has open. At the limit, every command
    /// it runs fails with "Too many open files".
    pub open_files: Option<u32>,
    /// Threads MergeTray keeps loaded in it: those with a turn under way.
    /// Codex unloads the others about a minute after their turn ends.
    pub threads_loaded: u32,
}

crate::domain::text_enum!(
    /// Which kind of app build is running.
    BuildKind {
        /// `pnpm dev`: rebuilds on every change, with its own data.
        Dev => "dev",
        /// A bundled app, such as the one `pnpm install:app` installs.
        Release => "release",
    }
);

/// What build of the app is running, as the app was compiled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BuildInfo {
    pub kind: BuildKind,
    /// The commit it was built from, when the build recorded it (for example
    /// `e5324c6`, with a note if there were uncommitted changes).
    pub commit: Option<String>,
}

const ACTIVITY_LIMIT: u32 = 200;
const RECENT_TERMINALS: u32 = 5;
const TAIL_LINES: usize = 12;
const RECENT_SESSIONS: u32 = 20;

impl Core {
    pub fn list_repositories(&self) -> Result<Vec<RepositoryView>, CoreError> {
        let (repositories, mut servers) = {
            let conn = self.lock()?;
            (
                db::all_repositories(&conn)?,
                crate::previews::all_repository_servers(&conn)?,
            )
        };
        Ok(repositories
            .into_iter()
            .map(|repository| {
                let servers = servers.remove(&repository.id).unwrap_or_default();
                RepositoryView {
                    servers,
                    ..repository_view(repository, self.deps.codex_home.as_deref())
                }
            })
            .collect())
    }

    /// Every attached pull request, including closed PRs and inactive streams.
    pub fn list_pull_requests(&self) -> Result<Vec<PullRequest>, CoreError> {
        pull_store::all(&*self.lock()?)
    }

    /// Every stream's summary, with the local facts its page last saw, so
    /// the sidebar and the header agree. Runs no git.
    pub fn list_streams(&self) -> Result<Vec<StreamSummary>, CoreError> {
        let observations = self.cached_git_observations();
        let pushes = self.recorded_pushes()?;
        let conn = self.lock()?;
        let now = self.now();
        let (local_changes, probed_heads) =
            cached_local_changes(&conn, observations, &pushes, now)?;
        Ok(summaries_with_pulls(
            &conn,
            now,
            None,
            &crate::snooze::load(&conn, now)?,
            local_changes,
            &probed_heads,
            Some(self.sessions.as_ref()),
        )?
        .0)
    }

    /// Returns the hidden singleton Oracle system stream detail, if created.
    pub fn oracle_stream(&self) -> Result<Option<StreamDetail>, CoreError> {
        let oracle = {
            let conn = self.lock()?;
            db::load_oracle_stream(&conn)?
        };
        oracle
            .map(|stream| self.stream_detail(stream.id))
            .transpose()
    }

    /// Streams with an active agent session or executing workflow run.
    pub fn working_stream_count(&self) -> Result<usize, CoreError> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM (
                     SELECT stream_id FROM sessions
                     WHERE ended_at IS NULL AND state IN {SESSION_WORKING_STATES}
                     UNION
                     SELECT stream_id FROM stream_runs
                     WHERE active = 1 AND json_extract(run_json, '$.state') = 'running'
                     UNION
                     SELECT stream_id FROM workflow_runs
                     WHERE status IN {WORKFLOW_EXECUTING_STATUSES} AND stream_id IS NOT NULL
                 )"
            ),
            [],
            |row| row.get(0),
        )?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Shell terminals still running, with the stream needed to find them.
    pub fn running_terminals(&self) -> Result<Vec<RunningTerminal>, CoreError> {
        let conn = self.lock()?;
        let columns = db::TERMINAL_COLUMNS
            .split(", ")
            .map(|column| format!("terminals.{column}"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut statement = conn.prepare(&format!(
            "SELECT {columns}, streams.title AS stream_title FROM terminals JOIN streams ON streams.id = terminals.stream_id
             WHERE terminals.ended_at IS NULL AND terminals.session_id IS NULL
             ORDER BY terminals.started_at DESC, terminals.id DESC"
        ))?;
        Ok(statement
            .query_map([], |row| {
                Ok(RunningTerminal {
                    terminal: db::terminal_from_row(row)?,
                    stream_title: row.get("stream_title")?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// What the stream page checks outside the database lock: the viewed
    /// stream's local changes (raw for the Workflow, withheld from readiness
    /// while a session works) and its latest session activity.
    fn detail_observations(&self, id: StreamId) -> Result<DetailObservations, CoreError> {
        let (workflow, readiness, environment, head, head_tree, dirty_tree) =
            match self.local_change_probe(id, false) {
                Ok(probe) => {
                    let readiness = (!probe.active_session)
                        .then_some(probe.facts)
                        .flatten()
                        .map(Ok);
                    (
                        probe.facts,
                        readiness,
                        probe.environment,
                        probe.head,
                        probe.head_tree,
                        probe.dirty_tree,
                    )
                }
                Err(error) => (None, Some(Err(error.to_string())), None, None, None, None),
            };
        let (session_activity, session_activity_error) = self.workflow_session_activity(
            id,
            readiness
                .as_ref()
                .and_then(|facts| facts.as_ref().ok())
                .copied(),
            environment.as_ref(),
            head.as_deref(),
            dirty_tree.as_deref(),
        )?;
        Ok(DetailObservations {
            workflow,
            readiness,
            session_activity,
            session_activity_error,
            environment,
            head,
            head_tree,
        })
    }

    /// Projects the viewed stream's latest cached git observation against live
    /// database state without spawning any git subprocesses.
    fn cached_detail_observations(&self, id: StreamId) -> Result<DetailObservations, CoreError> {
        use crate::stream_code::ProbedOutcome;
        let inputs = self.probe_inputs(id)?;
        let current_env = db::environment_for_stream(&*self.lock()?, id)?;
        let (workflow, readiness, environment, head, head_tree, dirty_tree) = if inputs.merged {
            (None, None, None, None, None, None)
        } else if let Some(cached) = self
            .cached_git_observation(id)
            .filter(|cached| cached.environment == current_env)
        {
            let active_session = match &current_env {
                Some(env) => self.active_session_for_environment(env, None)?.is_some(),
                None => false,
            };
            match cached.outcome {
                ProbedOutcome::Empty => (None, None, None, None, None, None),
                ProbedOutcome::Error(error) => (None, Some(Err(error)), None, None, None, None),
                ProbedOutcome::BrokenBranch(error) => {
                    if active_session {
                        (None, None, current_env, None, None, None)
                    } else {
                        (None, Some(Err(error)), None, None, None, None)
                    }
                }
                ProbedOutcome::Facts(probed) => {
                    let facts = cached_local_fact(
                        &probed,
                        &inputs,
                        current_env.as_ref(),
                        (
                            self.waiting_for_github(id, &inputs)?,
                            self.waiting_for_checks(id, &inputs)?,
                        ),
                    );
                    let readiness = (!active_session).then_some(Ok(facts));
                    (
                        Some(facts),
                        readiness,
                        current_env,
                        probed.head,
                        probed.head_tree,
                        probed.dirty_tree,
                    )
                }
            }
        } else {
            (None, None, None, None, None, None)
        };
        let (session_activity, session_activity_error) = self.workflow_session_activity_cached(
            id,
            readiness
                .as_ref()
                .and_then(|facts| facts.as_ref().ok())
                .copied(),
            head.as_deref(),
            dirty_tree.as_deref(),
        )?;
        Ok(DetailObservations {
            workflow,
            readiness,
            session_activity,
            session_activity_error,
            environment,
            head,
            head_tree,
        })
    }

    pub fn stream_detail(&self, id: StreamId) -> Result<StreamDetail, CoreError> {
        // Check only the viewed stream, outside the database lock. List refreshes
        // remain subprocess-free and never infer a current review from old output.
        let mut observed = self.detail_observations(id)?;
        let checkout = observed.environment.take();
        let head = observed.head.clone();
        let mut detail = self.load_stream_detail(id, observed)?;
        if let Some(run) = &mut detail.attached_workflow.run {
            self.describe_check_wait_with_head(run, checkout.as_ref(), head.as_deref(), true);
        }
        Ok(detail)
    }

    /// Reads stream detail without spawning git subprocesses, projecting the
    /// latest git facts cached by `inspect_environment_and_probe` against live
    /// database state.
    pub fn stream_detail_cached(&self, id: StreamId) -> Result<StreamDetail, CoreError> {
        let mut observed = self.cached_detail_observations(id)?;
        let checkout = observed.environment.take();
        let head = observed.head.clone();
        let mut detail = self.load_stream_detail(id, observed)?;
        if let Some(run) = &mut detail.attached_workflow.run {
            self.describe_check_wait_with_head(run, checkout.as_ref(), head.as_deref(), false);
        }
        Ok(detail)
    }

    fn tree_summaries_for(
        &self,
        conn: &Connection,
        id: StreamId,
        local_changes: Option<Result<readiness::LocalChangesFact, String>>,
        probed_head: Option<(String, String)>,
    ) -> Result<TreeSummariesWithPulls, CoreError> {
        tree_summaries_with_code_and_pulls(
            conn,
            self.now(),
            id,
            local_changes,
            probed_head,
            Some(self.sessions.as_ref()),
        )
    }

    fn load_stream_detail(
        &self,
        id: StreamId,
        observed: DetailObservations,
    ) -> Result<StreamDetail, CoreError> {
        let conn = self.lock()?;
        let probed_head = observed.head.zip(observed.head_tree);
        let (summaries, mut pull_requests, fixed_review_threads_by_stream) =
            self.tree_summaries_for(&conn, id, observed.readiness, probed_head)?;
        let by_id: HashMap<StreamId, &StreamSummary> = summaries
            .iter()
            .map(|summary| (summary.stream.id, summary))
            .collect();
        let summary = (*by_id
            .get(&id)
            .ok_or_else(|| CoreError::not_found("Stream", &id))?)
        .clone();

        let ancestors = ancestors_of(&by_id, &summary);

        let descendants = descendants_of(&summaries, &pull_requests, id);

        let repository = summary
            .stream
            .repository_id
            .map(|repository_id| {
                load_repository_view(&conn, repository_id, self.deps.codex_home.as_deref())
            })
            .transpose()?
            .flatten();

        let links = db::links_for_stream(&conn, id)?;
        let actions = stream_actions(&conn, id)?;
        let events = stream_events(&conn, id)?;

        let sessions = session_store::sessions_for_stream(&conn, id, RECENT_SESSIONS)?
            .into_iter()
            .map(|session| summarize_session(&conn, session))
            .collect::<Result<Vec<_>, _>>()?;

        let pull_request = pull_requests
            .remove(&id)
            .and_then(|mut pulls| pulls.drain(..).next());
        let fixed_review_threads = fixed_review_threads_by_stream
            .get(&id)
            .map_or(0, |fixed| fixed.closed);
        let latest_run = crate::workflows::attached::latest(&conn, id)?;
        let active_run = latest_run.as_ref().filter(|run| run.is_active());
        let (local_comment_actions, local_review_actions, review_actions, branch_update_actions) =
            stream_rule_actions(&conn, &summary, pull_request.as_ref(), active_run)?;
        let environment = environment_view(&conn, id, repository.as_ref())?;
        let mut stream_workflow = crate::stream_workflow::view(
            &conn,
            &workflow_input(
                &summary,
                pull_request.as_ref(),
                environment.as_ref(),
                observed.workflow,
                &sessions,
            ),
        )?;
        stream_workflow.session_activity = observed.session_activity;
        stream_workflow.session_activity_error = observed.session_activity_error;
        let attached_workflow = crate::workflows::attached_view(
            &conn,
            &summary,
            pull_request.as_ref(),
            &sessions,
            observed.session_activity,
            latest_run,
            issue_work(&summaries, id),
        )?;
        Ok(StreamDetail {
            stream_workflow,
            attached_workflow,
            read_sources: crate::reading::sources(&conn, id, false)?,
            summary,
            environment,
            repository,
            ancestors,
            descendants,
            comment_states: db::comment_states_for_stream(&conn, id)?,
            context: crate::context::state(&conn, id)?,
            context_threads: crate::context_comments::threads(&conn, id)?,
            has_stored_files: self.stream_has_stored_files(id),
            pull_request_preparation: crate::pulls::pull_request_preparation(
                &conn, &sessions, &links,
            )?,
            links,
            actions,
            events,
            terminals: self.terminal_summaries(&conn, id)?,
            sessions,
            pull_request_needs_you: pull_request
                .as_ref()
                .is_some_and(|pr| readiness::pull_request_needs_you(&pr.snapshot)),
            fixed_review_threads,
            branch_update_actions,
            local_review_actions,
            local_comment_actions,
            review_actions,
            pull_request,
        })
    }

    /// The most recent actions across the app, newest first.
    pub fn action_log(&self, limit: u32) -> Result<Vec<ActionRecord>, CoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(&format!(
            "SELECT {} FROM actions ORDER BY started_at DESC, id DESC LIMIT ?1",
            db::ACTION_COLUMNS
        ))?;
        Ok(statement
            .query_map(params![limit.min(1000)], db::action_from_row)?
            .collect::<Result<Vec<_>, _>>()?)
    }

    /// Describes what registering `path` as a repository would record, without registering it.
    pub fn inspect_repository(&self, path: &str) -> Result<RepositoryInspection, CoreError> {
        let chosen = expand_home(path);
        if !chosen.is_absolute() {
            return Err(CoreError::invalid("Choose a folder by its full path."));
        }
        if !chosen.is_dir() {
            return Err(CoreError::invalid(format!(
                "There is no folder at {}.",
                chosen.display()
            )));
        }
        let git = self.git()?;
        let root = git.toplevel(&chosen)?;
        if git.is_bare(&root)? {
            return Err(CoreError::invalid(
                "Bare repositories can't be added yet. Choose a regular checkout.",
            ));
        }
        if git.is_linked_worktree(&root)? {
            return Err(CoreError::invalid(
                "This folder is a linked git worktree. Choose the main repository folder instead.",
            ));
        }
        let root_text = root
            .to_str()
            .ok_or_else(|| CoreError::invalid("The repository path must be valid UTF-8."))?
            .to_owned();
        let origin = git.origin_url(&root)?;
        let has_origin_remote = origin.is_some();
        let repo = origin.as_deref().and_then(parse_github_remote);
        let origin_head = if has_origin_remote {
            git.origin_head_branch(&root)?
        } else {
            None
        };
        let (default_branch, default_branch_source) = match (origin_head, &repo) {
            (Some(branch), _) => (branch, DefaultBranchSource::OriginHead),
            (None, Some(repo)) => (
                self.deps.github.default_branch(repo)?,
                DefaultBranchSource::Github,
            ),
            (None, None) => {
                let branch = git.current_branch(&root)?.ok_or_else(|| {
                    CoreError::invalid(
                        "Choose a repository with a checked-out branch, rather than a detached HEAD.",
                    )
                })?;
                (branch, DefaultBranchSource::LocalHead)
            }
        };
        let existing_repository_id = {
            let conn = self.lock()?;
            repo.as_ref()
                .map(|repo| db::find_repository_by_repo(&conn, repo))
                .transpose()?
                .flatten()
                .or(db::find_repository_by_path(&conn, &root_text)?)
                .map(|repository| repository.id)
        };
        Ok(RepositoryInspection {
            path: root_text,
            repo,
            has_origin_remote,
            default_branch,
            default_branch_source,
            existing_repository_id,
        })
    }

    /// Parses an issue reference without contacting GitHub.
    pub(crate) fn parse_source_reference(
        &self,
        input: &str,
        context_repository: Option<RepositoryId>,
    ) -> Result<IssueRef, CoreError> {
        let (has_repository, default_repo) = match context_repository {
            Some(repository_id) => (
                true,
                db::require_repository(&*self.lock()?, repository_id)?.repo,
            ),
            None => (false, None),
        };
        match parse_reference(input, default_repo.as_ref()) {
            // The stream has a repository; it just isn't on GitHub.
            Err(crate::tools::github::SourceError::NeedsRepository) if has_repository => {
                Err(crate::tools::github::SourceError::NoGithubRemote.into())
            }
            parsed => Ok(parsed?),
        }
    }

    /// Resolves a pasted reference into source facts, without creating anything.
    ///
    /// `context_repository` supplies the repository for shorthand like `#12`.
    pub fn resolve_source(
        &self,
        input: &str,
        context_repository: Option<RepositoryId>,
    ) -> Result<SourceResolution, CoreError> {
        let issue = self.parse_source_reference(input, context_repository)?;
        let snapshot = self.deps.github.fetch_issue(&issue, self.now())?;
        let input = SourceInput::GithubIssue {
            issue: issue.clone(),
        };
        let source = LinkedSource::GithubIssue {
            issue: issue.clone(),
            snapshot,
        };

        let conn = self.lock()?;
        let linked_ids = db::streams_linked_to(&conn, source.kind(), &source.external_id())?;
        let now = self.now();
        let linked_streams = summaries_with_pulls(
            &conn,
            now,
            None,
            &crate::snooze::load(&conn, now)?,
            HashMap::new(),
            &HashMap::new(),
            Some(self.sessions.as_ref()),
        )?
        .0
        .into_iter()
        .filter(|summary| linked_ids.contains(&summary.stream.id))
        .collect();
        let matched_repository_id =
            db::find_repository_by_repo(&conn, &issue.repo)?.map(|repository| repository.id);
        Ok(SourceResolution {
            input,
            source,
            matched_repository_id,
            linked_streams,
        })
    }

    /// Inspects a stream's environment with git: health, changes, and commits.
    /// Returns `None` when the stream has no environment.
    pub fn inspect_environment(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<EnvironmentInspection>, CoreError> {
        Ok(self.inspect_environment_and_probe(stream_id)?.0)
    }

    /// Inspects a stream's environment with git and updates the cached local
    /// git observations for `stream_detail_cached` in the same pass. Returns
    /// `(inspection, git_changed)`.
    pub fn inspect_environment_and_probe(
        &self,
        stream_id: StreamId,
    ) -> Result<(Option<EnvironmentInspection>, bool), CoreError> {
        let (environment, repository) = {
            let conn = self.lock()?;
            let Some(environment) = db::environment_for_stream(&conn, stream_id)? else {
                drop(conn);
                let changed = self.update_git_observation_from_inspection(
                    stream_id, None, None, None, None, None,
                )?;
                return Ok((None, changed));
            };
            let repository = environment
                .repository_id
                .map(|id| db::load_repository(&conn, id))
                .transpose()?
                .flatten();
            (environment, repository)
        };
        let running_terminals =
            u32::try_from(self.terminals.running_for_stream(stream_id)?.len()).unwrap_or(u32::MAX);
        let health = environments::quick_health(&environment, repository.as_ref());
        let mut inspection = EnvironmentInspection {
            environment,
            health,
            unexpected_branch: None,
            changed_paths: None,
            commits_ahead_of_base: None,
            unpushed_commits: None,
            running_terminals,
        };
        let standalone = inspection.environment.kind == EnvironmentKind::Standalone;
        let Some(repository) = (!standalone).then_some(repository).flatten() else {
            let health = (!standalone).then_some(&inspection.health);
            let changed = self.update_git_observation_from_inspection(
                stream_id,
                Some(&inspection.environment),
                None,
                health,
                None,
                None,
            )?;
            return Ok((Some(inspection), changed));
        };
        let git = self.git()?;
        inspection.health = environments::inspect_health(
            &git,
            &self.deps.worktrees_root,
            &inspection.environment,
            &repository,
        );
        if matches!(inspection.health, EnvironmentHealth::Unrecognized { .. }) {
            let changed = self.update_git_observation_from_inspection(
                stream_id,
                Some(&inspection.environment),
                Some(&repository),
                Some(&inspection.health),
                None,
                None,
            )?;
            return Ok((Some(inspection), changed));
        }
        let mut current_branch = None;
        if inspection.health == EnvironmentHealth::Ready {
            let path = Path::new(&inspection.environment.path);
            let current = git.current_branch(path)?;
            if current.as_deref() != Some(inspection.environment.branch.as_str()) {
                inspection.unexpected_branch = Some(
                    current
                        .clone()
                        .unwrap_or_else(|| "detached HEAD".to_owned()),
                );
            }
            current_branch = current;
            inspection.changed_paths = Some(git.changed_paths(path)?);
        }
        // Commit counts come from the branch itself, so they work while retired too.
        let clone = Path::new(&repository.clone_path);
        if clone.exists() && git.branch_exists(clone, &inspection.environment.branch)? {
            let base_commit =
                crate::tools::git::check_ref_arg(&inspection.environment.base_commit, "commit")?;
            let branch_name = crate::tools::git::check_branch_arg(&inspection.environment.branch)?;
            let branch = format!("refs/heads/{branch_name}");
            let range = format!("{base_commit}..{branch}");
            inspection.commits_ahead_of_base =
                Some(git.count_commits(clone, &["--end-of-options", &range, "--"])?);
            // With no remote branches there's nowhere it could have been pushed.
            inspection.unpushed_commits = if git.has_remote_refs(clone)? {
                Some(git.count_commits(clone, &[&branch, "--not", "--remotes", "--"])?)
            } else {
                None
            };
        }
        let changed = self.update_git_observation_from_inspection(
            stream_id,
            Some(&inspection.environment),
            Some(&repository),
            Some(&inspection.health),
            current_branch.as_deref(),
            inspection.changed_paths,
        )?;
        if changed {
            self.runner_signal.notify();
        }
        Ok((Some(inspection), changed))
    }

    fn terminal_summaries(
        &self,
        conn: &Connection,
        stream_id: StreamId,
    ) -> Result<Vec<TerminalSummary>, CoreError> {
        db::recent_terminals(conn, stream_id, RECENT_TERMINALS)?
            .into_iter()
            .map(|session| self.terminal_summary(conn, session))
            .collect()
    }

    fn terminal_summary(
        &self,
        conn: &Connection,
        session: TerminalSession,
    ) -> Result<TerminalSummary, CoreError> {
        let live = self.terminals.scrollback(session.id)?;
        let running = live.is_some();
        let scrollback = match live {
            Some(bytes) => bytes,
            None => db::terminal_scrollback(conn, session.id)?,
        };
        Ok(TerminalSummary {
            tail: environments::readable_tail(&scrollback, TAIL_LINES),
            running,
            session,
        })
    }

    /// Read a tool result or a screenshot from the session's working folder.
    /// Symlinks are never followed. Images outside the working folder are read
    /// only for ordinary sessions when explicitly linked in a user message.
    pub fn session_image(&self, session_id: SessionId, path: &str) -> Result<String, CoreError> {
        let conn = self.lock()?;
        if path.starts_with("tool-image:") {
            return conn
                .query_row(
                    "SELECT image_data_url FROM session_items WHERE session_id = ?1 AND item_id = ?2",
                    params![session_id, path],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
                .ok_or_else(|| CoreError::not_found("tool image", &path));
        }
        let session = session_store::require_session(&conn, session_id)?;
        let environment = db::environment_for_stream(&conn, session.stream_id)?
            .ok_or_else(|| CoreError::invalid("Session has no working folder"))?;
        let source = Path::new(path);
        let mime = crate::context_images::image_mime(source)
            .ok_or_else(|| CoreError::invalid("Unsupported image format"))?;
        let file = match crate::context_images::open_worktree_image(
            Path::new(&environment.path),
            source,
            true,
        )? {
            crate::context_images::WorktreeImage::Inside(file) => file,
            crate::context_images::WorktreeImage::Outside => {
                let referenced_by_user = session.execution_policy.is_ordinary()
                    && source.is_absolute()
                    && session_store::items_for_session(&conn, session_id)?
                        .iter()
                        .any(|record| {
                            let crate::sessions::SessionItem::UserMessage { text } = &record.item
                            else {
                                return false;
                            };
                            text.contains(&format!("]({path})"))
                                || text.contains(&format!("](<{path}>)"))
                        });
                if !referenced_by_user {
                    return Err(CoreError::invalid(
                        "Image is outside the working folder and is not linked in this session",
                    ));
                }
                crate::context_images::open_source_nofollow(source)?
            }
        };
        crate::context_images::data_url_from_file(file, mime)
    }

    /// Resolve a Markdown file link inside a session to a verified, symlink-free
    /// path within that session's working folder before revealing it in Finder.
    pub fn session_file_path(
        &self,
        session_id: SessionId,
        path: &str,
    ) -> Result<String, CoreError> {
        use std::path::Component;

        let conn = self.lock()?;
        let session = session_store::require_session(&conn, session_id)?;
        let environment = db::environment_for_stream(&conn, session.stream_id)?
            .ok_or_else(|| CoreError::invalid("Session has no working folder"))?;
        let worktree = Path::new(&environment.path);
        let canonical_worktree = worktree.canonicalize()?;
        let source = Path::new(path);
        let normalized_source;
        let relative = if source.is_absolute() {
            normalized_source = crate::fs_security::normalize_system_prefix(source);
            source
                .strip_prefix(worktree)
                .or_else(|_| source.strip_prefix(&canonical_worktree))
                .or_else(|_| normalized_source.strip_prefix(&canonical_worktree))
                .map_err(|_outside| CoreError::invalid("File is outside the working folder"))?
        } else {
            source
        };
        let mut parts = Vec::new();
        for component in relative.components() {
            match component {
                Component::Normal(part) => parts.push(part),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(CoreError::invalid("File is outside the working folder"));
                }
            }
        }
        if parts.is_empty() {
            return Err(CoreError::invalid("File is outside the working folder"));
        }
        let last_index = parts.len().saturating_sub(1);
        let mut cursor = canonical_worktree.clone();
        for (index, part) in parts.into_iter().enumerate() {
            cursor.push(part);
            let metadata = std::fs::symlink_metadata(&cursor)?;
            if metadata.file_type().is_symlink() {
                return Err(CoreError::invalid(
                    "File links cannot follow symbolic links.",
                ));
            }
            if index < last_index && !metadata.file_type().is_dir() {
                return Err(CoreError::invalid("File path is not inside a directory."));
            }
        }
        if cursor.canonicalize()? != cursor || !cursor.starts_with(&canonical_worktree) {
            return Err(CoreError::invalid(
                "File links cannot follow symbolic links.",
            ));
        }
        cursor
            .to_str()
            .map(ToOwned::to_owned)
            .ok_or_else(|| CoreError::invalid("File path isn't valid UTF-8."))
    }

    /// Verify that `path` belongs to a tracked repository, active environment,
    /// MergeTray worktree/chat folder, or registered git worktree before
    /// revealing it in Finder. Refuses relative paths, traversal, and symlinks.
    pub fn verify_reveal_path(&self, path: &str) -> Result<PathBuf, CoreError> {
        use std::path::Component;

        let source = Path::new(path);
        if path.is_empty()
            || !source.is_absolute()
            || source
                .components()
                .any(|component| matches!(component, Component::ParentDir))
        {
            return Err(CoreError::invalid("Path cannot be revealed in Finder."));
        }

        let (repositories, environments) = {
            let conn = self.lock()?;
            (
                db::all_repositories(&conn)?,
                db::active_environments(&conn)?,
            )
        };

        for environment in &environments {
            if let Some(verified) = resolve_contained_path(
                Path::new(&environment.path),
                source,
                RevealScope::RootOrDescendant,
            )? {
                return Ok(verified);
            }
        }
        for repository in &repositories {
            if let Some(verified) = resolve_contained_path(
                Path::new(&repository.clone_path),
                source,
                RevealScope::RootOnly,
            )? {
                return Ok(verified);
            }
        }
        for root in [&self.deps.worktrees_root, &self.deps.chats_root] {
            if let Some(verified) =
                resolve_contained_path(root, source, RevealScope::VisibleDescendant)?
            {
                return Ok(verified);
            }
        }

        if let Ok(git) = self.git() {
            for repository in &repositories {
                let Ok(worktrees) = git.worktrees(Path::new(&repository.clone_path)) else {
                    continue;
                };
                for worktree in worktrees {
                    if let Some(verified) =
                        resolve_contained_path(&worktree.path, source, RevealScope::RootOnly)?
                    {
                        return Ok(verified);
                    }
                }
            }
        }

        Err(CoreError::invalid(
            "Path is outside MergeTray's tracked repositories and worktrees.",
        ))
    }

    /// A stream's sessions, newest first.
    pub fn stream_sessions(
        &self,
        stream_id: StreamId,
        limit: u32,
    ) -> Result<Vec<SessionSummary>, CoreError> {
        let conn = self.lock()?;
        let _stream = db::require_stream(&conn, stream_id)?;
        session_store::sessions_for_stream(&conn, stream_id, limit)?
            .into_iter()
            .map(|session| summarize_session(&conn, session))
            .collect()
    }

    pub fn session_detail(&self, session_id: SessionId) -> Result<SessionDetail, CoreError> {
        let conn = self.lock()?;
        let session = session_store::require_session(&conn, session_id)?;
        let terminal = match db::latest_session_terminal(&conn, session_id)? {
            Some(terminal) => Some(self.terminal_summary(&conn, terminal)?),
            None => None,
        };
        let (read_sources, unread_sources) =
            crate::reading::session_sources(&conn, session.stream_id, session_id)?;
        let turns = session_store::turns_for_session(&conn, session_id)?;
        let suggestion = self
            .sessions
            .suggestion_for(session_id)
            .filter(|suggestion| {
                session.state == crate::sessions::SessionState::Idle
                    && session.ended_at.is_none()
                    && turns.last().is_some_and(|turn| {
                        turn.turn_id == suggestion.turn_id
                            && turn.status == crate::sessions::TurnStatus::Completed
                    })
            });
        let items = session_store::items_for_session(&conn, session_id)?;
        let approvals = session_store::approvals_for_session(&conn, session_id)?;
        let commands = self.session_commands(&session);
        let summary = summarize_session_from_loaded(&conn, session, &items, &turns, &approvals)?;
        Ok(SessionDetail {
            commands,
            refill_resume_at: conn.query_row(
                "SELECT resume_at FROM session_refill_resumes r WHERE session_id = ?1 AND attempted = 0
                 AND EXISTS(SELECT 1 FROM sessions s WHERE s.id = r.session_id AND s.state = 'failed' AND s.ended_at IS NULL)
                 AND NOT EXISTS(SELECT 1 FROM session_turns WHERE session_id = r.session_id AND rowid >
                    (SELECT rowid FROM session_turns WHERE session_id = r.session_id AND turn_id = r.turn_id))",
                [session_id], |row| row.get(0),
            ).optional()?,
            read_sources,
            unread_sources,
            terminal,
            task_result: crate::sessions::results::load(&conn, session_id)?,
            items,
            turns,
            approvals,
            queued_messages: session_store::queued_messages(&conn, session_id)?,
            event_watch: crate::sessions::watches::load(&conn, session_id)?
                .filter(|watch| watch.status.is_shown()),
            suggestion,
            summary,
        })
    }

    pub fn diagnostics(&self) -> Diagnostics {
        Diagnostics {
            tools: self.deps.tools.snapshot(),
            database_path: self.database_path().map(|path| path.display().to_string()),
            build: self.deps.build.clone(),
            tool_activity: crate::tools::process::recent_activity(),
            open_file_limit: limits::open_file_limit(),
            open_files: limits::open_files(std::process::id()),
            codex: self.codex.running().and_then(|rpc| {
                let pid = rpc.pid()?;
                Some(CodexProcess {
                    pid,
                    open_files: limits::open_files(pid),
                    threads_loaded: u32::try_from(rpc.loaded_count()).unwrap_or(u32::MAX),
                })
            }),
        }
    }
}

struct DetailObservations {
    workflow: Option<readiness::LocalChangesFact>,
    readiness: Option<Result<readiness::LocalChangesFact, String>>,
    session_activity: Option<crate::stream_workflow::WorkflowSessionActivity>,
    session_activity_error: Option<String>,
    environment: Option<Environment>,
    head: Option<String>,
    head_tree: Option<String>,
}

fn load_repository_view(
    conn: &Connection,
    repository_id: RepositoryId,
    codex_home: Option<&Path>,
) -> Result<Option<RepositoryView>, CoreError> {
    db::load_repository(conn, repository_id)?
        .map(|repository| -> Result<_, CoreError> {
            Ok(RepositoryView {
                servers: crate::previews::repository_servers(conn, repository.id)?,
                ..repository_view(repository, codex_home)
            })
        })
        .transpose()
}

type StreamRuleActions = (
    Vec<readiness::CallToAction>,
    Vec<readiness::CallToAction>,
    Vec<readiness::CallToAction>,
    Vec<readiness::CallToAction>,
);

fn stream_rule_actions(
    conn: &Connection,
    summary: &StreamSummary,
    pull_request: Option<&PullRequest>,
    active_run: Option<&crate::workflows::attached::StreamRun>,
) -> Result<StreamRuleActions, CoreError> {
    let available = |rule| -> Result<_, CoreError> {
        crate::workflows::attached_actions_for_rule(conn, summary, pull_request, active_run, rule)
    };
    let local_comment_actions = available(readiness::RuleId::LocalCommentsOpen)?;
    let local_review_actions = available(readiness::RuleId::LocalReviewAvailable)?;
    let mut review_actions = available(readiness::RuleId::PrReviewCommentsOpen)?;
    // On your own PR, unresolved threads ask to be addressed before another
    // review; on a teammate's PR, open threads shouldn't hide reviewing it.
    if pull_request
        .is_none_or(|pull| !pull.snapshot.viewer_is_author || pull.snapshot.unresolved_threads == 0)
    {
        review_actions.extend(available(readiness::RuleId::PrReviewRequestedFromYou)?);
        review_actions.extend(available(readiness::RuleId::PrChangedSinceYourReview)?);
        review_actions.extend(available(readiness::RuleId::PrReviewAvailable)?);
        review_actions.extend(available(readiness::RuleId::PrReReviewAvailable)?);
    }
    let branch_update_actions = available(readiness::RuleId::PrBranchUpdateAvailable)?;
    Ok((
        local_comment_actions,
        local_review_actions,
        review_actions,
        branch_update_actions,
    ))
}

/// What the stream Workflow projects its stage from.
fn workflow_input<'a>(
    summary: &'a StreamSummary,
    pr: Option<&'a PullRequest>,
    environment: Option<&EnvironmentView>,
    local_changes: Option<readiness::LocalChangesFact>,
    sessions: &'a [SessionSummary],
) -> crate::stream_workflow::ProjectionInput<'a> {
    crate::stream_workflow::ProjectionInput {
        summary,
        pr,
        checked_out: environment.is_some_and(|env| env.health == EnvironmentHealth::Ready),
        on_pr_branch: environment
            .zip(pr)
            .is_some_and(|(env, pr)| env.environment.branch == pr.snapshot.head_branch),
        local_changes,
        sessions,
    }
}

fn stream_actions(conn: &Connection, id: StreamId) -> Result<Vec<ActionRecord>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT {} FROM actions WHERE stream_id = ?1 ORDER BY started_at DESC, id DESC LIMIT ?2",
        db::ACTION_COLUMNS
    ))?;
    Ok(statement
        .query_map(params![id, ACTIVITY_LIMIT], db::action_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

fn stream_events(conn: &Connection, id: StreamId) -> Result<Vec<Event>, CoreError> {
    // Find each set through its index before loading events. An OR here scans
    // the stream's entire history, including old non-PR activity.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {} FROM events WHERE id IN (
            SELECT id FROM events WHERE stream_id = ?1 AND kind = 'pull_request_changed'
            UNION ALL
            SELECT id FROM (SELECT id FROM events WHERE stream_id = ?1
                ORDER BY occurred_at DESC, id DESC LIMIT ?2)
         ) ORDER BY occurred_at DESC, id DESC",
        db::EVENT_COLUMNS
    ))?;
    Ok(statement
        .query_map(params![id, ACTIVITY_LIMIT], db::event_from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Most rules are checked against the current readiness and pending actions."
)]
pub(crate) fn supplemental_rule_holds(
    conn: &Connection,
    summary: &StreamSummary,
    pull: Option<&PullRequest>,
    rule: readiness::RuleId,
) -> Result<bool, CoreError> {
    use readiness::RuleId;
    let open = pull.filter(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Open);
    // Your own pull request gets the local review, which is posted to it.
    let local_review = summary.stream.repository_id.is_some()
        && pull.is_none_or(|pull| {
            pull.snapshot.state == crate::pulls::PullRequestState::Closed
                || (pull.snapshot.state == crate::pulls::PullRequestState::Open
                    && pull.snapshot.viewer_is_author)
        });
    Ok(match rule {
        RuleId::LocalReviewAvailable => local_review,
        // A re-review follows a review this stream has. Admission can't run
        // Git to see the worktree, so it reads the stored review instead.
        RuleId::LocalReReviewAvailable => {
            local_review
                && crate::code_reviews::list(conn, summary.stream.id)?
                    .iter()
                    .any(|review| review.kind == crate::code_reviews::ReviewKind::Review)
        }
        // Your pull request no agent has reviewed can always get a review,
        // whatever leads (checks running, open threads, a draft), until it's
        // set to merge on its own or joins the merge queue.
        RuleId::PrAgentReviewNeeded => {
            open.is_some_and(|pull| {
                pull.snapshot.viewer_is_author
                    && !pull.snapshot.in_merge_queue
                    && !readiness::pull_request_rule_holds(&pull.snapshot, RuleId::PrAutoMerge)
            }) && !agent_reviewed(conn, summary.stream.id)?
        }
        RuleId::PrAgentReReviewNeeded => {
            open.is_some_and(|pull| pull.snapshot.viewer_is_author)
                && agent_reviewed(conn, summary.stream.id)?
        }
        RuleId::PrReviewAvailable => open.is_some_and(|pull| {
            !pull.snapshot.viewer_is_author
                && !readiness::pull_request_rule_holds(
                    &pull.snapshot,
                    RuleId::PrReviewRequestedFromYou,
                )
                && !readiness::pull_request_rule_holds(
                    &pull.snapshot,
                    RuleId::PrChangedSinceYourReview,
                )
        }),
        RuleId::PrReReviewAvailable => {
            let sessions = session_store::sessions_for_stream(conn, summary.stream.id, 1)?;
            open.is_some_and(|pull| {
                !pull.snapshot.viewer_is_author
                    && !readiness::pull_request_rule_holds(
                        &pull.snapshot,
                        RuleId::PrChangedSinceYourReview,
                    )
                    && sessions.first().is_some_and(|session| {
                        !session.state.is_active()
                            && session.task.as_ref().is_some_and(|task| {
                                task.kind() == crate::prompts::AgentTaskKind::ReviewPullRequest
                                    && task.pull_request().ok() == Some(pull.snapshot.number)
                            })
                    })
            })
        }
        RuleId::PrBranchUpdateAvailable => open.is_some_and(|pull| {
            pull.snapshot.viewer_is_author
                && pull.snapshot.mergeable != crate::pulls::Mergeability::Conflicting
        }),
        _ => readiness_holds(summary, rule),
    })
}

/// The rule is the stream's own next step, or one of its pending actions.
pub(crate) fn readiness_holds(summary: &StreamSummary, rule: readiness::RuleId) -> bool {
    summary
        .status
        .pending_actions
        .iter()
        .any(|item| item.rule == rule)
        || (summary.readiness.rule == rule && summary.readiness.from_stream.is_none())
}

/// An agent has reviewed the stream's pull request (locally or posted to GitHub).
fn agent_reviewed(conn: &Connection, stream_id: StreamId) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM events
             WHERE stream_id = ?1 AND kind = 'agent_review_posted'
         ) OR EXISTS(
             SELECT 1 FROM code_reviews
             WHERE stream_id = ?1
               AND kind = 'review'
               AND status = 'completed'
               AND comments_cleared_at IS NULL
         )",
        params![stream_id],
        |row| row.get::<_, bool>(0),
    )?)
}

pub(crate) fn workflow_rule_holds(
    conn: &Connection,
    stream_id: StreamId,
    rule: readiness::RuleId,
    now: Timestamp,
) -> Result<bool, CoreError> {
    let summary = tree_summaries(conn, now, stream_id)?
        .into_iter()
        .find(|summary| summary.stream.id == stream_id)
        .ok_or_else(|| CoreError::not_found("Stream", &stream_id))?;
    supplemental_rule_holds(
        conn,
        &summary,
        pull_store::for_stream(conn, stream_id)?.as_ref(),
        rule,
    )
}

/// Preloaded stream summary and pull request for evaluating multiple readiness
/// or automatic State → Action rules on the same stream without recomputing
/// `tree_summaries` once per rule.
pub(crate) struct StreamRuleContext {
    summary: StreamSummary,
    pull: Option<PullRequest>,
    /// GitHub has the last push here but hasn't queued its checks. The
    /// summary has no worktree facts, so it can't tell.
    waiting_for_checks: bool,
}

impl StreamRuleContext {
    /// `push`: the last push made here, if it's still remembered.
    pub(crate) fn load(
        conn: &Connection,
        stream_id: StreamId,
        now: Timestamp,
        push: Option<&crate::pulls::PushedHead>,
        observation: Option<&crate::stream_code::CachedGitObservation>,
    ) -> Result<Self, CoreError> {
        let probed_head = probed_head_from_cached(conn, stream_id, observation)?;
        let (summaries, mut pulls, _) =
            tree_summaries_with_code_and_pulls(conn, now, stream_id, None, probed_head, None)?;
        let summary = summaries
            .into_iter()
            .find(|summary| summary.stream.id == stream_id)
            .ok_or_else(|| CoreError::not_found("Stream", &stream_id))?;
        let pull = pulls
            .remove(&stream_id)
            .and_then(|mut list| list.drain(..).next());
        let waiting_for_checks = push.zip(pull.as_ref()).is_some_and(|(push, pull)| {
            push.awaiting_checks(&pull.snapshot.head_sha, &pull.snapshot.checks, now)
        });
        Ok(Self {
            summary,
            pull,
            waiting_for_checks,
        })
    }

    /// Loads rule contexts for every stream in `stream_ids` in one batched summary pass
    /// across the union of their whole trees, instead of running `tree_summaries` per stream.
    pub(crate) fn load_batch(
        conn: &Connection,
        stream_ids: &[StreamId],
        now: Timestamp,
        pushes: &HashMap<StreamId, crate::pulls::PushedHead>,
        observations: &HashMap<StreamId, crate::stream_code::CachedGitObservation>,
    ) -> Result<HashMap<StreamId, Self>, CoreError> {
        if stream_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let (scope, snoozes) = crate::snooze::load_trees(conn, now, stream_ids)?;
        if scope.is_empty() {
            return Ok(HashMap::new());
        }
        let probed_heads = probed_heads_from_cached(conn, observations, &scope)?;
        let (summaries, mut pulls, _) = summaries_with_pulls(
            conn,
            now,
            Some(&scope),
            &snoozes,
            HashMap::new(),
            &probed_heads,
            None,
        )?;
        let wanted: HashSet<StreamId> = stream_ids.iter().copied().collect();
        let mut contexts = HashMap::with_capacity(wanted.len());
        for summary in summaries {
            let id = summary.stream.id;
            if !wanted.contains(&id) {
                continue;
            }
            let pull = pulls.remove(&id).and_then(|mut list| list.drain(..).next());
            let waiting_for_checks =
                pushes
                    .get(&id)
                    .zip(pull.as_ref())
                    .is_some_and(|(push, pull)| {
                        push.awaiting_checks(&pull.snapshot.head_sha, &pull.snapshot.checks, now)
                    });
            let _previous = contexts.insert(
                id,
                Self {
                    summary,
                    pull,
                    waiting_for_checks,
                },
            );
        }
        Ok(contexts)
    }

    pub(crate) const fn summary(&self) -> &StreamSummary {
        &self.summary
    }

    pub(crate) const fn pull(&self) -> Option<&PullRequest> {
        self.pull.as_ref()
    }

    /// Whether an automatic State → Action rule may fire. Agent review on your
    /// pull request is offered whenever no agent has reviewed it, but starts on
    /// its own only when it's the stream's next step: not on a draft, while
    /// checks run or a push's checks are still to be queued, or with threads
    /// open. A re-review likewise waits until the
    /// pull request has moved past the agent's review.
    pub(crate) fn automatic_rule_holds(
        &self,
        conn: &Connection,
        rule: readiness::RuleId,
    ) -> Result<bool, CoreError> {
        if rule == readiness::RuleId::PrAgentReviewNeeded && self.waiting_for_checks {
            return Ok(false);
        }
        let holds = supplemental_rule_holds(conn, &self.summary, self.pull.as_ref(), rule)?;
        if matches!(
            rule,
            readiness::RuleId::PrAgentReviewNeeded | readiness::RuleId::PrAgentReReviewNeeded
        ) {
            Ok(readiness_holds(&self.summary, rule) && holds)
        } else {
            Ok(holds)
        }
    }
}

fn environment_view(
    conn: &Connection,
    stream_id: StreamId,
    repository: Option<&RepositoryView>,
) -> Result<Option<EnvironmentView>, CoreError> {
    Ok(
        db::environment_for_stream(conn, stream_id)?.map(|environment| EnvironmentView {
            health: environments::quick_health(
                &environment,
                repository.map(|view| &view.repository),
            ),
            environment,
        }),
    )
}

fn summarize_session(conn: &Connection, session: Session) -> Result<SessionSummary, CoreError> {
    let outline = session_store::outline(conn, session.id)?;
    let latest_turn = session_store::latest_finished_turn(conn, session.id)?;
    Ok(SessionSummary {
        reviewed: latest_turn.is_some() && latest_turn == session.reviewed_turn_id,
        planning: crate::workflows::attached::is_planning_session(
            conn,
            session.stream_id,
            session.id,
        )?,
        pending_approvals: session_store::pending_approval_count(conn, session.id)?,
        session,
        last_message: outline.last_message,
        changed_files: outline.changed_files,
        commands_run: outline.commands_run,
        turns: outline.turns,
    })
}

fn summarize_session_from_loaded(
    conn: &Connection,
    session: Session,
    items: &[SessionItemRecord],
    turns: &[SessionTurn],
    approvals: &[Approval],
) -> Result<SessionSummary, CoreError> {
    let outline = session_store::outline_from_loaded(items, turns);
    let latest_turn = session_store::latest_finished_turn(conn, session.id)?;
    let pending_approvals = approvals
        .iter()
        .filter(|approval| approval.status == crate::sessions::ApprovalStatus::Pending)
        .count();
    Ok(SessionSummary {
        reviewed: latest_turn.is_some() && latest_turn == session.reviewed_turn_id,
        planning: crate::workflows::attached::is_planning_session(
            conn,
            session.stream_id,
            session.id,
        )?,
        pending_approvals: u32::try_from(pending_approvals).unwrap_or(u32::MAX),
        session,
        last_message: outline.last_message,
        changed_files: outline.changed_files,
        commands_run: outline.commands_run,
        turns: outline.turns,
    })
}

fn repository_view(repository: Repository, codex_home: Option<&Path>) -> RepositoryView {
    let path = Path::new(&repository.clone_path);
    let health = if !path.exists() {
        RepositoryHealth::CloneMissing
    } else if path.join(".git").exists() {
        RepositoryHealth::Ok
    } else {
        RepositoryHealth::NotARepository
    };
    let codex_config_trusted = crate::codex::user_config_trusts_paths(codex_home, &[path]);
    RepositoryView {
        repository,
        health,
        codex_config_trusted,
        servers: Vec::new(),
    }
}

/// For every stream, or only `scope`.
fn status_occurrences(
    conn: &Connection,
    scope: Option<&[StreamId]>,
) -> Result<HashMap<(StreamId, readiness::RuleId), i64>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let sql = if scope.is_some() {
        "SELECT stream_id, change_type, recorded_sequence
         FROM pull_request_status_occurrences
         WHERE stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        "SELECT stream_id, change_type, recorded_sequence
         FROM pull_request_status_occurrences"
    };
    let mut statement = conn.prepare_cached(sql)?;
    let rows = statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        let kind: String = row.get(1)?;
        let rule = match kind.as_str() {
            "conflicts_appeared" => readiness::RuleId::PrConflicts,
            "checks_failed" => readiness::RuleId::PrChecksFailing,
            "changes_requested" => readiness::RuleId::PrChangesRequested,
            _ => readiness::RuleId::PrReviewRequestedFromYou,
        };
        Ok(((row.get(0)?, rule), row.get(2)?))
    })?;
    rows.collect::<Result<_, _>>().map_err(CoreError::from)
}

#[cfg(test)]
fn all_summaries(conn: &Connection, now: Timestamp) -> Result<Vec<StreamSummary>, CoreError> {
    Ok(summaries_with_pulls(
        conn,
        now,
        None,
        &crate::snooze::load(conn, now)?,
        HashMap::new(),
        &HashMap::new(),
        None,
    )?
    .0)
}

type LocalChanges = HashMap<StreamId, Result<readiness::LocalChangesFact, String>>;
type ProbedHeadTrees = HashMap<StreamId, (String, String)>;

fn probed_head_from_cached(
    conn: &Connection,
    stream_id: StreamId,
    cached: Option<&crate::stream_code::CachedGitObservation>,
) -> Result<Option<(String, String)>, CoreError> {
    let Some(cached) = cached else {
        return Ok(None);
    };
    if cached.environment != db::environment_for_stream(conn, stream_id)? {
        return Ok(None);
    }
    match &cached.outcome {
        crate::stream_code::ProbedOutcome::Facts(probed) => {
            Ok(probed.head.clone().zip(probed.head_tree.clone()))
        }
        crate::stream_code::ProbedOutcome::Empty
        | crate::stream_code::ProbedOutcome::BrokenBranch(_)
        | crate::stream_code::ProbedOutcome::Error(_) => Ok(None),
    }
}

fn probed_heads_from_cached(
    conn: &Connection,
    observations: &HashMap<StreamId, crate::stream_code::CachedGitObservation>,
    scope: &[StreamId],
) -> Result<ProbedHeadTrees, CoreError> {
    let mut probed_heads = HashMap::new();
    for &stream_id in scope {
        if let Some(head_tree) =
            probed_head_from_cached(conn, stream_id, observations.get(&stream_id))?
        {
            let _previous = probed_heads.insert(stream_id, head_tree);
        }
    }
    Ok(probed_heads)
}

/// The local facts a cached git observation gives, as the stream page
/// projects them against the pull request and review recorded now.
fn cached_local_fact(
    probed: &crate::stream_code::ProbedLocalGit,
    inputs: &crate::stream_code::ProbeInputs,
    environment: Option<&Environment>,
    (waiting_for_github, waiting_for_checks): (bool, bool),
) -> readiness::LocalChangesFact {
    let review = crate::stream_code::local_review_state_from_trees(
        inputs.latest_review.as_ref(),
        probed.dirty,
        probed.head_tree.as_deref(),
        probed.dirty_tree.as_deref(),
    );
    let unpushed = match (&inputs.open, environment) {
        (Some(pull), Some(env)) if env.branch == pull.head_branch => {
            probed.head.as_deref() != Some(pull.head_sha.as_str()) && probed.unpushed
        }
        _ => false,
    };
    readiness::LocalChangesFact {
        has_commits: probed.has_commits,
        dirty: probed.dirty,
        review,
        unpushed,
        waiting_for_github,
        waiting_for_checks,
    }
}

/// Each stream's local facts from the git cache, projected as its page does
/// (`Core::cached_detail_observations`), for list readiness. Runs no git: a
/// stream with no observation for its current environment stays unknown,
/// and so does one merged locally, which only git can tell is still current.
fn cached_local_changes(
    conn: &Connection,
    observations: HashMap<StreamId, crate::stream_code::CachedGitObservation>,
    pushes: &HashMap<StreamId, crate::pulls::PushedHead>,
    now: Timestamp,
) -> Result<(LocalChanges, ProbedHeadTrees), CoreError> {
    use crate::stream_code::ProbedOutcome;
    let mut local = HashMap::new();
    let mut probed_heads = HashMap::new();
    for (id, cached) in observations {
        let environment = db::environment_for_stream(conn, id)?;
        if cached.environment != environment {
            continue;
        }
        let pull = pull_store::for_stream(conn, id)?;
        if pull
            .as_ref()
            .is_some_and(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Merged)
            || crate::local_merge::merged_into(conn, id)?.is_some()
        {
            continue;
        }
        let inputs = crate::stream_code::ProbeInputs {
            merged: false,
            open: pull
                .filter(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Open)
                .map(|pull| pull.snapshot),
            latest_review: crate::stream_code::latest_review(conn, id)?,
        };
        // Withheld while an agent works there, as on the stream page.
        let active_session = match &environment {
            Some(env) if env.state == crate::domain::EnvironmentState::Active => {
                session_store::active_session_in_environment(conn, env.id, None)?.is_some()
            }
            Some(_) | None => false,
        };
        let push = pushes.get(&id);
        let waiting = inputs.open.as_ref().map_or((false, false), |pull| {
            (
                push.is_some_and(|push| push.awaited(&pull.head_sha, now)),
                push.is_some_and(|push| push.awaiting_checks(&pull.head_sha, &pull.checks, now)),
            )
        });
        let code = match cached.outcome {
            ProbedOutcome::Empty => None,
            ProbedOutcome::Error(error) => Some(Err(error)),
            ProbedOutcome::BrokenBranch(error) => (!active_session).then_some(Err(error)),
            ProbedOutcome::Facts(probed) => {
                if let (Some(head), Some(head_tree)) =
                    (probed.head.clone(), probed.head_tree.clone())
                {
                    let _previous = probed_heads.insert(id, (head, head_tree));
                }
                (!active_session).then(|| {
                    Ok(cached_local_fact(
                        &probed,
                        &inputs,
                        environment.as_ref(),
                        waiting,
                    ))
                })
            }
        };
        if let Some(code) = code {
            let _previous = local.insert(id, code);
        }
    }
    Ok((local, probed_heads))
}

/// Summaries for the whole tree that contains `id`, the same as `all_summaries`
/// gives for those streams, including descendant counts. Empty if `id` doesn't exist.
fn tree_summaries(
    conn: &Connection,
    now: Timestamp,
    id: StreamId,
) -> Result<Vec<StreamSummary>, CoreError> {
    Ok(tree_summaries_with_code_and_pulls(conn, now, id, None, None, None)?.0)
}

type TreeSummariesWithPulls = (
    Vec<StreamSummary>,
    HashMap<StreamId, Vec<PullRequest>>,
    HashMap<StreamId, crate::pulls::agent_review::FixedHere>,
);

fn tree_summaries_with_code_and_pulls(
    conn: &Connection,
    now: Timestamp,
    id: StreamId,
    local_changes: Option<Result<readiness::LocalChangesFact, String>>,
    probed_head: Option<(String, String)>,
    runtime: Option<&SessionRuntime>,
) -> Result<TreeSummariesWithPulls, CoreError> {
    let tree = crate::snooze::tree(conn, id)?;
    if tree.is_empty() {
        return Ok((Vec::new(), HashMap::new(), HashMap::new()));
    }
    let probed_heads: ProbedHeadTrees = probed_head.map(|head| (id, head)).into_iter().collect();
    summaries_with_pulls(
        conn,
        now,
        Some(&tree),
        &crate::snooze::load_tree(conn, now, id)?,
        local_changes.map(|code| (id, code)).into_iter().collect(),
        &probed_heads,
        runtime,
    )
}

/// Group stack bases once by repository and branch, including closed history.
fn pull_requests_by_head<'a>(
    pulls: impl Iterator<Item = &'a PullRequest>,
) -> HashMap<(&'a RepoRef, &'a str), Vec<&'a PullRequest>> {
    let mut by_head = HashMap::new();
    for pull in pulls {
        by_head
            .entry((&pull.repo, pull.snapshot.head_branch.as_str()))
            .or_insert_with(Vec::new)
            .push(pull);
    }
    for pulls in by_head.values_mut() {
        pulls.sort_by_key(|pull| (pull.created_at, pull.id));
    }
    by_head
}

/// Summaries for every stream, or only `scope`, which must be whole trees.
/// `snoozes` covers at least the streams summarized.
fn summaries_with_pulls(
    conn: &Connection,
    now: Timestamp,
    scope: Option<&[StreamId]>,
    snoozes: &HashMap<StreamId, crate::status::SnoozeStatus>,
    local_changes: LocalChanges,
    probed_heads: &ProbedHeadTrees,
    runtime: Option<&SessionRuntime>,
) -> Result<TreeSummariesWithPulls, CoreError> {
    let mut summaries = base_summaries(conn, now, scope, snoozes)?;
    let mut inputs = ReadinessInputs::load(conn, now, scope, &summaries, probed_heads, runtime)?;
    inputs.local_changes.extend(local_changes);
    inputs.track_progress(&summaries);
    let catalog = crate::tasks::load(conn)?;
    let occurrences = status_occurrences(conn, scope)?;
    let pulls_by_head = scope
        .is_none()
        .then(|| pull_requests_by_head(inputs.pull_requests.values().flatten()));
    for summary in &mut summaries {
        populate_summary(
            conn,
            now,
            summary,
            &inputs,
            &catalog,
            &occurrences,
            pulls_by_head.as_ref(),
        )?;
    }
    apply_rollup(&mut summaries);
    for summary in &mut summaries {
        let progress = inputs
            .progress
            .get(&summary.stream.id)
            .copied()
            .unwrap_or_default();
        let descendants = &mut summary.status.descendants;
        descendants.work = progress.work;
        descendants.stacked_pull_requests = progress.stacked_pull_requests;
        descendants.delivery = progress.delivery;
    }
    Ok((summaries, inputs.pull_requests, inputs.fixed_review_threads))
}

fn populate_summary(
    conn: &Connection,
    now: Timestamp,
    summary: &mut StreamSummary,
    inputs: &ReadinessInputs,
    catalog: &crate::tasks::TaskCatalog,
    occurrences: &HashMap<(StreamId, readiness::RuleId), i64>,
    pulls_by_head: Option<&HashMap<(&RepoRef, &str), Vec<&PullRequest>>>,
) -> Result<(), CoreError> {
    if let Some(label) = inputs.pull_request_source_label(summary.stream.id) {
        summary.source_label = label;
    }
    let primary_pull = inputs
        .pull_requests
        .get(&summary.stream.id)
        .and_then(|pulls| pulls.first());
    if summary.stream.origin == StreamOrigin::PullRequestSync
        && let Some(pull) = primary_pull
    {
        summary.origin_reference = Some(format!(
            "{}/{}#{}",
            pull.repo.owner, pull.repo.name, pull.snapshot.number
        ));
    }
    let mut facts = inputs.facts(summary);
    let stored_base;
    let base = if let Some(pull) = primary_pull {
        if let Some(by_head) = pulls_by_head {
            by_head
                .get(&(&pull.repo, pull.snapshot.base_branch.as_str()))
                .and_then(|pulls| pulls.iter().rev().copied().find(|base| base.id != pull.id))
        } else {
            stored_base = pull_store::stack_base(conn, pull)?;
            stored_base.as_ref()
        }
    } else {
        None
    };
    facts.base_pull_request = base.map(|b| (b.snapshot.number, b.snapshot.state));
    let mut status = crate::status::project(&facts, Some(catalog));
    status.lifecycle = crate::status::LifecycleStatus::of(&summary.stream);
    status.recently_finished = status
        .lifecycle
        .changed_at
        .is_some_and(|closed| closed.plus_millis(7 * 86_400_000) > now);
    if summary.stream.attention != Attention::Done {
        status.completion = crate::status::completion_blockers(
            status.execution.iter().map(|s| (s.session_id, s.state)),
            facts.open_work,
            None,
        );
    }
    if let Some(pull) = primary_pull {
        crate::status::attach_pull_request(
            &mut status,
            pull,
            base,
            facts.fixed_review_threads,
            facts.waiting_for_github(),
        );
    }
    for action in &mut status.pending_actions {
        if let Some(occurrence) = occurrences.get(&(summary.stream.id, action.rule)) {
            action.stable_key = format!("{}:{occurrence}", action.stable_key);
        }
    }
    let involvement_facts = inputs
        .involvement_facts
        .get(&summary.stream.id)
        .copied()
        .unwrap_or_default();
    (status.involvement, status.involvement_override) = crate::status::resolve_involvement(
        &summary.stream,
        primary_pull.map(|p| &p.snapshot),
        involvement_facts,
    );
    let mut readiness = readiness::evaluate_with_tasks(&facts, catalog);
    if status.involvement == crate::status::Involvement::Team {
        readiness.category = readiness::ReadinessCategory::Quiet;
    }
    if let Some(pulls) = inputs.pull_requests.get(&summary.stream.id) {
        for pull in pulls {
            readiness.explanation.facts.push(format!(
                "PR #{} fetched at {} (Unix milliseconds).",
                pull.snapshot.number,
                pull.fetched_at.as_millis()
            ));
        }
    }
    status.snooze = std::mem::take(&mut summary.status.snooze);
    status.set_read_sources(summary.unread_sources.clone());
    summary.status = status;
    summary.readiness = readiness;
    Ok(())
}

fn open_pr_streams_for_workflow(
    conn: &Connection,
    definition: &crate::workflows::WorkflowDefinition,
) -> Result<Vec<Stream>, CoreError> {
    match definition.target {
        crate::workflows::WorkflowTarget::Stream { stream_id } => {
            if pull_store::state_for_stream(conn, stream_id)?
                != Some(crate::pulls::PullRequestState::Open)
            {
                return Ok(Vec::new());
            }
            Ok(db::load_stream(conn, stream_id)?.into_iter().collect())
        }
        crate::workflows::WorkflowTarget::NewStream
        | crate::workflows::WorkflowTarget::TriggerStream => {
            let columns = db::STREAM_COLUMNS
                .split(", ")
                .map(|column| format!("s.{column}"))
                .collect::<Vec<_>>()
                .join(", ");
            if definition.repository_ids.is_empty() {
                let mut statement = conn.prepare_cached(&format!(
                    "SELECT {columns} FROM pull_requests pr
                     JOIN streams s ON s.id = pr.stream_id
                     WHERE pr.state = 'open'
                     ORDER BY s.created_at, s.id"
                ))?;
                Ok(statement
                    .query_map([], db::stream_from_row)?
                    .collect::<Result<Vec<_>, _>>()?)
            } else {
                let repos_json = serde_json::to_string(&definition.repository_ids)?;
                let mut statement = conn.prepare_cached(&format!(
                    "SELECT {columns} FROM pull_requests pr
                     JOIN streams s ON s.id = pr.stream_id
                     WHERE pr.state = 'open'
                       AND s.repository_id IN (SELECT value FROM json_each(?1))
                     ORDER BY s.created_at, s.id"
                ))?;
                Ok(statement
                    .query_map([repos_json], db::stream_from_row)?
                    .collect::<Result<Vec<_>, _>>()?)
            }
        }
    }
}

/// Own-stream facts for condition admission. Temporary guards never rearm a condition.
/// Only open pull requests can satisfy a PR condition, so closed/merged history
/// and unrelated streams are skipped.
pub(crate) fn pr_condition_candidates(
    conn: &Connection,
    definition: &crate::workflows::WorkflowDefinition,
    now: Timestamp,
) -> Result<Vec<(PullRequest, bool)>, CoreError> {
    let streams = open_pr_streams_for_workflow(conn, definition)?;
    if streams.is_empty() {
        return Ok(Vec::new());
    }
    let stream_ids: Vec<StreamId> = streams.iter().map(|stream| stream.id).collect();
    let mut pulls_by_stream: HashMap<StreamId, Vec<PullRequest>> = HashMap::new();
    for pull in pull_store::for_streams(conn, &stream_ids)? {
        if pull.snapshot.state == crate::pulls::PullRequestState::Open {
            pulls_by_stream
                .entry(pull.stream_id)
                .or_default()
                .push(pull);
        }
    }
    let mut repo_cache: HashMap<RepositoryId, Option<(Repository, bool)>> = HashMap::new();
    let mut active_session_stmt = conn.prepare_cached(&format!(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE stream_id = ?1 AND ended_at IS NULL
            AND state IN {SESSION_WORKING_STATES})"
    ))?;
    let mut candidates = Vec::new();
    for stream in streams {
        let Some(pulls) = pulls_by_stream.remove(&stream.id) else {
            continue;
        };
        let repo_entry = match stream.repository_id {
            Some(repo_id) => match repo_cache.entry(repo_id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut().as_ref(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let loaded = db::load_repository(conn, repo_id)?.map(|repo| {
                        let ok = repository_view(repo.clone(), None).health == RepositoryHealth::Ok;
                        (repo, ok)
                    });
                    entry.insert(loaded).as_ref()
                }
            },
            None => None,
        };
        let clone_ready = repo_entry.is_some_and(|(_, ok)| *ok);
        let snoozes = crate::snooze::load_tree(conn, now, stream.id)?;
        let attention = crate::snooze::effective_attention(&stream, snoozes.get(&stream.id));
        let environment_health = db::environment_for_stream(conn, stream.id)?.map(|environment| {
            environments::quick_health(&environment, repo_entry.map(|(repo, _)| repo))
        });
        let has_active_session: bool =
            active_session_stmt.query_row([stream.id], |row| row.get(0))?;
        let eligible = attention == Attention::Active
            && clone_ready
            && matches!(
                environment_health,
                None | Some(EnvironmentHealth::Ready | EnvironmentHealth::Retired)
            )
            && !has_active_session;
        for pull in pulls {
            let (involvement, _) = crate::status::involvement(conn, &stream, Some(&pull.snapshot))?;
            candidates.push((
                pull,
                eligible && involvement == crate::status::Involvement::Yours,
            ));
        }
    }
    Ok(candidates)
}

/// Streams with their derived attention and counts, before readiness.
/// Each stream's origin as a short reference, such as `acme/widgets#12`.
fn origin_references(
    conn: &Connection,
    scope: Option<&[StreamId]>,
) -> Result<HashMap<StreamId, String>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let link_filter = if scope.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT stream_id,
                CASE json_extract(source_json, '$.kind')
                    WHEN 'github_issue' THEN
                        json_extract(source_json, '$.issue.repo.owner') || '/' ||
                        json_extract(source_json, '$.issue.repo.name') || '#' ||
                        json_extract(source_json, '$.issue.number')
                    WHEN 'linear_issue' THEN
                        json_extract(source_json, '$.issue.identifier')
                END
         FROM stream_links
         WHERE role = 'origin' {link_filter}"
    ))?;
    let rows = statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        Ok((row.get::<_, StreamId>(0)?, row.get::<_, Option<String>>(1)?))
    })?;
    let mut references = HashMap::new();
    for row in rows {
        let (stream_id, reference) = row?;
        if let Some(reference) = reference {
            let _previous = references.insert(stream_id, reference);
        }
    }
    Ok(references)
}

fn base_summaries(
    conn: &Connection,
    now: Timestamp,
    scope: Option<&[StreamId]>,
    snoozes: &HashMap<StreamId, crate::status::SnoozeStatus>,
) -> Result<Vec<StreamSummary>, CoreError> {
    let local_device = crate::device::require_identity(conn)?;
    let origin_references = origin_references(conn, scope)?;
    let mut unread_sources = crate::reading::sources_by_stream(conn, scope, true)?;
    let scope = scope.map(serde_json::to_string).transpose()?;
    // Start the approval count at the partial pending index instead of probing it for every session.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {},
            COALESCE((SELECT MAX(e.occurred_at) FROM events e WHERE e.stream_id = streams.id AND e.kind != 'sources_read_changed' AND e.kind != 'stream_pinned_changed'), updated_at) AS last_activity_at,
            (SELECT COUNT(*) FROM sessions s WHERE s.stream_id = streams.id
                AND s.state IN {SESSION_WORKING_STATES}) AS working_sessions,
            COALESCE(pending.count, 0) AS pending_approvals,
            (SELECT MIN(c.snoozed_until) FROM comment_states c JOIN stream_links l ON l.id = c.link_id
                WHERE l.stream_id = streams.id AND c.snoozed = 1 AND c.done_at IS NULL AND c.snoozed_until > ?1) AS comment_wakes_at
         FROM streams
         LEFT JOIN (
            SELECT s.stream_id, COUNT(*) AS count
            FROM approvals a CROSS JOIN sessions s ON s.id = a.session_id
            WHERE a.status = 'pending'
            GROUP BY s.stream_id
         ) pending ON pending.stream_id = streams.id
         WHERE (?2 IS NULL AND origin != 'oracle') OR id IN (SELECT value FROM json_each(?2))
         ORDER BY created_at, id",
        db::STREAM_COLUMNS
    ))?;
    let rows = statement.query_map(params![now, scope], |row| {
        let stream = db::stream_from_row(row)?;
        Ok((
            stream,
            row.get::<_, Timestamp>("last_activity_at")?,
            row.get::<_, u32>("working_sessions")?,
            row.get::<_, u32>("pending_approvals")?,
            row.get::<_, Option<Timestamp>>("comment_wakes_at")?,
        ))
    })?;
    let mut summaries = Vec::new();
    for row in rows {
        let (stream, last_activity_at, working_sessions, pending_approvals, comment_wakes_at) =
            row?;
        let snooze = snoozes.get(&stream.id);
        let facts = Facts {
            default_agent: crate::sessions::SessionProvider::Codex,
            workflow_results: Vec::new(),
            attached_run: None,
            stream_id: stream.id,
            attention: stream.attention,
            repository_id: stream.repository_id,
            has_repository: false,
            local_only: false,
            default_branch: "",
            merged_locally: None,
            has_title: false,
            planning: readiness::Planning::No,
            intent: "",
            environment: None,
            sessions: Vec::new(),
            pull_requests: Vec::new(),
            awaiting_comments: Vec::new(),
            open_work: 0,
            open_delivery: None,
            open_sub_stream: None,
            local_changes: None,
            open_local_comments: 0,
            fixed_review_threads: 0,
            rereview_threads: 0,
            waiting_to_post: readiness::WaitingToPost::default(),
            agent_review: None,
            base_pull_request: None,
            awaiting_pr_comments: Vec::new(),
        };
        let unread = unread_sources.remove(&stream.id).unwrap_or_default();
        summaries.push(StreamSummary {
            device_id: stream.device_id.unwrap_or(local_device.id),
            device_name: local_device.name.clone(),
            unread_sources: unread,
            status: crate::status::StreamStatus {
                snooze: snooze.cloned().unwrap_or_default(),
                ..crate::status::project(&facts, None)
            },
            comment_wakes_at,
            source_label: match stream.origin {
                StreamOrigin::User => "Created by you",
                StreamOrigin::Issue => "Imported from an issue",
                StreamOrigin::Automation => "Automation",
                StreamOrigin::PullRequestSync => "Found on GitHub",
                StreamOrigin::Oracle => "Oracle",
            }
            .to_owned(),
            effective_attention: crate::snooze::effective_attention(&stream, snooze),
            origin_reference: origin_references.get(&stream.id).cloned(),
            last_activity_at,
            working_sessions,
            pending_approvals,
            readiness: readiness::evaluate(&facts),
            descendant_counts: ReadinessCounts::default(),
            stream,
        });
    }
    Ok(summaries)
}

/// Replies and resolutions each stream has for GitHub's review threads.
fn waiting_to_post_by_stream(
    conn: &Connection,
    scope_json: Option<&str>,
) -> Result<HashMap<StreamId, readiness::WaitingToPost>, CoreError> {
    let pending_filter = if scope_json.is_some() {
        "AND c.stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut waiting_to_post: HashMap<StreamId, readiness::WaitingToPost> = HashMap::new();
    let mut statement = conn.prepare_cached(&format!(
        "SELECT c.stream_id, COUNT(*) FROM review_comments c
         WHERE c.github_resolved = 0 AND c.status != 'open' AND c.github_defer_resolution = 0
           {pending_filter}
           AND ({})
         GROUP BY c.stream_id",
        crate::review_comments::HAS_REQUIRED_EXPLANATION
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(scope_json), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })? {
        let (stream, count) = row?;
        waiting_to_post.entry(stream).or_default().resolutions = count;
    }
    let mut statement = conn.prepare_cached(&format!(
        "SELECT c.stream_id, COUNT(*) FROM review_comment_replies r
         JOIN review_comments c ON c.id = r.comment_id
         WHERE c.github_thread_id IS NOT NULL
           AND r.github_comment_id IS NULL AND NOT r.local_only
           {pending_filter}
         GROUP BY c.stream_id"
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(scope_json), |row| {
        Ok((row.get(0)?, row.get(1)?))
    })? {
        let (stream, count) = row?;
        waiting_to_post.entry(stream).or_default().replies = count;
    }
    Ok(waiting_to_post)
}

/// Stored readiness inputs, loaded once per summary pass. `facts` adds effective
/// attention from each summary and checks its environment's current paths.
struct ReadinessInputs {
    default_agent: crate::sessions::SessionProvider,
    local_changes: HashMap<StreamId, Result<readiness::LocalChangesFact, String>>,
    open_local_comments: HashMap<StreamId, u32>,
    /// Open threads on each stream's pull request for comments closed here.
    fixed_review_threads: HashMap<StreamId, crate::pulls::agent_review::FixedHere>,
    waiting_to_post: HashMap<StreamId, readiness::WaitingToPost>,
    involvement_facts: HashMap<StreamId, crate::status::InvolvementFacts>,
    repositories: HashMap<RepositoryId, Repository>,
    environments: HashMap<StreamId, Environment>,
    sessions: HashMap<StreamId, Vec<SessionFact>>,
    pull_requests: HashMap<StreamId, Vec<PullRequest>>,
    workflow_results: HashMap<StreamId, Vec<readiness::WorkflowResultFact>>,
    attached_runs: HashMap<StreamId, crate::workflows::attached::RunActivity>,
    awaiting_comments: HashMap<StreamId, Vec<readiness::AwaitingComment>>,
    awaiting_pr_comments: HashMap<StreamId, Vec<readiness::AwaitingPrComment>>,
    /// The agent's latest review posted to each stream's pull request.
    agent_reviews: HashMap<StreamId, readiness::AgentReviewFact>,
    /// Streams whose Workflow is at Planning.
    planning: HashSet<StreamId>,
    /// The main branch each stream was merged into locally.
    merged_locally: HashMap<StreamId, String>,
    /// Filled in once the stream tree is known.
    progress: HashMap<StreamId, crate::lifecycle::TreeProgress>,
    /// Each Issue's newest Delivery sub-stream that isn't done.
    open_deliveries: HashMap<StreamId, StreamId>,
    /// Each Issue's open sub-stream at any depth (see `open_sub_streams`).
    open_sub_streams: HashMap<StreamId, StreamId>,
}

/// When work last started in each stream or anywhere under it: a session
/// began, or a sub-stream was made. A scope lists whole trees so the rollup
/// includes descendants without linked issues.
fn work_started_by_stream(
    conn: &Connection,
    tree_ids_json: Option<&str>,
) -> Result<HashMap<StreamId, Timestamp>, CoreError> {
    let mut parent_of: HashMap<StreamId, Option<StreamId>> = HashMap::new();
    let mut started: Vec<(StreamId, Timestamp)> = Vec::new();
    let filter = if tree_ids_json.is_some() {
        "WHERE id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    // Seek the newest session in sessions_stream instead of grouping its history.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT id, parent_id, created_at,
            (SELECT created_at FROM sessions WHERE stream_id = streams.id
             ORDER BY created_at DESC LIMIT 1)
         FROM streams {filter}",
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(tree_ids_json), |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            row.get::<_, Option<StreamId>>(1)?,
            row.get::<_, Timestamp>(2)?,
            row.get::<_, Option<Timestamp>>(3)?,
        ))
    })? {
        let (id, parent, created_at, session_started_at) = row?;
        let _previous = parent_of.insert(id, parent);
        // A sub-stream counts as work started in its parent, not in itself.
        if let Some(parent) = parent {
            started.push((parent, created_at));
        }
        if let Some(at) = session_started_at {
            started.push((id, at));
        }
    }
    // Newest starts reach each ancestor first, so each timestamp is set once.
    started.sort_unstable_by_key(|&(_, at)| std::cmp::Reverse(at));
    let mut latest = HashMap::new();
    for (stream, at) in started {
        let mut cursor = Some(stream);
        while let Some(id) = cursor {
            let std::collections::hash_map::Entry::Vacant(entry) = latest.entry(id) else {
                break;
            };
            let _inserted = entry.insert(at);
            cursor = parent_of.get(&id).copied().flatten();
        }
    }
    Ok(latest)
}

/// The stream's ancestors, from the root down to its direct parent.
fn ancestors_of(
    by_id: &HashMap<StreamId, &StreamSummary>,
    summary: &StreamSummary,
) -> Vec<StreamSummary> {
    let mut ancestors = Vec::new();
    let mut cursor = summary.stream.parent_id;
    while let Some(parent_id) = cursor {
        let Some(parent) = by_id.get(&parent_id) else {
            break;
        };
        if ancestors
            .iter()
            .any(|ancestor: &StreamSummary| ancestor.stream.id == parent_id)
        {
            break; // Defensive: containment must be a tree.
        }
        ancestors.push((*parent).clone());
        cursor = parent.stream.parent_id;
    }
    ancestors.reverse();
    ancestors
}

/// The agent's latest review for each stream's pull request, from completed local
/// reviews as well as reviews posted to GitHub.
fn agent_reviews_by_stream(
    conn: &Connection,
    scope: Option<&[StreamId]>,
    probed_heads: &ProbedHeadTrees,
) -> Result<HashMap<StreamId, readiness::AgentReviewFact>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "WHERE id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let posted = posted_agent_reviews_by_stream(conn, scope.as_deref(), filter)?;
    let mut agent_reviews =
        local_agent_reviews_by_stream(conn, scope.as_deref(), filter, &posted, probed_heads)?;
    for (stream, (_, fact)) in posted {
        let _entry = agent_reviews.entry(stream).or_insert(fact);
    }
    Ok(agent_reviews)
}

type PostedAgentReviews = HashMap<StreamId, (Option<String>, readiness::AgentReviewFact)>;

fn posted_agent_reviews_by_stream(
    conn: &Connection,
    scope: Option<&str>,
    filter: &str,
) -> Result<PostedAgentReviews, CoreError> {
    let has_posted: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM events WHERE kind = 'agent_review_posted')")?
        .query_row([], |row| row.get(0))?;
    if !has_posted {
        return Ok(HashMap::new());
    }
    let mut posted = HashMap::new();
    let mut statement = conn.prepare_cached(&format!(
        "SELECT stream_id,
                json_extract(payload_json, '$.reviewId'),
                json_extract(payload_json, '$.headSha'),
                json_extract(payload_json, '$.approved')
         FROM events WHERE id IN (
             SELECT (SELECT id FROM events
                     WHERE stream_id = streams.id AND kind = 'agent_review_posted'
                     ORDER BY occurred_at DESC, recorded_sequence DESC LIMIT 1)
             FROM streams {filter}
         )",
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            row.get::<_, Option<String>>(1)?,
            readiness::AgentReviewFact {
                head_sha: row.get(2)?,
                approved: row.get(3)?,
            },
        ))
    })? {
        let (stream, review_id, review) = row?;
        let _previous = posted.insert(stream, (review_id, review));
    }
    Ok(posted)
}

fn local_agent_reviews_by_stream(
    conn: &Connection,
    scope: Option<&str>,
    filter: &str,
    posted: &PostedAgentReviews,
    probed_heads: &ProbedHeadTrees,
) -> Result<HashMap<StreamId, readiness::AgentReviewFact>, CoreError> {
    let has_local: bool = conn
        .prepare_cached(
            "SELECT EXISTS(
                 SELECT 1 FROM code_reviews
                 WHERE kind = 'review'
                   AND status = 'completed'
                   AND comments_cleared_at IS NULL
             )",
        )?
        .query_row([], |row| row.get(0))?;
    if !has_local {
        return Ok(HashMap::new());
    }
    let mut agent_reviews = HashMap::new();
    let mut statement = conn.prepare_cached(&format!(
        "SELECT r.stream_id,
                r.id,
                r.head,
                r.snapshot,
                NOT EXISTS(
                    SELECT 1 FROM review_comments c
                    WHERE c.stream_id = r.stream_id
                      AND c.status = 'open'
                      AND c.author_session_id IS NOT NULL
                      AND c.severity = 'blocking'
                )
         FROM code_reviews r WHERE r.id IN (
             SELECT (SELECT r2.id FROM code_reviews r2
                     WHERE r2.stream_id = streams.id
                       AND r2.kind = 'review'
                       AND r2.status = 'completed'
                       AND r2.comments_cleared_at IS NULL
                     ORDER BY r2.created_at DESC, r2.rowid DESC LIMIT 1)
             FROM streams {filter}
         )",
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
            row.get::<_, bool>(4)?,
        ))
    })? {
        let (stream, review_id, head, snapshot, approved) = row?;
        if let Some((posted_review_id, posted_fact)) = posted.get(&stream)
            && posted_review_id.as_deref() == Some(review_id.as_str())
        {
            let _previous = agent_reviews.insert(stream, posted_fact.clone());
            continue;
        }
        let head_sha = match probed_heads.get(&stream) {
            Some((probed_head, probed_tree))
                if snapshot.as_deref() == Some(probed_tree.as_str()) =>
            {
                probed_head.clone()
            }
            Some((probed_head, _)) if head.as_deref() == Some(probed_head.as_str()) => {
                // Reviewed dirty changes at this commit whose tree does not match the commit.
                String::new()
            }
            _ => head.unwrap_or_default(),
        };
        let _previous =
            agent_reviews.insert(stream, readiness::AgentReviewFact { head_sha, approved });
    }
    Ok(agent_reviews)
}

#[derive(Clone, Copy)]
enum RevealScope {
    RootOnly,
    RootOrDescendant,
    VisibleDescendant,
}

fn resolve_contained_path(
    root: &Path,
    source: &Path,
    scope: RevealScope,
) -> Result<Option<PathBuf>, CoreError> {
    use std::path::Component;

    let Ok(canonical_root) = root.canonicalize() else {
        return Ok(None);
    };
    let normalized_source = crate::fs_security::normalize_system_prefix(source);
    let Ok(relative) = source
        .strip_prefix(root)
        .or_else(|_| source.strip_prefix(&canonical_root))
        .or_else(|_| normalized_source.strip_prefix(&canonical_root))
    else {
        return Ok(None);
    };
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CoreError::invalid(
                    "Path cannot traverse outside its working folder.",
                ));
            }
        }
    }
    if parts.is_empty() {
        return match scope {
            RevealScope::RootOnly | RevealScope::RootOrDescendant => Ok(Some(canonical_root)),
            RevealScope::VisibleDescendant => Ok(None),
        };
    }
    if matches!(scope, RevealScope::RootOnly) {
        return Ok(None);
    }
    if matches!(scope, RevealScope::VisibleDescendant)
        && parts
            .first()
            .is_some_and(|first| first.as_encoded_bytes().starts_with(b"."))
    {
        return Err(CoreError::invalid(
            "Hidden MergeTray folders cannot be revealed in Finder.",
        ));
    }
    let last_index = parts.len().saturating_sub(1);
    let mut cursor = canonical_root.clone();
    for (index, part) in parts.into_iter().enumerate() {
        cursor.push(part);
        let metadata = std::fs::symlink_metadata(&cursor)?;
        if metadata.file_type().is_symlink() {
            return Err(CoreError::invalid(
                "Cannot reveal symbolic links in Finder.",
            ));
        }
        if index < last_index && !metadata.file_type().is_dir() {
            return Err(CoreError::invalid("Path is not inside a directory."));
        }
    }
    if cursor.canonicalize()? != cursor || !cursor.starts_with(&canonical_root) {
        return Err(CoreError::invalid(
            "Cannot reveal symbolic links in Finder.",
        ));
    }
    Ok(Some(cursor))
}

/// Comments on each stream's linked issues that are waiting for the person.
fn awaiting_comments_by_stream(
    conn: &Connection,
    now: Timestamp,
    scope: Option<&[StreamId]>,
) -> Result<HashMap<StreamId, Vec<readiness::AwaitingComment>>, CoreError> {
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {} FROM stream_links WHERE kind = 'github_issue' {filter}
         ORDER BY created_at, external_id",
        db::LINK_COLUMNS
    ))?;
    let links = statement
        .query_map(rusqlite::params_from_iter(&scope), db::link_from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    if links.is_empty() {
        return Ok(HashMap::new());
    }
    let mut states: HashMap<crate::ids::LinkId, Vec<crate::domain::CommentState>> = HashMap::new();
    let state_filter = if scope.is_some() {
        format!(
            "WHERE link_id IN (SELECT id FROM stream_links WHERE kind = 'github_issue' {filter})"
        )
    } else {
        String::new()
    };
    let mut statement = conn.prepare_cached(&format!(
        "SELECT link_id, comment_id, viewed_at, snoozed, snoozed_until, done_at, snoozed_at
         FROM comment_states {state_filter}",
    ))?;
    for state in statement.query_map(
        rusqlite::params_from_iter(&scope),
        db::comment_state_from_row,
    )? {
        let state = state?;
        states.entry(state.link_id).or_default().push(state);
    }
    let work_started = work_started_by_stream(conn, scope.as_deref())?;
    let mut awaiting_comments: HashMap<StreamId, Vec<readiness::AwaitingComment>> = HashMap::new();
    for link in links {
        let started = work_started.get(&link.stream_id).copied();
        let link_states = states.get(&link.id).map_or(&[][..], Vec::as_slice);
        let waiting = readiness::awaiting_comments(&link, link_states, now, started);
        awaiting_comments
            .entry(link.stream_id)
            .or_default()
            .extend(waiting);
    }
    Ok(awaiting_comments)
}

/// Comments on each stream's open pull requests that are waiting for the person.
fn awaiting_pr_comments_by_stream(
    conn: &Connection,
    pull_requests: &HashMap<StreamId, Vec<PullRequest>>,
    scope: Option<&[StreamId]>,
) -> Result<HashMap<StreamId, Vec<readiness::AwaitingPrComment>>, CoreError> {
    if !pull_requests
        .values()
        .flatten()
        .any(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Open)
    {
        return Ok(HashMap::new());
    }
    let scope_json = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope_json.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut dismissed: HashMap<(StreamId, u32), Vec<String>> = HashMap::new();
    let mut statement = conn.prepare_cached(&format!(
        "SELECT stream_id, number, comment_id FROM pull_request_comment_states
         WHERE dismissed_at IS NOT NULL {filter}"
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(&scope_json), |row| {
        Ok((
            row.get::<_, StreamId>(0)?,
            row.get::<_, u32>(1)?,
            row.get::<_, String>(2)?,
        ))
    })? {
        let (stream, number, comment) = row?;
        dismissed.entry((stream, number)).or_default().push(comment);
    }
    let work_started = work_started_by_stream(conn, scope_json.as_deref())?;
    let mut awaiting: HashMap<StreamId, Vec<readiness::AwaitingPrComment>> = HashMap::new();
    for (stream, pulls) in pull_requests {
        for pull in pulls {
            let waiting = readiness::awaiting_pr_comments(
                &pull.snapshot,
                pull.created_at,
                dismissed
                    .get(&(*stream, pull.snapshot.number))
                    .map_or(&[][..], Vec::as_slice),
                work_started.get(stream).copied(),
            );
            if !waiting.is_empty() {
                awaiting.entry(*stream).or_default().extend(waiting);
            }
        }
    }
    Ok(awaiting)
}

fn sessions_by_stream(
    conn: &Connection,
    scope: Option<&[StreamId]>,
    runtime: Option<&SessionRuntime>,
) -> Result<HashMap<StreamId, Vec<SessionFact>>, CoreError> {
    let mut sessions: HashMap<StreamId, Vec<SessionFact>> = HashMap::new();
    let session_scope = scope.map(serde_json::to_string).transpose()?;
    let session_filter = if session_scope.is_some() {
        "AND s.stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    let mut statement = conn.prepare_cached(
        &format!("SELECT s.id, s.stream_id, s.state, s.provider,
            EXISTS (SELECT 1 FROM session_turns t WHERE t.session_id = s.id AND t.status != 'in_progress'),
            (SELECT COUNT(*) FROM approvals a WHERE a.session_id = s.id AND a.status = 'pending'),
            NOT EXISTS (SELECT 1 FROM session_output_read_sources src
                WHERE src.session_id = s.id AND src.stream_id = s.stream_id AND src.workflow_owned = 0
                AND src.turn_rowid > COALESCE((SELECT r.rowid FROM session_turns r
                    WHERE r.session_id = s.id AND r.turn_id = s.reviewed_turn_id), 0)),
            EXISTS (SELECT 1 FROM session_items i WHERE i.session_id = s.id
                AND json_extract(i.item_json, '$.type') = 'file_change'),
            s.task, s.current_turn_id,
            (SELECT json_group_array(a.id ORDER BY a.id) FROM approvals a WHERE a.session_id = s.id AND a.status = 'pending'),
            EXISTS (SELECT 1 FROM session_event_watches w WHERE w.session_id = s.id AND w.status = 'armed')
         FROM sessions s WHERE s.ended_at IS NULL
         {session_filter}
         AND (s.state IN {SESSION_WORKING_STATES} OR s.state = 'idle' OR NOT EXISTS (
             SELECT 1 FROM workflow_run_session_steps step
             WHERE step.stream_id = s.stream_id AND step.session_id = s.id
             AND NOT EXISTS (SELECT 1 FROM session_turns t WHERE t.session_id = s.id AND t.turn_id != step.turn_id)))
         ORDER BY s.stream_id,
             MAX(
                 s.created_at,
                 COALESCE(
                     (SELECT MAX(COALESCE(t.completed_at, t.started_at))
                      FROM session_turns t WHERE t.session_id = s.id),
                     s.created_at
                 )
             ) DESC,
             s.created_at DESC, s.id DESC"),
    )?;
    let rows = statement.query_map(rusqlite::params_from_iter(&session_scope), |row| {
        let task: Option<crate::prompts::AgentTask> = db::optional_json_column(row, 8)?;
        let reviews = readiness::reviewed_pull_request(task.as_ref());
        Ok((
            row.get::<_, StreamId>(1)?,
            SessionFact {
                task,
                current_turn_id: row.get(9)?,
                pending_approval_ids: db::json_column(row, 10)?,
                id: row.get(0)?,
                state: row.get(2)?,
                provider: row.get(3)?,
                has_result: row.get(4)?,
                pending_approvals: row.get(5)?,
                reviewed: row.get(6)?,
                changed_files: row.get(7)?,
                reviews,
                doing: None,
                watching: row.get(11)?,
            },
        ))
    })?;
    for row in rows {
        let (stream_id, mut fact) = row?;
        fact.doing = doing_now(conn, &fact, runtime)?;
        sessions.entry(stream_id).or_default().push(fact);
    }
    Ok(sessions)
}

/// How many of a turn's newest items to look through for what its agent is doing.
const DOING_ITEMS: u32 = 8;

/// What a working session is doing now, in a few words, from its live
/// in-progress activity or its current turn's latest saved items. Starting or
/// saving a describable item notifies the interface, so this stays live
/// without polling.
fn doing_now(
    conn: &Connection,
    fact: &SessionFact,
    runtime: Option<&SessionRuntime>,
) -> Result<Option<String>, CoreError> {
    if !matches!(
        fact.state,
        crate::sessions::SessionState::Working | crate::sessions::SessionState::Starting
    ) {
        return Ok(None);
    }
    let Some(turn_id) = fact.current_turn_id.as_deref() else {
        return Ok(None);
    };
    if let Some(live) = runtime.and_then(|runtime| runtime.doing_for(fact.id, turn_id)) {
        return Ok(Some(live));
    }
    let items = session_store::describable_turn_items(conn, fact.id, turn_id, DOING_ITEMS)?;
    Ok(items.iter().find_map(crate::design_progress::status_line))
}

impl ReadinessInputs {
    fn pull_request_source_label(&self, id: StreamId) -> Option<String> {
        let pull = self.pull_requests.get(&id)?.first()?;
        Some(if pull.snapshot.viewer_is_author {
            "Your PR".to_owned()
        } else {
            pull.snapshot.author.as_ref().map_or_else(
                || "PR by unknown author".to_owned(),
                |author| format!("PR by {author}"),
            )
        })
    }

    fn load(
        conn: &Connection,
        now: Timestamp,
        scope: Option<&[StreamId]>,
        summaries: &[StreamSummary],
        probed_heads: &ProbedHeadTrees,
        runtime: Option<&SessionRuntime>,
    ) -> Result<Self, CoreError> {
        let scope_json = scope.map(serde_json::to_string).transpose()?;
        let mut repositories = HashMap::new();
        let mut statement = conn.prepare_cached(&format!(
            "SELECT {} FROM repositories",
            db::REPOSITORY_COLUMNS
        ))?;
        for repository in statement.query_map([], db::repository_from_row)? {
            let repository = repository?;
            let _previous = repositories.insert(repository.id, repository);
        }
        let mut environments = HashMap::new();
        let env_filter = if scope_json.is_some() {
            "WHERE stream_id IN (SELECT value FROM json_each(?1))"
        } else {
            ""
        };
        let mut statement = conn.prepare_cached(&format!(
            "SELECT {} FROM environments {env_filter}",
            db::ENVIRONMENT_COLUMNS
        ))?;
        for environment in statement.query_map(
            rusqlite::params_from_iter(&scope_json),
            db::environment_from_row,
        )? {
            let environment = environment?;
            let _previous = environments.insert(environment.stream_id, environment);
        }
        let sessions = sessions_by_stream(conn, scope, runtime)?;
        let mut pull_requests: HashMap<StreamId, Vec<PullRequest>> = HashMap::new();
        let pulls = if let Some(ids) = scope {
            pull_store::for_streams(conn, ids)?
        } else {
            pull_store::all_for_summaries(conn)?
        };
        for pull_request in pulls {
            pull_requests
                .entry(pull_request.stream_id)
                .or_default()
                .push(pull_request);
        }
        let awaiting_comments = awaiting_comments_by_stream(conn, now, scope)?;
        let awaiting_pr_comments = awaiting_pr_comments_by_stream(conn, &pull_requests, scope)?;
        let mut open_local_comments = HashMap::new();
        let comment_filter = if scope_json.is_some() {
            "AND stream_id IN (SELECT value FROM json_each(?1))"
        } else {
            ""
        };
        let mut statement = conn.prepare_cached(&format!(
            "SELECT stream_id, COUNT(*) FROM review_comments
             WHERE {} {comment_filter}
             GROUP BY stream_id",
            crate::review_comments::OPEN_HERE
        ))?;
        for row in statement.query_map(rusqlite::params_from_iter(&scope_json), |row| {
            Ok((row.get::<_, StreamId>(0)?, row.get::<_, u32>(1)?))
        })? {
            let (stream, count) = row?;
            let _previous = open_local_comments.insert(stream, count);
        }
        let posting_enabled: HashSet<StreamId> = summaries
            .iter()
            .filter(|summary| {
                summary
                    .stream
                    .repository_id
                    .and_then(|id| repositories.get(&id))
                    .is_some_and(|repo| repo.post_agent_reviews_to_github)
            })
            .map(|summary| summary.stream.id)
            .collect();
        let fixed_review_threads = crate::pulls::agent_review::fixed_here_by_stream(
            conn,
            &pull_requests,
            scope,
            Some(&posting_enabled),
        )?;
        let waiting_to_post = waiting_to_post_by_stream(conn, scope_json.as_deref())?;
        Ok(Self {
            default_agent: crate::settings::default_agent(conn)?,
            local_changes: HashMap::new(),
            agent_reviews: agent_reviews_by_stream(conn, scope, probed_heads)?,
            open_local_comments,
            fixed_review_threads,
            waiting_to_post,
            involvement_facts: crate::status::involvement_facts_by_stream(conn, scope)?,
            progress: HashMap::new(),
            open_deliveries: HashMap::new(),
            open_sub_streams: HashMap::new(),
            repositories,
            environments,
            sessions,
            pull_requests,
            awaiting_comments,
            awaiting_pr_comments,
            workflow_results: pending_workflow_results(conn, scope)?,
            attached_runs: crate::workflows::attached::activity(conn, scope)?,
            planning: crate::stream_workflow::planning(conn, scope)?,
            merged_locally: crate::local_merge::merged_by_stream(conn, scope)?,
        })
    }

    fn facts<'a>(&'a self, summary: &'a StreamSummary) -> Facts<'a> {
        let stream = &summary.stream;
        let repository = stream
            .repository_id
            .and_then(|id| self.repositories.get(&id));
        let environment = self
            .environments
            .get(&stream.id)
            .map(|environment| environments::quick_health(environment, repository));
        // The probe reports no changes while a local merge still covers the
        // stream's work. New commits or edits since are work to merge again.
        let merged_locally = self
            .merged_locally
            .get(&stream.id)
            .filter(|_| {
                !matches!(
                    self.local_changes.get(&stream.id),
                    Some(Ok(code)) if code.has_commits || code.dirty
                )
            })
            .map(String::as_str);
        Facts {
            default_agent: self.default_agent,
            local_changes: self.local_changes.get(&stream.id).cloned(),
            attached_run: self.attached_runs.get(&stream.id).cloned(),
            workflow_results: self
                .workflow_results
                .get(&stream.id)
                .cloned()
                .unwrap_or_default(),
            stream_id: stream.id,
            attention: summary.effective_attention,
            repository_id: stream.repository_id,
            has_repository: repository.is_some(),
            local_only: repository.is_some_and(|repository| repository.repo.is_none()),
            default_branch: repository.map_or("", |repository| &repository.default_branch),
            merged_locally,
            has_title: !stream.title.trim().is_empty()
                && stream.title != crate::domain::UNTITLED_STREAM,
            planning: if stream.kind == crate::domain::StreamKind::Issue {
                readiness::Planning::Issue
            } else if self.planning.contains(&stream.id)
                && self.pull_requests.get(&stream.id).is_none_or(Vec::is_empty)
                && merged_locally.is_none()
            {
                readiness::Planning::Open
            } else {
                readiness::Planning::No
            },
            intent: &stream.intent,
            environment,
            sessions: self.sessions.get(&stream.id).cloned().unwrap_or_default(),
            pull_requests: self
                .pull_requests
                .get(&stream.id)
                .map_or_default(|prs| prs.iter().map(|pr| &pr.snapshot).collect()),
            awaiting_comments: self
                .awaiting_comments
                .get(&stream.id)
                .cloned()
                .unwrap_or_default(),
            agent_review: self.agent_reviews.get(&stream.id).cloned(),
            open_local_comments: self
                .open_local_comments
                .get(&stream.id)
                .copied()
                .unwrap_or_default(),
            fixed_review_threads: self
                .fixed_review_threads
                .get(&stream.id)
                .map_or(0, |fixed| fixed.closed),
            rereview_threads: self
                .fixed_review_threads
                .get(&stream.id)
                .map_or(0, |fixed| fixed.by_rereview),
            waiting_to_post: self
                .waiting_to_post
                .get(&stream.id)
                .copied()
                .unwrap_or_default(),
            base_pull_request: None,
            awaiting_pr_comments: self
                .awaiting_pr_comments
                .get(&stream.id)
                .cloned()
                .unwrap_or_default(),
            open_work: self
                .progress
                .get(&stream.id)
                .map_or(0, |progress| progress.work.total - progress.work.done),
            open_delivery: self.open_deliveries.get(&stream.id).copied(),
            open_sub_stream: self.open_sub_streams.get(&stream.id).copied(),
        }
    }

    fn track_progress(&mut self, summaries: &[StreamSummary]) {
        let nodes: Vec<crate::lifecycle::Node> = summaries
            .iter()
            .map(|summary| crate::lifecycle::Node {
                id: summary.stream.id,
                parent_id: summary.stream.parent_id,
                relation: summary.stream.parent_relation,
                done: summary.stream.attention == Attention::Done,
                pull_request_merged: self
                    .pull_requests
                    .get(&summary.stream.id)
                    .and_then(|pulls| pulls.first())
                    .map(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Merged),
            })
            .collect();
        self.progress = crate::lifecycle::tree_progress(&nodes);
        self.open_deliveries = open_deliveries(summaries);
        self.open_sub_streams = open_sub_streams(summaries);
    }
}

/// The open work under `issue` that it waits on, as its readiness sees it.
pub(crate) fn issue_work(
    summaries: &[StreamSummary],
    issue: StreamId,
) -> Option<readiness::IssueWork> {
    readiness::IssueWork::from_parts(
        open_deliveries(summaries).get(&issue).copied(),
        open_sub_streams(summaries).get(&issue).copied(),
    )
}

/// Each Issue's open sub-stream at any depth: one that is neither snoozed
/// nor done, under sub-streams that aren't either, counting Issues as well
/// as Deliveries. The newest open Delivery
/// is the work under way, so it comes first; otherwise the nearest open
/// sub-stream, newest first. Scopes are whole trees, so every descendant is
/// among `summaries`.
fn open_sub_streams(summaries: &[StreamSummary]) -> HashMap<StreamId, StreamId> {
    use crate::domain::StreamKind;
    let mut children: HashMap<StreamId, Vec<&StreamSummary>> = HashMap::new();
    for summary in summaries {
        if let Some(parent) = summary.stream.parent_id {
            children.entry(parent).or_default().push(summary);
        }
    }
    let mut open = HashMap::new();
    for issue in summaries
        .iter()
        .filter(|summary| summary.stream.kind == StreamKind::Issue)
    {
        // (is a Delivery, nearer, created at, id): the largest wins.
        type Rank = (bool, std::cmp::Reverse<u32>, Timestamp, StreamId);
        let mut best: Option<(Rank, StreamId)> = None;
        let mut stack: Vec<(&StreamSummary, u32)> = children
            .get(&issue.stream.id)
            .into_iter()
            .flatten()
            .map(|child| (*child, 1))
            .collect();
        let mut seen = 0_usize;
        while let Some((summary, depth)) = stack.pop() {
            seen += 1;
            if seen > summaries.len() {
                break; // Defensive: containment must be a tree.
            }
            let stream = &summary.stream;
            // A snoozed or done sub-stream is put aside with everything
            // under it, as the rollup counts it: own-scope snoozes and
            // cancels don't reach its children themselves.
            if summary.effective_attention != Attention::Active {
                continue;
            }
            // Deliveries rank by age alone, whatever their depth.
            let delivery = stream.kind == StreamKind::Delivery;
            let key = (
                delivery,
                std::cmp::Reverse(if delivery { 0 } else { depth }),
                stream.created_at,
                stream.id,
            );
            if best.as_ref().is_none_or(|(current, _)| key > *current) {
                best = Some((key, stream.id));
            }
            stack.extend(
                children
                    .get(&stream.id)
                    .into_iter()
                    .flatten()
                    .map(|child| (*child, depth.saturating_add(1))),
            );
        }
        if let Some((_, stream_id)) = best {
            let _previous = open.insert(issue.stream.id, stream_id);
        }
    }
    open
}

/// Each Issue's newest Delivery sub-stream that is neither snoozed nor done,
/// by the same rule as `open_sub_streams`. Scopes are whole trees, so an
/// Issue's children are always among `summaries`.
fn open_deliveries(summaries: &[StreamSummary]) -> HashMap<StreamId, StreamId> {
    use crate::domain::StreamKind;
    let issues: HashSet<StreamId> = summaries
        .iter()
        .filter(|summary| summary.stream.kind == StreamKind::Issue)
        .map(|summary| summary.stream.id)
        .collect();
    let mut newest: HashMap<StreamId, &Stream> = HashMap::new();
    for summary in summaries {
        let child = &summary.stream;
        let Some(parent) = child.parent_id else {
            continue;
        };
        if child.kind != StreamKind::Delivery
            || summary.effective_attention != Attention::Active
            || !issues.contains(&parent)
        {
            continue;
        }
        let entry = newest.entry(parent).or_insert(child);
        if (child.created_at, child.id) > (entry.created_at, entry.id) {
            *entry = child;
        }
    }
    newest
        .into_iter()
        .map(|(issue, child)| (issue, child.id))
        .collect()
}

/// The streams under `root`, depth first in creation order, with their pull requests.
fn descendants_of(
    summaries: &[StreamSummary],
    pull_requests: &HashMap<StreamId, Vec<PullRequest>>,
    root: StreamId,
) -> Vec<DescendantStream> {
    let mut children: HashMap<StreamId, Vec<&StreamSummary>> = HashMap::new();
    for summary in summaries {
        if let Some(parent) = summary.stream.parent_id {
            children.entry(parent).or_default().push(summary);
        }
    }
    let mut descendants = Vec::new();
    let mut stack: Vec<(&StreamSummary, u32)> = children
        .get(&root)
        .into_iter()
        .flatten()
        .rev()
        .map(|summary| (*summary, 1))
        .collect();
    while let Some((summary, depth)) = stack.pop() {
        if descendants.len() > summaries.len() {
            break; // Defensive: containment must be a tree.
        }
        if summary.stream.id != root {
            descendants.push(DescendantStream {
                summary: summary.clone(),
                depth,
                pull_request: pull_requests
                    .get(&summary.stream.id)
                    .and_then(|pulls| pulls.first())
                    .cloned(),
            });
        }
        // Reversed so the oldest child comes off the stack first.
        stack.extend(
            children
                .get(&summary.stream.id)
                .into_iter()
                .flatten()
                .rev()
                .map(|summary| (*summary, depth + 1)),
        );
    }
    descendants
}

#[derive(Default)]
struct DescendantRollup {
    counts: ReadinessCounts,
    signals: crate::status::DescendantStatus,
    /// Its group, whether it's only being planned, and its index.
    primary: Option<(u8, bool, usize)>,
}

impl DescendantRollup {
    fn prefer_earlier(&mut self, candidate: Option<(u8, bool, usize)>) {
        if candidate.is_some_and(|(group, planning, _)| {
            self.primary
                .is_none_or(|(best, best_planning, _)| (group, planning) <= (best, best_planning))
        }) {
            self.primary = candidate;
        }
    }

    fn merge(&mut self, child: &Self) {
        self.counts.needs_you += child.counts.needs_you;
        self.counts.working += child.counts.working;
        self.counts.waiting += child.counts.waiting;
        self.signals.needs_you_streams += child.signals.needs_you_streams;
        self.signals.actionable_streams += child.signals.actionable_streams;
        self.signals.unread_streams += child.signals.unread_streams;
        self.signals.working_streams += child.signals.working_streams;
        self.signals.waiting_streams += child.signals.waiting_streams;
        self.prefer_earlier(child.primary);
    }

    fn include(&mut self, index: usize, summary: &StreamSummary) {
        if summary.effective_attention != Attention::Active
            || summary.status.involvement != crate::status::Involvement::Yours
        {
            return;
        }
        let status = &summary.status;
        self.counts.add(summary.readiness.category);
        self.signals.needs_you_streams +=
            u32::from(status.group == Some(crate::status::InboxGroup::NeedsYou));
        self.signals.actionable_streams += u32::from(status.actionable());
        self.signals.unread_streams += u32::from(!status.unread_sources.is_empty());
        self.signals.working_streams += u32::from(status.working());
        self.signals.waiting_streams += u32::from(status.waiting());
        self.prefer_earlier(Some((
            crate::status::group_rank(status.group),
            status.only_planning(),
            index,
        )));
    }
}

/// Count active descendant signals by passing each subtree to its parent once.
fn apply_rollup(summaries: &mut [StreamSummary]) {
    let mut children: HashMap<StreamId, Vec<usize>> = HashMap::new();
    for (index, summary) in summaries.iter().enumerate() {
        if let Some(parent) = summary.stream.parent_id {
            children.entry(parent).or_default().push(index);
        }
    }
    if children.is_empty() {
        return;
    }

    let mut order: Vec<(usize, Option<usize>)> = summaries
        .iter()
        .enumerate()
        .filter(|(_, summary)| summary.stream.parent_id.is_none())
        .map(|(index, _)| (index, None))
        .collect();
    let mut next = 0;
    while let Some((index, _)) = order.get(next).copied() {
        next += 1;
        if let Some(indices) = summaries
            .get(index)
            .and_then(|s| children.get(&s.stream.id))
        {
            order.extend(indices.iter().map(|&child| (child, Some(index))));
        }
    }

    // Children and later siblings come first in reverse order. On equal rank
    // the earlier sibling's subtree wins, and a child wins over its descendants.
    let mut rollups = Vec::new();
    rollups.resize_with(summaries.len(), DescendantRollup::default);
    for (index, parent) in order.into_iter().rev() {
        let Some(mut rollup) = rollups.get_mut(index).map(std::mem::take) else {
            continue;
        };
        rollup.signals.primary_source = rollup
            .primary
            .and_then(|(_, _, source)| summaries.get(source))
            .map(|source| StreamRef {
                id: source.stream.id,
                title: source.stream.title.clone(),
            });
        let Some(summary) = summaries.get_mut(index) else {
            continue;
        };
        if summary.effective_attention == Attention::Snoozed {
            continue;
        }
        if let Some(parent) = parent.and_then(|parent| rollups.get_mut(parent)) {
            parent.merge(&rollup);
            parent.include(index, summary);
        }
        summary.descendant_counts = rollup.counts;
        summary.status.descendants = rollup.signals;
    }
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ if path == "~" => {
            std::env::var_os("HOME").map_or_else(|| PathBuf::from(path), PathBuf::from)
        }
        _ => PathBuf::from(path),
    }
}

fn pending_workflow_results(
    conn: &Connection,
    scope: Option<&[StreamId]>,
) -> Result<HashMap<StreamId, Vec<readiness::WorkflowResultFact>>, CoreError> {
    let mut workflow_results: HashMap<StreamId, Vec<readiness::WorkflowResultFact>> =
        HashMap::new();
    let scope = scope.map(serde_json::to_string).transpose()?;
    let filter = if scope.is_some() {
        "AND stream_id IN (SELECT value FROM json_each(?1))"
    } else {
        ""
    };
    // Scan the partial attention index to skip settled runs.
    let mut statement = conn.prepare_cached(&format!(
        "SELECT stream_id, workflow_id, id, json_extract(run_json, '$.definition.name'),
        coalesce((SELECT json_extract(node.value, '$.body') FROM json_each(run_json, '$.definition.nodes') node
            WHERE status = 'review' AND json_extract(node.value, '$.id') = json_extract(run_json, '$.cursor')), 'null'),
        json_array_length(run_json, '$.steps') - 1
        FROM workflow_runs INDEXED BY workflow_runs_review
        WHERE json_extract(run_json, '$.needsAttention') = 1 AND stream_id IS NOT NULL {filter}
        ORDER BY queued_at, id"
    ))?;
    for row in statement.query_map(rusqlite::params_from_iter(&scope), |row| {
        let review = match db::json_column::<Option<crate::workflows::NodeBody>>(row, 4)? {
            Some(crate::workflows::NodeBody::HumanReview {
                question, choices, ..
            }) => Some((question, choices, row.get(5)?)),
            _ => None,
        };
        Ok((
            row.get(0)?,
            readiness::WorkflowResultFact {
                workflow_id: row.get(1)?,
                run_id: row.get(2)?,
                name: row.get(3)?,
                review,
            },
        ))
    })? {
        let (stream_id, fact) = row?;
        workflow_results.entry(stream_id).or_default().push(fact);
    }
    Ok(workflow_results)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;
    use crate::reading::ReadSource;

    const STREAMS: u32 = 400;
    const EVENTS_PER_STREAM: u32 = 20;

    fn stream_id(i: u32) -> StreamId {
        StreamId::parse(&format!("00000000-0000-7000-8000-{i:012}")).unwrap()
    }

    #[test]
    fn descendant_readiness_prefers_the_first_branch_and_stops_at_snoozes() {
        let conn = db::open(None).unwrap();
        conn.execute_batch(
            "WITH fixture(id, parent, attention) AS (VALUES
                (1, NULL, 'active'), (2, 3, 'active'), (3, 1, 'done'), (4, 1, 'active'),
                (5, 1, 'snoozed'), (6, 5, 'active'), (7, 6, 'active'))
             INSERT INTO streams (id, parent_id, title, intent, origin, attention,
                                  created_at, updated_at, snoozed_until, snoozed_at, snooze_scope)
             SELECT printf('00000000-0000-7000-8000-%012d', id),
                CASE WHEN parent IS NOT NULL THEN printf('00000000-0000-7000-8000-%012d', parent) END,
                'Stream', '', 'user', attention, CASE WHEN id = 5 THEN 0 ELSE id END, id,
                CASE WHEN attention = 'snoozed' THEN 100 END,
                CASE WHEN attention = 'snoozed' THEN id END,
                CASE WHEN attention = 'snoozed' THEN 'stream' END
             FROM fixture;",
        )
        .unwrap();
        let summaries = all_summaries(&conn, Timestamp::from_millis(10)).unwrap();
        let primary = |id| {
            summaries
                .iter()
                .find(|summary| summary.stream.id == stream_id(id))
                .unwrap()
                .status
                .descendants
                .primary_source
                .as_ref()
                .map(|source| source.id)
        };
        assert_eq!(primary(1), Some(stream_id(2)));
        assert_eq!(primary(5), None);
        assert_eq!(primary(6), Some(stream_id(7)));
    }

    /// Trees of ten streams (a root, a child, a grandchild, and seven more
    /// children), each stream with a finished session turn and pull request
    /// updates interleaved across streams, and some of both already read.
    fn many_streams() -> Connection {
        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let events = STREAMS * EVENTS_PER_STREAM;
        conn.execute_batch(&format!(
            r#"WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < {STREAMS})
             INSERT INTO streams (id, parent_id, title, intent, origin, attention, created_at, updated_at)
             SELECT printf('00000000-0000-7000-8000-%012d', i),
                CASE WHEN i % 10 = 1 THEN NULL
                     WHEN i % 10 IN (2, 3) THEN printf('00000000-0000-7000-8000-%012d', i - 1)
                     ELSE printf('00000000-0000-7000-8000-%012d', i - (i - 1) % 10) END,
                'Stream', '', 'user', 'active', i, i FROM n;
             INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title,
                brief, state, created_at, updated_at, ended_at)
             SELECT replace(id, '-8000-', '-a000-'), id, id, 'codex', id, 'Session', '', 'idle', 1, 1, 1
             FROM streams;
             INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
             SELECT id, turn, 'completed', 1, 2 FROM sessions, (SELECT 'answered' AS turn UNION ALL SELECT 'silent');
             INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
             SELECT id, 'answer', 'answered', 1, '{{"type":"agent_message","finalAnswer":true}}', 2 FROM sessions;
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < {events})
             INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
             SELECT printf('00000000-0000-7000-9000-%012d', i),
                printf('00000000-0000-7000-8000-%012d', (i - 1) % {STREAMS} + 1), 'pull_request_changed',
                '{{"type":"pull_request_changed","pullRequestId":"00000000-0000-7000-b000-000000000001","number":1,"changes":[{{"type":"'
                    || CASE i % 3 WHEN 0 THEN 'ready_for_review' ELSE 'checks_passed' END || '"}}]}}',
                i, i FROM n;
             INSERT INTO read_marks (stream_id, source)
             SELECT stream_id, json_object('type', 'pull_request_update', 'eventId', id)
             FROM events WHERE recorded_sequence <= {STREAMS} * 2;
             INSERT INTO read_marks (stream_id, source)
             SELECT stream_id, json_object('type', 'session_output', 'sessionId', id, 'turnId', 'answered')
             FROM sessions WHERE stream_id < '00000000-0000-7000-8000-000000000100';"#
        ))
        .unwrap();
        conn
    }

    /// Counts SQLite virtual machine steps, in thousands, while `run` executes.
    fn thousands_of_steps<T>(
        conn: &mut Connection,
        run: impl FnOnce(&Connection) -> T,
    ) -> (T, u64) {
        let steps = Arc::new(AtomicU64::new(0));
        let counter = Arc::clone(&steps);
        conn.progress_handler(
            1000,
            Some(move || {
                let _previous = counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
        let value = run(conn);
        conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        (value, steps.load(Ordering::Relaxed))
    }

    #[test]
    fn unread_sources_match_serialized_marks_and_preserve_history_order() {
        let conn = many_streams();
        let stream = stream_id(107);
        let escaped_turn = "answer \"quoted\" \\ / \n\t\u{0000} café";
        let session = SessionId::parse("00000000-0000-7000-a000-000000000107").unwrap();
        let _rows = conn
            .execute("DELETE FROM read_marks WHERE stream_id = ?1", [stream])
            .unwrap();
        for table in ["session_turns", "session_items"] {
            let _rows = conn.execute(
                &format!("UPDATE {table} SET turn_id = ?1 WHERE session_id = ?2 AND turn_id = 'answered'"),
                params![escaped_turn, session],
            ).unwrap();
        }
        let all = crate::reading::sources(&conn, stream, false).unwrap();
        assert_eq!(
            all.first(),
            Some(&ReadSource::SessionOutput {
                session_id: session,
                turn_id: escaped_turn.to_owned(),
            })
        );
        for source in all.iter().step_by(2) {
            let _rows = conn
                .execute(
                    "INSERT OR IGNORE INTO read_marks (stream_id, source) VALUES (?1, ?2)",
                    params![stream, serde_json::to_string(source).unwrap()],
                )
                .unwrap();
        }
        let expected: Vec<_> = all.iter().skip(1).step_by(2).cloned().collect();
        assert!(!expected.is_empty());
        assert_eq!(
            crate::reading::sources(&conn, stream, true).unwrap(),
            expected
        );
        assert_eq!(
            crate::reading::sources_by_stream(&conn, None, true)
                .unwrap()
                .remove(&stream)
                .unwrap(),
            expected
        );
        assert_eq!(crate::reading::sources(&conn, stream, false).unwrap(), all);
    }

    #[test]
    fn stream_detail_summarizes_only_the_target_tree() {
        use readiness::RuleId;
        let mut conn = many_streams();
        conn.execute_batch(
            r#"INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                        snapshot_json, fetched_at, created_at)
             SELECT replace(id, '-8000-', '-c000-'), id, 'acme', 'widgets', created_at, state,
                json_set('{"title":"PR","url":"","isDraft":false,"viewerIsAuthor":true,
                           "reviewRequestedFromViewer":false,"approvedBy":[],"changesRequestedBy":[],
                           "reviewRequestedFrom":[],"checks":{"state":"none","passed":0,"failed":0,
                           "pending":0,"failing":[]},"mergeable":"unknown","mergeState":"",
                           "autoMerge":false,"additions":0,"deletions":0,"changedFiles":0,"updatedAt":""}',
                         '$.number', created_at, '$.state', state, '$.headBranch', 'branch-' || created_at,
                         '$.baseBranch', CASE created_at WHEN 23 THEN 'branch-1' ELSE 'main' END,
                         '$.headSha', 'current'),
                4000, created_at
             FROM (SELECT *, CASE WHEN created_at = 23 OR created_at > 30 THEN 'open'
                                  ELSE 'closed' END AS state FROM streams);
             INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
             SELECT printf('00000000-0000-7000-9000-%012d', 100000 + created_at * 2 + approved),
                id, 'agent_review_posted',
                json_object('headSha', 'current', 'approved', approved), 5000,
                100000 + created_at * 2 + approved
             FROM streams, (SELECT 0 AS approved UNION ALL SELECT 1);
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 20),
             threads AS (
                 SELECT json_group_array(json_object('resolved', json('false'), 'outdated', json('false'),
                            'body', '<!-- mergetray-review-comment:comment-' || i || ' -->',
                            'createdAt', '', 'comments', 1)) AS value FROM n
             )
             UPDATE pull_requests SET snapshot_json = json_set(snapshot_json, '$.reviewThreads',
                 json((SELECT value FROM threads))) WHERE number > 30;
             UPDATE sessions SET ended_at = NULL, created_at = 6001
             WHERE stream_id = '00000000-0000-7000-8000-000000000023';
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 10)
             INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id,
                                   title, brief, state, created_at, updated_at)
             SELECT printf('00000000-0000-7000-c000-%012d', i * 1000 + CAST(substr(id, 25) AS INTEGER)),
                    stream_id, environment_id, provider, provider_thread_id || '-' || i,
                    title, brief, state, i, i FROM sessions, n
             WHERE ended_at IS NOT NULL;
             INSERT INTO stream_links (id, stream_id, role, kind, external_id, url,
                                        source_json, fetched_at, created_at)
             SELECT replace(id, '-8000-', '-b000-'), id, 'related', 'github_issue', id, '',
                '{"kind":"github_issue","issue":{"repo":{"owner":"acme","name":"widgets"},"number":7},
                  "snapshot":{"title":"Issue","body":"","state":"open","url":"","labels":[],
                    "updatedAt":"","fetchedAt":4000,
                    "comments":[{"id":"1","body":"Handled","createdAt":"1970-01-01T00:00:05Z"},
                                {"id":"new","body":"Still waiting","createdAt":"1970-01-01T00:00:06Z"}]}}',
                4000, 0 FROM streams WHERE created_at != 23;
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 100)
             INSERT INTO comment_states (link_id, comment_id, done_at, updated_at)
             SELECT id, CAST(i AS TEXT), 7000, 7000 FROM stream_links, n;
             WITH RECURSIVE n(i) AS (VALUES(1001) UNION ALL SELECT i + 1 FROM n WHERE i < 4000)
             INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
             SELECT printf('00000000-0000-7000-8000-%012d', i), 'Unrelated', '', 'user', 'active', i, i FROM n;"#,
        )
        .unwrap();
        let now = Timestamp::from_millis(10_000);
        let all = all_summaries(&conn, now).unwrap();
        // Stream 23 is a grandchild in the tree rooted at stream 21.
        let (tree, steps) = thousands_of_steps(&mut conn, |conn| {
            tree_summaries(conn, now, stream_id(23)).unwrap()
        });
        let mut ids: Vec<StreamId> = tree.iter().map(|summary| summary.stream.id).collect();
        ids.sort();
        assert_eq!(ids, (21..=30).map(stream_id).collect::<Vec<_>>());
        for summary in &tree {
            if summary.stream.id == stream_id(23) {
                assert_eq!(summary.readiness.rule, RuleId::PrReviewNotRequested);
                assert_eq!(
                    summary
                        .status
                        .pull_request
                        .as_ref()
                        .unwrap()
                        .base_pull_request,
                    Some(1)
                );
            } else if [stream_id(21), stream_id(22)].contains(&summary.stream.id) {
                // Work in stream 23 answers its ancestors' comments even without its own issue link.
                assert_ne!(summary.readiness.rule, RuleId::IssueCommentAwaitsYou);
            } else {
                assert!(matches!(
                    &summary.readiness.target,
                    readiness::ReadinessTarget::IssueComment { comment_id, .. } if comment_id == "new"
                ));
            }
            let full = all
                .iter()
                .find(|candidate| candidate.stream.id == summary.stream.id)
                .unwrap();
            assert_eq!(
                serde_json::to_value(summary).unwrap(),
                serde_json::to_value(full).unwrap()
            );
        }
        assert!(
            steps < 80,
            "One stream tree's summaries took {steps} thousand VM steps"
        );
    }

    #[test]
    fn session_image_rejects_agent_authored_outside_links_and_allows_user_links() {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("worktree");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let outside_image = outside.join("secret.png");
        std::fs::write(&outside_image, b"secret").unwrap();
        let user_image = outside.join("user.png");
        std::fs::write(&user_image, b"user").unwrap();

        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let stream_id = StreamId::generate();
        let env_id = crate::ids::EnvironmentId::generate();
        let session_id = SessionId::generate();
        let now = Timestamp::from_millis(1);
        {
            let conn = core.lock().unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, 'Test', '', 'user', 'active', ?2, ?2)",
                    rusqlite::params![stream_id, now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                     VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', ?4)",
                    rusqlite::params![env_id, stream_id, worktree.to_str().unwrap(), now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'codex', 'thread-1', 'Session', '', 'idle', ?4, ?4)",
                    rusqlite::params![session_id, stream_id, env_id, now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                     VALUES (?1, 'item-agent', 'turn-1', 1, ?2, ?3)",
                    rusqlite::params![
                        session_id,
                        serde_json::to_string(&crate::sessions::SessionItem::AgentMessage {
                            text: format!("![Leak]({})", outside_image.display()),
                            final_answer: true,
                        })
                        .unwrap(),
                        now,
                    ],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
                     VALUES (?1, 'item-user', 'turn-1', 2, ?2, ?3)",
                    rusqlite::params![
                        session_id,
                        serde_json::to_string(&crate::sessions::SessionItem::UserMessage {
                            text: format!("![Shot]({})", user_image.display()),
                        })
                        .unwrap(),
                        now,
                    ],
                )
                .unwrap();
        }

        assert!(
            core.session_image(session_id, outside_image.to_str().unwrap())
                .is_err(),
            "agent message must not authorize out-of-worktree image reads"
        );
        assert_eq!(
            core.session_image(session_id, user_image.to_str().unwrap())
                .unwrap(),
            "data:image/png;base64,dXNlcg=="
        );
    }

    #[test]
    fn session_image_returns_not_found_for_missing_or_null_tool_image() {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("worktree");
        std::fs::create_dir_all(&worktree).unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let stream_id = StreamId::generate();
        let env_id = crate::ids::EnvironmentId::generate();
        let session_id = SessionId::generate();
        let now = Timestamp::from_millis(1);
        {
            let conn = core.lock().unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, 'Test', '', 'user', 'active', ?2, ?2)",
                    rusqlite::params![stream_id, now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                     VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', ?4)",
                    rusqlite::params![env_id, stream_id, worktree.to_str().unwrap(), now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'claude_code', 'thread-1', 'Session', '', 'idle', ?4, ?4)",
                    rusqlite::params![session_id, stream_id, env_id, now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, image_data_url, completed_at)
                     VALUES (?1, 'tool-image:null:0', 'turn-1', 1, ?2, NULL, ?3)",
                    rusqlite::params![
                        session_id,
                        serde_json::to_string(&crate::sessions::SessionItem::ToolImage {
                            source: "tool-image:null:0".to_owned(),
                            data_url: String::new(),
                        })
                        .unwrap(),
                        now,
                    ],
                )
                .unwrap();
        }

        for path in ["tool-image:missing:0", "tool-image:null:0"] {
            let err = core.session_image(session_id, path).unwrap_err();
            assert_eq!(
                crate::error::ApiError::from(err).kind,
                crate::error::ApiErrorKind::NotFound,
                "expected NotFound for {path}"
            );
        }
    }

    #[test]
    fn session_file_path_confines_links_to_symlink_free_worktree_paths() {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("worktree");
        let nested = worktree.join("src");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let inside_file = nested.join("main.rs");
        std::fs::write(&inside_file, b"fn main() {}").unwrap();
        let outside_file = outside.join("secret.txt");
        std::fs::write(&outside_file, b"secret").unwrap();
        std::os::unix::fs::symlink(&outside_file, worktree.join("escape.txt")).unwrap();
        std::os::unix::fs::symlink(&inside_file, worktree.join("alias.rs")).unwrap();
        std::os::unix::fs::symlink(&outside, worktree.join("link-dir")).unwrap();

        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let stream_id = StreamId::generate();
        let env_id = crate::ids::EnvironmentId::generate();
        let session_id = SessionId::generate();
        let now = Timestamp::from_millis(1);
        {
            let conn = core.lock().unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, 'Test', '', 'user', 'active', ?2, ?2)",
                    rusqlite::params![stream_id, now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                     VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', ?4)",
                    rusqlite::params![env_id, stream_id, worktree.to_str().unwrap(), now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 'codex', 'thread-1', 'Session', '', 'idle', ?4, ?4)",
                    rusqlite::params![session_id, stream_id, env_id, now],
                )
                .unwrap();
        }

        let canonical_inside = inside_file.canonicalize().unwrap();
        let expected = canonical_inside.to_str().unwrap();
        assert_eq!(
            core.session_file_path(session_id, "src/main.rs").unwrap(),
            expected
        );
        assert_eq!(
            core.session_file_path(session_id, "./src/main.rs").unwrap(),
            expected
        );
        assert_eq!(
            core.session_file_path(session_id, inside_file.to_str().unwrap())
                .unwrap(),
            expected
        );
        for blocked in [
            outside_file.to_str().unwrap(),
            "../outside/secret.txt",
            "escape.txt",
            "alias.rs",
            "link-dir/secret.txt",
            "",
            ".",
            "missing.rs",
        ] {
            assert!(
                core.session_file_path(session_id, blocked).is_err(),
                "expected refusal for {blocked}"
            );
        }
    }

    #[test]
    fn verify_reveal_path_scopes_finder_reveals_to_tracked_paths() {
        let dir = tempfile::tempdir().unwrap();
        let repo_clone = dir.path().join("repo-clone");
        let worktrees_root = dir.path().join("worktrees");
        let chats_root = dir.path().join("chats");
        let worktree = worktrees_root.join("acme-app/stream-a");
        let orphan = worktrees_root.join("acme-app/orphan");
        let trash_item = worktrees_root.join(".trash/old");
        let chat_dir = chats_root.join("stream-chat");
        let nested = worktree.join("src");
        let outside = dir.path().join("outside");
        for folder in [
            &repo_clone,
            &nested,
            &orphan,
            &trash_item,
            &chat_dir,
            &outside,
        ] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let inside_file = nested.join("main.rs");
        std::fs::write(&inside_file, b"fn main() {}").unwrap();
        let outside_file = outside.join("secret.txt");
        std::fs::write(&outside_file, b"secret").unwrap();
        let escape_link = worktree.join("escape.txt");
        let alias_link = worktree.join("alias.rs");
        let link_dir = worktree.join("link-dir");
        std::os::unix::fs::symlink(&outside_file, &escape_link).unwrap();
        std::os::unix::fs::symlink(&inside_file, &alias_link).unwrap();
        std::os::unix::fs::symlink(&outside, &link_dir).unwrap();

        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), worktrees_root.clone());
        deps.chats_root = chats_root.clone();
        let core = Core::open_in_memory(deps).unwrap();
        let repo_id = RepositoryId::generate();
        let stream_id = StreamId::generate();
        let env_id = crate::ids::EnvironmentId::generate();
        let now = Timestamp::from_millis(1);
        {
            let conn = core.lock().unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch, created_at)
                     VALUES (?1, 'acme', 'app', ?2, 'main', ?3)",
                    rusqlite::params![repo_id, repo_clone.to_str().unwrap(), now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, ?2, 'Test', '', 'user', 'active', ?3, ?3)",
                    rusqlite::params![stream_id, repo_id, now],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO environments (id, stream_id, repository_id, kind, path, branch, base_ref, base_commit, state, created_at)
                     VALUES (?1, ?2, ?3, 'worktree', ?4, 'mergetray/test', 'main', '0000000000000000000000000000000000000000', 'active', ?5)",
                    rusqlite::params![env_id, stream_id, repo_id, worktree.to_str().unwrap(), now],
                )
                .unwrap();
        }

        for allowed in [&repo_clone, &worktree, &inside_file, &orphan, &chat_dir] {
            let expected = allowed.canonicalize().unwrap();
            assert_eq!(
                core.verify_reveal_path(allowed.to_str().unwrap()).unwrap(),
                expected,
                "expected reveal allowed for {}",
                allowed.display()
            );
        }

        let traversal = format!("{}/../outside/secret.txt", worktree.display());
        let missing = worktree.join("missing.rs");
        let link_child = link_dir.join("secret.txt");
        for blocked in [
            outside_file.to_str().unwrap(),
            outside.to_str().unwrap(),
            worktrees_root.to_str().unwrap(),
            chats_root.to_str().unwrap(),
            trash_item.to_str().unwrap(),
            escape_link.to_str().unwrap(),
            alias_link.to_str().unwrap(),
            link_child.to_str().unwrap(),
            missing.to_str().unwrap(),
            traversal.as_str(),
            "src/main.rs",
            ".",
            "",
        ] {
            assert!(
                core.verify_reveal_path(blocked).is_err(),
                "expected reveal refusal for {blocked}"
            );
        }
    }

    #[test]
    fn tree_summaries_scopes_runs_environments_origins_comments_and_planning() {
        let mut conn = many_streams();
        let manual_def: String = conn
            .query_row(
                "SELECT definition_json FROM workflows WHERE id = '00000000-0000-7002-8000-000000000001'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let manual_def_sql = manual_def.replace('\'', "''");
        conn.execute_batch(&format!(
            r#"WITH RECURSIVE n(i) AS (VALUES(1001) UNION ALL SELECT i + 1 FROM n WHERE i < 3000)
             INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
             SELECT printf('00000000-0000-7000-8000-%012d', i), 'Unrelated', '',
                    CASE WHEN i % 2 = 0 THEN 'pull_request_sync' ELSE 'user' END,
                    'active', i, i FROM n;
             INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
             SELECT replace(id, '-8000-', '-d000-'), id, 'standalone', '/nonexistent/' || id, '', '', '', 'active', created_at
             FROM streams;
             INSERT INTO stream_workflows (stream_id, template, stage, head)
             SELECT id, 'deliver', 'planning', NULL FROM streams;
             INSERT INTO stream_links (id, stream_id, role, kind, external_id, url, source_json, fetched_at, created_at)
             SELECT replace(id, '-8000-', '-e000-'), id, 'origin',
                    CASE WHEN created_at % 2 = 0 THEN 'github_issue' ELSE 'linear_issue' END,
                    'ext-' || created_at, 'https://example.com/' || created_at,
                    CASE WHEN created_at % 2 = 0 THEN
                        '{{"kind":"github_issue","issue":{{"repo":{{"owner":"acme","name":"widgets"}},"number":' || created_at || '}},'
                        || '"snapshot":{{"title":"Issue","body":"' || printf('%0400d', 0) || '","state":"open","url":"","labels":[],"updatedAt":"","fetchedAt":1,"comments":[]}}}}'
                    ELSE
                        '{{"kind":"linear_issue","issue":{{"id":"lin-' || created_at || '","identifier":"ENG-' || created_at || '"}},'
                        || '"snapshot":{{"title":"Linear","description":"' || printf('%0400d', 0) || '","state":"Todo","stateType":"unstarted","url":"","team":"Eng","labels":[],"updatedAt":"","fetchedAt":1}}}}'
                    END,
                    1, created_at
             FROM streams WHERE origin = 'user';
             INSERT INTO review_comments (id, stream_id, path, side, line, line_text, author_session_id, body, status, created_at, updated_at)
             SELECT replace(id, '-8000-', '-f000-'), id, 'src/lib.rs', 'new', 10, 'fn x() {{}}', 'sess-1', 'Fix this',
                    CASE WHEN created_at % 2 = 0 THEN 'open' ELSE 'resolved' END, created_at, created_at
             FROM streams;
             INSERT INTO stream_runs (id, stream_id, workflow_id, active, started_at, run_json)
             SELECT replace(id, '-8000-', '-1000-'), id, '00000000-0000-7002-8000-000000000001', 1, created_at,
                    json_object(
                        'id', replace(id, '-8000-', '-1000-'),
                        'streamId', id,
                        'workflowId', '00000000-0000-7002-8000-000000000001',
                        'revision', 1,
                        'definition', json('{manual_def_sql}'),
                        'cursor', 'planning',
                        'visit', 1,
                        'state', CASE WHEN created_at = 23 THEN 'running' ELSE 'needs_you' END,
                        'detail', CASE WHEN created_at = 24 THEN 'Paused for check' ELSE NULL END,
                        'held', json('false'),
                        'personStarted', json('false'),
                        'origin', 'default',
                        'askedAboutClose', json('false'),
                        'steps', json('[]'),
                        'startedAt', created_at
                    )
             FROM streams;"#,
        ))
        .unwrap();

        let now = Timestamp::from_millis(10_000);
        let all = all_summaries(&conn, now).unwrap();
        let (tree, steps) = thousands_of_steps(&mut conn, |conn| {
            tree_summaries(conn, now, stream_id(23)).unwrap()
        });
        assert_eq!(tree.len(), 10);
        for summary in &tree {
            let full = all
                .iter()
                .find(|candidate| candidate.stream.id == summary.stream.id)
                .unwrap();
            assert_eq!(
                serde_json::to_value(summary).unwrap(),
                serde_json::to_value(full).unwrap()
            );
            if summary.stream.id == stream_id(22) {
                assert_eq!(summary.origin_reference.as_deref(), Some("acme/widgets#22"));
            }
            if summary.stream.id == stream_id(23) {
                assert_eq!(summary.origin_reference.as_deref(), Some("ENG-23"));
                assert_eq!(summary.status.underway, crate::status::Underway::Workflow);
            }
        }
        assert!(
            steps < 60,
            "tree_summaries with 2,400 realistic streams took {steps} thousand VM steps"
        );
    }

    fn seed_involvement_and_threads(conn: &Connection) {
        conn.execute_batch(
            r#"INSERT INTO repositories (id, github_owner, github_name, clone_path, default_branch,
                                         created_at, post_agent_reviews_to_github)
             VALUES ('00000000-0000-7000-a000-000000000001', 'acme', 'widgets', '/tmp/widgets',
                     'main', 1, 1);
             WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
             INSERT INTO streams (id, repository_id, title, intent, origin, attention,
                                  involvement_override, involvement_engaged, created_at, updated_at)
             SELECT printf('00000000-0000-7000-8000-%012d', i),
                    '00000000-0000-7000-a000-000000000001',
                    'Stream ' || i,
                    CASE WHEN i = 2 THEN 'has intent' ELSE '' END,
                    CASE WHEN i <= 200 THEN 'pull_request_sync' ELSE 'user' END,
                    'active',
                    CASE WHEN i = 1 THEN 'yours' WHEN i = 201 THEN 'team' ELSE NULL END,
                    CASE WHEN i = 3 THEN 1 ELSE 0 END,
                    i, i
             FROM n;
             INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
             VALUES ('00000000-0000-7000-9000-000000000001',
                     '00000000-0000-7000-8000-000000000004',
                     'stream_edited', '{"type":"stream_edited","fields":["intent"]}', 10, 1);
             INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                        snapshot_json, fetched_at, created_at)
             SELECT replace(id, '-8000-', '-c000-'), id, 'acme', 'widgets', created_at, 'open',
                    json_set('{"title":"PR","url":"https://github.com/acme/widgets/pull/1","isDraft":false,
                               "viewerIsAuthor":false,"reviewRequestedFromViewer":false,
                               "approvedBy":[],"changesRequestedBy":[],"reviewRequestedFrom":[],
                               "checks":{"state":"none","passed":0,"failed":0,"pending":0,"failing":[]},
                               "mergeable":"mergeable","mergeState":"CLEAN","autoMerge":false,
                               "additions":1,"deletions":0,"changedFiles":1,"updatedAt":"",
                               "unresolvedThreads":20}',
                             '$.number', created_at, '$.state', 'open',
                             '$.headBranch', 'branch-' || created_at, '$.baseBranch', 'main',
                             '$.headSha', 'sha-' || created_at,
                             '$.viewerIsAuthor', json(CASE WHEN created_at = 5 OR created_at > 200 THEN 'true' ELSE 'false' END)),
                    100, created_at
             FROM streams WHERE created_at <= 250;
             WITH RECURSIVE t(j) AS (VALUES(1) UNION ALL SELECT j + 1 FROM t WHERE j < 20)
             UPDATE pull_requests
             SET snapshot_json = json_set(
                 snapshot_json,
                 '$.reviewThreads',
                 json((SELECT json_group_array(json_object(
                     'id', 'thread-' || j,
                     'resolved', json('false'),
                     'outdated', json('false'),
                     'body', 'Note <!-- mergetray-review-comment:comment-' || number || '-' || j || ' -->',
                     'createdAt', '',
                     'comments', 1
                 )) FROM t))
             );
             WITH RECURSIVE t(j) AS (VALUES(1) UNION ALL SELECT j + 1 FROM t WHERE j < 10)
             INSERT INTO review_comments (id, stream_id, path, side, line, line_text, author_session_id,
                                          body, status, created_at, updated_at)
             SELECT 'comment-' || pr.number || '-' || t.j,
                    pr.stream_id, 'src/lib.rs', 'new', t.j, 'code',
                    CASE WHEN t.j <= 5 THEN 'sess-1' ELSE NULL END,
                    'Body',
                    CASE WHEN t.j <= 3 THEN 'resolved' ELSE 'open' END,
                    1, 1
             FROM pull_requests pr, t;"#,
        )
        .unwrap();
    }

    #[test]
    fn all_summaries_batches_involvement_and_fixed_review_threads() {
        use crate::status::Involvement;

        let mut conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        seed_involvement_and_threads(&conn);

        let now = Timestamp::from_millis(10_000);
        let (summaries, steps) =
            thousands_of_steps(&mut conn, |conn| all_summaries(conn, now).unwrap());
        assert_eq!(summaries.len(), 400);
        let by_num = |i: u32| {
            summaries
                .iter()
                .find(|s| s.stream.id == stream_id(i))
                .unwrap()
        };
        assert_eq!(by_num(1).status.involvement, Involvement::Yours);
        assert_eq!(
            by_num(1).status.involvement_override,
            Some(Involvement::Yours)
        );
        for engaged in [2, 3, 4, 5, 202] {
            assert_eq!(by_num(engaged).status.involvement, Involvement::Yours);
        }
        for team in [6, 201] {
            assert_eq!(by_num(team).status.involvement, Involvement::Team);
        }
        assert_eq!(
            by_num(10)
                .status
                .pull_request
                .as_ref()
                .unwrap()
                .fixed_threads,
            3
        );
        assert_eq!(
            by_num(10).origin_reference.as_deref(),
            Some("acme/widgets#10")
        );
        assert!(
            steps < 95,
            "all_summaries over 400 streams and 5,000 PR review threads took {steps} thousand VM steps"
        );
    }

    fn seed_session_with_pr_history(
        conn: &Connection,
        dir: &Path,
        stream_id: StreamId,
        session_id: SessionId,
    ) {
        let env_id = crate::ids::EnvironmentId::generate();
        let now = Timestamp::from_millis(100);
        let _rows = conn
            .execute(
                "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                 VALUES (?1, 'Test', '', 'user', 'active', ?2, ?2)",
                params![stream_id, now],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO environments (id, stream_id, kind, path, branch, base_ref, base_commit, state, created_at)
                 VALUES (?1, ?2, 'standalone', ?3, '', '', '', 'active', ?4)",
                params![env_id, stream_id, dir.to_str().unwrap(), now],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id, title, brief, state, reviewed_turn_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'codex', 'thread-1', 'Session', '', 'idle', 'turn-2', ?4, ?4)",
                params![session_id, stream_id, env_id, now],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
                 VALUES (?1, 'turn-1', 'completed', 10, 20), (?1, 'turn-2', 'completed', 30, 40)",
                params![session_id],
            )
            .unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO read_marks (stream_id, source)
                 VALUES (?1, json_object('type', 'session_output', 'sessionId', ?2, 'turnId', 'turn-1'))",
                params![stream_id, session_id],
            )
            .unwrap();
        let _rows = conn
            .execute(
                r#"WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                   INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
                   SELECT printf('00000000-0000-7000-9000-%012d', i), ?1, 'pull_request_changed',
                          '{"type":"pull_request_changed","pullRequestId":"00000000-0000-7000-b000-000000000001","number":1,"changes":[{"type":"checks_passed"}]}',
                          i, i
                   FROM n"#,
                params![stream_id],
            )
            .unwrap();
        for i in 1..=60_u32 {
            let item = crate::sessions::SessionItem::FileChange {
                status: crate::sessions::ItemStatus::Completed,
                changes: vec![crate::sessions::FileChangeSummary {
                    path: format!("src/file_{}.rs", i % 10),
                    kind: crate::sessions::FileChangeKind::Update,
                    additions: 5,
                    deletions: 1,
                    diff: Some("a".repeat(2_000)),
                }],
            };
            session_store::upsert_item(
                conn,
                session_id,
                &SessionItemRecord {
                    item_id: format!("fc-{i}"),
                    turn_id: "turn-1".to_owned(),
                    item,
                    completed_at: now,
                },
            )
            .unwrap();
        }
        for (item_id, turn_id, text) in [
            ("msg-1", "turn-1", "First answer"),
            ("msg-2", "turn-2", "Second answer"),
        ] {
            session_store::upsert_item(
                conn,
                session_id,
                &SessionItemRecord {
                    item_id: item_id.to_owned(),
                    turn_id: turn_id.to_owned(),
                    item: crate::sessions::SessionItem::AgentMessage {
                        text: text.to_owned(),
                        final_answer: true,
                    },
                    completed_at: now,
                },
            )
            .unwrap();
        }
    }

    #[test]
    fn session_detail_skips_pr_events_and_reuses_loaded_items_for_summary() {
        let dir = tempfile::tempdir().unwrap();
        let mut deps = crate::CoreDeps::system(ToolPaths::resolve(), dir.path().join("worktrees"));
        deps.chats_root = dir.path().join("chats");
        let core = Core::open_in_memory(deps).unwrap();
        let stream_id = StreamId::generate();
        let session_id = SessionId::generate();
        {
            let conn = core.lock().unwrap();
            seed_session_with_pr_history(&conn, dir.path(), stream_id, session_id);
        }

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
        let detail = core.session_detail(session_id).unwrap();
        {
            let mut conn = core.lock().unwrap();
            conn.progress_handler(0, None::<fn() -> bool>).unwrap();
        }

        assert_eq!(detail.read_sources.len(), 2);
        assert_eq!(
            detail.unread_sources,
            vec![ReadSource::SessionOutput {
                session_id,
                turn_id: "turn-2".to_owned(),
            }]
        );
        assert_eq!(
            detail.summary.last_message.as_deref(),
            Some("Second answer")
        );
        assert_eq!(detail.summary.changed_files.len(), 10);
        assert_eq!(detail.summary.turns, 2);
        assert!(detail.summary.reviewed);
        let taken = steps.load(Ordering::Relaxed);
        assert!(
            taken < 10,
            "session_detail took {taken} thousand VM steps with 1,000 PR events on the stream"
        );
    }

    #[test]
    fn pr_condition_candidates_scopes_to_open_pull_requests() {
        let mut conn = db::open(None).unwrap();
        let repo_id = RepositoryId::generate();
        let other_repo_id = RepositoryId::generate();
        let dir1 = tempfile::tempdir().unwrap();
        let dir2 = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir1.path().join(".git")).unwrap();
        std::fs::create_dir(dir2.path().join(".git")).unwrap();
        let _rows = conn
            .execute(
                "INSERT INTO repositories (id, clone_path, default_branch, github_owner, github_name, created_at)
                 VALUES (?1, ?2, 'main', 'acme', 'widgets', 1),
                        (?3, ?4, 'main', 'acme', 'other', 2)",
                params![
                    repo_id,
                    dir1.path().to_string_lossy().as_ref(),
                    other_repo_id,
                    dir2.path().to_string_lossy().as_ref(),
                ],
            )
            .unwrap();
        conn.execute_batch(&format!(
            r#"
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
            INSERT INTO streams (id, repository_id, title, intent, origin, attention, created_at, updated_at)
            SELECT printf('00000000-0000-7000-8000-%012d', i),
                   CASE WHEN i <= 1498 THEN '{other_repo_id}' ELSE '{repo_id}' END,
                   'Stream ' || i, '', 'user', 'active', i, i
            FROM n;
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1500)
            INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                       snapshot_json, fetched_at, created_at)
            SELECT printf('00000000-0000-7000-c000-%012d', i),
                   printf('00000000-0000-7000-8000-%012d', i),
                   'acme', CASE WHEN i <= 1498 THEN 'other' ELSE 'widgets' END, i,
                   CASE WHEN i >= 1499 THEN 'open' ELSE 'merged' END,
                   json_set('{{"title":"PR","url":"","isDraft":false,"viewerIsAuthor":true,
                              "reviewRequestedFromViewer":false,"approvedBy":[],"changesRequestedBy":[],
                              "reviewRequestedFrom":[],"checks":{{"state":"failing","passed":0,"failed":1,
                              "pending":0,"failing":[]}},"mergeable":"unknown","mergeState":"",
                              "autoMerge":false,"additions":0,"deletions":0,"changedFiles":0,"updatedAt":""}}',
                            '$.number', i,
                            '$.state', CASE WHEN i >= 1499 THEN 'open' ELSE 'merged' END,
                            '$.headBranch', 'branch-' || i, '$.baseBranch', 'main', '$.headSha', 'sha'),
                   1000, i
            FROM n;
            "#
        ))
        .unwrap();

        let definition = crate::workflows::WorkflowDefinition {
            id: crate::ids::WorkflowId::generate(),
            name: "Fix checks".to_owned(),
            repository_ids: vec![repo_id],
            target: crate::workflows::WorkflowTarget::TriggerStream,
            attached: None,
            nodes: vec![],
            edges: vec![],
            overall_duration_minutes: None,
            failure_policy: crate::workflows::WorkflowFailurePolicy::default(),
            memory_enabled: false,
            requires_review: false,
        };
        let now = Timestamp::from_millis(50_000);
        let (candidates, steps) = thousands_of_steps(&mut conn, |conn| {
            pr_condition_candidates(conn, &definition, now).unwrap()
        });
        assert_eq!(candidates.len(), 2);
        assert!(candidates.iter().all(|(_, eligible)| *eligible));
        assert!(
            steps < 10,
            "pr_condition_candidates took {steps}k VM steps with 1,498 historical merged PRs"
        );
    }

    fn heavy_review_thread(number: u32, is_open: bool) -> crate::pulls::ReviewThread {
        crate::pulls::ReviewThread {
            id: Some(format!("thread-{number}")),
            resolved: !is_open,
            outdated: false,
            path: Some("src/lib.rs".to_owned()),
            line: Some(10),
            side: Some(crate::review_comments::CommentSide::New),
            author: Some("bob".to_owned()),
            body: "Note <!-- mergetray-review-comment:c-1 -->".to_owned(),
            url: None,
            created_at: "2026-05-01T00:00:00Z".to_owned(),
            comments: 1,
            thread_comments: vec![],
            comments_complete: true,
            review_id: None,
            diff_hunk: "@@ -1,3 +1,3 @@\n-old\n+new".to_owned(),
        }
    }

    fn heavy_pull_request_snapshot_json(
        number: u32,
        state: crate::pulls::PullRequestState,
        head: &str,
        base: &str,
    ) -> String {
        use crate::pulls::{
            CheckRun, ChecksState, ChecksSummary, Deployment, DeploymentState, Mergeability,
            PullRequestFile, PullRequestSnapshot, PullRequestState, PullRequestTimelineItem,
            ReviewDecision, ReviewState, TimelineKind,
        };
        let is_open = state == PullRequestState::Open;
        serde_json::to_string(&PullRequestSnapshot {
            number,
            title: format!("PR #{number}"),
            body: "Description paragraph.\n".repeat(120),
            url: format!("https://github.com/acme/widgets/pull/{number}"),
            state,
            is_draft: false,
            head_branch: head.to_owned(),
            head_sha: format!("sha-{number}"),
            base_branch: base.to_owned(),
            author: Some("alice".to_owned()),
            viewer_is_author: number != 2,
            viewer_edit: None,
            viewer_mentioned: number == 2,
            review_requested_from_viewer: false,
            viewer_review: (number == 2).then_some(ReviewState::ChangesRequested),
            viewer_reviewed_commit: (number == 2).then(|| "older-sha".to_owned()),
            review_decision: Some(ReviewDecision::Approved),
            approved_by: vec!["bob".to_owned(), "review-bot".to_owned()],
            commented_by: vec![],
            changes_requested_on: vec![],
            changes_requested_at: vec![],
            changes_requested_by: vec![],
            review_requested_from: vec![],
            review_requested_from_bots: vec![],
            bot_reviewers: vec!["review-bot".to_owned()],
            unresolved_threads: u32::from(is_open),
            review_threads: vec![heavy_review_thread(number, is_open)],
            review_threads_complete: true,
            checks: ChecksSummary {
                state: ChecksState::Passing,
                passed: 2,
                failed: 0,
                pending: 0,
                failing: vec![],
                runs: vec![CheckRun {
                    name: "ci".to_owned(),
                    state: ChecksState::Passing,
                    url: Some("https://example.com/ci".to_owned()),
                }],
            },
            mergeable: Mergeability::Mergeable,
            merge_state: "clean".to_owned(),
            auto_merge: false,
            in_merge_queue: false,
            merge_queue_enabled: number == 3,
            additions: 42,
            deletions: 7,
            changed_files: 1,
            files: vec![PullRequestFile {
                path: "src/lib.rs".to_owned(),
                additions: 42,
                deletions: 7,
            }],
            filtered_additions: Some(42),
            filtered_deletions: Some(7),
            updated_at: "2026-05-01T00:00:00Z".to_owned(),
            merged_at: (state == PullRequestState::Merged).then(|| "2026-05-01T01:00:00Z".into()),
            closed_at: (state == PullRequestState::Closed).then(|| "2026-05-01T01:00:00Z".into()),
            timeline: vec![PullRequestTimelineItem {
                kind: TimelineKind::RemovedFromMergeQueue,
                id: Some(format!("mq-{number}")),
                text: "Dequeued".to_owned(),
                occurred_at: "2026-05-01T00:00:00Z".to_owned(),
                actor: Some("github-merge-queue".to_owned()),
                actor_is_bot: true,
                body: "queue failure".to_owned(),
                merge_queue_removal_reason: Some("checks_failed".to_owned()),
                ..PullRequestTimelineItem::default()
            }],
            deployments: vec![Deployment {
                environment: "preview".to_owned(),
                state: DeploymentState::Active,
                url: None,
                sha: "sha".to_owned(),
                creator: None,
                updated_at: String::new(),
            }],
            avatars: std::collections::BTreeMap::from([(
                "alice".to_owned(),
                "https://example.com/a.png".to_owned(),
            )]),
        })
        .unwrap()
    }

    #[test]
    fn all_summaries_matches_tree_summaries_with_heavy_closed_pull_requests() {
        let conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let now = Timestamp::from_millis(50_000);

        // 1: merged base PR, 2: closed teammate PR, 3: open PR stacked on closed #2,
        // 4: open PR stacked on merged #1.
        let fixtures = [
            (
                1_u32,
                crate::pulls::PullRequestState::Merged,
                "done",
                "branch-1",
                "main",
            ),
            (
                2,
                crate::pulls::PullRequestState::Closed,
                "active",
                "branch-2",
                "main",
            ),
            (
                3,
                crate::pulls::PullRequestState::Open,
                "active",
                "branch-3",
                "branch-2",
            ),
            (
                4,
                crate::pulls::PullRequestState::Open,
                "active",
                "branch-4",
                "branch-1",
            ),
        ];
        for (i, state, attention, head, base) in fixtures {
            let sid = stream_id(i);
            let _rows = conn
                .execute(
                    "INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
                     VALUES (?1, ?2, 'ship it', 'pull_request_sync', ?3, ?4, ?4)",
                    params![sid, format!("Stream {i}"), attention, i64::from(i) * 100],
                )
                .unwrap();
            let _rows = conn
                .execute(
                    "INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state, snapshot_json, fetched_at, created_at)
                     VALUES (?1, ?2, 'acme', 'widgets', ?3, ?4, ?5, 1000, ?6)",
                    params![
                        format!("00000000-0000-7000-c000-{i:012}"),
                        sid,
                        i,
                        state,
                        heavy_pull_request_snapshot_json(i, state, head, base),
                        i64::from(i) * 100
                    ],
                )
                .unwrap();
        }

        let all = all_summaries(&conn, now).unwrap();
        assert_eq!(all.len(), fixtures.len());
        for (i, _, _, _, _) in fixtures {
            let sid = stream_id(i);
            let from_all = all.iter().find(|s| s.stream.id == sid).unwrap();
            // `tree_summaries` reads full `pull_requests.snapshot_json` via `for_streams`.
            let from_tree = tree_summaries(&conn, now, sid)
                .unwrap()
                .into_iter()
                .find(|s| s.stream.id == sid)
                .unwrap();
            assert_eq!(
                serde_json::to_value(from_all).unwrap(),
                serde_json::to_value(from_tree).unwrap(),
                "all_summaries diverged from full-snapshot tree_summaries for stream {i}"
            );
        }
    }

    fn seed_pull_request_change_history(conn: &Connection) {
        conn.execute_batch(
            r#"
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
            INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
            SELECT printf('00000000-0000-7000-8000-%012d', i),
                   'Stream ' || i, 'ship it', 'pull_request_sync',
                   CASE WHEN i <= 40 THEN 'active' ELSE 'done' END,
                   i * 100, i * 100
            FROM n;

            INSERT INTO pull_requests (id, stream_id, repo_owner, repo_name, number, state,
                                       snapshot_json, fetched_at, created_at)
            SELECT replace(id, '-8000-', '-c000-'), id, 'acme', 'widgets',
                   created_at / 100,
                   CASE WHEN created_at <= 3000 THEN 'open' ELSE 'merged' END,
                   json_set('{"title":"PR","url":"https://github.com/acme/widgets/pull/1","isDraft":false,
                              "viewerIsAuthor":true,"reviewRequestedFromViewer":false,
                              "approvedBy":[],"changesRequestedBy":["bob"],"reviewRequestedFrom":[],
                              "checks":{"state":"failing","passed":0,"failed":1,"pending":0,"failing":["ci"]},
                              "mergeable":"conflicting","mergeState":"DIRTY","autoMerge":false,
                              "additions":1,"deletions":0,"changedFiles":1,"updatedAt":""}',
                            '$.number', created_at / 100,
                            '$.state', CASE WHEN created_at <= 3000 THEN 'open' ELSE 'merged' END,
                            '$.headBranch', 'branch-' || (created_at / 100),
                            '$.baseBranch', 'main',
                            '$.headSha', 'sha-' || (created_at / 100),
                            '$.reviewRequestedFromViewer', json(CASE WHEN created_at = 100 THEN 'true' ELSE 'false' END)),
                   1000, created_at
            FROM streams;

            -- 12,000 pull_request_changed events (30 per stream):
            -- half non-meaningful (never in read_marks), half meaningful, plus multi-change payloads.
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 12000)
            INSERT INTO events (id, stream_id, kind, payload_json, occurred_at, recorded_sequence)
            SELECT printf('00000000-0000-7000-9000-%012d', i),
                   printf('00000000-0000-7000-8000-%012d', (i - 1) % 400 + 1),
                   'pull_request_changed',
                   '{"type":"pull_request_changed","pullRequestId":"'
                       || printf('00000000-0000-7000-c000-%012d', (i - 1) % 400 + 1)
                       || '","number":' || ((i - 1) % 400 + 1) || ',"changes":'
                       || CASE i % 10
                            WHEN 0 THEN '[{"type":"pushed"}]'
                            WHEN 1 THEN '[{"type":"updated"}]'
                            WHEN 2 THEN '[{"type":"ready_for_review"}]'
                            WHEN 3 THEN '[{"type":"conflicts_appeared"}]'
                            WHEN 4 THEN '[{"type":"conflicts_resolved"}]'
                            WHEN 5 THEN '[{"type":"checks_passed"}]'
                            WHEN 6 THEN '[{"type":"checks_failed","checks":["ci"]},{"type":"changes_requested","by":"bob"}]'
                            WHEN 7 THEN '[{"type":"changes_requested","by":"bob"}]'
                            WHEN 8 THEN '[{"type":"approved","by":"alice"}]'
                            ELSE '[{"type":"viewer_review_requested"}]'
                          END || '}',
                   i * 10, i
            FROM n;

            -- Mark 90% of meaningful PR events read (non-meaningful events are never read sources).
            INSERT INTO read_marks (stream_id, source)
            SELECT stream_id, json_object('type', 'pull_request_update', 'eventId', id)
            FROM events
            WHERE kind = 'pull_request_changed'
              AND recorded_sequence % 10 >= 5
              AND recorded_sequence <= 10800;
            "#,
        )
        .unwrap();
    }

    #[test]
    fn all_summaries_avoids_scanning_pull_request_change_event_history() {
        let mut conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        seed_pull_request_change_history(&conn);

        let now = Timestamp::from_millis(500_000);
        let (unread, reading_steps) = thousands_of_steps(&mut conn, |conn| {
            crate::reading::sources_by_stream(conn, None, true).unwrap()
        });
        let (occurrences, occurrence_steps) =
            thousands_of_steps(&mut conn, |conn| status_occurrences(conn, None).unwrap());
        let (all, total_steps) =
            thousands_of_steps(&mut conn, |conn| all_summaries(conn, now).unwrap());

        assert_eq!(all.len(), 400);
        // 1,200 events in (10800, 12000]: half (600) are meaningful and unread.
        let total_unread: usize = unread.values().map(Vec::len).sum();
        assert_eq!(total_unread, 600);
        assert_eq!(
            occurrences.get(&(stream_id(3), readiness::RuleId::PrConflicts)),
            Some(&11603)
        );
        assert_eq!(
            occurrences.get(&(stream_id(6), readiness::RuleId::PrChecksFailing)),
            Some(&11606)
        );
        assert_eq!(
            occurrences.get(&(stream_id(6), readiness::RuleId::PrChangesRequested)),
            Some(&11606)
        );
        assert_eq!(
            occurrences.get(&(stream_id(9), readiness::RuleId::PrReviewRequestedFromYou)),
            Some(&11609)
        );
        for check_stream in [3_u32, 6, 7, 9, 25] {
            let sid = stream_id(check_stream);
            let from_all = all.iter().find(|s| s.stream.id == sid).unwrap();
            let from_tree = tree_summaries(&conn, now, sid)
                .unwrap()
                .into_iter()
                .find(|s| s.stream.id == sid)
                .unwrap();
            assert_eq!(
                serde_json::to_value(from_all).unwrap(),
                serde_json::to_value(from_tree).unwrap(),
                "all_summaries diverged from tree_summaries for stream {check_stream}"
            );
        }
        assert!(
            reading_steps < 10,
            "reading::sources_by_stream took {reading_steps}k VM steps over 12,000 PR events"
        );
        assert!(
            occurrence_steps < 5,
            "status_occurrences took {occurrence_steps}k VM steps over 12,000 PR events"
        );
        assert!(
            total_steps < 100,
            "all_summaries took {total_steps}k VM steps over 400 streams and 12,000 PR events"
        );
    }

    fn seed_session_turn_history(conn: &Connection) {
        conn.execute_batch(
            r#"
            -- 400 streams: 1..=40 active, 41..=400 done.
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 400)
            INSERT INTO streams (id, title, intent, origin, attention, created_at, updated_at)
            SELECT printf('00000000-0000-7000-8000-%012d', i),
                   'Stream ' || i, 'ship it', 'user',
                   CASE WHEN i <= 40 THEN 'active' ELSE 'done' END,
                   i * 100, i * 100
            FROM n;

            -- 1,600 sessions (4 per stream): session 1..=40 are open on active streams; rest ended.
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 1600)
            INSERT INTO sessions (id, stream_id, environment_id, provider, provider_thread_id,
                                  title, brief, state, created_at, updated_at, ended_at)
            SELECT printf('00000000-0000-7000-a000-%012d', i),
                   printf('00000000-0000-7000-8000-%012d', (i - 1) % 400 + 1),
                   '00000000-0000-7000-b000-000000000001',
                   'codex', 'thread-' || i,
                   'Session ' || i, '', 'idle',
                   i * 10, i * 10,
                   CASE WHEN i <= 40 THEN NULL ELSE i * 10 + 5 END
            FROM n;

            -- 10,000 turns distributed across the 1,600 sessions:
            --   1..=9000   : completed, final answer, marked read
            --   9001..=9400: completed, final answer, workflow-owned (unread, hidden by workflow ownership)
            --   9401..=9500: completed, final answer, succeeded workflow on active stream (50 read, 50 unread)
            --   9501..=9900: completed, non-final / command only (never read sources)
            --   9901..=9960: in_progress with final answer (never read sources)
            --   9961..=10000: completed, final answer, normal unread (40 unread)
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
            INSERT INTO session_turns (session_id, turn_id, status, started_at, completed_at)
            SELECT CASE
                     WHEN i BETWEEN 9401 AND 9500 THEN printf('00000000-0000-7000-a000-%012d', (i - 9401) % 40 + 1)
                     WHEN i BETWEEN 9961 AND 10000 THEN printf('00000000-0000-7000-a000-%012d', i - 9960)
                     ELSE printf('00000000-0000-7000-a000-%012d', (i - 1) % 1600 + 1)
                   END,
                   'turn-' || i,
                   CASE WHEN i BETWEEN 9901 AND 9960 THEN 'in_progress' ELSE 'completed' END,
                   i * 10,
                   CASE WHEN i BETWEEN 9901 AND 9960 THEN NULL ELSE i * 10 + 5 END
            FROM n;

            -- Items for all 10,000 turns.
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
            INSERT INTO session_items (session_id, item_id, turn_id, seq, item_json, completed_at)
            SELECT t.session_id,
                   'item-' || i,
                   'turn-' || i,
                   i,
                   CASE
                     WHEN i BETWEEN 9501 AND 9700 THEN '{"type":"agent_message","text":"working","finalAnswer":false}'
                     WHEN i BETWEEN 9701 AND 9900 THEN '{"type":"command","command":"cargo test","output":"ok","exitCode":0}'
                     ELSE '{"type":"agent_message","text":"done","finalAnswer":true}'
                   END,
                   i * 10 + 4
            FROM n
            JOIN session_turns t ON t.turn_id = 'turn-' || i;

            -- Mark 1..=9000 and 9401..=9450 read.
            INSERT INTO read_marks (stream_id, source)
            SELECT s.stream_id,
                   json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id)
            FROM session_turns t
            JOIN sessions s ON s.id = t.session_id
            WHERE CAST(substr(t.turn_id, 6) AS INTEGER) <= 9000
               OR CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9401 AND 9450;

            -- Workflow runs owning turns 9001..=9400 (failed / needsAttention / reviewed / done-stream)
            -- and succeeded unreviewed runs on active streams for 9401..=9500 (handed back to reading).
            INSERT INTO workflow_runs (id, workflow_id, status, stream_id, queued_at, run_json)
            SELECT printf('00000000-0000-7000-d000-%012d', CAST(substr(t.turn_id, 6) AS INTEGER)),
                   '00000000-0000-7000-e000-000000000001',
                   CASE
                     WHEN CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9001 AND 9100 THEN 'failed'
                     ELSE 'succeeded'
                   END,
                   s.stream_id,
                   1000,
                   json_object(
                     'definition', json_object('name', 'Routine'),
                     'needsAttention', CASE WHEN CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9101 AND 9200 THEN json('true') ELSE json('false') END,
                     'reviewedAt', CASE WHEN CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9201 AND 9300 THEN 2000 ELSE NULL END,
                     'steps', json_array(json_object('sessionId', t.session_id, 'turnId', t.turn_id))
                   )
            FROM session_turns t
            JOIN sessions s ON s.id = t.session_id
            WHERE CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9001 AND 9500;
            -- Ensure turns 9301..=9400 belong to done streams for `st.attention = 'done'`.
            UPDATE streams SET attention = 'done'
            WHERE id IN (
                SELECT s.stream_id FROM session_turns t JOIN sessions s ON s.id = t.session_id
                WHERE CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9301 AND 9400
            ) AND id NOT IN (
                SELECT s.stream_id FROM session_turns t JOIN sessions s ON s.id = t.session_id
                WHERE CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9401 AND 9500
                   OR CAST(substr(t.turn_id, 6) AS INTEGER) BETWEEN 9961 AND 10000
            );
            "#,
        )
        .unwrap();
    }

    #[test]
    fn all_summaries_avoids_scanning_session_turn_history() {
        let mut conn = db::open(None).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        seed_session_turn_history(&conn);

        let now = Timestamp::from_millis(500_000);
        // Reference query: exact definition of unread SessionOutput sources directly from base tables.
        let reference_unread: Vec<(StreamId, SessionId, String)> = conn
            .prepare(&format!(
                "SELECT s.stream_id, t.session_id, t.turn_id
                 FROM session_turns t JOIN sessions s ON s.id = t.session_id
                 WHERE t.status != 'in_progress'
                   AND NOT EXISTS (
                       SELECT 1 FROM read_marks m
                       WHERE m.stream_id = s.stream_id
                         AND m.source = json_object('type', 'session_output', 'sessionId', t.session_id, 'turnId', t.turn_id)
                   )
                   AND EXISTS (
                       SELECT 1 FROM session_items i
                       WHERE i.session_id = t.session_id AND i.turn_id = t.turn_id
                         AND json_extract(i.item_json, '$.type') = 'agent_message'
                         AND json_extract(i.item_json, '$.finalAnswer') = 1
                         AND NOT {}
                   )
                 ORDER BY t.completed_at, t.rowid",
                crate::reading::WORKFLOW_OWNED_TURN_SQL
            ))
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        let (unread, reading_steps) = thousands_of_steps(&mut conn, |conn| {
            crate::reading::sources_by_stream(conn, None, true).unwrap()
        });
        let (all, total_steps) =
            thousands_of_steps(&mut conn, |conn| all_summaries(conn, now).unwrap());

        assert_eq!(all.len(), 400);
        let mut expected_by_stream: HashMap<StreamId, Vec<ReadSource>> = HashMap::new();
        for (sid, sess_id, turn_id) in reference_unread {
            expected_by_stream
                .entry(sid)
                .or_default()
                .push(ReadSource::SessionOutput {
                    session_id: sess_id,
                    turn_id,
                });
        }
        assert_eq!(unread, expected_by_stream);
        // At least 90 unread turns: 50 from 9451..=9500 + 40 from 9961..=10000.
        let total_unread: usize = unread.values().map(Vec::len).sum();
        assert!(
            total_unread >= 90,
            "expected >= 90 unread turns, got {total_unread}"
        );

        for check_stream in [1_u32, 10, 40, 100, 350] {
            let sid = stream_id(check_stream);
            let from_all = all.iter().find(|s| s.stream.id == sid).unwrap();
            let from_tree = tree_summaries(&conn, now, sid)
                .unwrap()
                .into_iter()
                .find(|s| s.stream.id == sid)
                .unwrap();
            assert_eq!(
                serde_json::to_value(from_all).unwrap(),
                serde_json::to_value(from_tree).unwrap(),
                "all_summaries diverged from tree_summaries for stream {check_stream}"
            );
        }
        assert!(
            reading_steps < 5,
            "reading::sources_by_stream took {reading_steps}k VM steps over 10,000 session turns"
        );
        assert!(
            total_steps < 100,
            "all_summaries took {total_steps}k VM steps over 400 streams and 10,000 session turns"
        );
    }
}
