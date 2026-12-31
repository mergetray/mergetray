//! GitHub access through the `gh` CLI, which reuses the user's existing auth.

pub mod parse;
mod reference;

use std::collections::{HashMap, VecDeque};
use std::fmt::{Debug, Write as _};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mergetray_types::domain::{
    IssueComment, IssueRef, IssueSnapshot, MergeMethod, Reaction, RepoRef,
};
use mergetray_types::pulls::{
    EditAccess, FoundPullRequest, ListedPullRequest, MergeSettings, OwnedPullRequestText,
    PullRequestProbe, PullRequestSnapshot, PullRequestState, Viewer,
};
use mergetray_types::setup::{ToolAuthStatus, ToolSetupStatus};
use mergetray_types::time::Timestamp;
use serde::Deserialize;
use serde::de::DeserializeOwned;

pub use reference::parse_reference;

use super::process::{Cancellation, Invocation, ToolError};

/// Why an external source could not be resolved.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("That doesn't look like a GitHub issue link or reference: \"{input}\".")]
    Unrecognized { input: String },
    #[error("Include the repository, like owner/repo#123, or choose a repository first.")]
    NeedsRepository,
    /// Shorthand like `#123` in a repository that isn't on GitHub.
    #[error(
        "This repository has no GitHub remote, so name the issue's repository, like owner/repo#123, or paste its URL."
    )]
    NoGithubRemote,
    #[error(
        "{reference} is a pull request. Pull requests attach to streams through sync, not import."
    )]
    IsPullRequest { reference: String },
    #[error("{reference} could not be found, or your GitHub account can't access it.")]
    Inaccessible { reference: String, detail: String },
    #[error("The GitHub CLI isn't signed in. Run `gh auth login` in a terminal, then try again.")]
    NotAuthenticated { detail: String },
    #[error("GitHub request failed.")]
    Request {
        #[source]
        source: ToolError,
    },
    #[error("Unexpected response from `gh`: {detail}")]
    Parse { detail: String },
    #[error("Open this issue in MergeTray from Linear's Custom script instead.")]
    LinearHandoffOnly,
}

impl SourceError {
    /// Raw diagnostic output worth showing to the user, if any.
    pub fn detail(&self) -> Option<String> {
        match self {
            Self::Inaccessible { detail, .. } | Self::NotAuthenticated { detail } => {
                Some(detail.clone())
            }
            Self::Request { source } => Some(source.to_string()),
            Self::Unrecognized { .. }
            | Self::NeedsRepository
            | Self::NoGithubRemote
            | Self::IsPullRequest { .. }
            | Self::Parse { .. }
            | Self::LinearHandoffOnly => None,
        }
    }
}

/// Fields sent to GitHub when creating a pull request.
#[derive(Debug)]
pub struct NewPullRequest<'a> {
    pub head: &'a str,
    pub base: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub draft: bool,
}

/// A review's verdict, as GitHub takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewEvent {
    Approve,
    RequestChanges,
    /// No verdict: GitHub refuses either one on your own pull request.
    Comment,
}

impl ReviewEvent {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "APPROVE",
            Self::RequestChanges => "REQUEST_CHANGES",
            Self::Comment => "COMMENT",
        }
    }
}

/// A comment on a line, posted with a review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReviewComment {
    pub path: String,
    pub line: u32,
    /// On the old side of the diff (a removed line) rather than the new.
    pub old_side: bool,
    pub body: String,
}

/// A review posted to a pull request at `commit_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReview {
    pub commit_id: String,
    pub body: String,
    pub event: ReviewEvent,
    pub comments: Vec<NewReviewComment>,
}

/// Minimal state of one issue comment returned by a lightweight probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueCommentProbe {
    pub id: String,
    pub updated_at: String,
    pub reactions: Vec<Reaction>,
}

/// Lightweight facts for a GitHub issue used to skip full re-fetches when nothing changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueProbe {
    pub state: String,
    pub updated_at: String,
    pub reactions: Vec<Reaction>,
    pub comments_total_count: u32,
    pub comments: Vec<IssueCommentProbe>,
}

impl IssueProbe {
    /// Whether `snapshot` already reflects everything this probe shows, meaning
    /// a full `fetch_issue` call can be skipped safely.
    pub fn matches(&self, snapshot: &IssueSnapshot) -> bool {
        if self.comments_total_count > 100
            || self.state != snapshot.state
            || self.updated_at != snapshot.updated_at
            || self.reactions != snapshot.reactions
            || self.comments.len() != snapshot.comments.len()
        {
            return false;
        }
        self.comments
            .iter()
            .zip(&snapshot.comments)
            .all(|(probed, stored)| {
                stored.id.as_deref() == Some(probed.id.as_str())
                    && probed.reactions == stored.reactions
                    && probed.updated_at.as_str() <= snapshot.updated_at.as_str()
            })
    }
}

/// Text on a pull request that a person can edit on GitHub: its description,
/// or one of its comments by GitHub node id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditableText<'a> {
    Description {
        number: u32,
    },
    /// A comment on the conversation.
    Comment {
        id: &'a str,
    },
    /// A review's summary.
    Review {
        id: &'a str,
    },
    /// A comment in a review thread.
    ReviewComment {
        id: &'a str,
    },
}

impl std::fmt::Display for EditableText<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Description { number } => write!(f, "#{number}'s description"),
            Self::Comment { id } | Self::Review { id } | Self::ReviewComment { id } => {
                write!(f, "comment {id}")
            }
        }
    }
}

/// Editable text as GitHub has it now, and whether the signed-in user may edit it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditableBody {
    pub body: String,
    pub access: EditAccess,
}

/// GitHub access. A trait so tests can substitute a fake.
pub trait GitHub: Send + Sync + Debug {
    /// Cancel in-flight calls and refuse further I/O during engine shutdown.
    /// Adapters with no blocking I/O need no cancellation work.
    fn cancel_pending(&self) {}

    fn create_pull_request(
        &self,
        _repo: &RepoRef,
        _request: &NewPullRequest<'_>,
    ) -> Result<u32, SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot open pull requests.".to_owned(),
        })
    }

    fn fetch_issue(&self, issue: &IssueRef, now: Timestamp) -> Result<IssueSnapshot, SourceError>;
    fn comment_on_pull_request(
        &self,
        _repo: &RepoRef,
        _number: u32,
        _body: &str,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot comment on pull requests.".to_owned(),
        })
    }
    /// Ask these people to review the pull request.
    fn request_reviewers(
        &self,
        _repo: &RepoRef,
        _number: u32,
        _reviewers: &[String],
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot request reviews.".to_owned(),
        })
    }
    /// Replace the pull request's title and description.
    fn edit_pull_request(
        &self,
        _repo: &RepoRef,
        _number: u32,
        _title: &str,
        _body: &str,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot edit pull requests.".to_owned(),
        })
    }
    /// A description's or comment's current text, and whether the signed-in
    /// user may edit it.
    fn fetch_editable_body(
        &self,
        _repo: &RepoRef,
        _text: EditableText<'_>,
    ) -> Result<EditableBody, SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot read comments.".to_owned(),
        })
    }
    /// Replace a description's or comment's text.
    fn update_body(
        &self,
        _repo: &RepoRef,
        _text: EditableText<'_>,
        _body: &str,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot edit comments.".to_owned(),
        })
    }
    /// Take a draft pull request out of draft.
    fn mark_pull_request_ready(&self, _repo: &RepoRef, _number: u32) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot mark pull requests ready.".to_owned(),
        })
    }
    /// Close the pull request without merging it.
    fn close_pull_request(&self, _repo: &RepoRef, _number: u32) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot close pull requests.".to_owned(),
        })
    }
    fn reopen_pull_request(&self, _repo: &RepoRef, _number: u32) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot reopen pull requests.".to_owned(),
        })
    }
    /// The merge methods `repo` allows, in GitHub's order, and whether it
    /// allows auto-merge.
    fn merge_settings(&self, _repo: &RepoRef) -> Result<MergeSettings, SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot read merge settings.".to_owned(),
        })
    }
    /// Merge the pull request with `method`, only at the observed head.
    fn merge_pull_request(
        &self,
        _repo: &RepoRef,
        _number: u32,
        _head_sha: &str,
        _method: MergeMethod,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot merge.".to_owned(),
        })
    }
    /// Turn on auto-merge with `method`, only at the observed head, so GitHub
    /// merges the pull request once its requirements pass.
    fn enable_auto_merge(
        &self,
        _repo: &RepoRef,
        _number: u32,
        _head_sha: &str,
        _method: MergeMethod,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot turn on auto-merge.".to_owned(),
        })
    }
    /// Logins of people who can be assigned in `repo`, and so asked to review.
    fn assignable_users(&self, _repo: &RepoRef) -> Result<Vec<String>, SourceError> {
        Ok(Vec::new())
    }
    /// Post a review, with its comments inline.
    fn post_review(
        &self,
        _repo: &RepoRef,
        _number: u32,
        _review: &NewReview,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot post reviews.".to_owned(),
        })
    }
    /// Mark a review thread resolved, by its node id.
    fn resolve_review_thread(&self, _repo: &RepoRef, _thread_id: &str) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot resolve review threads.".to_owned(),
        })
    }
    /// Mark a review thread unresolved, by its node id.
    fn unresolve_review_thread(
        &self,
        _repo: &RepoRef,
        _thread_id: &str,
    ) -> Result<(), SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot reopen review threads.".to_owned(),
        })
    }
    /// Post a reply to a review thread, returning GitHub's node id for the reply comment.
    fn reply_to_review_thread(
        &self,
        _repo: &RepoRef,
        _thread_id: &str,
        _body: &str,
    ) -> Result<String, SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot reply to review threads.".to_owned(),
        })
    }
    fn issue_children(&self, _issue: &IssueRef) -> Result<Vec<IssueRef>, SourceError> {
        Err(SourceError::Parse {
            detail: "This GitHub adapter cannot read sub-issues.".to_owned(),
        })
    }
    fn default_branch(&self, repo: &RepoRef) -> Result<String, SourceError>;
    /// The signed-in user's login.
    fn viewer_login(&self) -> Result<String, SourceError>;
    /// Numbers of pull requests (any state) whose head is `branch`.
    fn find_pull_requests(&self, repo: &RepoRef, branch: &str) -> Result<Vec<u32>, SourceError>;
    /// Pull requests (any state) whose head is `branch`, with their current state.
    fn find_pull_requests_with_state(
        &self,
        repo: &RepoRef,
        branch: &str,
    ) -> Result<Vec<FoundPullRequest>, SourceError> {
        self.find_pull_requests(repo, branch)?
            .into_iter()
            .map(|number| {
                let snapshot = self.fetch_pull_request(repo, number, None)?;
                Ok(FoundPullRequest {
                    number,
                    state: snapshot.state,
                })
            })
            .collect()
    }
    /// Just a pull request's current title and description, for edit conflict checks.
    fn fetch_pull_request_text(
        &self,
        repo: &RepoRef,
        number: u32,
    ) -> Result<OwnedPullRequestText, SourceError> {
        let snapshot = self.fetch_pull_request(repo, number, None)?;
        Ok(OwnedPullRequestText {
            title: snapshot.title,
            body: snapshot.body,
        })
    }
    fn fetch_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        viewer: Option<&Viewer>,
    ) -> Result<PullRequestSnapshot, SourceError>;
    /// Lightweight probe of one or more pull requests in `repo`, keyed by PR
    /// number. Returns `Ok(None)` when this adapter does not support probing.
    fn probe_pull_requests(
        &self,
        _repo: &RepoRef,
        _numbers: &[u32],
        _viewer: Option<&Viewer>,
    ) -> Result<Option<HashMap<u32, PullRequestProbe>>, SourceError> {
        Ok(None)
    }
    /// Lightweight probe of one or more GitHub issues in `repo`, keyed by issue
    /// number. Returns `Ok(None)` when this adapter does not support probing.
    fn probe_issues(
        &self,
        _repo: &RepoRef,
        _numbers: &[u32],
    ) -> Result<Option<HashMap<u32, IssueProbe>>, SourceError> {
        Ok(None)
    }
    /// Every open pull request in `repo`, newest first, up to
    /// [`OPEN_PULL_REQUEST_LIMIT`].
    fn list_open_pull_requests(
        &self,
        repo: &RepoRef,
    ) -> Result<Vec<ListedPullRequest>, SourceError>;
    /// Direct mentions in open PRs, once per repository listing pass.
    fn mentioned_pull_requests(&self, _repo: &RepoRef) -> Result<Vec<u32>, SourceError> {
        Ok(Vec::new())
    }
    /// Remaining and total GraphQL rate-limit points, when known. Checking it
    /// doesn't count against the limit.
    fn rate_limit(&self) -> Result<Option<(u64, u64)>, SourceError> {
        Ok(None)
    }
    /// A REST API read, such as `repos/acme/widgets/releases?per_page=30`,
    /// as GitHub's JSON. Sources poll through this.
    fn api_get(&self, path: &str) -> Result<serde_json::Value, SourceError> {
        Err(SourceError::Parse {
            detail: format!("This GitHub adapter cannot read {path}."),
        })
    }
    /// An image's bytes from an https address: an `avatarUrl` GitHub gave, or
    /// an image in a comment. The caller checks the address first.
    fn image(&self, url: &str) -> Result<Vec<u8>, SourceError> {
        Err(SourceError::Parse {
            detail: format!("This GitHub adapter cannot fetch {url}."),
        })
    }
    /// Availability and sign-in state of the GitHub CLI backing this adapter.
    fn cli_status(&self) -> ToolSetupStatus {
        ToolSetupStatus {
            path: Some("/fake/gh".to_owned()),
            auth: Some(ToolAuthStatus::SignedIn),
        }
    }
}

/// The largest image [`GitHub::image`] downloads: larger than any comment
/// image GitHub would show inline.
pub const MAX_IMAGE_BYTES: usize = 10 * 1024 * 1024;
/// How long [`GitHub::image`] waits for an image.
const IMAGE_TIMEOUT_SECONDS: u64 = 10;

/// How many open pull requests a repository listing returns at most.
pub const OPEN_PULL_REQUEST_LIMIT: u32 = 200;

