//! End-to-end tests of the core against real git repositories, real shells,
//! and a fake GitHub. The shared harness lives here; tests are grouped by area.

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "Test and fixture matches select the variants relevant to each scenario."
)]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "integration tests should fail loudly on unexpected state"
)]

mod agent_review;
mod antigravity;
mod archiving;
mod automation_configuration;
mod commits;
mod completion;
mod context;
mod context_comments;
mod design_system;
mod design_tokens;
mod device;
mod dingus_skins;
mod discard;
mod drafts;
mod environments;
mod external_actions;
mod github_review_comments;
mod headless_claude;
mod headless_pi;
mod lifecycle;
mod links;
mod local_checkout;
mod local_merge;
mod mcp_event_watches;
mod mcp_events;
mod mcp_orchestration;
mod mcp_stream_inspection;
mod mcp_workflow_runs;
mod merge_methods;
mod metrics;
mod navigation;
mod needs_you;
mod next_step_buttons;
mod notifications;
mod observation;
mod oracle;
mod page_styles;
mod pinned;
mod planning;
mod pr_streams;
mod prepare_pull_request;
mod previews;
mod pull_request_page;
mod pull_request_tasks;
mod pulls;
mod reading;
mod remote_access;
mod remote_cli;
mod remote_client;
mod remote_host;
mod repositories;
mod request;
mod review_comments;
mod review_threads;
mod runtime;
mod sessions;
mod settings;
mod setup;
mod shared_nodes;
mod simulator;
mod sketches;
mod snoozes;
mod sources;
mod start_building;
mod stream_code;
mod stream_kind;
mod streams;
mod suggestions;
mod tasks;
mod triggers;
mod updates;
mod voice;
mod workflow_exchange;
mod workflows;
mod worktrees;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use mergetray_core::actions::{
    Action, ActionOutcome, ActionStatus, Actor, ActorKind, AttentionChange, SourceInput,
};
use mergetray_core::domain::{
    Attention, IssueComment, IssueRef, IssueSnapshot, LinkRole, RepoRef, Stream, StreamOrigin,
};
use mergetray_core::error::{ApiError, ApiErrorKind, CoreError};
use mergetray_core::events::EventPayload;
use mergetray_core::ids::{RepositoryId, StreamId, WorkflowId};
use mergetray_core::pulls::{
    ChecksState, ChecksSummary, EditAccess, FoundPullRequest, ListedPullRequest, MergeMethod,
    MergeSettings, Mergeability, OwnedPullRequestText, ProbeThreadState, PullRequestProbe,
    PullRequestSnapshot, PullRequestState, ReviewDecision, TimelineKind, Viewer,
};
use mergetray_core::queries::{
    BuildInfo, BuildKind, DefaultBranchSource, RepositoryHealth, StreamDetail,
};
use mergetray_core::setup::AgentSetupCommands;
use mergetray_core::signals::AgentSignals;
use mergetray_core::time::{ManualClock, Timestamp};
use mergetray_core::tools::env::{PathSource, ToolPaths};
use mergetray_core::tools::github::{
    EditableBody, EditableText, GitHub, IssueCommentProbe, IssueProbe, SourceError,
};
use mergetray_core::tools::process::ToolError;
use mergetray_core::{Core, CoreDeps};
use tempfile::TempDir;

const HOUR: i64 = 60 * 60 * 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct CreatedPullRequest {
    head: String,
    base: String,
    title: String,
    body: String,
    draft: bool,
}

#[derive(Debug, Default)]
struct FakeGitHub {
    created: Mutex<Vec<CreatedPullRequest>>,
    /// The repository's allowed merge methods; all of them when unset.
    merge_methods: Mutex<Option<Vec<MergeMethod>>>,
    /// The repository has auto-merge turned off; it's on when unset.
    auto_merge_disallowed: Mutex<bool>,
    /// Merges made, as (pull request number, method).
    merges: Mutex<Vec<(u32, MergeMethod)>>,
    /// Auto-merges turned on, as (pull request number, method).
    auto_merges: Mutex<Vec<(u32, MergeMethod)>>,
    create_failure: Mutex<bool>,
    mention_searches: Mutex<Vec<String>>,
    issues: Mutex<HashMap<String, IssueSnapshot>>,
    children: Mutex<HashMap<String, Vec<IssueRef>>>,
    pulls: Mutex<HashMap<u32, PullRequestSnapshot>>,
    rate_limit: Mutex<Option<(u64, u64)>>,
    /// Review requests made, as (pull request number, logins).
    review_requests: Mutex<Vec<(u32, Vec<String>)>>,
    pull_comments: Mutex<Vec<(u32, String)>>,
    /// Reviews posted, as (pull request number, review).
    reviews: Mutex<Vec<(u32, mergetray_core::tools::github::NewReview)>>,
    /// Refuse reviews with inline comments, as GitHub does for a line outside the diff.
    reject_inline: Mutex<bool>,
    resolve_failure: Mutex<bool>,
    review_reply_started: std::sync::atomic::AtomicBool,
    review_reply_response_lost: Mutex<bool>,
    review_refresh_failure: Mutex<bool>,
    /// REST reads by path, for sources: GitHub's JSON, or `gh`'s error.
    api: Mutex<HashMap<String, Result<serde_json::Value, String>>>,
    /// REST paths read, in order.
    api_reads: Mutex<Vec<String>>,
    /// Images (avatars and comment images) by address.
    images: Mutex<HashMap<String, Vec<u8>>>,
    /// Image addresses fetched, in order.
    image_reads: Mutex<Vec<String>>,
    listing_blocked: std::sync::atomic::AtomicBool,
    listing_calls: std::sync::atomic::AtomicUsize,
    rate_limit_calls: std::sync::atomic::AtomicUsize,
    fetch_pull_request_calls: std::sync::atomic::AtomicUsize,
    fetch_pull_request_text_calls: std::sync::atomic::AtomicUsize,
    probe_pull_requests_calls: std::sync::atomic::AtomicUsize,
    fetch_issue_calls: std::sync::atomic::AtomicUsize,
    probe_issues_calls: std::sync::atomic::AtomicUsize,
    pr_probes_enabled: std::sync::atomic::AtomicBool,
    issue_probes_enabled: std::sync::atomic::AtomicBool,
    /// Once set, the next pull request fetch reports on the first channel
    /// after reading its answer and waits on the second before returning it.
    pause_after_fetch: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    /// Descriptions and comments written, as GitHub ids (`#n` for a description).
    body_updates: Mutex<Vec<String>>,
    /// Once set, editing a description or comment fails with this message.
    body_update_failure: Mutex<Option<String>>,
}

impl FakeGitHub {
    fn add_issue(&self, issue: &IssueRef, title: &str) {
        let snapshot = IssueSnapshot {
            title: title.to_owned(),
            body: format!("Body of {issue}"),
            state: "OPEN".to_owned(),
            url: format!("https://github.com/{}/issues/{}", issue.repo, issue.number),
            author: Some("octocat".to_owned()),
            labels: vec!["bug".to_owned()],
            updated_at: "2026-09-01T00:00:00Z".to_owned(),
            created_at: Some("2026-08-30T12:00:00Z".to_owned()),
            comments: vec![IssueComment {
                id: Some(format!("IC_{}", issue.number)),
                url: Some(format!(
                    "https://github.com/{}/issues/{}#issuecomment-1",
                    issue.repo, issue.number
                )),
                author: Some("hubot".to_owned()),
                body: "Seen this too.".to_owned(),
                created_at: "2026-08-31T09:00:00Z".to_owned(),
                viewer_did_author: false,
                reactions: Vec::new(),
            }],
            reactions: Vec::new(),
            fetched_at: Timestamp::from_millis(0),
        };
        let _previous = self
            .issues
            .lock()
            .unwrap()
            .insert(issue.external_id(), snapshot);
    }
}

impl GitHub for FakeGitHub {
    fn cancel_pending(&self) {
        self.listing_blocked
            .store(false, std::sync::atomic::Ordering::SeqCst);
    }

    fn comment_on_pull_request(
        &self,
        _repo: &RepoRef,
        number: u32,
        body: &str,
    ) -> Result<(), SourceError> {
        self.pull_comments
            .lock()
            .unwrap()
            .push((number, body.to_owned()));
        Ok(())
    }
    fn issue_children(&self, issue: &IssueRef) -> Result<Vec<IssueRef>, SourceError> {
        Ok(self
            .children
            .lock()
            .unwrap()
            .get(&issue.external_id())
            .cloned()
            .unwrap_or_default())
    }
    fn fetch_issue(&self, issue: &IssueRef, now: Timestamp) -> Result<IssueSnapshot, SourceError> {
        let _calls = self
            .fetch_issue_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.issues
            .lock()
            .unwrap()
            .get(&issue.external_id())
            .cloned()
            .map(|snapshot| IssueSnapshot {
                fetched_at: now,
                ..snapshot
            })
            .ok_or_else(|| SourceError::Inaccessible {
                reference: issue.to_string(),
                detail: "GraphQL: Could not resolve to an issue".to_owned(),
            })
    }