/// Maximum number of `reviewThreads` pages fetched for one pull request (100 threads/page).
const MAX_REVIEW_THREAD_PAGES: usize = 20;

/// Maximum number of `comments` pages fetched for one GitHub issue (100 comments/page).
const MAX_ISSUE_COMMENT_PAGES: usize = 20;

/// Maximum number of pull requests or issues probed in one aliased GraphQL request.
const MAX_PROBE_BATCH: usize = 10;

/// Maximum number of REST API paths retained in [`GhCli`]'s `ETag` cache.
const API_CACHE_CAPACITY: usize = 64;

/// How long a healthy (`>= 15%` remaining) cached GraphQL rate limit stays fresh.
const RATE_LIMIT_HEALTHY_TTL: Duration = Duration::from_secs(120);

/// How long a low (`< 15%` remaining) cached GraphQL rate limit stays fresh so
/// hourly resets are picked up promptly.
const RATE_LIMIT_LOW_TTL: Duration = Duration::from_secs(30);

/// Remaining-budget threshold separating the healthy and low rate-limit TTLs.
const RATE_LIMIT_HEALTHY_PERCENT: u128 = 15;

const MERGE_SETTINGS_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed autoMergeAllowed}rateLimit{remaining limit}}";
const VIEWER_LOGIN_QUERY: &str = "{viewer{login}rateLimit{remaining limit}}";
const ASSIGNABLE_USERS_QUERY: &str = "query($owner:String!,$name:String!,$endCursor:String){repository(owner:$owner,name:$name){assignableUsers(first:100,after:$endCursor){nodes{login}pageInfo{hasNextPage endCursor}}}rateLimit{remaining limit}}";
const MENTIONED_PULL_REQUESTS_QUERY: &str = "query($q:String!,$endCursor:String){search(query:$q,type:ISSUE,first:100,after:$endCursor){issueCount pageInfo{hasNextPage endCursor}nodes{...on PullRequest{number}}}rateLimit{remaining limit}}";
const ISSUE_CHILDREN_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$endCursor:String){repository(owner:$owner,name:$name){issue(number:$number){subIssues(first:100,after:$endCursor){nodes{url}pageInfo{hasNextPage endCursor}}}}rateLimit{remaining limit}}";
const DEFAULT_BRANCH_QUERY: &str = "query($owner:String!,$name:String!){repository(owner:$owner,name:$name){defaultBranchRef{name}}rateLimit{remaining limit}}";
const FIND_PULL_REQUESTS_QUERY: &str = "query($owner:String!,$name:String!,$branch:String!){repository(owner:$owner,name:$name){pullRequests(headRefName:$branch,first:100,orderBy:{field:CREATED_AT,direction:DESC}){nodes{number state}}}rateLimit{remaining limit}}";
const LIST_OPEN_PULL_REQUESTS_QUERY: &str = "query($owner:String!,$name:String!,$endCursor:String){repository(owner:$owner,name:$name){pullRequests(states:OPEN,first:100,orderBy:{field:CREATED_AT,direction:DESC},after:$endCursor){nodes{number headRefName headRefOid baseRefName isDraft updatedAt}pageInfo{hasNextPage endCursor}}}rateLimit{remaining limit}}";
const FETCH_ISSUE_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){issueOrPullRequest(number:$number){__typename ...on PullRequest{number}...on Issue{title body state url author{login}labels(first:100){nodes{name}}updatedAt createdAt reactionGroups{content users{totalCount}}comments(first:100){nodes{id url author{login}body createdAt viewerDidAuthor reactionGroups{content users{totalCount}}}pageInfo{hasNextPage endCursor}}}}}rateLimit{remaining limit}}";
const ISSUE_COMMENTS_PAGE_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!,$endCursor:String!){repository(owner:$owner,name:$name){issue(number:$number){comments(first:100,after:$endCursor){nodes{id url author{login}body createdAt viewerDidAuthor reactionGroups{content users{totalCount}}}pageInfo{hasNextPage endCursor}}}}rateLimit{remaining limit}}";
const ISSUE_PROBE_FRAGMENT: &str = "fragment I on Issue{state updatedAt reactionGroups{content users{totalCount}}comments(first:100){totalCount nodes{id updatedAt reactionGroups{content users{totalCount}}}}}";
const DESCRIPTION_BODY_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){body viewerCanUpdate viewerCannotUpdateReasons}}rateLimit{remaining limit}}";
const COMMENT_BODY_QUERY: &str = "query($id:ID!){node(id:$id){...on IssueComment{body viewerCanUpdate viewerCannotUpdateReasons}...on PullRequestReview{body viewerCanUpdate viewerCannotUpdateReasons}...on PullRequestReviewComment{body viewerCanUpdate viewerCannotUpdateReasons}}rateLimit{remaining limit}}";
const PULL_REQUEST_TEXT_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){title body}}rateLimit{remaining limit}}";

#[derive(Debug, Clone, Copy)]
struct CachedRateLimit {
    remaining: u64,
    limit: u64,
    observed_at: Instant,
}

impl CachedRateLimit {
    fn is_fresh(self, now: Instant) -> bool {
        let ttl = if self.limit > 0
            && u128::from(self.remaining) * 100
                >= u128::from(self.limit) * RATE_LIMIT_HEALTHY_PERCENT
        {
            RATE_LIMIT_HEALTHY_TTL
        } else {
            RATE_LIMIT_LOW_TTL
        };
        now.saturating_duration_since(self.observed_at) < ttl
    }
}

#[derive(Debug)]
struct ApiCacheEntry {
    path: String,
    etag: String,
    value: Arc<serde_json::Value>,
}

/// Bounded LRU cache mapping REST API paths to their last `ETag` and parsed JSON body.
#[derive(Debug, Default)]
struct ApiGetCache {
    /// Most recently used entries sit at the back; eviction pops from the front.
    entries: VecDeque<ApiCacheEntry>,
}

impl ApiGetCache {
    fn get(&self, path: &str) -> Option<(String, Arc<serde_json::Value>)> {
        self.entries
            .iter()
            .find(|entry| entry.path == path)
            .map(|entry| (entry.etag.clone(), Arc::clone(&entry.value)))
    }

    fn insert(&mut self, path: &str, etag: String, value: Arc<serde_json::Value>) {
        if let Some(position) = self.entries.iter().position(|entry| entry.path == path) {
            let _previous = self.entries.remove(position);
        } else {
            while self.entries.len() >= API_CACHE_CAPACITY {
                let _evicted = self.entries.pop_front();
            }
        }
        self.entries.push_back(ApiCacheEntry {
            path: path.to_owned(),
            etag,
            value,
        });
    }

    fn touch_not_modified(
        &mut self,
        path: &str,
        sent_etag: &str,
        refreshed_etag: Option<&str>,
        value: &Arc<serde_json::Value>,
    ) {
        if let Some(position) = self.entries.iter().position(|entry| entry.path == path) {
            if let Some(entry) = self.entries.get(position)
                && entry.etag != sent_etag
                && refreshed_etag.is_none_or(|etag| entry.etag != etag)
            {
                // A concurrent response already replaced this path with a newer entry.
                return;
            }
            if let Some(mut entry) = self.entries.remove(position) {
                if let Some(etag) = refreshed_etag {
                    etag.clone_into(&mut entry.etag);
                }
                self.entries.push_back(entry);
            }
        } else {
            let etag = refreshed_etag.unwrap_or(sent_etag).to_owned();
            self.insert(path, etag, Arc::clone(value));
        }
    }

    fn remove(&mut self, path: &str) {
        if let Some(position) = self.entries.iter().position(|entry| entry.path == path) {
            let _removed = self.entries.remove(position);
        }
    }
}

/// [`GitHub`] implemented by shelling out to `gh`.
#[derive(Debug, Clone)]
pub struct GhCli {
    exe: Arc<Mutex<Option<PathBuf>>>,
    path_env: Arc<Mutex<String>>,
    /// When set, re-discovers `gh` through `path_env` and this login shell if
    /// the startup binary was missing or moved.
    discover_shell: Option<PathBuf>,
    cancellation: Cancellation,
    api_cache: Arc<Mutex<ApiGetCache>>,
    rate_limit_cache: Arc<Mutex<Option<CachedRateLimit>>>,
}

impl GhCli {
    /// Fetches a long thread's remaining comments, oldest first. A thread
    /// still unfinished after the page limit stays marked incomplete.
    fn fetch_thread_comments(
        &self,
        snapshot: &mut PullRequestSnapshot,
        thread_id: &str,
        cursor: String,
        reference: &str,
    ) -> Result<(), SourceError> {
        let mut next = Some(cursor);
        for _ in 0..MAX_REVIEW_THREAD_PAGES {
            let Some(cursor) = next else {
                break;
            };
            let invocation = self
                .invocation()?
                .args(["api", "graphql", "-f"])
                .arg(format!("query={}", parse::THREAD_COMMENTS_PAGE_QUERY))
                .args(["-f", &format!("id={thread_id}")])
                .args(["-f", &format!("endCursor={cursor}")]);
            let response = self.graphql_json(&invocation, reference)?;
            let node = response
                .pointer("/data/node")
                .filter(|node| !node.is_null())
                .ok_or_else(|| SourceError::Parse {
                    detail: format!("missing review thread {thread_id} in {reference}"),
                })?;
            next = parse::append_thread_comments(snapshot, thread_id, node)
                .map_err(|detail| SourceError::Parse { detail })?;
        }
        Ok(())
    }

    pub fn new(exe: Option<PathBuf>, path_env: String) -> Self {
        Self {
            exe: Arc::new(Mutex::new(exe)),
            path_env: Arc::new(Mutex::new(path_env)),
            discover_shell: None,
            cancellation: Cancellation::default(),
            api_cache: Arc::new(Mutex::new(ApiGetCache::default())),
            rate_limit_cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Creates a `GhCli` that can discover `gh` after startup using `shell`
    /// when it wasn't installed at launch.
    pub fn discovering(exe: Option<PathBuf>, path_env: String, shell: PathBuf) -> Self {
        Self {
            exe: Arc::new(Mutex::new(exe)),
            path_env: Arc::new(Mutex::new(path_env)),
            discover_shell: Some(shell),
            cancellation: Cancellation::default(),
            api_cache: Arc::new(Mutex::new(ApiGetCache::default())),
            rate_limit_cache: Arc::new(Mutex::new(None)),
        }
    }

    fn resolve_exe(&self) -> (Option<PathBuf>, String) {
        let cached = self
            .exe
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let current_path = self
            .path_env
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(path) = cached.filter(|path| super::env::is_executable(path)) {
            return (Some(path), current_path);
        }
        let Some(shell) = self.discover_shell.as_deref() else {
            return (None, current_path);
        };
        if let Some(found) = super::env::find_executable(&current_path, "gh") {
            *self
                .exe
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(found.clone());
            return (Some(found), current_path);
        }
        if let Ok(fresh_path) = super::env::login_shell_path_for(shell, &current_path)
            && let Some(found) = super::env::find_executable(&fresh_path, "gh")
        {
            *self
                .exe
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(found.clone());
            fresh_path.clone_into(
                &mut self
                    .path_env
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
            return (Some(found), fresh_path);
        }
        (None, current_path)
    }

    fn invocation(&self) -> Result<Invocation, SourceError> {
        let (exe, path_env) = self.resolve_exe();
        let exe = exe.ok_or(SourceError::Request {
            source: ToolError::Missing { tool: "gh" },
        })?;
        Ok(Invocation::new(&exe, &path_env)
            .timeout(Duration::from_secs(30))
            .cancelled_by(self.cancellation.clone()))
    }

    fn update_comment_invocation(
        invocation: Invocation,
        mutation: &str,
        id: &str,
        body: &str,
    ) -> Invocation {
        let input = serde_json::json!({
            "query": mutation,
            "variables": { "id": id, "body": body },
        });
        invocation
            .args(["api", "graphql", "--input", "-"])
            .stdin(input.to_string())
    }

    fn output(invocation: &Invocation, reference: &str) -> Result<String, SourceError> {
        invocation
            .run()
            .map(|output| output.stdout)
            .map_err(|source| classify_failure(reference, source))
    }

    fn json<T: DeserializeOwned>(
        invocation: &Invocation,
        reference: &str,
    ) -> Result<T, SourceError> {
        serde_json::from_str(&Self::output(invocation, reference)?).map_err(|error| {
            SourceError::Parse {
                detail: error.to_string(),
            }
        })
    }

    fn store_rate_limit(&self, remaining: u64, limit: u64) {
        *self
            .rate_limit_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(CachedRateLimit {
            remaining,
            limit,
            observed_at: Instant::now(),
        });
    }

    fn record_rate_limit(&self, value: &serde_json::Value) {
        let remaining = value
            .pointer("/data/rateLimit/remaining")
            .and_then(serde_json::Value::as_u64);
        let limit = value
            .pointer("/data/rateLimit/limit")
            .and_then(serde_json::Value::as_u64);
        if let (Some(remaining), Some(limit)) = (remaining, limit) {
            self.store_rate_limit(remaining, limit);
        }
    }

    fn graphql_json(
        &self,
        invocation: &Invocation,
        reference: &str,
    ) -> Result<serde_json::Value, SourceError> {
        let value: serde_json::Value = Self::json(invocation, reference)?;
        self.record_rate_limit(&value);
        Ok(value)
    }

    fn graphql_pages(
        &self,
        invocation: &Invocation,
        reference: &str,
    ) -> Result<Vec<serde_json::Value>, SourceError> {
        let pages: Vec<serde_json::Value> = Self::json(invocation, reference)?;
        for page in &pages {
            self.record_rate_limit(page);
        }
        Ok(pages)
    }

    fn rate_limit_at(&self, now: Instant) -> Result<Option<(u64, u64)>, SourceError> {
        if let Some(cached) = *self
            .rate_limit_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            && cached.is_fresh(now)
        {
            return Ok(Some((cached.remaining, cached.limit)));
        }
        let output = self
            .invocation()?
            .args([
                "api",
                "rate_limit",
                "--jq",
                r#".resources.graphql | "\(.remaining) \(.limit)""#,
            ])
            .output()
            .map_err(|source| SourceError::Request { source })?;
        if !output.success {
            return Ok(None);
        }
        let mut parts = output.stdout.split_whitespace().map(str::parse::<u64>);
        let rate_limit = match (parts.next(), parts.next()) {
            (Some(Ok(remaining)), Some(Ok(limit))) => {
                self.store_rate_limit(remaining, limit);
                Some((remaining, limit))
            }
            _ => None,
        };
        Ok(rate_limit)
    }

    /// `gh pr <command> N --repo R`, for commands that take nothing else.
    fn pull_request_command(
        &self,
        command: &str,
        repo: &RepoRef,
        number: u32,
    ) -> Result<(), SourceError> {
        let invocation = self.invocation()?.args([
            "pr",
            command,
            &number.to_string(),
            "--repo",
            &repo.to_string(),
        ]);
        Self::output(&invocation, &format!("{repo}#{number}")).map(|_| ())
    }

    fn probe_pull_request_chunk(
        &self,
        repo: &RepoRef,
        chunk: &[u32],
        viewer: Option<&Viewer>,
    ) -> Result<HashMap<u32, PullRequestProbe>, SourceError> {
        let reference = if let [number] = chunk {
            format!("{repo}#{number}")
        } else {
            repo.to_string()
        };
        let mut aliases = String::new();
        for (idx, number) in chunk.iter().enumerate() {
            let _written = write!(aliases, "p{idx}:pullRequest(number:{number}){{...P}}");
        }
        let query = format!(
            "query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{{aliases}}}rateLimit{{remaining limit}}}}{}",
            parse::PULL_REQUEST_PROBE_FRAGMENT
        );
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={query}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)]);
        let response = self.graphql_json(&invocation, &reference)?;
        let repository = graphql_repository(&response, &reference)?;
        let mut results = HashMap::with_capacity(chunk.len());
        for (idx, &number) in chunk.iter().enumerate() {
            let alias = format!("p{idx}");
            let pr_value = repository.get(&alias).ok_or_else(|| SourceError::Parse {
                detail: format!("missing {alias} in pull request probe response for {reference}"),
            })?;
            if pr_value.is_null() {
                if chunk.len() == 1 {
                    return Err(SourceError::Inaccessible {
                        reference,
                        detail: format!("GitHub returned no pull request for {repo}#{number}"),
                    });
                }
                continue;
            }
            let probe =
                parse::probe(pr_value, viewer).map_err(|detail| SourceError::Parse { detail })?;
            let _previous = results.insert(number, probe);
        }
        Ok(results)
    }