    fn probe_issues(
        &self,
        repo: &RepoRef,
        numbers: &[u32],
    ) -> Result<Option<HashMap<u32, IssueProbe>>, SourceError> {
        if !self
            .issue_probes_enabled
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Ok(None);
        }
        let _calls = self
            .probe_issues_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let issues = self.issues.lock().unwrap();
        let mut map = HashMap::new();
        for &number in numbers {
            let issue_ref = IssueRef {
                repo: repo.clone(),
                number,
            };
            if let Some(snapshot) = issues.get(&issue_ref.external_id()) {
                let comments = snapshot
                    .comments
                    .iter()
                    .filter_map(|comment| {
                        comment.id.as_ref().map(|id| IssueCommentProbe {
                            id: id.clone(),
                            updated_at: comment.created_at.clone(),
                            reactions: comment.reactions.clone(),
                        })
                    })
                    .collect();
                let _prev = map.insert(
                    number,
                    IssueProbe {
                        state: snapshot.state.clone(),
                        updated_at: snapshot.updated_at.clone(),
                        reactions: snapshot.reactions.clone(),
                        comments_total_count: u32::try_from(snapshot.comments.len()).unwrap(),
                        comments,
                    },
                );
            }
        }
        Ok(Some(map))
    }

    fn default_branch(&self, _repo: &RepoRef) -> Result<String, SourceError> {
        Ok("trunk".to_owned())
    }

    fn viewer_login(&self) -> Result<String, SourceError> {
        Ok("tester".to_owned())
    }

    fn image(&self, url: &str) -> Result<Vec<u8>, SourceError> {
        self.image_reads.lock().unwrap().push(url.to_owned());
        self.images
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .ok_or_else(|| SourceError::Inaccessible {
                reference: url.to_owned(),
                detail: "HTTP 404".to_owned(),
            })
    }

    fn api_get(&self, path: &str) -> Result<serde_json::Value, SourceError> {
        self.api_reads.lock().unwrap().push(path.to_owned());
        match self.api.lock().unwrap().get(path).cloned() {
            Some(Ok(value)) => Ok(value),
            Some(Err(stderr)) => Err(SourceError::Request {
                source: ToolError::Failed {
                    command: format!("gh api {path}"),
                    code: Some(1),
                    stderr,
                },
            }),
            None => Err(SourceError::Inaccessible {
                reference: path.to_owned(),
                detail: "gh: Not Found (HTTP 404)".to_owned(),
            }),
        }
    }

    fn request_reviewers(
        &self,
        _repo: &RepoRef,
        number: u32,
        reviewers: &[String],
    ) -> Result<(), SourceError> {
        self.review_requests
            .lock()
            .unwrap()
            .push((number, reviewers.to_vec()));
        if let Some(pr) = self.pulls.lock().unwrap().get_mut(&number) {
            pr.review_requested_from.extend(reviewers.iter().cloned());
        }
        Ok(())
    }

    fn merge_settings(&self, _repo: &RepoRef) -> Result<MergeSettings, SourceError> {
        Ok(MergeSettings {
            methods: self
                .merge_methods
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| {
                    vec![MergeMethod::Merge, MergeMethod::Squash, MergeMethod::Rebase]
                }),
            auto_merge: !*self.auto_merge_disallowed.lock().unwrap(),
        })
    }

    fn merge_pull_request(
        &self,
        _repo: &RepoRef,
        number: u32,
        head_sha: &str,
        method: MergeMethod,
    ) -> Result<(), SourceError> {
        self.merges.lock().unwrap().push((number, method));
        if let Some(pr) = self.pulls.lock().unwrap().get_mut(&number) {
            if pr.head_sha != head_sha {
                return Err(SourceError::Parse {
                    detail: "Pull request head changed.".to_owned(),
                });
            }
            pr.state = PullRequestState::Merged;
            pr.merged_at = Some("2026-09-25T00:00:00Z".to_owned());
        }
        Ok(())
    }

    fn enable_auto_merge(
        &self,
        _repo: &RepoRef,
        number: u32,
        head_sha: &str,
        method: MergeMethod,
    ) -> Result<(), SourceError> {
        self.auto_merges.lock().unwrap().push((number, method));
        if let Some(pr) = self.pulls.lock().unwrap().get_mut(&number) {
            if pr.head_sha != head_sha {
                return Err(SourceError::Parse {
                    detail: "Pull request head changed.".to_owned(),
                });
            }
            pr.auto_merge = true;
        }
        Ok(())
    }

    fn edit_pull_request(
        &self,
        _repo: &RepoRef,
        number: u32,
        title: &str,
        body: &str,
    ) -> Result<(), SourceError> {
        self.update_pull_request(number, |pr| {
            title.clone_into(&mut pr.title);
            body.clone_into(&mut pr.body);
        });
        Ok(())
    }

    fn mark_pull_request_ready(&self, _repo: &RepoRef, number: u32) -> Result<(), SourceError> {
        self.update_pull_request(number, |pr| pr.is_draft = false);
        Ok(())
    }

    fn close_pull_request(&self, _repo: &RepoRef, number: u32) -> Result<(), SourceError> {
        self.update_pull_request(number, |pr| {
            pr.state = PullRequestState::Closed;
            pr.closed_at = Some("2026-09-25T00:00:00Z".to_owned());
        });
        Ok(())
    }

    fn reopen_pull_request(&self, _repo: &RepoRef, number: u32) -> Result<(), SourceError> {
        self.update_pull_request(number, |pr| {
            pr.state = PullRequestState::Open;
            pr.closed_at = None;
        });
        Ok(())
    }

    fn post_review(
        &self,
        _repo: &RepoRef,
        number: u32,
        review: &mergetray_core::tools::github::NewReview,
    ) -> Result<(), SourceError> {
        if *self.reject_inline.lock().unwrap() && !review.comments.is_empty() {
            return Err(SourceError::Parse {
                detail: "Line could not be resolved".to_owned(),
            });
        }
        self.reviews.lock().unwrap().push((number, review.clone()));
        self.update_pull_request(number, |pr| {
            for (index, comment) in review.comments.iter().enumerate() {
                let comment_id = format!("PRRC_{number}_{}_{index}", pr.review_threads.len());
                pr.review_threads.push(mergetray_core::pulls::ReviewThread {
                    id: Some(format!("PRRT_{number}_{}_{index}", pr.review_threads.len())),
                    resolved: false,
                    outdated: false,
                    path: Some(comment.path.clone()),
                    line: Some(comment.line),
                    side: Some(if comment.old_side {
                        mergetray_core::review_comments::CommentSide::Old
                    } else {
                        mergetray_core::review_comments::CommentSide::New
                    }),
                    author: Some("tester".to_owned()),
                    body: comment.body.clone(),
                    url: None,
                    created_at: "2026-09-24T00:00:00Z".to_owned(),
                    comments: 1,
                    comments_complete: true,
                    thread_comments: vec![mergetray_core::pulls::ReviewThreadComment {
                        id: comment_id,
                        author: Some("tester".to_owned()),
                        author_is_bot: false,
                        body: comment.body.clone(),
                        url: None,
                        created_at: "2026-09-24T00:00:00Z".to_owned(),
                        updated_at: None,
                        viewer_did_author: None,
                        viewer_edit: None,
                    }],
                    review_id: None,
                    diff_hunk: String::new(),
                });
                pr.unresolved_threads += 1;
            }
        });
        Ok(())
    }

    fn resolve_review_thread(&self, _repo: &RepoRef, thread_id: &str) -> Result<(), SourceError> {
        if *self.resolve_failure.lock().unwrap() {
            return Err(SourceError::NotAuthenticated {
                detail: "Sign in again.".to_owned(),
            });
        }
        for pr in self.pulls.lock().unwrap().values_mut() {
            for thread in &mut pr.review_threads {
                if thread.id.as_deref() == Some(thread_id) && !thread.resolved {
                    thread.resolved = true;
                    pr.unresolved_threads = pr.unresolved_threads.saturating_sub(1);
                }
            }
        }
        Ok(())
    }

    fn unresolve_review_thread(&self, _repo: &RepoRef, thread_id: &str) -> Result<(), SourceError> {
        if *self.resolve_failure.lock().unwrap() {
            return Err(SourceError::NotAuthenticated {
                detail: "Sign in again.".to_owned(),
            });
        }
        for pr in self.pulls.lock().unwrap().values_mut() {
            for thread in &mut pr.review_threads {
                if thread.id.as_deref() == Some(thread_id) && thread.resolved {
                    thread.resolved = false;
                    pr.unresolved_threads += 1;
                }
            }
        }
        Ok(())
    }

    fn fetch_editable_body(
        &self,
        _repo: &RepoRef,
        text: EditableText<'_>,
    ) -> Result<EditableBody, SourceError> {
        let pulls = self.pulls.lock().unwrap();
        let found = pulls.values().find_map(|pr| editable(pr, text));
        found
            .map(|(body, access)| EditableBody { body, access })
            .ok_or_else(|| SourceError::Inaccessible {
                reference: text.to_string(),
                detail: "no such comment".to_owned(),
            })
    }

    fn update_body(
        &self,
        _repo: &RepoRef,
        text: EditableText<'_>,
        body: &str,
    ) -> Result<(), SourceError> {
        if let Some(message) = self.body_update_failure.lock().unwrap().clone() {
            return Err(SourceError::Request {
                source: ToolError::Failed {
                    command: "gh api graphql".to_owned(),
                    code: Some(1),
                    stderr: message,
                },
            });
        }
        let number = self
            .pulls
            .lock()
            .unwrap()
            .values()
            .find(|pr| editable(pr, text).is_some())
            .map(|pr| pr.number)
            .unwrap();
        self.update_pull_request(number, |pr| match text {
            EditableText::Description { .. } => body.clone_into(&mut pr.body),
            EditableText::Comment { id } | EditableText::Review { id } => {
                for item in &mut pr.timeline {
                    if item.id.as_deref() == Some(id) {
                        body.clone_into(&mut item.body);
                    }
                }
            }
            EditableText::ReviewComment { id } => {
                for thread in &mut pr.review_threads {
                    if thread.thread_comments.first().is_some_and(|c| c.id == id) {
                        body.clone_into(&mut thread.body);
                    }
                    for comment in &mut thread.thread_comments {
                        if comment.id == id {
                            body.clone_into(&mut comment.body);
                        }
                    }
                }
            }
        });
        self.body_updates.lock().unwrap().push(match text {
            EditableText::Description { number } => format!("#{number}"),
            EditableText::Comment { id }
            | EditableText::Review { id }
            | EditableText::ReviewComment { id } => id.to_owned(),
        });
        Ok(())
    }

    fn reply_to_review_thread(
        &self,
        _repo: &RepoRef,
        thread_id: &str,
        body: &str,
    ) -> Result<String, SourceError> {
        self.review_reply_started
            .store(true, std::sync::atomic::Ordering::SeqCst);
        if *self.resolve_failure.lock().unwrap() {
            return Err(SourceError::NotAuthenticated {
                detail: "Sign in again.".to_owned(),
            });
        }
        for pr in self.pulls.lock().unwrap().values_mut() {
            for thread in &mut pr.review_threads {
                if thread.id.as_deref() == Some(thread_id) {
                    let reply_id = format!("PRRC_reply_{thread_id}_{}", thread.comments + 1);
                    thread.comments += 1;
                    thread
                        .thread_comments
                        .push(mergetray_core::pulls::ReviewThreadComment {
                            id: reply_id.clone(),
                            author: Some("tester".to_owned()),
                            author_is_bot: false,
                            body: body.to_owned(),
                            url: thread.url.clone(),
                            created_at: "2026-09-25T00:00:00Z".to_owned(),
                            updated_at: None,
                            viewer_did_author: None,
                            viewer_edit: None,
                        });
                    if std::mem::take(&mut *self.review_reply_response_lost.lock().unwrap()) {
                        return Err(SourceError::Parse {
                            detail: "Lost the response after posting the reply.".to_owned(),
                        });
                    }
                    return Ok(reply_id);
                }
            }
        }
        Err(SourceError::Parse {
            detail: format!("Unknown thread {thread_id}"),
        })
    }

    fn assignable_users(&self, _repo: &RepoRef) -> Result<Vec<String>, SourceError> {
        Ok(vec![
            "tester".to_owned(),
            "mona".to_owned(),
            "Hubot".to_owned(),
        ])
    }

    fn find_pull_requests(&self, _repo: &RepoRef, branch: &str) -> Result<Vec<u32>, SourceError> {
        let pulls = self.pulls.lock().unwrap();
        let mut numbers: Vec<u32> = pulls
            .values()
            .filter(|pr| pr.head_branch == branch)
            .map(|pr| pr.number)
            .collect();
        numbers.sort_unstable_by(|a, b| b.cmp(a));
        Ok(numbers)
    }

    fn find_pull_requests_with_state(
        &self,
        _repo: &RepoRef,
        branch: &str,
    ) -> Result<Vec<FoundPullRequest>, SourceError> {
        let pulls = self.pulls.lock().unwrap();
        let mut found: Vec<FoundPullRequest> = pulls
            .values()
            .filter(|pr| pr.head_branch == branch)
            .map(|pr| FoundPullRequest {
                number: pr.number,
                state: pr.state,
            })
            .collect();
        found.sort_unstable_by_key(|a| std::cmp::Reverse(a.number));
        Ok(found)
    }

    fn fetch_pull_request_text(
        &self,
        repo: &RepoRef,
        number: u32,
    ) -> Result<OwnedPullRequestText, SourceError> {
        let _calls = self
            .fetch_pull_request_text_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.pulls
            .lock()
            .unwrap()
            .get(&number)
            .map(|pr| OwnedPullRequestText {
                title: pr.title.clone(),
                body: pr.body.clone(),
            })
            .ok_or_else(|| SourceError::Inaccessible {
                reference: format!("{repo}#{number}"),
                detail: "no such pull request".to_owned(),
            })
    }

    fn mentioned_pull_requests(&self, repo: &RepoRef) -> Result<Vec<u32>, SourceError> {
        self.mention_searches.lock().unwrap().push(repo.key());
        Ok(self
            .pulls
            .lock()
            .unwrap()
            .values()
            .filter(|pr| pr.viewer_mentioned)
            .map(|pr| pr.number)
            .collect())
    }

    fn list_open_pull_requests(
        &self,
        _repo: &RepoRef,
    ) -> Result<Vec<ListedPullRequest>, SourceError> {
        let _previous = self
            .listing_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        while self
            .listing_blocked
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut open: Vec<ListedPullRequest> = self
            .pulls
            .lock()
            .unwrap()
            .values()
            .filter(|pr| pr.state == PullRequestState::Open)
            .map(|pr| ListedPullRequest {
                number: pr.number,
                head_branch: pr.head_branch.clone(),
                head_sha: pr.head_sha.clone(),
                base_branch: pr.base_branch.clone(),
                is_draft: pr.is_draft,
                updated_at: pr.updated_at.clone(),
            })
            .collect();
        open.sort_by_key(|pr| std::cmp::Reverse(pr.number));
        Ok(open)
    }

    fn create_pull_request(
        &self,
        _repo: &RepoRef,
        request: &mergetray_core::tools::github::NewPullRequest<'_>,
    ) -> Result<u32, SourceError> {
        if *self.create_failure.lock().unwrap() {
            return Err(SourceError::NotAuthenticated {
                detail: "create denied by GitHub".to_owned(),
            });
        }
        self.created.lock().unwrap().push(CreatedPullRequest {
            head: request.head.to_owned(),
            base: request.base.to_owned(),
            title: request.title.to_owned(),
            body: request.body.to_owned(),
            draft: request.draft,
        });
        Ok(self.add_pull_request(request.head, request.base, request.title, request.draft))
    }

    fn fetch_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        _viewer: Option<&Viewer>,
    ) -> Result<PullRequestSnapshot, SourceError> {
        let _calls = self
            .fetch_pull_request_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if *self.review_refresh_failure.lock().unwrap() && !self.reviews.lock().unwrap().is_empty()
        {
            return Err(SourceError::NotAuthenticated {
                detail: "Refresh failed after posting.".to_owned(),
            });
        }
        let fetched = self.pulls.lock().unwrap().get(&number).cloned();
        let pause = self.pause_after_fetch.lock().unwrap().take();
        if let Some((fetched, resume)) = pause {
            fetched.send(()).unwrap();
            resume.recv().unwrap();
        }
        fetched.ok_or_else(|| SourceError::Inaccessible {
            reference: format!("{repo}#{number}"),
            detail: "no such pull request".to_owned(),
        })
    }

    fn probe_pull_requests(
        &self,
        _repo: &RepoRef,
        numbers: &[u32],
        _viewer: Option<&Viewer>,
    ) -> Result<Option<HashMap<u32, PullRequestProbe>>, SourceError> {
        if !self
            .pr_probes_enabled
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            return Ok(None);
        }
        let _calls = self
            .probe_pull_requests_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let pulls = self.pulls.lock().unwrap();
        let mut map = HashMap::new();
        for &number in numbers {
            if let Some(pr) = pulls.get(&number) {
                let last_queue_removal_id = pr
                    .timeline
                    .iter()
                    .rev()
                    .find(|item| item.kind == TimelineKind::RemovedFromMergeQueue)
                    .and_then(|item| item.id.clone());
                let review_threads = pr
                    .review_threads
                    .iter()
                    .filter_map(|thread| {
                        thread.id.as_ref().map(|id| ProbeThreadState {
                            id: id.clone(),
                            resolved: thread.resolved,
                            outdated: thread.outdated,
                            comments: thread.comments,
                        })
                    })
                    .collect();
                let _prev = map.insert(
                    number,
                    PullRequestProbe {
                        updated_at: pr.updated_at.clone(),
                        state: pr.state,
                        is_draft: pr.is_draft,
                        head_sha: pr.head_sha.clone(),
                        base_branch: pr.base_branch.clone(),
                        mergeable: pr.mergeable,
                        merge_state: pr.merge_state.clone(),
                        in_merge_queue: pr.in_merge_queue,
                        merge_queue_enabled: pr.merge_queue_enabled,
                        review_decision: pr.review_decision,
                        auto_merge: pr.auto_merge,
                        additions: pr.additions,
                        deletions: pr.deletions,
                        changed_files: pr.changed_files,
                        review_requested_from: pr.review_requested_from.clone(),
                        review_requested_from_bots: pr.review_requested_from_bots.clone(),
                        review_requested_from_viewer: pr.review_requested_from_viewer,
                        checks: pr.checks.clone(),
                        review_threads_total_count: u32::try_from(pr.review_threads.len()).unwrap(),
                        review_threads,
                        last_queue_removal_id,
                        deployments: pr.deployments.clone(),
                    },
                );
            }
        }
        Ok(Some(map))
    }

    fn rate_limit(&self) -> Result<Option<(u64, u64)>, SourceError> {
        let _calls = self
            .rate_limit_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(*self.rate_limit.lock().unwrap())
    }
}

impl FakeGitHub {
    /// Adds an open pull request, as if opened on GitHub. Returns its number.
    fn add_pull_request(&self, head: &str, base: &str, title: &str, draft: bool) -> u32 {
        let mut pulls = self.pulls.lock().unwrap();
        let number = u32::try_from(pulls.len()).unwrap() + 1;
        let _previous = pulls.insert(
            number,
            PullRequestSnapshot {
                number,
                title: title.to_owned(),
                body: String::new(),
                url: format!("https://github.com/acme/widgets/pull/{number}"),
                state: PullRequestState::Open,
                is_draft: draft,
                head_branch: head.to_owned(),
                head_sha: format!("{head}-1"),
                base_branch: base.to_owned(),
                author: Some("tester".to_owned()),
                viewer_is_author: true,
                viewer_edit: None,
                viewer_mentioned: false,
                review_requested_from_viewer: false,
                viewer_review: None,
                viewer_reviewed_commit: None,
                review_decision: Some(ReviewDecision::ReviewRequired),
                approved_by: Vec::new(),
                changes_requested_by: Vec::new(),
                changes_requested_on: Vec::new(),
                changes_requested_at: Vec::new(),
                review_requested_from: Vec::new(),
                review_requested_from_bots: Vec::new(),
                bot_reviewers: Vec::new(),
                commented_by: Vec::new(),
                unresolved_threads: 0,
                review_threads: Vec::new(),
                review_threads_complete: true,
                checks: ChecksSummary {
                    state: ChecksState::None,
                    passed: 0,
                    failed: 0,
                    pending: 0,
                    failing: Vec::new(),
                    runs: Vec::new(),
                },
                mergeable: Mergeability::Mergeable,
                merge_state: "blocked".to_owned(),
                auto_merge: false,
                in_merge_queue: false,
                merge_queue_enabled: false,
                additions: 1,
                deletions: 0,
                changed_files: 1,
                files: Vec::new(),
                filtered_additions: None,
                filtered_deletions: None,
                updated_at: "2026-09-24T00:00:00Z".to_owned(),
                merged_at: None,
                closed_at: None,
                timeline: Vec::new(),
                deployments: Vec::new(),
                avatars: std::collections::BTreeMap::new(),
            },
        );
        number
    }