    fn probe_issue_chunk(
        &self,
        repo: &RepoRef,
        chunk: &[u32],
    ) -> Result<HashMap<u32, IssueProbe>, SourceError> {
        let reference = if let [number] = chunk {
            format!("{repo}#{number}")
        } else {
            repo.to_string()
        };
        let mut aliases = String::new();
        for (idx, number) in chunk.iter().enumerate() {
            let _written = write!(aliases, "i{idx}:issue(number:{number}){{...I}}");
        }
        let query = format!(
            "query($owner:String!,$name:String!){{repository(owner:$owner,name:$name){{{aliases}}}rateLimit{{remaining limit}}}}{ISSUE_PROBE_FRAGMENT}"
        );
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={query}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)]);
        let response = self.graphql_json(&invocation, &reference)?;
        let repository = graphql_repository(&response, &reference)?;
        let mut results = HashMap::with_capacity(chunk.len());
        for (idx, &number) in chunk.iter().enumerate() {
            let alias = format!("i{idx}");
            let issue_value = repository.get(&alias).ok_or_else(|| SourceError::Parse {
                detail: format!("missing {alias} in issue probe response for {reference}"),
            })?;
            if issue_value.is_null() {
                if chunk.len() == 1 {
                    return Err(SourceError::Inaccessible {
                        reference,
                        detail: format!("GitHub returned no issue for {repo}#{number}"),
                    });
                }
                continue;
            }
            let parsed: GhIssueProbe =
                serde_json::from_value(issue_value.clone()).map_err(|error| {
                    SourceError::Parse {
                        detail: error.to_string(),
                    }
                })?;
            let _previous = results.insert(number, parsed.into_probe());
        }
        Ok(results)
    }
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhPageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhLabelsConnection {
    nodes: Vec<Option<GhLabel>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhCommentsConnection {
    nodes: Vec<Option<GhComment>>,
    page_info: GhPageInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhIssue {
    title: String,
    body: String,
    state: String,
    url: String,
    author: Option<GhLogin>,
    labels: GhLabelsConnection,
    updated_at: String,
    created_at: String,
    comments: GhCommentsConnection,
    reaction_groups: Vec<GhReactionGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhIssueProbe {
    state: String,
    updated_at: String,
    reaction_groups: Vec<GhReactionGroup>,
    comments: GhIssueProbeComments,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhIssueProbeComments {
    total_count: u32,
    nodes: Vec<Option<GhIssueProbeComment>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhIssueProbeComment {
    id: String,
    updated_at: String,
    reaction_groups: Vec<GhReactionGroup>,
}

impl GhIssueProbe {
    fn into_probe(self) -> IssueProbe {
        IssueProbe {
            state: self.state,
            updated_at: self.updated_at,
            reactions: reactions(self.reaction_groups),
            comments_total_count: self.comments.total_count,
            comments: self
                .comments
                .nodes
                .into_iter()
                .flatten()
                .map(|comment| IssueCommentProbe {
                    id: comment.id,
                    updated_at: comment.updated_at,
                    reactions: reactions(comment.reaction_groups),
                })
                .collect(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct GhMergeMethods {
    #[serde(rename = "mergeCommitAllowed")]
    merge_commit: bool,
    #[serde(rename = "squashMergeAllowed")]
    squash_merge: bool,
    #[serde(rename = "rebaseMergeAllowed")]
    rebase_merge: bool,
    #[serde(default, rename = "autoMergeAllowed")]
    auto_merge: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct GhFoundPullRequest {
    number: u32,
    state: String,
}

fn convert_issue_comments(nodes: Vec<Option<GhComment>>) -> Vec<IssueComment> {
    nodes
        .into_iter()
        .flatten()
        .map(|comment| IssueComment {
            id: comment.id,
            url: comment.url,
            author: comment.author.map(|author| author.login),
            body: comment.body,
            created_at: comment.created_at,
            viewer_did_author: comment.viewer_did_author,
            reactions: reactions(comment.reaction_groups),
        })
        .collect()
}

fn next_page_cursor(page_info: &GhPageInfo, context: &str) -> Result<Option<String>, SourceError> {
    if !page_info.has_next_page {
        return Ok(None);
    }
    let cursor = page_info
        .end_cursor
        .as_deref()
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| SourceError::Parse {
            detail: format!("missing pageInfo.endCursor in {context}"),
        })?;
    Ok(Some(cursor))
}

fn dedup_numbers(numbers: &[u32]) -> Vec<u32> {
    let mut unique = Vec::with_capacity(numbers.len());
    for &number in numbers {
        if !unique.contains(&number) {
            unique.push(number);
        }
    }
    unique
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhComment {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    url: Option<String>,
    author: Option<GhLogin>,
    body: String,
    created_at: String,
    viewer_did_author: bool,
    reaction_groups: Vec<GhReactionGroup>,
}

#[derive(Debug, Deserialize)]
struct GhReactionGroup {
    content: String,
    users: GhCount,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhCount {
    total_count: u32,
}

fn reactions(groups: Vec<GhReactionGroup>) -> Vec<Reaction> {
    groups
        .into_iter()
        .filter(|group| group.users.total_count > 0)
        .map(|group| Reaction {
            content: group.content,
            count: group.users.total_count,
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct GhLogin {
    login: String,
}

#[derive(Debug, Deserialize)]
struct GhLabel {
    name: String,
}

impl GitHub for GhCli {
    fn cancel_pending(&self) {
        self.cancellation.cancel();
    }

    fn cli_status(&self) -> ToolSetupStatus {
        let (exe, path_env) = self.resolve_exe();
        let Some(exe) = exe else {
            return ToolSetupStatus {
                path: None,
                auth: None,
            };
        };
        let auth = check_gh_auth(&exe, &path_env, &self.cancellation);
        ToolSetupStatus {
            path: Some(exe.display().to_string()),
            auth: Some(auth),
        }
    }

    fn fetch_issue(&self, issue: &IssueRef, now: Timestamp) -> Result<IssueSnapshot, SourceError> {
        let reference = issue.to_string();
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={FETCH_ISSUE_QUERY}"))
            .args(["-f", &format!("owner={}", issue.repo.owner)])
            .args(["-f", &format!("name={}", issue.repo.name)])
            .args(["-F", &format!("number={}", issue.number)]);
        let response = self.graphql_json(&invocation, &reference)?;
        let repository = graphql_repository(&response, &reference)?;
        let item = repository
            .get("issueOrPullRequest")
            .ok_or_else(|| SourceError::Parse {
                detail: format!("missing issueOrPullRequest in response for {reference}"),
            })?;
        if item.is_null() {
            return Err(SourceError::Inaccessible {
                reference,
                detail: format!("GitHub returned no issue for {issue}"),
            });
        }
        match item.get("__typename").and_then(serde_json::Value::as_str) {
            Some("PullRequest") => return Err(SourceError::IsPullRequest { reference }),
            Some("Issue") => {}
            other => {
                return Err(SourceError::Parse {
                    detail: format!("unexpected issueOrPullRequest type {other:?} for {reference}"),
                });
            }
        }
        let parsed: GhIssue =
            serde_json::from_value(item.clone()).map_err(|error| SourceError::Parse {
                detail: error.to_string(),
            })?;
        let mut next_cursor =
            next_page_cursor(&parsed.comments.page_info, &format!("issue {reference}"))?;
        let mut comments = convert_issue_comments(parsed.comments.nodes);

        for _ in 1..MAX_ISSUE_COMMENT_PAGES {
            let Some(cursor) = next_cursor else {
                break;
            };
            let invocation = self
                .invocation()?
                .args(["api", "graphql", "-f"])
                .arg(format!("query={ISSUE_COMMENTS_PAGE_QUERY}"))
                .args(["-f", &format!("owner={}", issue.repo.owner)])
                .args(["-f", &format!("name={}", issue.repo.name)])
                .args(["-F", &format!("number={}", issue.number)])
                .args(["-f", &format!("endCursor={cursor}")]);
            let response = self.graphql_json(&invocation, &reference)?;
            let repository = graphql_repository(&response, &reference)?;
            let issue_node = repository.get("issue").ok_or_else(|| SourceError::Parse {
                detail: format!("missing issue in comments continuation for {reference}"),
            })?;
            if issue_node.is_null() {
                return Err(SourceError::Inaccessible {
                    reference,
                    detail: format!("GitHub returned no issue for {issue}"),
                });
            }
            let comments_value = issue_node
                .get("comments")
                .ok_or_else(|| SourceError::Parse {
                    detail: format!("missing comments in continuation for {reference}"),
                })?;
            let page: GhCommentsConnection = serde_json::from_value(comments_value.clone())
                .map_err(|error| SourceError::Parse {
                    detail: error.to_string(),
                })?;
            next_cursor = next_page_cursor(&page.page_info, &format!("issue {reference}"))?;
            comments.extend(convert_issue_comments(page.nodes));
        }

        Ok(IssueSnapshot {
            title: parsed.title,
            body: parsed.body,
            state: parsed.state,
            url: parsed.url,
            author: parsed.author.map(|author| author.login),
            labels: parsed
                .labels
                .nodes
                .into_iter()
                .flatten()
                .map(|label| label.name)
                .collect(),
            updated_at: parsed.updated_at,
            created_at: Some(parsed.created_at),
            comments,
            reactions: reactions(parsed.reaction_groups),
            fetched_at: now,
        })
    }

    fn probe_issues(
        &self,
        repo: &RepoRef,
        numbers: &[u32],
    ) -> Result<Option<HashMap<u32, IssueProbe>>, SourceError> {
        let unique = dedup_numbers(numbers);
        if unique.is_empty() {
            return Ok(Some(HashMap::new()));
        }
        let mut results = HashMap::with_capacity(unique.len());
        for chunk in unique.chunks(MAX_PROBE_BATCH) {
            match self.probe_issue_chunk(repo, chunk) {
                Ok(chunk_map) => results.extend(chunk_map),
                Err(error) if !is_partial_batch_error(&error) || unique.len() == 1 => {
                    return Err(error);
                }
                Err(_) if chunk.len() > 1 => {
                    for &number in chunk {
                        match self.probe_issue_chunk(repo, &[number]) {
                            Ok(single) => results.extend(single),
                            Err(error) if !is_partial_batch_error(&error) => {
                                return Err(error);
                            }
                            Err(_) => {}
                        }
                    }
                }
                Err(_) => {}
            }
        }
        Ok(Some(results))
    }

    fn issue_children(&self, issue: &IssueRef) -> Result<Vec<IssueRef>, SourceError> {
        let reference = issue.to_string();
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "--paginate", "--slurp", "-f"])
            .arg(format!("query={ISSUE_CHILDREN_QUERY}"))
            .args(["-f", &format!("owner={}", issue.repo.owner)])
            .args(["-f", &format!("name={}", issue.repo.name)])
            .args(["-F", &format!("number={}", issue.number)]);
        let pages = self.graphql_pages(&invocation, &reference)?;
        let mut children = Vec::new();
        for page in &pages {
            let repository = graphql_repository(page, &reference)?;
            let issue_node = repository.get("issue").ok_or_else(|| SourceError::Parse {
                detail: format!("missing issue in sub-issues response for {reference}"),
            })?;
            if issue_node.is_null() {
                return Err(SourceError::Inaccessible {
                    reference,
                    detail: format!("GitHub returned no issue for {issue}"),
                });
            }
            let nodes = issue_node
                .pointer("/subIssues/nodes")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| SourceError::Parse {
                    detail: format!("missing subIssues.nodes in response for {reference}"),
                })?;
            for node in nodes {
                if node.is_null() {
                    continue;
                }
                let url = node
                    .get("url")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| SourceError::Parse {
                        detail: format!("missing sub-issue url in response for {reference}"),
                    })?;
                children.push(parse_reference(url, None)?);
            }
        }
        Ok(children)
    }

    fn image(&self, url: &str) -> Result<Vec<u8>, SourceError> {
        // `gh api` sends the user's token only to GitHub's own hosts. Comment
        // images can come from any server, so the download stops as soon as
        // it passes the size limit, and a slow server gives up sooner.
        self.invocation()?
            .args(["api", url])
            .max_stdout(MAX_IMAGE_BYTES)
            .timeout(Duration::from_secs(IMAGE_TIMEOUT_SECONDS))
            .run_bytes()
            .map_err(|source| classify_failure(url, source))
    }

    fn viewer_login(&self) -> Result<String, SourceError> {
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={VIEWER_LOGIN_QUERY}"));
        let response = self.graphql_json(&invocation, "the signed-in user")?;
        let login = response
            .pointer("/data/viewer/login")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|login| !login.is_empty())
            .ok_or_else(|| SourceError::Parse {
                detail: "GitHub returned no login for the signed-in user".to_owned(),
            })?;
        Ok(login.to_owned())
    }

    fn list_open_pull_requests(
        &self,
        repo: &RepoRef,
    ) -> Result<Vec<ListedPullRequest>, SourceError> {
        let limit = usize::try_from(OPEN_PULL_REQUEST_LIMIT).unwrap_or(usize::MAX);
        let max_pages = limit.div_ceil(100);
        let reference = repo.to_string();
        let mut collected = Vec::new();
        let mut cursor: Option<String> = None;

        for _ in 0..max_pages {
            let mut invocation = self
                .invocation()?
                .args(["api", "graphql", "-f"])
                .arg(format!("query={LIST_OPEN_PULL_REQUESTS_QUERY}"))
                .args(["-f", &format!("owner={}", repo.owner)])
                .args(["-f", &format!("name={}", repo.name)]);
            if let Some(end_cursor) = &cursor {
                invocation = invocation.args(["-f", &format!("endCursor={end_cursor}")]);
            }
            let response = self.graphql_json(&invocation, &reference)?;
            let repository = graphql_repository(&response, &reference)?;
            let pull_requests =
                repository
                    .get("pullRequests")
                    .ok_or_else(|| SourceError::Parse {
                        detail: format!("missing pullRequests in open PR listing for {repo}"),
                    })?;
            let nodes = pull_requests
                .get("nodes")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| SourceError::Parse {
                    detail: format!("missing pullRequests.nodes in open PR listing for {repo}"),
                })?;
            for node in nodes {
                if collected.len() >= limit {
                    break;
                }
                collected
                    .push(parse::listing(node).map_err(|detail| SourceError::Parse { detail })?);
            }
            let has_next_page = pull_requests
                .pointer("/pageInfo/hasNextPage")
                .and_then(serde_json::Value::as_bool)
                .ok_or_else(|| SourceError::Parse {
                    detail: format!(
                        "missing pullRequests.pageInfo.hasNextPage in open PR listing for {repo}"
                    ),
                })?;
            if !has_next_page || collected.len() >= limit {
                break;
            }
            let next_cursor = pull_requests
                .pointer("/pageInfo/endCursor")
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .map(ToOwned::to_owned)
                .ok_or_else(|| SourceError::Parse {
                    detail: format!(
                        "missing pullRequests.pageInfo.endCursor in open PR listing for {repo}"
                    ),
                })?;
            cursor = Some(next_cursor);
        }
        Ok(collected)
    }

    fn mentioned_pull_requests(&self, repo: &RepoRef) -> Result<Vec<u32>, SourceError> {
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "--paginate", "--slurp", "-f"])
            .arg(format!("query={MENTIONED_PULL_REQUESTS_QUERY}"))
            .args(["-f", &format!("q=is:pr is:open repo:{repo} mentions:@me")]);
        let pages = self.graphql_pages(&invocation, &repo.to_string())?;
        let mut numbers = Vec::new();
        for page in &pages {
            let nodes = page
                .pointer("/data/search/nodes")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| SourceError::Parse {
                    detail: "Invalid GitHub mention search results.".to_owned(),
                })?;
            for node in nodes {
                if node.is_null() || node.as_object().is_some_and(serde_json::Map::is_empty) {
                    continue;
                }
                let number = node
                    .get("number")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| SourceError::Parse {
                        detail: "Invalid PR number in mention search.".to_owned(),
                    })?;
                numbers.push(number);
            }
        }
        Ok(numbers)
    }

    fn comment_on_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        body: &str,
    ) -> Result<(), SourceError> {
        let invocation = self
            .invocation()?
            .args([
                "pr",
                "comment",
                &number.to_string(),
                "--repo",
                &repo.to_string(),
                "--body-file",
                "-",
            ])
            .stdin(body);
        Self::output(&invocation, &format!("{repo}#{number}")).map(|_| ())
    }

    fn request_reviewers(
        &self,
        repo: &RepoRef,
        number: u32,
        reviewers: &[String],
    ) -> Result<(), SourceError> {
        let invocation = self.invocation()?.args([
            "pr",
            "edit",
            &number.to_string(),
            "--repo",
            &repo.to_string(),
            "--add-reviewer",
            &reviewers.join(","),
        ]);
        Self::output(&invocation, &format!("{repo}#{number}")).map(|_| ())
    }

    fn edit_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        title: &str,
        body: &str,
    ) -> Result<(), SourceError> {
        let invocation = self
            .invocation()?
            .args([
                "pr",
                "edit",
                &number.to_string(),
                "--repo",
                &repo.to_string(),
                "--title",
                title,
                "--body-file",
                "-",
            ])
            .stdin(body);
        Self::output(&invocation, &format!("{repo}#{number}")).map(|_| ())
    }

    fn fetch_editable_body(
        &self,
        repo: &RepoRef,
        text: EditableText<'_>,
    ) -> Result<EditableBody, SourceError> {
        let reference = format!("{repo} {text}");
        let invocation = match text {
            EditableText::Description { number } => self
                .invocation()?
                .args(["api", "graphql", "-f"])
                .arg(format!("query={DESCRIPTION_BODY_QUERY}"))
                .args(["-f", &format!("owner={}", repo.owner)])
                .args(["-f", &format!("name={}", repo.name)])
                .args(["-F", &format!("number={number}")]),
            EditableText::Comment { id }
            | EditableText::Review { id }
            | EditableText::ReviewComment { id } => self
                .invocation()?
                .args(["api", "graphql", "-f"])
                .arg(format!("query={COMMENT_BODY_QUERY}"))
                .args(["-f", &format!("id={id}")]),
        };
        let response = self.graphql_json(&invocation, &reference)?;
        let node = match text {
            EditableText::Description { .. } => graphql_pull_request(&response, &reference)?,
            EditableText::Comment { .. }
            | EditableText::Review { .. }
            | EditableText::ReviewComment { .. } => response
                .pointer("/data/node")
                .filter(|node| node.get("body").is_some())
                .ok_or_else(|| SourceError::Inaccessible {
                    reference: reference.clone(),
                    detail: format!("GitHub returned no comment for {reference}"),
                })?,
        };
        let body = match node.get("body") {
            Some(serde_json::Value::String(body)) => body.clone(),
            Some(serde_json::Value::Null) => String::new(),
            _ => {
                return Err(SourceError::Parse {
                    detail: format!("missing body in response for {reference}"),
                });
            }
        };
        let access = parse::edit_access(node).ok_or_else(|| SourceError::Parse {
            detail: format!("missing viewerCanUpdate in response for {reference}"),
        })?;
        Ok(EditableBody { body, access })
    }

    fn update_body(
        &self,
        repo: &RepoRef,
        text: EditableText<'_>,
        body: &str,
    ) -> Result<(), SourceError> {
        let reference = format!("{repo} {text}");
        let invocation = match text {
            EditableText::Description { number } => self
                .invocation()?
                .args(["api", "--method", "PATCH"])
                .arg(format!("repos/{}/{}/pulls/{number}", repo.owner, repo.name))
                .args(["--input", "-"])
                .stdin(serde_json::json!({ "body": body }).to_string()),
            EditableText::Comment { id } => Self::update_comment_invocation(
                self.invocation()?,
                "mutation($id: ID!, $body: String!) { updateIssueComment(input: {id: $id, body: $body}) { issueComment { id } } }",
                id,
                body,
            ),
            EditableText::Review { id } => Self::update_comment_invocation(
                self.invocation()?,
                "mutation($id: ID!, $body: String!) { updatePullRequestReview(input: {pullRequestReviewId: $id, body: $body}) { pullRequestReview { id } } }",
                id,
                body,
            ),
            EditableText::ReviewComment { id } => Self::update_comment_invocation(
                self.invocation()?,
                "mutation($id: ID!, $body: String!) { updatePullRequestReviewComment(input: {pullRequestReviewCommentId: $id, body: $body}) { pullRequestReviewComment { id } } }",
                id,
                body,
            ),
        };
        Self::output(&invocation, &reference).map(|_| ())
    }

    fn mark_pull_request_ready(&self, repo: &RepoRef, number: u32) -> Result<(), SourceError> {
        self.pull_request_command("ready", repo, number)
    }

    fn close_pull_request(&self, repo: &RepoRef, number: u32) -> Result<(), SourceError> {
        self.pull_request_command("close", repo, number)
    }

    fn reopen_pull_request(&self, repo: &RepoRef, number: u32) -> Result<(), SourceError> {
        self.pull_request_command("reopen", repo, number)
    }

    fn merge_settings(&self, repo: &RepoRef) -> Result<MergeSettings, SourceError> {
        let reference = repo.to_string();
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={MERGE_SETTINGS_QUERY}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)]);
        let response = self.graphql_json(&invocation, &reference)?;
        let repository = graphql_repository(&response, &reference)?;
        let allows: GhMergeMethods =
            serde_json::from_value(repository.clone()).map_err(|error| SourceError::Parse {
                detail: error.to_string(),
            })?;
        Ok(MergeSettings {
            methods: MergeMethod::ALL
                .into_iter()
                .filter(|method| match method {
                    MergeMethod::Merge => allows.merge_commit,
                    MergeMethod::Squash => allows.squash_merge,
                    MergeMethod::Rebase => allows.rebase_merge,
                })
                .collect(),
            auto_merge: allows.auto_merge.unwrap_or(false),
        })
    }

    fn merge_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        head_sha: &str,
        method: MergeMethod,
    ) -> Result<(), SourceError> {
        let invocation = self.invocation()?.args([
            "pr",
            "merge",
            &number.to_string(),
            "--repo",
            &repo.to_string(),
            &format!("--{}", method.name()),
            "--match-head-commit",
            head_sha,
        ]);
        Self::output(&invocation, &format!("{repo}#{number}")).map(|_| ())
    }

    fn enable_auto_merge(
        &self,
        repo: &RepoRef,
        number: u32,
        head_sha: &str,
        method: MergeMethod,
    ) -> Result<(), SourceError> {
        let reference = format!("{repo}#{number}");
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "--paginate", "--slurp", "-f"])
            .arg(format!("query={}", parse::AUTO_MERGE_QUERY))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)])
            .args(["-F", &format!("number={number}")]);
        let pages = self.graphql_pages(&invocation, &reference)?;
        let id = parse::auto_merge_id(&pages, head_sha)
            .map_err(|detail| SourceError::Parse { detail })?;
        // `gh pr merge --auto` merges immediately when GitHub considers a PR
        // mergeable, even with optional checks pending. Only enable auto-merge.
        let input = serde_json::json!({
            "query": "mutation($input: EnablePullRequestAutoMergeInput!) { enablePullRequestAutoMerge(input: $input) { clientMutationId } }",
            "variables": {"input": {
                "pullRequestId": id,
                "expectedHeadOid": head_sha,
                "mergeMethod": method.name().to_ascii_uppercase(),
            }},
        });
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "--input", "-"])
            .stdin(input.to_string());
        Self::output(&invocation, &reference).map(|_| ())
    }

    fn post_review(
        &self,
        repo: &RepoRef,
        number: u32,
        review: &NewReview,
    ) -> Result<(), SourceError> {
        let comments: Vec<serde_json::Value> = review
            .comments
            .iter()
            .map(|comment| {
                serde_json::json!({
                    "path": comment.path,
                    "line": comment.line,
                    "side": if comment.old_side { "LEFT" } else { "RIGHT" },
                    "body": comment.body,
                })
            })
            .collect();
        let input = serde_json::json!({
            "commit_id": review.commit_id,
            "body": review.body,
            "event": review.event.as_str(),
            "comments": comments,
        });
        let invocation = self
            .invocation()?
            .args([
                "api",
                "--method",
                "POST",
                &format!("repos/{repo}/pulls/{number}/reviews"),
                "--input",
                "-",
            ])
            .stdin(input.to_string());
        Self::output(&invocation, &format!("{repo}#{number}")).map(|_| ())
    }

    fn resolve_review_thread(&self, repo: &RepoRef, thread_id: &str) -> Result<(), SourceError> {
        let invocation = self.invocation()?.args([
            "api",
            "graphql",
            "-f",
            "query=mutation($id: ID!) { resolveReviewThread(input: {threadId: $id}) { thread { isResolved } } }",
            "-f",
            &format!("id={thread_id}"),
        ]);
        let response: serde_json::Value = Self::json(&invocation, &repo.to_string())?;
        if response
            .pointer("/data/resolveReviewThread/thread/isResolved")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        {
            return Err(SourceError::Parse {
                detail: format!(
                    "GitHub did not confirm that review thread {thread_id} was resolved"
                ),
            });
        }
        Ok(())
    }

    fn unresolve_review_thread(&self, repo: &RepoRef, thread_id: &str) -> Result<(), SourceError> {
        let invocation = self.invocation()?.args([
            "api",
            "graphql",
            "-f",
            "query=mutation($id: ID!) { unresolveReviewThread(input: {threadId: $id}) { thread { isResolved } } }",
            "-f",
            &format!("id={thread_id}"),
        ]);
        let response: serde_json::Value = Self::json(&invocation, &repo.to_string())?;
        if response
            .pointer("/data/unresolveReviewThread/thread/isResolved")
            .and_then(serde_json::Value::as_bool)
            != Some(false)
        {
            return Err(SourceError::Parse {
                detail: format!(
                    "GitHub did not confirm that review thread {thread_id} was reopened"
                ),
            });
        }
        Ok(())
    }

    fn reply_to_review_thread(
        &self,
        repo: &RepoRef,
        thread_id: &str,
        body: &str,
    ) -> Result<String, SourceError> {
        let input = serde_json::json!({
            "query": "mutation($threadId: ID!, $body: String!) { addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: $threadId, body: $body}) { comment { id } } }",
            "variables": {
                "threadId": thread_id,
                "body": body,
            },
        });
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "--input", "-"])
            .stdin(input.to_string());
        let response: serde_json::Value = Self::json(&invocation, &repo.to_string())?;
        response
            .pointer("/data/addPullRequestReviewThreadReply/comment/id")
            .and_then(serde_json::Value::as_str)
            .filter(|id| !id.is_empty())
            .map(ToOwned::to_owned)
            .ok_or_else(|| SourceError::Parse {
                detail: format!("GitHub did not confirm a reply id for review thread {thread_id}"),
            })
    }

    fn assignable_users(&self, repo: &RepoRef) -> Result<Vec<String>, SourceError> {
        let reference = repo.to_string();
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "--paginate", "--slurp", "-f"])
            .arg(format!("query={ASSIGNABLE_USERS_QUERY}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)]);
        let pages = self.graphql_pages(&invocation, &reference)?;
        let mut logins = Vec::new();
        for page in &pages {
            let repository = graphql_repository(page, &reference)?;
            let nodes = repository
                .pointer("/assignableUsers/nodes")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| SourceError::Parse {
                    detail: format!("missing assignableUsers.nodes in response for {reference}"),
                })?;
            for node in nodes {
                if node.is_null() {
                    continue;
                }
                let login = node
                    .get("login")
                    .and_then(serde_json::Value::as_str)
                    .map(str::trim)
                    .ok_or_else(|| SourceError::Parse {
                        detail: format!(
                            "missing assignable user login in response for {reference}"
                        ),
                    })?;
                if !login.is_empty() {
                    logins.push(login.to_owned());
                }
            }
        }
        Ok(logins)
    }

    fn create_pull_request(
        &self,
        repo: &RepoRef,
        request: &NewPullRequest<'_>,
    ) -> Result<u32, SourceError> {
        let mut invocation = self
            .invocation()?
            .args([
                "pr",
                "create",
                "--repo",
                &repo.to_string(),
                "--head",
                request.head,
                "--base",
                request.base,
                "--title",
                request.title,
                "--body-file",
                "-",
            ])
            .stdin(request.body);
        if request.draft {
            invocation = invocation.arg("--draft");
        }
        // gh prints the new pull request's URL, ending in its number.
        let url = Self::output(&invocation, &repo.to_string())?;
        url.trim()
            .rsplit('/')
            .next()
            .and_then(|number| number.parse().ok())
            .ok_or_else(|| SourceError::Parse {
                detail: format!("expected a pull request URL, got {}", url.trim()),
            })
    }

    fn find_pull_requests(&self, repo: &RepoRef, branch: &str) -> Result<Vec<u32>, SourceError> {
        self.find_pull_requests_with_state(repo, branch)
            .map(|found| found.into_iter().map(|pr| pr.number).collect())
    }

    fn find_pull_requests_with_state(
        &self,
        repo: &RepoRef,
        branch: &str,
    ) -> Result<Vec<FoundPullRequest>, SourceError> {
        let reference = repo.to_string();
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={FIND_PULL_REQUESTS_QUERY}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)])
            .args(["-f", &format!("branch={branch}")]);
        let response = self.graphql_json(&invocation, &reference)?;
        let repository = graphql_repository(&response, &reference)?;
        let nodes = repository
            .pointer("/pullRequests/nodes")
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| SourceError::Parse {
                detail: format!("missing pullRequests.nodes in response for {reference}"),
            })?;
        nodes
            .iter()
            .map(|node| {
                let parsed: GhFoundPullRequest =
                    serde_json::from_value(node.clone()).map_err(|error| SourceError::Parse {
                        detail: error.to_string(),
                    })?;
                let state = match parsed.state.as_str() {
                    "OPEN" => PullRequestState::Open,
                    "MERGED" => PullRequestState::Merged,
                    "CLOSED" => PullRequestState::Closed,
                    other => {
                        return Err(SourceError::Parse {
                            detail: format!("unknown pull request state {other:?}"),
                        });
                    }
                };
                Ok(FoundPullRequest {
                    number: parsed.number,
                    state,
                })
            })
            .collect()
    }

    fn fetch_pull_request_text(
        &self,
        repo: &RepoRef,
        number: u32,
    ) -> Result<OwnedPullRequestText, SourceError> {
        let reference = format!("{repo}#{number}");
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={PULL_REQUEST_TEXT_QUERY}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)])
            .args(["-F", &format!("number={number}")]);
        let response = self.graphql_json(&invocation, &reference)?;
        let pull_request = graphql_pull_request(&response, &reference)?;
        let title = pull_request
            .get("title")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| SourceError::Parse {
                detail: format!("missing pull request title in response for {reference}"),
            })?
            .to_owned();
        let body = match pull_request.get("body") {
            Some(serde_json::Value::String(text)) => text.clone(),
            Some(serde_json::Value::Null) => String::new(),
            _ => {
                return Err(SourceError::Parse {
                    detail: format!("missing pull request body in response for {reference}"),
                });
            }
        };
        Ok(OwnedPullRequestText { title, body })
    }

    fn probe_pull_requests(
        &self,
        repo: &RepoRef,
        numbers: &[u32],
        viewer: Option<&Viewer>,
    ) -> Result<Option<HashMap<u32, PullRequestProbe>>, SourceError> {
        let unique = dedup_numbers(numbers);
        if unique.is_empty() {
            return Ok(Some(HashMap::new()));
        }
        let mut results = HashMap::with_capacity(unique.len());
        for chunk in unique.chunks(MAX_PROBE_BATCH) {
            match self.probe_pull_request_chunk(repo, chunk, viewer) {
                Ok(chunk_map) => results.extend(chunk_map),
                Err(error) if !is_partial_batch_error(&error) || unique.len() == 1 => {
                    return Err(error);
                }
                Err(_) if chunk.len() > 1 => {
                    for &number in chunk {
                        match self.probe_pull_request_chunk(repo, &[number], viewer) {
                            Ok(single) => results.extend(single),
                            Err(error) if !is_partial_batch_error(&error) => {
                                return Err(error);
                            }
                            Err(_) => {}
                        }
                    }
                }
                Err(_) => {}
            }
        }
        Ok(Some(results))
    }

    fn fetch_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        viewer: Option<&Viewer>,
    ) -> Result<PullRequestSnapshot, SourceError> {
        let reference = format!("{repo}#{number}");
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={}", parse::PULL_REQUEST_QUERY))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)])
            .args(["-F", &format!("number={number}")]);
        let response = self.graphql_json(&invocation, &reference)?;
        let pull_request = graphql_pull_request(&response, &reference)?;
        let mut snapshot = parse::snapshot(pull_request, repo, viewer)
            .map_err(|detail| SourceError::Parse { detail })?;
        let mut next_cursor = parse::review_threads_next_cursor(pull_request)
            .map_err(|detail| SourceError::Parse { detail })?;
        let mut comment_cursors = parse::thread_comment_cursors(pull_request)
            .map_err(|detail| SourceError::Parse { detail })?;

        for _ in 1..MAX_REVIEW_THREAD_PAGES {
            let Some(cursor) = next_cursor else {
                break;
            };
            let invocation = self
                .invocation()?
                .args(["api", "graphql", "-f"])
                .arg(format!("query={}", parse::REVIEW_THREADS_PAGE_QUERY))
                .args(["-f", &format!("owner={}", repo.owner)])
                .args(["-f", &format!("name={}", repo.name)])
                .args(["-F", &format!("number={number}")])
                .args(["-f", &format!("endCursor={cursor}")]);
            let response = self.graphql_json(&invocation, &reference)?;
            let pull_request = graphql_pull_request(&response, &reference)?;
            parse::append_review_threads(&mut snapshot, pull_request)
                .map_err(|detail| SourceError::Parse { detail })?;
            next_cursor = parse::review_threads_next_cursor(pull_request)
                .map_err(|detail| SourceError::Parse { detail })?;
            comment_cursors.extend(
                parse::thread_comment_cursors(pull_request)
                    .map_err(|detail| SourceError::Parse { detail })?,
            );
        }
        snapshot.review_threads_complete = next_cursor.is_none();
        for (thread_id, cursor) in comment_cursors {
            self.fetch_thread_comments(&mut snapshot, &thread_id, cursor, &reference)?;
        }
        Ok(snapshot)
    }

    fn rate_limit(&self) -> Result<Option<(u64, u64)>, SourceError> {
        self.rate_limit_at(Instant::now())
    }

    fn api_get(&self, path: &str) -> Result<serde_json::Value, SourceError> {
        let cached = self
            .api_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(path);
        let mut invocation = self.invocation()?.args([
            "api",
            "--method",
            "GET",
            "-i",
            "-H",
            "Accept: application/vnd.github+json",
        ]);
        if let Some((etag, _)) = &cached {
            invocation = invocation.args(["-H", &format!("If-None-Match: {etag}")]);
        }
        invocation = invocation.arg(path);
        let output = invocation
            .output()
            .map_err(|source| SourceError::Request { source })?;
        let response = parse_http_response(&output.stdout);
        if let Some(response) = &response
            && response.status == 304
            && let Some((sent_etag, cached_value)) = cached
        {
            self.api_cache
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .touch_not_modified(path, &sent_etag, response.etag, &cached_value);
            return Ok((*cached_value).clone());
        }
        if !output.success {
            return Err(classify_failure(path, invocation.failure(&output)));
        }
        let Some(response) = response else {
            return Err(SourceError::Parse {
                detail: "missing HTTP response headers from `gh api -i`".to_owned(),
            });
        };
        if !(200..=299).contains(&response.status) {
            return Err(SourceError::Parse {
                detail: format!(
                    "unexpected HTTP status {} from `gh api -i`",
                    response.status
                ),
            });
        }
        let value: serde_json::Value =
            serde_json::from_str(response.body).map_err(|error| SourceError::Parse {
                detail: error.to_string(),
            })?;
        let mut cache = self
            .api_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(etag) = response.etag {
            cache.insert(path, etag.to_owned(), Arc::new(value.clone()));
        } else {
            cache.remove(path);
        }
        Ok(value)
    }

    fn default_branch(&self, repo: &RepoRef) -> Result<String, SourceError> {
        let repo_name = repo.to_string();
        let invocation = self
            .invocation()?
            .args(["api", "graphql", "-f"])
            .arg(format!("query={DEFAULT_BRANCH_QUERY}"))
            .args(["-f", &format!("owner={}", repo.owner)])
            .args(["-f", &format!("name={}", repo.name)]);
        let response = self.graphql_json(&invocation, &repo_name)?;
        let repository = graphql_repository(&response, &repo_name)?;
        let branch = repository
            .pointer("/defaultBranchRef/name")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|branch| !branch.is_empty())
            .ok_or_else(|| SourceError::Parse {
                detail: format!("GitHub reported no default branch for {repo}"),
            })?;
        Ok(branch.to_owned())
    }
}

fn graphql_repository<'a>(
    value: &'a serde_json::Value,
    reference: &str,
) -> Result<&'a serde_json::Value, SourceError> {
    let repository = value
        .pointer("/data/repository")
        .ok_or_else(|| SourceError::Parse {
            detail: format!("missing repository in GraphQL response for {reference}"),
        })?;
    if repository.is_null() {
        return Err(SourceError::Inaccessible {
            reference: reference.to_owned(),
            detail: format!("GitHub returned no repository for {reference}"),
        });
    }
    Ok(repository)
}

fn graphql_pull_request<'a>(
    value: &'a serde_json::Value,
    reference: &str,
) -> Result<&'a serde_json::Value, SourceError> {
    let repository = graphql_repository(value, reference)?;
    let pull_request = repository
        .get("pullRequest")
        .ok_or_else(|| SourceError::Parse {
            detail: format!("missing pullRequest in GraphQL response for {reference}"),
        })?;
    if pull_request.is_null() {
        return Err(SourceError::Inaccessible {
            reference: reference.to_owned(),
            detail: format!("GitHub returned no pull request for {reference}"),
        });
    }
    Ok(pull_request)
}

struct HttpResponse<'a> {
    status: u16,
    etag: Option<&'a str>,
    body: &'a str,
}

fn split_http_response(raw: &str) -> Option<(&str, &str)> {
    ["\r\n\r\n", "\n\r\n", "\n\n"]
        .into_iter()
        .filter_map(|separator| raw.split_once(separator))
        .min_by_key(|(headers, _)| headers.len())
}