    /// Adds someone else's open pull request. Returns its number.
    fn add_their_pull_request(&self, head: &str, base: &str, title: &str, author: &str) -> u32 {
        let number = self.add_pull_request(head, base, title, false);
        let mut pulls = self.pulls.lock().unwrap();
        let pr = pulls.get_mut(&number).unwrap();
        pr.author = Some(author.to_owned());
        pr.viewer_is_author = false;
        number
    }

    /// Changes a pull request, as GitHub activity would.
    fn update_pull_request(&self, number: u32, change: impl FnOnce(&mut PullRequestSnapshot)) {
        let mut pulls = self.pulls.lock().unwrap();
        let pr = pulls.get_mut(&number).unwrap();
        change(pr);
        pr.updated_at = format!("{}-changed", pr.updated_at);
    }
}

/// A description's or comment's text in `pr`, and who may edit it (anyone, unless set).
fn editable(pr: &PullRequestSnapshot, text: EditableText<'_>) -> Option<(String, EditAccess)> {
    let access = |access: &Option<EditAccess>| {
        access.clone().unwrap_or(EditAccess {
            allowed: true,
            reason: None,
        })
    };
    match text {
        EditableText::Description { number } => {
            (pr.number == number).then(|| (pr.body.clone(), access(&pr.viewer_edit)))
        }
        EditableText::Comment { id } | EditableText::Review { id } => pr
            .timeline
            .iter()
            .find(|item| item.id.as_deref() == Some(id))
            .map(|item| (item.body.clone(), access(&item.viewer_edit))),
        EditableText::ReviewComment { id } => pr
            .review_threads
            .iter()
            .flat_map(|thread| &thread.thread_comments)
            .find(|comment| comment.id == id)
            .map(|comment| (comment.body.clone(), access(&comment.viewer_edit))),
    }
}