fn parse_http_response(raw: &str) -> Option<HttpResponse<'_>> {
    let (header_block, body) = split_http_response(raw).unwrap_or((raw, ""));
    let mut lines = header_block.lines();
    let status_line = lines.next()?;
    let mut parts = status_line.split_whitespace();
    let protocol = parts.next()?;
    if !protocol.starts_with("HTTP/") {
        return None;
    }
    let status = parts.next()?.parse::<u16>().ok()?;
    let etag = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.trim().eq_ignore_ascii_case("etag") {
            let value = value.trim();
            (!value.is_empty()).then_some(value)
        } else {
            None
        }
    });
    Some(HttpResponse { status, etag, body })
}

/// Whether a multi-item GraphQL batch failure may be isolated to one item
/// (for example a missing/inaccessible PR or issue or a per-item GraphQL error),
/// as opposed to a shared transport, auth, rate-limit, timeout, or cancellation
/// failure that should fail fast without retrying each item individually.
fn is_partial_batch_error(error: &SourceError) -> bool {
    match error {
        SourceError::Inaccessible { .. } | SourceError::Parse { .. } => true,
        SourceError::Request {
            source: ToolError::Failed { stderr, .. },
        } => {
            let lower = stderr.to_ascii_lowercase();
            lower.contains("graphql:") && !lower.contains("rate limit")
        }
        SourceError::Unrecognized { .. }
        | SourceError::NeedsRepository
        | SourceError::NoGithubRemote
        | SourceError::IsPullRequest { .. }
        | SourceError::NotAuthenticated { .. }
        | SourceError::Request { .. }
        | SourceError::LinearHandoffOnly => false,
    }
}