struct Harness {
    core: Arc<Core>,
    github: Arc<FakeGitHub>,
    clock: Arc<ManualClock>,
    dirs: Vec<TempDir>,
    worktrees: TempDir,
}

fn fake_state_dir(name: &str) -> PathBuf {
    std::env::var_os("MERGETRAY_FAKE_STATE_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(name)
}

fn remove_fake_state_files(dir: &Path, thread_id: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let dotted = format!("{thread_id}.");
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name == thread_id || name.starts_with(&dotted) {
            let _removed = std::fs::remove_file(entry.path());
        }
    }
}

/// Ends terminals and agents when a test finishes, as quitting the app would,
/// so fake agents don't outlive their test, and removes the fake provider state
/// files created for this harness's sessions.
impl Drop for Harness {
    fn drop(&mut self) {
        let sessions: Vec<_> = self
            .core
            .list_streams()
            .into_iter()
            .flatten()
            .flat_map(|row| {
                self.core
                    .stream_sessions(row.stream.id, 1000)
                    .unwrap_or_default()
            })
            .collect();
        self.core.shutdown();
        for summary in sessions {
            let dir = match summary.session.provider {
                mergetray_core::sessions::SessionProvider::Codex => {
                    fake_state_dir("mergetray-fake-codex")
                }
                mergetray_core::sessions::SessionProvider::ClaudeCode => {
                    fake_state_dir("mergetray-fake-claude")
                }
                mergetray_core::sessions::SessionProvider::Pi => {
                    fake_state_dir("mergetray-fake-pi")
                }
                mergetray_core::sessions::SessionProvider::Antigravity => continue,
            };
            remove_fake_state_files(&dir, &summary.session.provider_thread_id);
        }
    }
}