fn classify_failure(reference: &str, source: ToolError) -> SourceError {
    let ToolError::Failed { stderr, .. } = &source else {
        return SourceError::Request { source };
    };
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("http 401")
        || lower.contains("gh auth login")
        || lower.contains("not logged")
        || lower.contains("authentication")
    {
        SourceError::NotAuthenticated {
            detail: stderr.clone(),
        }
    } else if lower.contains("could not resolve to ") || lower.contains("http 404") {
        SourceError::Inaccessible {
            reference: reference.to_owned(),
            detail: stderr.clone(),
        }
    } else {
        SourceError::Request { source }
    }
}

fn check_gh_auth(
    exe: &std::path::Path,
    path_env: &str,
    cancellation: &Cancellation,
) -> ToolAuthStatus {
    let run = |args: &[&str]| {
        Invocation::new(exe, path_env)
            .args(args.iter().copied())
            .timeout(Duration::from_secs(10))
            .cancelled_by(cancellation.clone())
            .output()
    };
    let Ok(mut output) = run(&["auth", "status", "--active", "--no-refresh"]) else {
        return ToolAuthStatus::Unknown;
    };
    if !output.success && output.stderr.to_ascii_lowercase().contains("unknown flag") {
        let Ok(fallback) = run(&["auth", "status"]) else {
            return ToolAuthStatus::Unknown;
        };
        output = fallback;
    }
    classify_gh_auth(output.success, &output.stdout, &output.stderr)
}

fn classify_gh_auth(success: bool, stdout: &str, stderr: &str) -> ToolAuthStatus {
    if success {
        return ToolAuthStatus::SignedIn;
    }
    let combined = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if combined.contains("not logged")
        || combined.contains("gh auth login")
        || combined.contains("failed to log in")
        || combined.contains("token in") && combined.contains("invalid")
        || combined.contains("authentication")
    {
        ToolAuthStatus::SignedOut
    } else {
        ToolAuthStatus::Unknown
    }
}

#[cfg(test)]
mod tests {
    use crate::test_support::write_executable;

    use serde_json::json;

    use super::*;

    #[test]
    fn comment_failures_keep_the_body_out_of_diagnostics() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        write_executable(
            &program,
            "#!/bin/sh\ncat > \"$0.body\"\nprintf 'Comment refused' >&2\nexit 7\n",
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("acme", "widgets").unwrap();
        let body = "🦀".repeat(65_000) + "\nReview: `value` $HOME\n";
        let error = gh.comment_on_pull_request(&repo, 12, &body).unwrap_err();
        let detail = error.detail().unwrap();
        assert!(
            !detail.contains("Review:"),
            "comment body leaked into diagnostics"
        );
        assert!(detail.ends_with("failed: Comment refused"));
        assert_eq!(std::fs::read_to_string(dir.path().join("gh.body"))?, body);
        Ok(())
    }

    #[test]
    fn api_reads_use_get_with_etag_cache_and_not_modified() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        write_executable(
            &program,
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$0.calls"
mode=$(cat "$0.mode")
case "$mode:$*" in
  'v1:api --method GET -i -H Accept: application/vnd.github+json repos/acme/widgets/releases?per_page=30')
    printf 'HTTP/2.0 200 OK\nEtag: W/"v1"\r\nX-Test: 1\r\n\r\n[{"id":7}]'
    ;;
  'not-modified-refresh:api --method GET -i -H Accept: application/vnd.github+json -H If-None-Match: W/"v1" repos/acme/widgets/releases?per_page=30')
    printf 'HTTP/2.0 304 Not Modified\nEtag: "v1-strong"\r\n\r\n'
    echo 'gh: HTTP 304' >&2
    exit 1
    ;;
  'v2:api --method GET -i -H Accept: application/vnd.github+json -H If-None-Match: "v1-strong" repos/acme/widgets/releases?per_page=30')
    printf 'HTTP/2.0 200 OK\nETag: W/"v2"\n\n[{"id":8}]'
    ;;
  'not-modified-no-etag:api --method GET -i -H Accept: application/vnd.github+json -H If-None-Match: W/"v2" repos/acme/widgets/releases?per_page=30')
    printf 'HTTP/1.1 304 Not Modified\r\n\r\n'
    echo 'gh: HTTP 304' >&2
    exit 1
    ;;
  *)
    echo "unexpected invocation ($mode): $*" >&2
    exit 1
    ;;
esac
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let cloned = gh.clone();
        let path = "repos/acme/widgets/releases?per_page=30";

        std::fs::write(dir.path().join("gh.mode"), "v1")?;
        assert_eq!(gh.api_get(path)?, json!([{"id": 7}]));

        // Clones share the ETag cache; 304 returns the cached body and refreshes the ETag.
        std::fs::write(dir.path().join("gh.mode"), "not-modified-refresh")?;
        assert_eq!(cloned.api_get(path)?, json!([{"id": 7}]));

        // A 200 with a new ETag replaces the cached value and ETag.
        std::fs::write(dir.path().join("gh.mode"), "v2")?;
        assert_eq!(gh.api_get(path)?, json!([{"id": 8}]));

        // A 304 without an ETag header keeps the existing ETag and returns the updated value.
        std::fs::write(dir.path().join("gh.mode"), "not-modified-no-etag")?;
        assert_eq!(cloned.api_get(path)?, json!([{"id": 8}]));
        assert_eq!(gh.api_get(path)?, json!([{"id": 8}]));
        Ok(())
    }

    #[test]
    fn api_read_failures_are_classified_and_never_return_stale_cache()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        write_executable(
            &program,
            r#"#!/bin/sh
mode=$(cat "$0.mode")
case "$mode" in
  seed)
    printf 'HTTP/2.0 200 OK\r\nETag: "v1"\r\n\r\n[{"id":7}]'
    ;;
  not-found)
    printf 'HTTP/2.0 404 Not Found\r\n\r\n{"message":"Not Found"}'
    echo 'gh: Not Found (HTTP 404)' >&2
    exit 1
    ;;
  unauth)
    printf 'HTTP/2.0 401 Unauthorized\r\n\r\n{"message":"Bad credentials"}'
    echo 'gh: Bad credentials (HTTP 401)' >&2
    exit 1
    ;;
  network)
    echo 'Could not resolve host: api.github.com' >&2
    exit 1
    ;;
  unexpected-304)
    printf 'HTTP/2.0 304 Not Modified\r\n\r\n'
    echo 'gh: HTTP 304' >&2
    exit 1
    ;;
  missing-headers)
    printf '[{"id":7}]'
    ;;
esac
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let path = "repos/acme/widgets/releases?per_page=30";

        std::fs::write(dir.path().join("gh.mode"), "seed")?;
        assert_eq!(gh.api_get(path)?, json!([{"id": 7}]));

        std::fs::write(dir.path().join("gh.mode"), "not-found")?;
        let not_found = gh.api_get(path).err().ok_or("expected 404 failure")?;
        assert!(matches!(not_found, SourceError::Inaccessible { .. }));
        assert!(
            not_found
                .detail()
                .is_some_and(|detail| detail.contains("404"))
        );

        std::fs::write(dir.path().join("gh.mode"), "unauth")?;
        let unauth = gh.api_get(path).err().ok_or("expected 401 failure")?;
        assert!(matches!(unauth, SourceError::NotAuthenticated { .. }));

        std::fs::write(dir.path().join("gh.mode"), "network")?;
        let network = gh.api_get(path).err().ok_or("expected network failure")?;
        assert!(matches!(network, SourceError::Request { .. }));

        std::fs::write(dir.path().join("gh.mode"), "unexpected-304")?;
        let uncached_304 = gh
            .api_get("repos/acme/widgets/uncached")
            .err()
            .ok_or("expected uncached 304 failure")?;
        assert!(matches!(uncached_304, SourceError::Request { .. }));

        std::fs::write(dir.path().join("gh.mode"), "missing-headers")?;
        let missing_headers = gh
            .api_get("repos/acme/widgets/raw")
            .err()
            .ok_or("expected parse failure when HTTP headers are absent")?;
        assert!(matches!(missing_headers, SourceError::Parse { .. }));
        Ok(())
    }

    #[test]
    fn auto_merge_waits_only_on_required_checks_and_never_uses_pr_merge()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        write_executable(
            &program,
            r#"#!/bin/sh
case "$*" in
  'api graphql --paginate --slurp '*) cat "$0.checks" ;;
  'api graphql --input -') cat > "$0.mutation" ;;
  *) printf '%s' "$*" > "$0.other" ;;
esac
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;
        let page = |head: &str, checks| {
            json!({"data": {"repository": {"pullRequest": {
                "id": "PR_12", "headRefOid": head,
                "commits": {"nodes": [{"commit": {"statusCheckRollup": {
                    "contexts": {"nodes": checks}
                }}}]}
            }}, "rateLimit": {"remaining": 4980, "limit": 5000}}})
        };
        let required = json!({
            "__typename": "CheckRun", "name": "CI", "status": "IN_PROGRESS",
            "isRequired": true
        });
        let optional = json!({
            "__typename": "StatusContext", "context": "Preview", "state": "PENDING",
            "isRequired": false
        });
        // Even an optional check on a later page must finish before scheduling.
        std::fs::write(
            dir.path().join("gh.checks"),
            json!([page("c1", json!([required])), page("c1", json!([optional]))]).to_string(),
        )?;
        let error = gh
            .enable_auto_merge(&repo, 12, "c1", MergeMethod::Merge)
            .err()
            .ok_or("scheduled with an optional check pending")?;
        assert!(error.to_string().contains("Preview"), "{error}");
        assert!(!dir.path().join("gh.mutation").exists());
        assert!(!dir.path().join("gh.other").exists());

        // Required pending checks are safe to delegate, for both GitHub check types.
        let mut required_status = optional.clone();
        required_status["isRequired"] = json!(true);
        let mut passed = optional.clone();
        passed["state"] = json!("SUCCESS");
        std::fs::write(
            dir.path().join("gh.checks"),
            json!([page("c1", json!([required, required_status, passed]))]).to_string(),
        )?;
        gh.enable_auto_merge(&repo, 12, "c1", MergeMethod::Squash)?;
        assert_eq!(gh.rate_limit()?, Some((4980, 5000)));
        let mutation: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("gh.mutation"))?)?;
        assert_eq!(
            mutation["variables"]["input"],
            json!({
                "pullRequestId": "PR_12", "expectedHeadOid": "c1", "mergeMethod": "SQUASH"
            })
        );
        assert_eq!(
            mutation["query"],
            "mutation($input: EnablePullRequestAutoMergeInput!) { enablePullRequestAutoMerge(input: $input) { clientMutationId } }"
        );
        std::fs::remove_file(dir.path().join("gh.mutation"))?;
        // A new head, failed check, or unknown required status cannot schedule a merge.
        for checks in [
            json!([page("c2", json!([required]))]),
            json!([page(
                "c1",
                json!([{
                    "__typename": "CheckRun", "name": "Preview", "status": "QUEUED",
                    "isRequired": false
                }])
            )]),
            json!([page(
                "c1",
                json!([{
                    "__typename": "CheckRun", "name": "CI", "status": "COMPLETED",
                    "conclusion": "FAILURE", "isRequired": true
                }])
            )]),
            json!([page(
                "c1",
                json!([{
                    "__typename": "StatusContext", "context": "Preview", "state": "PENDING"
                }])
            )]),
        ] {
            std::fs::write(dir.path().join("gh.checks"), checks.to_string())?;
            assert!(
                gh.enable_auto_merge(&repo, 12, "c1", MergeMethod::Merge)
                    .is_err()
            );
            assert!(!dir.path().join("gh.mutation").exists());
        }
        Ok(())
    }

    fn graphql_pr_response(
        threads: &[serde_json::Value],
        has_next_page: bool,
        end_cursor: Option<&str>,
        remaining: u64,
    ) -> serde_json::Value {
        json!({
            "data": {
                "repository": {
                    "pullRequest": {
                        "number": 12,
                        "title": "Fix checkout",
                        "body": "Body text",
                        "url": "https://github.com/123/true/pull/12",
                        "state": "OPEN",
                        "isDraft": false,
                        "headRefName": "fix",
                        "headRefOid": "c3",
                        "baseRefName": "main",
                        "author": null,
                        "reviewDecision": null,
                        "mergeable": "UNKNOWN",
                        "mergeStateStatus": "UNKNOWN",
                        "mergedAt": null,
                        "closedAt": null,
                        "updatedAt": "2026-09-24T10:00:00Z",
                        "autoMergeRequest": null,
                        "isInMergeQueue": false,
                        "isMergeQueueEnabled": false,
                        "additions": 0,
                        "deletions": 0,
                        "changedFiles": 0,
                        "files": { "nodes": [] },
                        "latestReviews": { "nodes": [] },
                        "latestOpinionatedReviews": { "nodes": [] },
                        "reviewRequests": { "nodes": [] },
                        "headCommit": { "nodes": [{ "commit": { "statusCheckRollup": null } }] },
                        "reviewThreads": {
                            "nodes": threads,
                            "pageInfo": { "hasNextPage": has_next_page, "endCursor": end_cursor }
                        },
                        "timelineItems": { "nodes": [] },
                        "commits": { "nodes": [] }
                    }
                },
                "rateLimit": { "remaining": remaining, "limit": 5000 }
            }
        })
    }

    fn review_threads_page_response(
        threads: &[serde_json::Value],
        has_next_page: bool,
        end_cursor: Option<&str>,
        remaining: u64,
    ) -> serde_json::Value {
        json!({
            "data": {
                "repository": {
                    "pullRequest": {
                        "reviewThreads": {
                            "nodes": threads,
                            "pageInfo": { "hasNextPage": has_next_page, "endCursor": end_cursor }
                        }
                    }
                },
                "rateLimit": { "remaining": remaining, "limit": 5000 }
            }
        })
    }

    fn review_thread_node(
        id: &str,
        resolved: bool,
        outdated: bool,
        line: Option<u32>,
        orig: Option<u32>,
    ) -> serde_json::Value {
        json!({
            "id": id,
            "path": "src/main.rs",
            "isResolved": resolved,
            "isOutdated": outdated,
            "line": line,
            "originalLine": orig,
            "comments": {
                "totalCount": 1,
                "nodes": [{
                    "state": "SUBMITTED",
                    "body": "Feedback",
                    "createdAt": "2026-09-24T10:00:00Z",
                    "url": format!("https://github.com/123/true/pull/12#discussion_{id}"),
                    "author": null
                }]
            }
        })
    }

    fn write_fetch_pr_fake_gh(
        dir: &std::path::Path,
    ) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let program = dir.join("gh");
        write_executable(
            &program,
            r#"#!/bin/sh
printf '%s\n' "---" >> "$0.calls"
printf '%s\n' "$@" >> "$0.calls"
case "$1" in
  pr) echo "must not call gh pr view" >&2; exit 1 ;;