fn deps(github: Arc<FakeGitHub>, clock: Arc<ManualClock>, worktrees_root: &Path) -> CoreDeps {
    let mut tools =
        ToolPaths::from_path_env(&std::env::var("PATH").unwrap(), PathSource::Fallback, None);
    // Isolate all core git invocations from the contributor's real ~/.gitconfig.
    tools.isolate_git_config();
    // Never the real Codex, Claude Code, or Pi: tests talk to scripted stand-ins.
    tools.gh = None;
    tools.codex = Some(env!("CARGO_BIN_EXE_fake-codex-app-server").into());
    tools.claude = Some(env!("CARGO_BIN_EXE_fake-claude").into());
    tools.agy = Some(env!("CARGO_BIN_EXE_fake-agy").into());
    tools.pi = Some(env!("CARGO_BIN_EXE_fake-pi").into());
    // Never a real simulator either.
    tools.xcrun = Some(env!("CARGO_BIN_EXE_fake-xcrun").into());
    tools.axe = Some(env!("CARGO_BIN_EXE_fake-axe").into());
    tools.tailscale = None;
    CoreDeps {
        tools,
        github,
        clock,
        worktrees_root: worktrees_root.to_path_buf(),
        chats_root: worktrees_root.join(".chats"),
        shell: "/bin/sh".into(),
        signals: Some(AgentSignals {
            socket: worktrees_root.join("signals.control.sock"),
            forwarder: env!("CARGO_BIN_EXE_mergetray-headless").to_owned(),
            hook: vec![
                env!("CARGO_BIN_EXE_mergetray-headless").to_owned(),
                "--data-dir".to_owned(),
                worktrees_root.to_str().unwrap().to_owned(),
            ],
        }),
        build: BuildInfo {
            kind: BuildKind::Dev,
            commit: None,
        },
        on_change: None,
        on_open: None,
        updater: None,
        // Never a real installer: commands that only show whether they ran.
        setup_commands: AgentSetupCommands {
            antigravity: "echo antigravity".into(),
            codex: "echo \"codex-$((40 + 2))\"".to_owned(),
            claude_code: "echo \"claude-$((40 + 2))\"".to_owned(),
            pi: "echo \"pi-$((40 + 2))\"".to_owned(),
            sign_in_codex: "echo login-codex".to_owned(),
            sign_in_claude_code: "echo login-claude".to_owned(),
            sign_in_pi: "echo login-pi".to_owned(),
            sign_in_antigravity: "echo login-agy".to_owned(),
            install_git: "echo install-git".to_owned(),
            install_github_cli: "echo install-gh".to_owned(),
            sign_in_github_cli: "echo login-gh".to_owned(),
        },
        codex_home: Some(worktrees_root.join(".codex-home")),
        default_device_name: None,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        // Never the real Keychain or OpenAI.
        secrets: Arc::new(mergetray_core::voice::key::MemorySecretStore::default()),
        voice: None,
    }
}

fn harness() -> Harness {
    harness_with_tools(|_tools| {})
}

/// A harness whose tools `edit` changes first, such as to take one away.
fn harness_with_tools(edit: impl FnOnce(&mut ToolPaths)) -> Harness {
    let github = Arc::new(FakeGitHub::default());
    let clock = Arc::new(ManualClock::new(Timestamp::from_millis(1_800_000_000_000)));
    let worktrees = tempfile::tempdir().unwrap();
    let mut deps = deps(github.clone(), clock.clone(), worktrees.path());
    edit(&mut deps.tools);
    let core = Arc::new(Core::open_in_memory(deps).unwrap());
    Harness {
        core,
        github,
        clock,
        dirs: Vec::new(),
        worktrees,
    }
}

/// Runs git isolated from global and system git config with a fixed test identity.
fn git_command(dir: &Path, args: &[&str]) -> std::process::Output {
    #[expect(
        clippy::disallowed_methods,
        reason = "Build git fixtures independently of the application wrapper"
    )]
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .output()
        .unwrap()
}

/// Runs git with an empty global config and a fixed identity, panicking on failure.
fn git_output(dir: &Path, args: &[&str]) -> String {
    let output = git_command(dir, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn git(dir: &Path, args: &[&str]) {
    let _output = git_output(dir, args);
}

fn commit(dir: &Path, message: &str) -> String {
    git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
    git_output(dir, &["rev-parse", "HEAD"])
}

/// Creates a clone-like repository with the given origin and, optionally, `origin/HEAD`.
fn make_repo(origin: Option<&str>, origin_head: bool) -> TempDir {
    static SNAPSHOT: LazyLock<Snapshot> = LazyLock::new(|| {
        Snapshot::of(|path| {
            git(path, &["init", "-q", "-b", "main"]);
            configure_fixture(path);
            let _sha = commit(path, "init");
        })
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    SNAPSHOT.write(path, &[]);
    if let Some(origin) = origin {
        git(path, &["remote", "add", "origin", origin]);
        if origin_head {
            git(path, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
            git(
                path,
                &[
                    "symbolic-ref",
                    "refs/remotes/origin/HEAD",
                    "refs/remotes/origin/main",
                ],
            );
        }
    }
    dir
}

/// Gives a fixture repository a test identity, and stops git from starting
/// background maintenance after every commit, fetch and push.
fn configure_fixture(repo: &Path) {
    git(repo, &["config", "user.name", "Test"]);
    git(repo, &["config", "user.email", "test@example.com"]);
    git(repo, &["config", "maintenance.auto", "false"]);
    git(repo, &["config", "receive.autogc", "false"]);
}

/// A small directory held in memory. Tests write copies of it instead of each
/// starting the same couple of dozen git processes to build it again.
struct Snapshot {
    root: String,
    directories: Vec<PathBuf>,
    files: Vec<(PathBuf, Vec<u8>)>,
}

impl Snapshot {
    fn of(build: impl FnOnce(&Path)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        build(&root);
        let mut snapshot = Self {
            root: root.to_str().unwrap().to_owned(),
            directories: Vec::new(),
            files: Vec::new(),
        };
        let mut pending = vec![root.clone()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                let relative = path.strip_prefix(&root).unwrap().to_owned();
                if entry.file_type().unwrap().is_dir() {
                    snapshot.directories.push(relative);
                    pending.push(path);
                } else if path.extension().is_none_or(|kind| kind != "sample") {
                    // Git's sample hooks do nothing, and are most of a new repository.
                    snapshot
                        .files
                        .push((relative, std::fs::read(&path).unwrap()));
                }
            }
        }
        snapshot
    }

    /// Writes a copy into `target`. Git config files get `target` in place of
    /// the path the snapshot was made at, and then each of `replacements`.
    fn write(&self, target: &Path, replacements: &[(&str, &str)]) {
        for directory in &self.directories {
            std::fs::create_dir_all(target.join(directory)).unwrap();
        }
        for (relative, contents) in &self.files {
            let path = target.join(relative);
            if relative.file_name().is_some_and(|name| name == "config") {
                let mut config = String::from_utf8(contents.clone())
                    .unwrap()
                    .replace(&self.root, target.to_str().unwrap());
                for (from, to) in replacements {
                    config = config.replace(from, to);
                }
                std::fs::write(path, config).unwrap();
            } else {
                std::fs::write(path, contents).unwrap();
            }
        }
    }
}

fn path_of(dir: &TempDir) -> String {
    dir.path()
        .canonicalize()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned()
}

/// A realistic repository: a bare "GitHub" origin, a seed checkout that can push
/// to it, and the user's clone. The clone's origin URL is a GitHub URL that
/// git rewrites (`insteadOf`) to the local bare repository.
struct CloneFixture {
    repository: RepositoryId,
    seed: PathBuf,
    clone: PathBuf,
    _dir: TempDir,
}

/// The GitHub URL in [`CLONE_SNAPSHOT`], replaced in each copy.
const SNAPSHOT_URL: &str = "https://github.com/acme/snapshot-placeholder";

/// The directories of a [`CloneFixture`]: `origin.git`, `seed` and `clone`.
static CLONE_SNAPSHOT: LazyLock<Snapshot> = LazyLock::new(|| {
    Snapshot::of(|root| {
        let origin = root.join("origin.git");
        let seed = root.join("seed");
        let clone = root.join("clone");
        let origin_path = origin.to_str().unwrap();
        git(root, &["init", "-q", "--bare", "-b", "main", origin_path]);
        configure_fixture(&origin);
        git(root, &["init", "-q", "-b", "main", seed.to_str().unwrap()]);
        configure_fixture(&seed);
        let _sha = commit(&seed, "initial");
        git(&seed, &["remote", "add", "origin", origin_path]);
        git(&seed, &["push", "-q", "origin", "main"]);
        git(root, &["clone", "-q", origin_path, clone.to_str().unwrap()]);
        configure_fixture(&clone);
        git(&clone, &["config", "remote.origin.url", SNAPSHOT_URL]);
        let rewrite = format!("url.{origin_path}.insteadOf");
        git(&clone, &["config", &rewrite, SNAPSHOT_URL]);
    })
});

impl CloneFixture {
    /// Pushes a new commit to origin's main from elsewhere, making the clone stale.
    fn advance_origin(&self, message: &str) -> String {
        let sha = commit(&self.seed, message);
        git(&self.seed, &["push", "-q", "origin", "main"]);
        sha
    }
}

impl Harness {
    fn dispatch(&self, action: Action) -> Result<ActionOutcome, CoreError> {
        self.core.dispatch(Actor::Human, action)
    }

    fn enable_cross_stream_and_automation_mcp(&self) {
        self.set_cross_stream_and_automation_mcp(true);
    }

    fn set_cross_stream_and_automation_mcp(&self, allow: bool) {
        let mut settings = self.core.settings().unwrap();
        settings.allow_cross_stream_reads_mcp = allow;
        settings.allow_cross_stream_orchestration_mcp = allow;
        settings.allow_workflow_runs_mcp = allow;
        settings.allow_workflow_configuration_mcp = allow;
        let _saved = self.dispatch(Action::SetSettings { settings }).unwrap();
    }

    fn update_settings(&self, edit: impl FnOnce(&mut mergetray_core::settings::Settings)) {
        let mut settings = self.core.settings().unwrap();
        edit(&mut settings);
        let _saved = self.dispatch(Action::SetSettings { settings }).unwrap();
    }

    fn set_automatic_full_access(&self, allow: bool) {
        let mut settings = self.core.settings().unwrap();
        settings.allow_automatic_full_access = allow;
        let _saved = self.dispatch(Action::SetSettings { settings }).unwrap();
    }

    fn register(&mut self, origin: &str) -> RepositoryId {
        let dir = make_repo(Some(origin), true);
        let path = path_of(&dir);
        self.dirs.push(dir);
        match self.dispatch(Action::RegisterRepository { path }).unwrap() {
            ActionOutcome::RepositoryRegistered { repository } => repository.id,
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn register_clone(&self, name: &str) -> CloneFixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let seed = root.join("seed");
        let clone = root.join("clone");
        CLONE_SNAPSHOT.write(
            &root,
            &[(SNAPSHOT_URL, &format!("https://github.com/acme/{name}"))],
        );
        let repository = match self
            .dispatch(Action::RegisterRepository {
                path: clone.to_str().unwrap().to_owned(),
            })
            .unwrap()
        {
            ActionOutcome::RepositoryRegistered { repository } => repository.id,
            other => panic!("unexpected outcome {other:?}"),
        };
        CloneFixture {
            repository,
            seed,
            clone,
            _dir: dir,
        }
    }

    fn create(
        &self,
        title: &str,
        repository_id: Option<RepositoryId>,
        parent_id: Option<StreamId>,
    ) -> StreamId {
        match self
            .dispatch(Action::CreateStream {
                title: title.to_owned(),
                intent: String::new(),
                repository_id,
                parent_id,
                source: None,
                local_checkout: false,
                // Most tests build; `stream_kind` covers the default.
                kind: Some(mergetray_core::domain::StreamKind::Delivery),
            })
            .unwrap()
        {
            ActionOutcome::StreamCreated { stream } => stream.id,
            other => panic!("unexpected outcome {other:?}"),
        }
    }

    fn detail(&self, stream_id: StreamId) -> StreamDetail {
        self.core.stream_detail(stream_id).unwrap()
    }
}

fn issue(number: u32) -> IssueRef {
    IssueRef {
        repo: RepoRef::new("acme", "widgets").unwrap(),
        number,
    }
}

/// Polls `check` until it returns true, failing after ten seconds.
fn wait_until(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

impl Harness {
    fn log(&self, kind: &str) -> Vec<mergetray_core::actions::ActionRecord> {
        self.core
            .action_log(500)
            .unwrap()
            .into_iter()
            .filter(|record| record.kind == kind)
            .collect()
    }
}