esac
for arg do
  case "$arg" in
    --paginate|--slurp) echo "must not use --paginate/--slurp" >&2; exit 1 ;;
  esac
done
mode=$(cat "$0.mode")
case "$mode:$*" in
  'single:'*'endCursor='*) echo "unexpected endCursor on single-page fetch" >&2; exit 1 ;;
  'single:'*) cat "$0.single" ;;
  'multi:'*'-f endCursor=cursor_1'*) cat "$0.page2" ;;
  'multi:'*'endCursor='*) echo "unexpected continuation cursor: $*" >&2; exit 1 ;;
  'multi:'*) cat "$0.page1" ;;
  'missing-cursor:'*) cat "$0.bad_cursor" ;;
  'null-repo:'*) printf '%s' '{"data":{"repository":null}}' ;;
  'null-pr:'*) printf '%s' '{"data":{"repository":{"pullRequest":null}}}' ;;
  'capped:'*'-f endCursor='*)
    count=$(cat "$0.page_count")
    count=$((count + 1))
    printf '%s' "$count" > "$0.page_count"
    printf '{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":[],"pageInfo":{"hasNextPage":true,"endCursor":"c%s"}}}},"rateLimit":{"remaining":4900,"limit":5000}}}' "$count"
    ;;
  'capped:'*)
    printf '1' > "$0.page_count"
    cat "$0.page1"
    ;;
  *) echo "unexpected invocation ($mode): $*" >&2; exit 1 ;;
esac
"#,
        )?;
        Ok(program)
    }

    #[test]
    fn fetch_pull_request_uses_single_query_and_thread_only_continuation()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = write_fetch_pr_fake_gh(dir.path())?;
        let first_threads =
            vec![review_thread_node("PRRT_first", true, false, Some(1), Some(1)); 100];
        let second_threads = vec![review_thread_node("PRRT_later", false, true, None, Some(8)); 2];

        std::fs::write(
            dir.path().join("gh.single"),
            graphql_pr_response(
                &[review_thread_node(
                    "PRRT_only",
                    false,
                    false,
                    Some(3),
                    Some(3),
                )],
                false,
                None,
                4970,
            )
            .to_string(),
        )?;
        std::fs::write(
            dir.path().join("gh.page1"),
            graphql_pr_response(&first_threads, true, Some("cursor_1"), 4969).to_string(),
        )?;
        std::fs::write(
            dir.path().join("gh.page2"),
            review_threads_page_response(&second_threads, false, None, 4968).to_string(),
        )?;

        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("123", "true").ok_or("invalid test repository")?;
        let calls_path = dir.path().join("gh.calls");
        let mode_path = dir.path().join("gh.mode");

        // Single-page fetch: 1 invocation, string flags preserved, rateLimit piggybacked.
        std::fs::write(&mode_path, "single")?;
        let single = gh.fetch_pull_request(&repo, 12, None)?;
        assert_eq!(single.unresolved_threads, 1);
        assert_eq!(single.review_threads.len(), 1);
        assert_eq!(gh.rate_limit()?, Some((4970, 5000)));
        let calls = std::fs::read_to_string(&calls_path)?;
        let invocations: Vec<&str> = calls
            .split("---\n")
            .filter(|part| !part.is_empty())
            .collect();
        assert_eq!(invocations.len(), 1, "{calls}");
        assert!(
            invocations[0].contains("\n-f\nowner=123\n-f\nname=true\n-F\nnumber=12\n"),
            "{}",
            invocations[0]
        );

        // Multi-page fetch: page 2 uses tiny thread-only query without body/files/timeline/deployments/latestReviews/latestOpinionatedReviews.
        std::fs::write(&calls_path, "")?;
        std::fs::write(&mode_path, "multi")?;
        let multi = gh.fetch_pull_request(&repo, 12, None)?;
        assert_eq!(multi.unresolved_threads, 2);
        assert_eq!(multi.review_threads.len(), 102);
        let later = multi
            .review_threads
            .last()
            .ok_or("missing later-page thread")?;
        assert_eq!(later.id.as_deref(), Some("PRRT_later"));
        assert!(later.outdated && !later.resolved);
        assert_eq!(later.line, Some(8));
        assert_eq!(gh.rate_limit()?, Some((4968, 5000)));
        let calls = std::fs::read_to_string(&calls_path)?;
        let invocations: Vec<&str> = calls
            .split("---\n")
            .filter(|part| !part.is_empty())
            .collect();
        assert_eq!(invocations.len(), 2, "{calls}");
        assert!(
            invocations[1].contains(
                "\n-f\nowner=123\n-f\nname=true\n-F\nnumber=12\n-f\nendCursor=cursor_1\n"
            ),
            "{}",
            invocations[1]
        );
        for forbidden in [
            "timelineItems",
            "deployments",
            "latestReviews",
            "latestOpinionatedReviews",
            "statusCheckRollup",
            "files(",
            "title ",
        ] {
            assert!(
                !invocations[1].contains(forbidden),
                "continuation query must not re-fetch {forbidden}: {}",
                invocations[1]
            );
        }
        Ok(())
    }

    #[test]
    fn rate_limit_cache_uses_piggybacked_values_ttls_and_ghes_nulls()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        write_executable(
            &program,
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$0.calls"
mode=$(cat "$0.mode")
case "$1:$2:$mode" in
  api:rate_limit:cold)
    printf '750 5000\n'
    ;;
  api:rate_limit:refreshed)
    printf '4800 5000\n'
    ;;
  api:rate_limit:recovered)
    printf '5000 5000\n'
    ;;
  api:graphql:low)
    printf '%s' '{"data":{"viewer":{"login":"octocat"},"rateLimit":{"remaining":749,"limit":5000}}}'
    ;;
  api:graphql:null-rate-limit)
    printf '%s' '{"data":{"viewer":{"login":"octocat"},"rateLimit":null}}'
    ;;
  api:graphql:missing-rate-limit)
    printf '%s' '{"data":{"viewer":{"login":"octocat"}}}'
    ;;
  *)
    echo "unexpected invocation ($mode): $*" >&2
    exit 1
    ;;
esac
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let cloned = gh.clone();
        let calls_path = dir.path().join("gh.calls");
        let mode_path = dir.path().join("gh.mode");

        // Cold start hits `gh api rate_limit` and populates the shared cache (750/5000 == exact 15% => 120s TTL).
        std::fs::write(&mode_path, "cold")?;
        assert_eq!(gh.rate_limit()?, Some((750, 5000)));
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 1);

        // Clone reuses cache without spawning `gh`, including at 119s.
        assert_eq!(cloned.rate_limit()?, Some((750, 5000)));
        assert_eq!(
            cloned.rate_limit_at(Instant::now() + Duration::from_secs(119))?,
            Some((750, 5000))
        );
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 1);

        // At 120s, healthy cache expires and spawns `gh api rate_limit`.
        std::fs::write(&mode_path, "refreshed")?;
        assert_eq!(
            gh.rate_limit_at(Instant::now() + Duration::from_secs(120))?,
            Some((4800, 5000))
        );
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 2);

        // GraphQL read piggybacks low budget (749/5000 < 15% => 30s TTL).
        std::fs::write(&mode_path, "low")?;
        assert_eq!(gh.viewer_login()?, "octocat");
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 3);

        // Missing or null rateLimit (GHES) succeeds silently and does not wipe cached rate limit.
        std::fs::write(&mode_path, "null-rate-limit")?;
        assert_eq!(gh.viewer_login()?, "octocat");
        std::fs::write(&mode_path, "missing-rate-limit")?;
        assert_eq!(gh.viewer_login()?, "octocat");
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 5);

        // Still cached at 29s without spawning `gh`.
        assert_eq!(
            cloned.rate_limit_at(Instant::now() + Duration::from_secs(29))?,
            Some((749, 5000))
        );
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 5);

        // Expires at 30s when below 15% budget so hourly resets are picked up promptly.
        std::fs::write(&mode_path, "recovered")?;
        assert_eq!(
            cloned.rate_limit_at(Instant::now() + Duration::from_secs(30))?,
            Some((5000, 5000))
        );
        assert_eq!(std::fs::read_to_string(&calls_path)?.lines().count(), 6);
        Ok(())
    }

    fn probe_pr_node(updated_at: &str, thread_total: u32) -> serde_json::Value {
        json!({
            "updatedAt": updated_at,
            "state": "OPEN",
            "isDraft": false,
            "headRefOid": "c3",
            "baseRefName": "main",
            "mergeable": "MERGEABLE",
            "mergeStateStatus": "CLEAN",
            "isInMergeQueue": false,
            "isMergeQueueEnabled": false,
            "reviewDecision": null,
            "autoMergeRequest": null,
            "additions": 5,
            "deletions": 1,
            "changedFiles": 1,
            "reviewRequests": { "nodes": [] },
            "headCommit": { "nodes": [{ "commit": { "statusCheckRollup": null } }] },
            "reviewThreads": {
                "totalCount": thread_total,
                "nodes": [{
                    "id": "PRRT_1",
                    "isResolved": false,
                    "isOutdated": false,
                    "comments": { "totalCount": 1 }
                }]
            },
            "queueRemovals": { "nodes": [] },
            "commits": { "nodes": [] }
        })
    }

    fn write_probe_pr_fake_gh(
        dir: &std::path::Path,
    ) -> Result<PathBuf, Box<dyn std::error::Error>> {
        let program = dir.join("gh");
        write_executable(
            &program,
            r#"#!/bin/sh
printf '%s\n' "---" >> "$0.calls"
printf '%s\n' "$@" >> "$0.calls"
mode=$(cat "$0.mode")
case "$mode:$*" in
  'single:'*'p0:pullRequest(number:12){...P}'*) cat "$0.single" ;;
  'batch:'*'p0:pullRequest(number:1){...P}p1:pullRequest(number:2){...P}'*) cat "$0.batch" ;;
  'chunked:'*'p9:pullRequest(number:10){...P}'*) cat "$0.chunk1" ;;
  'chunked:'*'p0:pullRequest(number:11){...P}'*) cat "$0.chunk2" ;;
  'partial:'*'p0:pullRequest(number:10){...P}p1:pullRequest(number:999){...P}'*)
    echo 'gh: Could not resolve to a PullRequest with the number of 999.' >&2
    exit 1
    ;;
  'partial:'*'p0:pullRequest(number:10){...P}'*) cat "$0.pr10" ;;
  'partial:'*'p0:pullRequest(number:999){...P}'*)
    echo 'gh: Could not resolve to a PullRequest with the number of 999.' >&2
    exit 1
    ;;
  *) echo "unexpected invocation ($mode): $*" >&2; exit 1 ;;
esac
"#,
        )?;
        Ok(program)
    }

    #[test]
    fn probe_pull_requests_chunks_over_ten_and_falls_back_on_partial_batch_error()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = write_probe_pr_fake_gh(dir.path())?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("123", "true").ok_or("invalid test repository")?;
        let calls_path = dir.path().join("gh.calls");
        let mode_path = dir.path().join("gh.mode");

        let mut chunk1_repo = serde_json::Map::new();
        for idx in 0..10 {
            let _previous =
                chunk1_repo.insert(format!("p{idx}"), probe_pr_node("2026-10-01T00:00:00Z", 1));
        }
        std::fs::write(
            dir.path().join("gh.chunk1"),
            json!({ "data": { "repository": chunk1_repo, "rateLimit": { "remaining": 4958, "limit": 5000 } } }).to_string(),
        )?;
        std::fs::write(
            dir.path().join("gh.chunk2"),
            json!({ "data": { "repository": { "p0": probe_pr_node("2026-10-03T00:00:00Z", 1) }, "rateLimit": { "remaining": 4957, "limit": 5000 } } }).to_string(),
        )?;
        std::fs::write(&mode_path, "chunked")?;
        let chunked = gh
            .probe_pull_requests(&repo, &(1..=11).collect::<Vec<_>>(), None)?
            .ok_or("expected probe map")?;
        assert_eq!(chunked.len(), 11);
        assert_eq!(chunked[&11].updated_at, "2026-10-03T00:00:00Z");
        let calls = std::fs::read_to_string(&calls_path)?;
        assert_eq!(
            calls.split("---\n").filter(|part| !part.is_empty()).count(),
            2,
            "{calls}"
        );

        std::fs::write(
            dir.path().join("gh.pr10"),
            json!({ "data": { "repository": { "p0": probe_pr_node("2026-10-04T00:00:00Z", 1) } } })
                .to_string(),
        )?;
        std::fs::write(&calls_path, "")?;
        std::fs::write(&mode_path, "partial")?;
        let partial = gh
            .probe_pull_requests(&repo, &[10, 999], None)?
            .ok_or("expected probe map")?;
        assert_eq!(partial.len(), 1);
        assert!(partial.contains_key(&10));
        assert!(!partial.contains_key(&999));
        Ok(())
    }

    fn issue_probe_node(
        state: &str,
        updated_at: &str,
        total: u32,
        heart: u32,
    ) -> serde_json::Value {
        json!({
            "state": state,
            "updatedAt": updated_at,
            "reactionGroups": [{ "content": "THUMBS_UP", "users": { "totalCount": 1 } }],
            "comments": {
                "totalCount": total,
                "nodes": [{
                    "id": "IC_1",
                    "updatedAt": "2026-10-01T00:00:00Z",
                    "reactionGroups": [{ "content": "HEART", "users": { "totalCount": heart } }]
                }]
            }
        })
    }

    #[test]
    fn batch_probes_short_circuit_on_transport_rate_limit_auth_and_cancellation()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        let calls_path = dir.path().join("gh.calls");
        let mode_path = dir.path().join("gh.mode");
        write_executable(
            &program,
            r#"#!/bin/sh
printf '%s\n' "---" >> "$0.calls"
mode=$(cat "$0.mode")
case "$mode" in
  offline) echo 'Could not resolve host: api.github.com' >&2; exit 1 ;;
  ratelimit) echo 'GraphQL: API rate limit exceeded for user' >&2; exit 1 ;;
  auth) echo 'gh: Bad credentials (HTTP 401)' >&2; exit 1 ;;
  graphql-item)
    case "$*" in
      *pullRequest\(number:10\)*pullRequest\(number:11\)*|*issue\(number:10\)*issue\(number:11\)*)
        echo 'GraphQL: Resource not accessible by integration' >&2; exit 1 ;;
      *pullRequest\(number:10\)*) cat "$0.pr10" ;;
      *issue\(number:10\)*) cat "$0.issue10" ;;
      *) echo 'GraphQL: Resource not accessible by integration' >&2; exit 1 ;;
    esac
    ;;
  *) echo "unexpected mode: $mode" >&2; exit 1 ;;
esac
"#,
        )?;
        let gh = GhCli::new(Some(program.clone()), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;
        let count_calls = || -> usize {
            std::fs::read_to_string(&calls_path)
                .unwrap_or_default()
                .lines()
                .filter(|line| *line == "---")
                .count()
        };

        for mode in ["offline", "ratelimit", "auth"] {
            std::fs::write(&mode_path, mode)?;
            std::fs::write(&calls_path, "")?;
            assert!(
                gh.probe_pull_requests(&repo, &[10, 11, 12], None).is_err(),
                "PR batch probe should fail fast on {mode}"
            );
            assert_eq!(
                count_calls(),
                1,
                "PR batch probe retried per-item on {mode}"
            );

            std::fs::write(&calls_path, "")?;
            assert!(
                gh.probe_issues(&repo, &[10, 11, 12]).is_err(),
                "issue batch probe should fail fast on {mode}"
            );
            assert_eq!(
                count_calls(),
                1,
                "issue batch probe retried per-item on {mode}"
            );
        }

        // Missing executable fails fast without spawning anything.
        let missing = GhCli::new(None, "/usr/bin:/bin".to_owned());
        assert!(missing.probe_pull_requests(&repo, &[10, 11], None).is_err());
        assert!(missing.probe_issues(&repo, &[10, 11]).is_err());

        // Cancelled adapter fails fast without spawning anything.
        let cancelled = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        cancelled.cancel_pending();
        std::fs::write(&calls_path, "")?;
        assert!(
            cancelled
                .probe_pull_requests(&repo, &[10, 11, 12], None)
                .is_err()
        );
        assert!(cancelled.probe_issues(&repo, &[10, 11, 12]).is_err());
        assert_eq!(count_calls(), 0);

        // Per-item GraphQL errors still fall back and return the healthy item.
        std::fs::write(
            dir.path().join("gh.pr10"),
            json!({ "data": { "repository": { "p0": probe_pr_node("2026-10-04T00:00:00Z", 1) } } })
                .to_string(),
        )?;
        std::fs::write(
            dir.path().join("gh.issue10"),
            json!({ "data": { "repository": { "i0": issue_probe_node("OPEN", "2026-10-02T00:00:00Z", 1, 1) } } })
                .to_string(),
        )?;
        std::fs::write(&mode_path, "graphql-item")?;
        let pr_partial = gh
            .probe_pull_requests(&repo, &[10, 11], None)?
            .ok_or("expected PR probe map")?;
        assert_eq!(pr_partial.len(), 1);
        assert!(pr_partial.contains_key(&10));
        let issue_partial = gh
            .probe_issues(&repo, &[10, 11])?
            .ok_or("expected issue probe map")?;
        assert_eq!(issue_partial.len(), 1);
        assert!(issue_partial.contains_key(&10));
        Ok(())
    }

    #[test]
    fn resolve_review_thread_passes_thread_id_as_raw_string_field()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        let calls_path = dir.path().join("gh.calls");
        write_executable(
            &program,
            r#"#!/bin/sh
for arg in "$@"; do
  printf '%s\n' "$arg" >> "$0.calls"
done
printf '{"data":{"resolveReviewThread":{"thread":{"isResolved":true}}}}\n'
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;
        gh.resolve_review_thread(&repo, "@/etc/passwd")?;
        let args: Vec<String> = std::fs::read_to_string(&calls_path)?
            .lines()
            .map(ToOwned::to_owned)
            .collect();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-f", "id=@/etc/passwd"]),
            "expected -f id=@/etc/passwd, got {args:?}"
        );
        assert!(
            !args.iter().any(|arg| arg == "-F"),
            "resolve_review_thread must not use -F: {args:?}"
        );
        Ok(())
    }

    #[test]
    fn create_pull_request_passes_body_via_stdin_body_file()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        let args_path = dir.path().join("gh.args");
        let stdin_path = dir.path().join("gh.stdin");
        write_executable(
            &program,
            r#"#!/bin/sh
: > "$0.args"
for arg in "$@"; do
  printf '%s\n' "$arg" >> "$0.args"
done
cat > "$0.stdin"
printf 'https://github.com/acme/widgets/pull/42\n'
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;
        let body = "--flag-like-body\n\nLine 2 with secret-details";
        let number = gh.create_pull_request(
            &repo,
            &NewPullRequest {
                head: "feat/stdin-body",
                base: "main",
                title: "Use stdin for PR body",
                body,
                draft: true,
            },
        )?;
        assert_eq!(number, 42);
        let args: Vec<String> = std::fs::read_to_string(&args_path)?
            .lines()
            .map(ToOwned::to_owned)
            .collect();
        assert!(
            args.windows(2).any(|pair| pair == ["--body-file", "-"]),
            "expected --body-file -, got {args:?}"
        );
        assert!(
            !args
                .iter()
                .any(|arg| arg == "--body" || arg.contains("secret-details")),
            "PR body must not be passed in CLI argv: {args:?}"
        );
        assert!(args.iter().any(|arg| arg == "--draft"), "{args:?}");
        assert_eq!(std::fs::read_to_string(&stdin_path)?, body);
        Ok(())
    }

    #[test]
    fn reply_and_unresolve_review_thread_pass_safe_graphql_inputs()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        let args_path = dir.path().join("gh.args");
        let stdin_path = dir.path().join("gh.stdin");
        write_executable(
            &program,
            r#"#!/bin/sh
: > "$0.args"
for arg in "$@"; do
  printf '%s\n' "$arg" >> "$0.args"
done
case "$*" in
  *--input*)
    cat > "$0.stdin"
    printf '{"data":{"addPullRequestReviewThreadReply":{"comment":{"id":"PRRC_new"}}}}\n'
    ;;
  *)
    printf '{"data":{"unresolveReviewThread":{"thread":{"isResolved":false}}}}\n'
    ;;
esac
"#,
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;
        let reply_id = gh.reply_to_review_thread(&repo, "PRRT_1", "@/etc/passwd\nLine 2")?;
        assert_eq!(reply_id, "PRRC_new");
        let payload: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&stdin_path)?)?;
        assert_eq!(payload["variables"]["threadId"], "PRRT_1");
        assert_eq!(payload["variables"]["body"], "@/etc/passwd\nLine 2");

        gh.unresolve_review_thread(&repo, "@/etc/passwd")?;
        let args: Vec<String> = std::fs::read_to_string(&args_path)?
            .lines()
            .map(ToOwned::to_owned)
            .collect();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["-f", "id=@/etc/passwd"]),
            "expected -f id=@/etc/passwd, got {args:?}"
        );
        assert!(
            !args.iter().any(|arg| arg == "-F"),
            "unresolve_review_thread must not use -F: {args:?}"
        );
        Ok(())
    }

    /// A fake `gh` for editable bodies: it records its arguments and stdin, and
    /// answers the body queries.
    struct EditableBodyGh {
        gh: GhCli,
        args_path: PathBuf,
        stdin_path: PathBuf,
    }

    impl EditableBodyGh {
        /// The arguments of the last invocation.
        fn args(&self) -> Vec<String> {
            std::fs::read_to_string(&self.args_path)
                .unwrap_or_default()
                .lines()
                .map(ToOwned::to_owned)
                .collect()
        }

        /// The stdin of the last invocation that read it.
        fn stdin(&self) -> String {
            std::fs::read_to_string(&self.stdin_path).unwrap_or_default()
        }
    }

    fn editable_body_gh(
        dir: &std::path::Path,
    ) -> Result<EditableBodyGh, Box<dyn std::error::Error>> {
        let program = dir.join("gh");
        let args_path = dir.join("gh.args");
        let stdin_path = dir.join("gh.stdin");
        write_executable(
            &program,
            r#"#!/bin/sh
: > "$0.args"
for arg in "$@"; do
  printf '%s\n' "$arg" >> "$0.args"
done
case "$*" in
  *'query=query('*'pullRequest(number:$number)'*)
    printf '%s' '{"data":{"repository":{"pullRequest":{"body":null,"viewerCanUpdate":false,"viewerCannotUpdateReasons":["LOCKED"]}}}}'
    ;;
  *'query=query('*'node(id:$id)'*)
    printf '%s' '{"data":{"node":{"body":"- [ ] Autofix","viewerCanUpdate":true,"viewerCannotUpdateReasons":[]}}}'
    ;;
  *--input*)
    cat > "$0.stdin"
    printf '{}\n'
    ;;
  *) echo "unexpected invocation: $*" >&2; exit 1 ;;
esac
"#,
        )?;
        Ok(EditableBodyGh {
            gh: GhCli::new(Some(program), "/usr/bin:/bin".to_owned()),
            args_path,
            stdin_path,
        })
    }

    #[test]
    fn editable_bodies_are_read_with_whether_you_may_edit_them()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let fake = editable_body_gh(dir.path())?;
        let gh = &fake.gh;
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;

        let description =
            gh.fetch_editable_body(&repo, EditableText::Description { number: 12 })?;
        assert_eq!(description.body, "");
        assert_eq!(
            description.access,
            EditAccess::from_github(false, &["LOCKED"])
        );
        let sent = fake.args();
        assert!(
            sent.windows(6)
                .any(|six| six == ["-f", "owner=acme", "-f", "name=widgets", "-F", "number=12"]),
            "{sent:?}"
        );

        let comment = gh.fetch_editable_body(&repo, EditableText::Comment { id: "IC_1" })?;
        assert_eq!(comment.body, "- [ ] Autofix");
        assert!(comment.access.allowed);
        let sent = fake.args();
        assert!(
            sent.windows(2).any(|pair| pair == ["-f", "id=IC_1"]),
            "{sent:?}"
        );
        Ok(())
    }

    #[test]
    fn editable_bodies_are_written_through_stdin() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let fake = editable_body_gh(dir.path())?;
        let gh = &fake.gh;
        let repo = RepoRef::new("acme", "widgets").ok_or("invalid test repository")?;

        // The description is patched through REST, with the body on stdin.
        let body = "- [x] Autofix\n@/etc/passwd";
        gh.update_body(&repo, EditableText::Description { number: 12 }, body)?;
        assert_eq!(
            fake.args(),
            [
                "api",
                "--method",
                "PATCH",
                "repos/acme/widgets/pulls/12",
                "--input",
                "-"
            ]
        );
        let payload: serde_json::Value = serde_json::from_str(&fake.stdin())?;
        assert_eq!(payload, json!({ "body": body }));

        // Comments, reviews and review comments each use their own mutation.
        for (text, field, id) in [
            (
                EditableText::Comment { id: "IC_1" },
                "updateIssueComment(input: {id: $id, body: $body})",
                "IC_1",
            ),
            (
                EditableText::Review { id: "PRR_1" },
                "updatePullRequestReview(input: {pullRequestReviewId: $id, body: $body})",
                "PRR_1",
            ),
            (
                EditableText::ReviewComment { id: "PRRC_1" },
                "updatePullRequestReviewComment(input: {pullRequestReviewCommentId: $id, body: $body})",
                "PRRC_1",
            ),
        ] {
            gh.update_body(&repo, text, body)?;
            assert_eq!(fake.args(), ["api", "graphql", "--input", "-"]);
            let payload: serde_json::Value = serde_json::from_str(&fake.stdin())?;
            let query = payload["query"].as_str().unwrap_or_default();
            assert!(query.contains(field), "{query}");
            assert_eq!(payload["variables"], json!({ "id": id, "body": body }));
        }
        Ok(())
    }

    #[test]
    fn gh_auth_classification_distinguishes_signed_out_from_network_errors() {
        assert_eq!(
            classify_gh_auth(true, "github.com\n  Logged in", ""),
            ToolAuthStatus::SignedIn
        );
        assert_eq!(
            classify_gh_auth(
                false,
                "",
                "You are not logged into any GitHub hosts. To log in, run: gh auth login"
            ),
            ToolAuthStatus::SignedOut
        );
        assert_eq!(
            classify_gh_auth(false, "", "The token in default is invalid."),
            ToolAuthStatus::SignedOut
        );
        assert_eq!(
            classify_gh_auth(
                false,
                "",
                "error connecting to api.github.com: dial tcp: no such host"
            ),
            ToolAuthStatus::Unknown
        );
    }

    #[test]
    fn gh_auth_status_falls_back_when_flags_are_unsupported()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let program = dir.path().join("gh");
        write_executable(
            &program,
            "#!/bin/sh\nfor arg in \"$@\"; do\n  if [ \"$arg\" = \"--no-refresh\" ]; then\n    echo 'unknown flag: --no-refresh' >&2\n    exit 1\n  fi\ndone\necho 'Logged in to github.com'\nexit 0\n",
        )?;
        let gh = GhCli::new(Some(program), "/usr/bin:/bin".to_owned());
        assert_eq!(gh.cli_status().auth, Some(ToolAuthStatus::SignedIn));
        Ok(())
    }
}
