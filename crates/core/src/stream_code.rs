//! Git views of a stream's work. Diff contents are computed, never stored.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use rusqlite::OptionalExtension;

use crate::Core;
use crate::actions::ActionOutcome;
use crate::db;
use crate::domain::{Environment, EnvironmentKind};
use crate::environments::{self, EnvironmentHealth};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::SessionId;
use crate::ids::{ActionId, StreamId};
use crate::sessions::{FileChangeKind, SessionItem};
use crate::time::Timestamp;
use crate::tools::process::{Invocation, ToolError};

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
/// The lens the stream's changes are seen through.
pub enum CodeScope {
    /// Everything since the merge base with the base branch, committed or not.
    Branch,
    /// The worktree against HEAD: staged, unstaged and untracked.
    Uncommitted,
    /// The worktree against the index, untracked files included.
    Unstaged,
    /// The index against HEAD.
    Staged,
    /// Every commit since the merge base, without what's uncommitted.
    Committed,
    /// One commit.
    Commit { sha: String },
    /// What the model changed in the latest turn that changed anything.
    LastTurn,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StreamCode {
    pub branch: Option<String>,
    pub base_branch: String,
    pub base_commit: String,
    pub commits: Vec<CodeCommit>,
    pub uncommitted_files: u32,
    /// Files with staged changes, against HEAD.
    pub staged_files: u32,
    /// Files changed but not staged, untracked ones included.
    pub unstaged_files: u32,
    /// New files git isn't tracking yet.
    pub untracked_files: u32,
    pub files: Vec<CodeFile>,
    pub excluded_paths: Vec<String>,
    /// For the last-turn lens: the turn the files came from.
    pub last_turn: Option<CodeTurn>,
    pub reviews: Vec<crate::code_reviews::CodeReview>,
    pub open_comments: u32,
    pub unlisted_comments: Vec<crate::review_comments::CodeComment>,
    /// A git merge, rebase, cherry-pick, revert, sequencer, or bisect is in progress.
    #[serde(default)]
    pub operation_in_progress: bool,
    /// Once the stream's branch has merged: where it went. Its changes are
    /// then read against the base it merged from, not the base branch now.
    pub merged: Option<CodeMerge>,
}

/// Where a stream's branch merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeMerge {
    /// The branch it merged into, such as `main`.
    pub into: String,
    /// The commit it landed as, full or abbreviated, when known.
    pub commit: Option<String>,
}

/// What a stream's changes are read against.
pub(crate) struct BranchBase {
    pub(crate) commit: String,
    pub(crate) merged: Option<CodeMerge>,
}

/// The session turn a last-turn diff came from.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeTurn {
    pub session_id: SessionId,
    pub session_title: String,
    pub completed_at: Timestamp,
    /// What the person asked for in that turn.
    pub prompt: String,
    /// Some diffs were cut short when they were recorded.
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeCommit {
    pub sha: String,
    pub title: String,
    pub body: String,
    pub author: String,
    pub committed_at: Timestamp,
    pub files: u32,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeFile {
    pub path: String,
    pub old_path: Option<String>,
    pub is_new: bool,
    /// For an uncommitted file, how much of it is staged.
    pub staging: Option<CodeStaging>,
    pub binary: bool,
    pub conflicted: bool,
    pub additions: u32,
    pub deletions: u32,
    pub hunks: Vec<CodeHunk>,
    pub comments: Vec<crate::review_comments::CodeComment>,
}

/// How much of an uncommitted file's change is staged for the next commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CodeStaging {
    Staged,
    Unstaged,
    /// Staged, then changed again.
    Partly,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeHunk {
    pub header: String,
    pub lines: Vec<CodeLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeLine {
    pub kind: DiffLineKind,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DiffLineKind {
    Context,
    Addition,
    Deletion,
    NoNewline,
}

pub(crate) struct Reader<'a> {
    pub(crate) git: crate::tools::git::Git,
    pub(crate) worktree: &'a Path,
}

/// Resolves an environment's stored `base_ref`, preferring `refs/remotes/origin/...`
/// when it names an `origin/` tracking ref so a local branch with the same name
/// cannot shadow the remote tip.
pub(crate) fn resolve_base_ref(
    git: &crate::tools::git::Git,
    worktree: &Path,
    base_ref: &str,
) -> Result<String, CoreError> {
    if let Some(remote_branch) = base_ref.strip_prefix("origin/") {
        let qualified = format!("refs/remotes/origin/{remote_branch}");
        if let Some(commit) = git.resolve_commit(worktree, &qualified)? {
            return Ok(commit);
        }
    }
    git.resolve_commit(worktree, base_ref)?
        .ok_or_else(|| CoreError::invalid(format!("Base branch {base_ref} is missing.")))
}

impl Reader<'_> {
    pub(crate) fn command(&self, args: &[&str]) -> Invocation {
        self.git
            .literal_paths(self.worktree)
            .args(args.iter().copied())
    }

    fn commit_command(&self, args: &[&str]) -> Invocation {
        self.git
            .literal_paths_with_hooks(self.worktree)
            .args(args.iter().copied())
    }

    fn read(&self, args: &[&str]) -> Result<String, CoreError> {
        Ok(self.command(args).run()?.stdout)
    }

    pub(crate) fn paths(&self, args: &[&str]) -> Result<BTreeSet<String>, CoreError> {
        Ok(split_paths(&self.read(args)?))
    }

    /// Runs Git against another index file, such as a private copy of the real one.
    fn command_on(&self, index: &Path, args: &[&str]) -> Invocation {
        self.command(args)
            .env("GIT_INDEX_FILE", index.to_string_lossy())
    }

    fn paths_on(&self, index: &Path, args: &[&str]) -> Result<BTreeSet<String>, CoreError> {
        Ok(split_paths(&self.command_on(index, args).run()?.stdout))
    }

    /// The files among `paths` whose content on disk is as it is in HEAD.
    fn unchanged_from_head(&self, paths: &[&str]) -> Result<BTreeSet<String>, CoreError> {
        if paths.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut tree = vec!["ls-tree", "-r", "-z", "HEAD", "--"];
        tree.extend(paths.iter().copied());
        let tree = self.read(&tree)?;
        // Each entry is `<mode> <type> <object>\t<path>`.
        let head: BTreeMap<&str, &str> = tree
            .split('\0')
            .filter_map(|entry| {
                let (meta, path) = entry.split_once('\t')?;
                Some((path, meta.split(' ').nth(2)?))
            })
            .collect();
        // One object ID per line, in the order of `paths`.
        let mut hash = vec!["hash-object", "--"];
        hash.extend(paths.iter().copied());
        let hashes = self.read(&hash)?;
        Ok(paths
            .iter()
            .zip(hashes.lines())
            .filter(|(path, object)| head.get(**path) == Some(object))
            .map(|(path, _)| (*path).to_owned())
            .collect())
    }

    /// Local checkouts keep their attachment snapshot; worktrees follow their base branch.
    pub(crate) fn base_commit(
        &self,
        environment: &Environment,
        head: &str,
    ) -> Result<String, CoreError> {
        if environment.kind == EnvironmentKind::LocalCheckout {
            return Ok(environment.base_commit.clone());
        }
        let base = resolve_base_ref(&self.git, self.worktree, &environment.base_ref)?;
        Ok(self.git.merge_base(self.worktree, &base, head)?)
    }

    /// For a branch already in its base branch: the merge base it had right
    /// before merging, and the commit that merged it. That's the first parent
    /// of the base branch's earliest first-parent commit that contains `head`
    /// (`merge_commit` when it's known and does). None for a fast-forward,
    /// whose first parent is a branch commit.
    fn base_before_merge(
        &self,
        environment: &Environment,
        head: &str,
        merge_commit: Option<&str>,
    ) -> Result<Option<(String, String)>, CoreError> {
        let known = match merge_commit {
            Some(rev) => self.git.resolve_commit(self.worktree, rev)?,
            None => None,
        };
        let merge = match known {
            Some(commit)
                if commit != head && self.git.is_ancestor(self.worktree, head, &commit)? =>
            {
                Some(commit)
            }
            _ => {
                let tip = resolve_base_ref(&self.git, self.worktree, &environment.base_ref)?;
                let head = crate::tools::git::check_ref_arg(head, "revision")?;
                let tip = crate::tools::git::check_ref_arg(&tip, "revision")?;
                self.read(&[
                    "rev-list",
                    "--first-parent",
                    "--ancestry-path",
                    "--reverse",
                    "--end-of-options",
                    &format!("{head}..{tip}"),
                    "--",
                ])?
                .lines()
                .next()
                .map(ToOwned::to_owned)
            }
        };
        let Some(merge) = merge else {
            return Ok(None);
        };
        let Some(parent) = self
            .git
            .resolve_commit(self.worktree, &format!("{merge}^1"))?
        else {
            return Ok(None);
        };
        let base = self.git.merge_base(self.worktree, head, &parent)?;
        Ok((base != head).then_some((base, merge)))
    }

    /// Whether `head` has moved on from where the stream started.
    fn moved_past_start(&self, environment: &Environment, head: &str) -> Result<bool, CoreError> {
        Ok(!environment.base_commit.is_empty()
            && head != environment.base_commit
            && self
                .git
                .resolve_commit(self.worktree, &environment.base_commit)?
                .is_some()
            && self
                .git
                .is_ancestor(self.worktree, &environment.base_commit, head)?)
    }

    /// Whether anything was committed on the stream's branch itself, by its
    /// reflog. Catching up with the base branch (a fast-forward pull, merge,
    /// or rebase with nothing of its own, or a reset) commits nothing there.
    /// False when the branch has no reflog.
    fn committed_on_branch(&self, environment: &Environment) -> Result<bool, CoreError> {
        if environment.branch.is_empty() {
            return Ok(false);
        }
        let branch = format!("refs/heads/{}", environment.branch);
        let branch = crate::tools::git::check_ref_arg(&branch, "branch")?;
        let output = self
            .command(&[
                "reflog",
                "show",
                "--format=%gs",
                "--end-of-options",
                branch,
                "--",
            ])
            .output()?;
        Ok(output.success
            && output.stdout.lines().any(|subject| {
                ["commit:", "commit (", "cherry-pick:", "revert:"]
                    .iter()
                    .any(|kind| subject.starts_with(kind))
            }))
    }

    /// Whether `head` is `commit` or behind it. True when `commit` is unknown
    /// or not here to compare with.
    fn is_in_commit(&self, head: &str, commit: &str) -> Result<bool, CoreError> {
        if commit.is_empty() {
            return Ok(true);
        }
        match self.git.resolve_commit(self.worktree, commit)? {
            Some(commit) => Ok(self.git.is_ancestor(self.worktree, head, &commit)?),
            None => Ok(true),
        }
    }

    /// During an in-progress merge that brings in commits from the base branch,
    /// diff the Branch lens against the incoming base commit so unrelated
    /// upstream changes stay out of the stream's diff.
    fn branch_diff_base(
        &self,
        environment: &Environment,
        git_dir: &Path,
        merge_base: &str,
    ) -> Result<String, CoreError> {
        if environment.kind == EnvironmentKind::LocalCheckout {
            return Ok(merge_base.to_owned());
        }
        let merge_head = match std::fs::read_to_string(git_dir.join("MERGE_HEAD")) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(merge_base.to_owned());
            }
            Err(error) => return Err(error.into()),
        };
        let incoming: Vec<&str> = merge_head
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if incoming.is_empty() {
            return Ok(merge_base.to_owned());
        }
        let base = resolve_base_ref(&self.git, self.worktree, &environment.base_ref)?;
        let mut best = merge_base.to_owned();
        for rev in incoming {
            let Some(candidate) = self.git.resolve_commit(self.worktree, rev)? else {
                continue;
            };
            let Ok(incoming_base) = self.git.merge_base(self.worktree, &base, &candidate) else {
                continue;
            };
            if incoming_base != best
                && self.git.is_ancestor(self.worktree, &best, &incoming_base)?
            {
                best = incoming_base;
            }
        }
        Ok(best)
    }

    /// Revision arguments for `git diff` for scopes read directly alongside `shape`.
    fn lens_revisions(
        &self,
        scope: &CodeScope,
        environment: &Environment,
        git_dir: &Path,
        merge_base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, CoreError> {
        Ok(match scope {
            CodeScope::Branch => Some(vec![self.branch_diff_base(
                environment,
                git_dir,
                merge_base,
            )?]),
            CodeScope::Uncommitted => Some(vec![head.to_owned()]),
            CodeScope::Unstaged => Some(vec!["--ours".to_owned()]),
            CodeScope::Staged => Some(vec!["--cached".to_owned(), head.to_owned()]),
            CodeScope::Committed => Some(vec![merge_base.to_owned(), head.to_owned()]),
            CodeScope::Commit { .. } | CodeScope::LastTurn => None,
        })
    }

    /// Raw paths and their patches come from one Git invocation, including during edits.
    fn tracked(&self, revisions: &[&str]) -> Result<Vec<CodeFile>, CoreError> {
        self.tracked_in(revisions, &[])
    }

    /// [`Self::tracked`] for only `paths` (every path when empty).
    fn tracked_in(&self, revisions: &[&str], paths: &[&str]) -> Result<Vec<CodeFile>, CoreError> {
        let mut args = PATCH.to_vec();
        // Working-tree paths also drive staging, which needs both sides of a rename.
        if revisions.len() != 2 || revisions.contains(&"--cached") {
            args.push("--no-renames");
        }
        args.extend(["--raw", "-z"]);
        let (flags, refs): (Vec<&str>, Vec<&str>) = revisions
            .iter()
            .copied()
            .partition(|arg| matches!(*arg, "--ours" | "--cached"));
        for rev in &refs {
            let _checked = crate::tools::git::check_ref_arg(rev, "revision")?;
        }
        args.extend(flags);
        args.push("--end-of-options");
        args.extend(refs);
        args.push("--");
        args.extend(paths.iter().copied());
        parse_tracked(&self.read(&args)?)
    }

    fn files(
        &self,
        revisions: &[&str],
        mut files: Vec<CodeFile>,
        untracked: &BTreeSet<String>,
    ) -> Result<Vec<CodeFile>, CoreError> {
        let replacements: BTreeSet<_> = files
            .iter()
            .filter(|file| untracked.contains(&file.path))
            .map(|file| file.path.clone())
            .collect();
        if !replacements.is_empty() {
            // A staged removal can leave the same path untracked. Compare its
            // contents against the lens's commit using a private index.
            let base = revisions.first().ok_or_else(|| {
                CoreError::invalid("Git changed while reading this lens. Refresh it.")
            })?;
            let base = crate::tools::git::check_ref_arg(base, "revision")?;
            let temporary = tempfile::tempdir()?;
            let index = temporary.path().join("index");
            let _read = self
                .command(&["read-tree", "--end-of-options", base])
                .env("GIT_INDEX_FILE", index.to_string_lossy())
                .run()?;
            let mut args = PATCH.to_vec();
            args.extend(["--raw", "-z", "--"]);
            args.extend(replacements.iter().map(String::as_str));
            let patch = self
                .command(&args)
                .env("GIT_INDEX_FILE", index.to_string_lossy())
                .run()?
                .stdout;
            files.retain(|file| !replacements.contains(&file.path));
            files.extend(parse_tracked(&patch)?);
        }
        let untracked = untracked.difference(&replacements).cloned().collect();
        files.extend(self.untracked_files(&untracked)?);
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// Git diffs untracked files one at a time, so a few run side by side.
    fn untracked_files(&self, untracked: &BTreeSet<String>) -> Result<Vec<CodeFile>, CoreError> {
        let paths: Vec<&String> = untracked.iter().collect();
        std::thread::scope(|scope| {
            let workers: Vec<_> = paths
                .chunks(paths.len().div_ceil(4).max(1))
                .map(|chunk| {
                    scope.spawn(move || {
                        chunk
                            .iter()
                            .map(|path| self.untracked_file(path))
                            .collect::<Result<Vec<_>, CoreError>>()
                    })
                })
                .collect();
            let mut files = Vec::new();
            for worker in workers {
                files.extend(joined(worker)?);
            }
            Ok(files)
        })
    }

    fn untracked_file(&self, path: &str) -> Result<CodeFile, CoreError> {
        let mut args = PATCH.to_vec();
        args.extend(["--no-index", "--", "/dev/null", path]);
        let invocation = self.command(&args);
        let output = invocation.output()?;
        if !output.success && output.code != Some(1) {
            return Err(ToolError::Failed {
                command: invocation.display(),
                code: output.code,
                stderr: output.stderr,
            }
            .into());
        }
        Ok(parse_file(path.to_owned(), &output.stdout))
    }

    /// Every commit in the range with its stats, from one log. A merge counts
    /// what it brought in against its first parent.
    fn commits(&self, range: &str) -> Result<Vec<CodeCommit>, CoreError> {
        let range = crate::tools::git::check_ref_arg(range, "commit range")?;
        let log = self.read(&[
            "log",
            "--topo-order",
            "--find-renames",
            "--diff-merges=first-parent",
            "--numstat",
            "--format=%x1e%H%x00%an%x00%ct%x00%s%x00%b%x00",
            "--end-of-options",
            range,
            "--",
        ])?;
        Ok(log
            .split('\u{1e}')
            .filter(|record| !record.is_empty())
            .map(parse_commit)
            .collect())
    }

    /// Everything a lens reads, with git running the reads side by side.
    fn shape(
        &self,
        range: &str,
        head: &str,
        revisions: Option<&[&str]>,
    ) -> Result<Shape, CoreError> {
        std::thread::scope(|scope| {
            let commits = scope.spawn(|| self.commits(range));
            let untracked =
                scope.spawn(|| self.paths(&["ls-files", "--others", "--exclude-standard", "-z"]));
            let head = crate::tools::git::check_ref_arg(head, "revision")?;
            let staged = scope.spawn(move || {
                self.paths(&[
                    "diff",
                    "--no-renames",
                    "--name-only",
                    "-z",
                    "--cached",
                    "--end-of-options",
                    head,
                    "--",
                ])
            });
            let unstaged =
                scope.spawn(|| self.paths(&["diff", "--no-renames", "--name-only", "-z", "--"]));
            let unmerged = scope.spawn(|| {
                Ok(self
                    .read(&["ls-files", "--unmerged", "-z"])?
                    .split('\0')
                    .filter_map(|entry| entry.split_once('\t').map(|(_, path)| path.to_owned()))
                    .collect::<BTreeSet<String>>())
            });
            let tracked = revisions.map(|revisions| scope.spawn(move || self.tracked(revisions)));
            Ok(Shape {
                commits: joined(commits)?,
                untracked: joined(untracked)?,
                staged: joined(staged)?,
                unstaged: joined(unstaged)?,
                tracked: tracked.map(joined).transpose()?,
                unmerged: joined(unmerged)?,
            })
        })
    }
}

/// A full-context diff, so the viewer can expand gaps without filesystem access.
const PATCH: [&str; 6] = [
    "diff",
    "--no-ext-diff",
    "--no-textconv",
    "--find-renames",
    "--no-color",
    "--unified=2147483647",
];

/// What every lens knows about the branch and the working tree.
struct Shape {
    commits: Vec<CodeCommit>,
    untracked: BTreeSet<String>,
    staged: BTreeSet<String>,
    /// Changed against the index, untracked files not included.
    unstaged: BTreeSet<String>,
    /// The lens's own diff, when it comes from git.
    tracked: Option<Vec<CodeFile>>,
    unmerged: BTreeSet<String>,
}

fn joined<T>(
    worker: std::thread::ScopedJoinHandle<'_, Result<T, CoreError>>,
) -> Result<T, CoreError> {
    worker
        .join()
        .map_err(|_panic| CoreError::invalid("Reading the worktree failed."))?
}

/// Paths from Git's `-z` output.
fn split_paths(output: &str) -> BTreeSet<String> {
    output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Whether a repository-relative path is a non-code file (documentation,
/// media/fonts, or OS metadata) that should not by itself re-trigger an
/// automatic review loop after review already passed.
pub(crate) fn is_non_code_path(path: &str) -> bool {
    let file_name = Path::new(path)
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap_or(path);
    let lower_name = file_name.to_ascii_lowercase();
    if matches!(
        lower_name.as_str(),
        ".ds_store"
            | "thumbs.db"
            | "license"
            | "copying"
            | "authors"
            | "notice"
            | "changelog"
            | "changes"
            | "history"
    ) || lower_name.starts_with("license.")
        || lower_name.starts_with("copying.")
    {
        return true;
    }
    let Some(ext) = Path::new(file_name)
        .extension()
        .and_then(std::ffi::OsStr::to_str)
    else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "mdx"
            | "markdown"
            | "rst"
            | "adoc"
            | "asciidoc"
            | "org"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "ico"
            | "icns"
            | "bmp"
            | "tif"
            | "tiff"
            | "avif"
            | "heic"
            | "mp4"
            | "mov"
            | "webm"
            | "mkv"
            | "mp3"
            | "wav"
            | "ogg"
            | "flac"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "eot"
            | "pdf"
    )
}

/// One file's part of a patch per `diff --git` header, in order. Content
/// lines start with a space, `+` or `-`, so a header can't hide in one.
fn split_patch(patch: &str) -> Vec<&str> {
    let mut starts: Vec<usize> = patch
        .match_indices("diff --git ")
        .map(|(start, _)| start)
        .filter(|&start| {
            start == 0
                || patch
                    .get(..start)
                    .is_some_and(|before| before.ends_with('\n'))
        })
        .collect();
    starts.push(patch.len());
    starts
        .windows(2)
        .filter_map(|pair| match pair {
            [start, end] => patch.get(*start..*end),
            _ => None,
        })
        .collect()
}

/// `--raw -z --patch` supplies unquoted paths and patches in the same order.
fn parse_tracked(output: &str) -> Result<Vec<CodeFile>, CoreError> {
    if output.is_empty() {
        return Ok(Vec::new());
    }
    let (raw, contents) = output
        .split_once("\0\0")
        .ok_or_else(|| CoreError::invalid("Git returned an invalid diff."))?;
    let mut records = raw.split('\0');
    let mut paths = Vec::new();
    let mut unmerged = BTreeSet::new();
    while let Some(header) = records.next() {
        let path = records
            .next()
            .ok_or_else(|| CoreError::invalid("Git returned a diff without a path."))?;
        let (path, old_path) = if header
            .split_whitespace()
            .last()
            .is_some_and(|status| status.starts_with('R'))
        {
            let destination = records.next().ok_or_else(|| {
                CoreError::invalid("Git returned a rename without a destination.")
            })?;
            (destination, Some(path.to_owned()))
        } else {
            (path, None)
        };
        if header.ends_with(" U") {
            let _inserted = unmerged.insert(path.to_owned());
        } else {
            paths.push((path.to_owned(), old_path));
        }
    }
    let sections = split_patch(contents);
    if paths.len() != sections.len() {
        return Err(CoreError::invalid(
            "Git returned mismatched diff paths and patches. Refresh this lens.",
        ));
    }
    let mut files: Vec<_> = paths
        .into_iter()
        .zip(sections)
        .map(|((path, old_path), patch)| {
            let mut file = parse_file(path, patch);
            file.old_path = old_path;
            file
        })
        .collect();
    for path in unmerged {
        if !files.iter().any(|file| file.path == path) {
            let mut file = parse_file(path, "");
            file.conflicted = true;
            files.push(file);
        }
    }
    Ok(files)
}

fn parse_commit(record: &str) -> CodeCommit {
    let mut fields = record.splitn(6, '\0');
    let sha = fields.next().unwrap_or_default();
    let author = fields.next().unwrap_or_default();
    let seconds = fields
        .next()
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or_default();
    let title = fields.next().unwrap_or_default();
    let body = fields.next().unwrap_or_default();
    let mut commit = CodeCommit {
        sha: sha.to_owned(),
        title: title.to_owned(),
        body: body.trim_end().to_owned(),
        author: author.to_owned(),
        committed_at: Timestamp::from_millis(seconds.saturating_mul(1000)),
        files: 0,
        additions: 0,
        deletions: 0,
    };
    for stat in fields.next().unwrap_or_default().lines() {
        let mut parts = stat.splitn(3, '\t');
        let (Some(added), Some(deleted), Some(_path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        commit.files += 1;
        commit.additions += added.parse::<u32>().unwrap_or_default();
        commit.deletions += deleted.parse::<u32>().unwrap_or_default();
    }
    commit
}

impl Core {
    /// What the stream's changes are read against at `head`. An open stream's
    /// branch is read against its live merge base with the base branch. Once
    /// it merged, that base is `head` itself (or for a squash or rebase, the
    /// same as before), so a merged stream is read against the base recorded
    /// when it merged, or else the one GitHub's merge commit implies, or else
    /// where the stream started. With no record and no merged pull request, a
    /// branch its base branch contains counts as merged once it moved past
    /// where it started with work of its own: something committed on the
    /// branch, or the stream closed as done. Commits since a pull request merged make the stream open again.
    pub(crate) fn branch_base(
        &self,
        reader: &Reader<'_>,
        environment: &Environment,
        head: &str,
    ) -> Result<BranchBase, CoreError> {
        let live = reader.base_commit(environment, head)?;
        if environment.kind == EnvironmentKind::LocalCheckout {
            return Ok(BranchBase {
                commit: live,
                merged: None,
            });
        }
        let (recorded, pull, resolved) = {
            let conn = self.lock()?;
            (
                crate::stream_merges::load(&conn, environment.stream_id)?,
                crate::pulls::store::for_stream(&conn, environment.stream_id)?,
                db::load_stream(&conn, environment.stream_id)?
                    .and_then(|stream| stream.closure)
                    .is_some_and(|closure| {
                        closure.reason != Some(crate::domain::ClosureReason::Cancelled)
                    }),
            )
        };
        if let Some(merge) = recorded.filter(|merge| merge.head == head) {
            return Ok(BranchBase {
                commit: merge.base,
                merged: Some(CodeMerge {
                    into: merge.into_branch,
                    commit: Some(merge.merge_commit),
                }),
            });
        }
        let open = BranchBase {
            commit: live.clone(),
            merged: None,
        };
        let Some(pull) =
            pull.filter(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Merged)
        else {
            // No record and no merged pull request, as for a local merge made
            // before merges were recorded: a branch its base branch now
            // contains has merged if it has work of its own, committed on the
            // branch or closed as done. A branch that only caught up with its
            // base branch, before committing anything, is still open.
            if live != head
                || !reader.moved_past_start(environment, head)?
                || !(resolved || reader.committed_on_branch(environment)?)
            {
                return Ok(open);
            }
            // A fast-forward landed as `head`, read from where the stream started.
            let (commit, merge) = reader
                .base_before_merge(environment, head, None)?
                .unwrap_or_else(|| (environment.base_commit.clone(), head.to_owned()));
            return Ok(BranchBase {
                commit,
                merged: Some(CodeMerge {
                    into: environment
                        .base_ref
                        .strip_prefix("origin/")
                        .unwrap_or(&environment.base_ref)
                        .to_owned(),
                    commit: Some(merge),
                }),
            });
        };
        // Work on the branch since it merged (commits after the merge, or a
        // later base branch pulled in) is an open stream's again.
        if !reader.is_in_commit(head, &pull.snapshot.head_sha)? {
            return Ok(open);
        }
        let mut merged = CodeMerge {
            into: pull.snapshot.base_branch.clone(),
            commit: pull
                .snapshot
                .timeline
                .iter()
                .rev()
                .find(|item| item.kind == crate::pulls::TimelineKind::Merged)
                .and_then(|item| item.sha.clone()),
        };
        // A squash or rebase leaves the branch out of the base branch, as
        // does a merge not fetched yet: its live merge base still holds.
        if live != head {
            return Ok(BranchBase {
                commit: live,
                merged: Some(merged),
            });
        }
        let commit = match reader.base_before_merge(environment, head, merged.commit.as_deref())? {
            Some((base, merge)) => {
                merged.commit = merged.commit.take().or(Some(merge));
                base
            }
            None => environment.base_commit.clone(),
        };
        Ok(BranchBase {
            commit,
            merged: Some(merged),
        })
    }

    /// The stream's checkout, if it has one MergeTray can read: its worktree
    /// or the local checkout, healthy. A standalone folder has no git history.
    pub(crate) fn code_checkout(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<Environment>, CoreError> {
        let (environment, repository) = {
            let conn = self.lock()?;
            let _stream = db::load_stream(&conn, stream_id)?
                .ok_or_else(|| CoreError::not_found("Stream", &stream_id))?;
            let Some(environment) = db::environment_for_stream(&conn, stream_id)? else {
                return Ok(None);
            };
            if environment.kind == EnvironmentKind::Standalone {
                return Ok(None);
            }
            let repository = environment
                .repository_id
                .map(|id| db::require_repository(&conn, id))
                .transpose()?
                .ok_or_else(|| CoreError::invalid("This stream's repository was removed."))?;
            (environment, repository)
        };
        let git = self.git()?;
        let health = environments::inspect_health(
            &git,
            &self.deps.worktrees_root,
            &environment,
            &repository,
        );
        match checkout_health_error(&health, &environment, &repository) {
            None => Ok(Some(environment)),
            Some(detail) => Err(CoreError::invalid(detail)),
        }
    }

    /// Claims a stream's healthy checkout and verifies that Git currently has
    /// the stream's own branch checked out. `check` validates any
    /// action-specific environment precondition before claiming and checking Git.
    pub(crate) fn claim_branch_checkout(
        &self,
        stream_id: StreamId,
        missing_message: &str,
        check: impl FnOnce(&Environment) -> Result<(), CoreError>,
    ) -> Result<ClaimedBranchCheckout<'_>, CoreError> {
        let preparing = self.begin_preparing(stream_id)?;
        let environment = self
            .code_checkout(stream_id)?
            .ok_or_else(|| CoreError::invalid(missing_message))?;
        check(&environment)?;
        let claim = self.claim_environment(&environment, None)?;
        let git = self.git()?;
        if git.current_branch(Path::new(&environment.path))?.as_deref()
            != Some(environment.branch.as_str())
        {
            return Err(CoreError::invalid(
                "The worktree is on a different branch. Restore the stream's branch first.",
            ));
        }
        Ok(ClaimedBranchCheckout {
            _preparing: preparing,
            _claim: claim,
            environment,
            git,
        })
    }

    pub(crate) fn local_commit_exists(&self, environment: &Environment) -> Result<bool, CoreError> {
        let base = environment
            .base_ref
            .strip_prefix("origin/")
            .unwrap_or(&environment.base_ref);
        if environment.branch == base {
            return Err(CoreError::invalid(
                "The stream's branch is its base branch. Use a worktree on a separate branch to create a pull request.",
            ));
        }
        let reader = Reader {
            git: self.git()?,
            worktree: Path::new(&environment.path),
        };
        let base = reader.base_commit(environment, "HEAD")?;
        let base = crate::tools::git::check_ref_arg(&base, "base commit")?;
        Ok(!reader
            .read(&[
                "rev-list",
                "--max-count=1",
                "--end-of-options",
                &format!("{base}..HEAD"),
                "--",
            ])?
            .trim()
            .is_empty())
    }
}

pub(crate) fn checkout_health_error(
    health: &EnvironmentHealth,
    environment: &Environment,
    repository: &crate::domain::Repository,
) -> Option<String> {
    match health {
        EnvironmentHealth::Ready => None,
        EnvironmentHealth::Retired => Some("This stream's worktree is retired.".to_owned()),
        EnvironmentHealth::Missing => Some(format!(
            "The stream's worktree is missing from {}.",
            environment.path
        )),
        EnvironmentHealth::CloneMissing => Some(format!(
            "The repository clone is missing from {}.",
            repository.clone_path
        )),
        EnvironmentHealth::Unrecognized { detail } => Some(detail.clone()),
    }
}

/// Pure git facts observed for a stream's checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProbedLocalGit {
    pub(crate) has_commits: bool,
    pub(crate) dirty: bool,
    pub(crate) unpushed: bool,
    pub(crate) head: Option<String>,
    pub(crate) head_tree: Option<String>,
    pub(crate) dirty_tree: Option<String>,
}

/// What a local git probe concluded for one stream's checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProbedOutcome {
    Empty,
    Facts(ProbedLocalGit),
    BrokenBranch(String),
    Error(String),
}

/// Cached git observation keyed to the stream's environment at probe time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedGitObservation {
    pub(crate) environment: Option<Environment>,
    pub(crate) outcome: ProbedOutcome,
}

pub(crate) struct LocalChangeProbe {
    pub(crate) facts: Option<crate::readiness::LocalChangesFact>,
    pub(crate) active_session: bool,
    pub(crate) environment: Option<Environment>,
    pub(crate) head: Option<String>,
    pub(crate) head_tree: Option<String>,
    pub(crate) dirty_tree: Option<String>,
}

impl LocalChangeProbe {
    fn empty(active_session: bool, environment: Option<Environment>) -> Self {
        Self {
            facts: None,
            active_session,
            environment,
            head: None,
            head_tree: None,
            dirty_tree: None,
        }
    }
}

pub(crate) fn local_review_state_from_trees(
    review: Option<&crate::code_reviews::CodeReview>,
    dirty: bool,
    head_tree: Option<&str>,
    dirty_tree: Option<&str>,
) -> crate::readiness::LocalReviewState {
    use crate::code_reviews::ReviewStatus;
    use crate::readiness::LocalReviewState;
    let Some(review) = review else {
        return LocalReviewState::Missing;
    };
    match review.status {
        ReviewStatus::Running => LocalReviewState::Running,
        ReviewStatus::Failed => LocalReviewState::Failed,
        ReviewStatus::Incomplete => LocalReviewState::Incomplete,
        ReviewStatus::Completed => {
            let current = if dirty { dirty_tree } else { head_tree };
            if current.is_some() && review.snapshot.as_deref() == current {
                LocalReviewState::Current
            } else {
                LocalReviewState::Outdated
            }
        }
    }
}

pub(crate) struct ProbeInputs {
    pub(crate) merged: bool,
    pub(crate) open: Option<crate::pulls::PullRequestSnapshot>,
    pub(crate) latest_review: Option<crate::code_reviews::CodeReview>,
}

/// The stream's latest review whose comments are still shown: what its
/// local review state is measured against.
pub(crate) fn latest_review(
    conn: &rusqlite::Connection,
    stream: StreamId,
) -> Result<Option<crate::code_reviews::CodeReview>, CoreError> {
    use crate::code_reviews::ReviewKind;
    Ok(crate::code_reviews::list(conn, stream)?
        .into_iter()
        .rev()
        .find(|r| r.kind == ReviewKind::Review && r.comments_cleared_at.is_none()))
}

fn outcome_to_probe(
    outcome: ProbedOutcome,
    inputs: &ProbeInputs,
    active_session: bool,
    (waiting_for_github, waiting_for_checks): (bool, bool),
    environment: Environment,
) -> Result<LocalChangeProbe, CoreError> {
    use crate::readiness::LocalChangesFact;
    match outcome {
        ProbedOutcome::Empty => Ok(LocalChangeProbe::empty(active_session, Some(environment))),
        ProbedOutcome::BrokenBranch(message) => {
            if active_session {
                Ok(LocalChangeProbe::empty(true, Some(environment)))
            } else {
                Err(CoreError::invalid(message))
            }
        }
        ProbedOutcome::Error(message) => Err(CoreError::invalid(message)),
        ProbedOutcome::Facts(probed) => {
            let review = local_review_state_from_trees(
                inputs.latest_review.as_ref(),
                probed.dirty,
                probed.head_tree.as_deref(),
                probed.dirty_tree.as_deref(),
            );
            Ok(LocalChangeProbe {
                facts: Some(LocalChangesFact {
                    has_commits: probed.has_commits,
                    dirty: probed.dirty,
                    review,
                    unpushed: probed.unpushed,
                    waiting_for_github,
                    waiting_for_checks,
                }),
                active_session,
                environment: Some(environment),
                head: probed.head,
                head_tree: probed.head_tree,
                dirty_tree: probed.dirty_tree,
            })
        }
    }
}

impl Core {
    pub(crate) fn probe_inputs(&self, stream: StreamId) -> Result<ProbeInputs, CoreError> {
        let (pull, merged_locally) = {
            let conn = self.lock()?;
            (
                crate::pulls::store::for_stream(&conn, stream)?,
                crate::local_merge::merged_into(&conn, stream)?,
            )
        };
        // Merged through its pull request, or locally with nothing new since,
        // its work is finished.
        let merged = pull
            .as_ref()
            .is_some_and(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Merged)
            || self
                .local_merge_still_current(stream, merged_locally)?
                .is_some();
        let conn = self.lock()?;
        let open = pull
            .filter(|pull| pull.snapshot.state == crate::pulls::PullRequestState::Open)
            .map(|pull| pull.snapshot);
        let latest_review = latest_review(&conn, stream)?;
        Ok(ProbeInputs {
            merged,
            open,
            latest_review,
        })
    }

    pub(crate) fn record_git_observation(
        &self,
        stream: StreamId,
        observation: CachedGitObservation,
    ) -> bool {
        let changed = {
            let Ok(mut cache) = self.local_git.lock() else {
                return false;
            };
            if cache.get(&stream) == Some(&observation) {
                false
            } else {
                let _previous = cache.insert(stream, observation);
                true
            }
        };
        if changed {
            self.remote_hub.notify_git_changed(stream);
        }
        changed
    }

    /// Every stream's cached git observation.
    pub(crate) fn cached_git_observations(&self) -> HashMap<StreamId, CachedGitObservation> {
        self.local_git
            .lock()
            .map_or_else(|_poisoned| HashMap::new(), |cache| cache.clone())
    }

    pub(crate) fn cached_git_observation(&self, stream: StreamId) -> Option<CachedGitObservation> {
        self.local_git
            .lock()
            .ok()
            .and_then(|cache| cache.get(&stream).cloned())
    }

    pub(crate) fn evict_git_observation(&self, stream: StreamId) {
        if let Ok(mut cache) = self.local_git.lock() {
            let _removed = cache.remove(&stream);
        }
    }

    pub(crate) fn local_change_facts(
        &self,
        stream: StreamId,
    ) -> Result<Option<crate::readiness::LocalChangesFact>, CoreError> {
        Ok(self.local_change_probe(stream, true)?.facts)
    }

    pub(crate) fn local_change_facts_raw(
        &self,
        stream: StreamId,
    ) -> Result<(Option<crate::readiness::LocalChangesFact>, bool), CoreError> {
        let probe = self.local_change_probe(stream, false)?;
        Ok((probe.facts, probe.active_session))
    }

    /// Whether any path differing between `before_tree` and `after_tree` is a
    /// code file (not excluded by `excluded_files` and not a non-code asset/doc).
    pub(crate) fn has_code_changes_since_tree(
        &self,
        worktree: &Path,
        before_tree: &str,
        after_tree: &str,
        excluded_files: &[String],
    ) -> Result<bool, CoreError> {
        let before = crate::tools::git::check_ref_arg(before_tree, "revision")?;
        let after = crate::tools::git::check_ref_arg(after_tree, "revision")?;
        let reader = Reader {
            git: self.git()?,
            worktree,
        };
        let output = reader
            .command(&[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-only",
                "-z",
                "--end-of-options",
                before,
                after,
                "--",
            ])
            .run()?
            .stdout;
        let globs: Vec<glob::Pattern> = excluded_files
            .iter()
            .filter_map(|pattern| glob::Pattern::new(pattern).ok())
            .collect();
        Ok(output
            .split('\0')
            .filter(|path| !path.is_empty())
            .any(|path| !globs.iter().any(|glob| glob.matches(path)) && !is_non_code_path(path)))
    }

    fn record_empty_git_observation(
        &self,
        stream: StreamId,
        environment: Option<Environment>,
    ) -> bool {
        self.record_git_observation(
            stream,
            CachedGitObservation {
                environment,
                outcome: ProbedOutcome::Empty,
            },
        )
    }

    /// Probes a ready worktree using any git facts already collected (such as
    /// branch and dirty status from `inspect_environment`).
    fn probe_ready_worktree(
        &self,
        stream: StreamId,
        environment: &Environment,
        inputs: &ProbeInputs,
        current_branch: Option<&str>,
        known_dirty_status: Option<bool>,
        allow_working_tree: bool,
    ) -> Result<ProbedOutcome, CoreError> {
        use crate::code_reviews::ReviewStatus;
        let path = Path::new(&environment.path);
        if current_branch != Some(environment.branch.as_str()) {
            return Ok(ProbedOutcome::BrokenBranch(
                "The worktree is on a different branch.".to_owned(),
            ));
        }
        let reader = Reader {
            git: self.git()?,
            worktree: path,
        };
        let dirty = match known_dirty_status {
            Some(true) => true,
            Some(false) => self.git()?.has_hidden_index_entries(path)?,
            None => {
                !reader
                    .read(&[
                        "--no-optional-locks",
                        "status",
                        "--porcelain",
                        "--untracked-files=normal",
                    ])?
                    .is_empty()
                    || self.git()?.has_hidden_index_entries(path)?
            }
        };
        let (head, head_tree) = self.git()?.resolve_head_and_tree(path)?;
        let need_dirty_tree = dirty
            && allow_working_tree
            && (inputs
                .latest_review
                .as_ref()
                .is_some_and(|r| r.status == ReviewStatus::Completed)
                || self.sessions.workflow_observations.latest(stream).is_some());
        let dirty_tree = if need_dirty_tree {
            Some(crate::sessions::working_tree(&self.deps.tools, path)?)
        } else {
            None
        };
        let unpushed = match inputs.open.as_ref() {
            // Commits on top of the pull request's head. A head that isn't
            // here (not fetched yet) or a worktree behind it isn't a push.
            Some(pull) if environment.branch == pull.head_branch => {
                let pushed = self.pushed_head(stream, &pull.head_sha)?;
                let pull_head = pushed.as_deref().unwrap_or(&pull.head_sha);
                if head.as_deref() == Some(pull_head) {
                    false
                } else {
                    crate::tools::git::check_ref_arg(pull_head, "commit")
                        .ok()
                        .and_then(|head_sha| {
                            reader
                                .read(&[
                                    "rev-list",
                                    "--count",
                                    "--end-of-options",
                                    &format!("{head_sha}..HEAD"),
                                    "--",
                                ])
                                .ok()
                        })
                        .and_then(|count| count.trim().parse::<u32>().ok())
                        .is_some_and(|count| count > 0)
                }
            }
            _ => false,
        };
        let has_commits = self.local_commit_exists(environment)?;
        Ok(ProbedOutcome::Facts(ProbedLocalGit {
            has_commits,
            dirty,
            unpushed,
            head,
            head_tree,
            dirty_tree,
        }))
    }

    pub(crate) fn local_change_probe(
        &self,
        stream: StreamId,
        skip_if_active: bool,
    ) -> Result<LocalChangeProbe, CoreError> {
        let inputs = self.probe_inputs(stream)?;
        if inputs.merged {
            let env = db::environment_for_stream(&*self.lock()?, stream)
                .ok()
                .flatten();
            let _changed = self.record_empty_git_observation(stream, env);
            return Ok(LocalChangeProbe::empty(false, None));
        }
        let environment = match self.code_checkout(stream) {
            Ok(Some(environment)) => environment,
            Ok(None) => {
                let env = db::environment_for_stream(&*self.lock()?, stream)
                    .ok()
                    .flatten();
                let _changed = self.record_empty_git_observation(stream, env);
                return Ok(LocalChangeProbe::empty(false, None));
            }
            Err(error) => {
                let env = db::environment_for_stream(&*self.lock()?, stream)
                    .ok()
                    .flatten();
                let _changed = self.record_git_observation(
                    stream,
                    CachedGitObservation {
                        environment: env,
                        outcome: ProbedOutcome::Error(error.to_string()),
                    },
                );
                return Err(error);
            }
        };
        let active_session = self
            .active_session_for_environment(&environment, None)?
            .is_some();
        if skip_if_active && active_session {
            return Ok(LocalChangeProbe::empty(true, Some(environment)));
        }
        let current_branch = self.git()?.current_branch(Path::new(&environment.path))?;
        let outcome = match self.probe_ready_worktree(
            stream,
            &environment,
            &inputs,
            current_branch.as_deref(),
            None,
            true,
        ) {
            Ok(outcome) => outcome,
            Err(error) => {
                let _changed = self.record_git_observation(
                    stream,
                    CachedGitObservation {
                        environment: Some(environment),
                        outcome: ProbedOutcome::Error(error.to_string()),
                    },
                );
                return Err(error);
            }
        };
        let _changed = self.record_git_observation(
            stream,
            CachedGitObservation {
                environment: Some(environment.clone()),
                outcome: outcome.clone(),
            },
        );
        let waiting = (
            self.waiting_for_github(stream, &inputs)?,
            self.waiting_for_checks(stream, &inputs)?,
        );
        outcome_to_probe(outcome, &inputs, active_session, waiting, environment)
    }

    /// Whether GitHub still reports a head from before the last push here.
    pub(crate) fn waiting_for_github(
        &self,
        stream: StreamId,
        inputs: &ProbeInputs,
    ) -> Result<bool, CoreError> {
        Ok(match &inputs.open {
            Some(pull) => self.pushed_head(stream, &pull.head_sha)?.is_some(),
            None => false,
        })
    }

    /// Whether GitHub reports the last push here but hasn't queued its checks.
    pub(crate) fn waiting_for_checks(
        &self,
        stream: StreamId,
        inputs: &ProbeInputs,
    ) -> Result<bool, CoreError> {
        match &inputs.open {
            Some(pull) => self.awaiting_checks(stream, pull),
            None => Ok(false),
        }
    }

    /// Updates the stream's cached git observation using facts already gathered
    /// by `inspect_environment`. Returns whether the cached observation changed.
    pub(crate) fn update_git_observation_from_inspection(
        &self,
        stream: StreamId,
        environment: Option<&Environment>,
        repository: Option<&crate::domain::Repository>,
        health: Option<&EnvironmentHealth>,
        current_branch: Option<&str>,
        changed_paths: Option<u32>,
    ) -> Result<bool, CoreError> {
        let Some(environment) = environment else {
            return Ok(self.record_empty_git_observation(stream, None));
        };
        if environment.kind == EnvironmentKind::Standalone {
            return Ok(self.record_empty_git_observation(stream, Some(environment.clone())));
        }
        let inputs = self.probe_inputs(stream)?;
        if inputs.merged {
            return Ok(self.record_empty_git_observation(stream, Some(environment.clone())));
        }
        let Some(repository) = repository else {
            return Ok(self.record_git_observation(
                stream,
                CachedGitObservation {
                    environment: Some(environment.clone()),
                    outcome: ProbedOutcome::Error(
                        "This stream's repository was removed.".to_owned(),
                    ),
                },
            ));
        };
        if let Some(health) = health
            && let Some(error) = checkout_health_error(health, environment, repository)
        {
            return Ok(self.record_git_observation(
                stream,
                CachedGitObservation {
                    environment: Some(environment.clone()),
                    outcome: ProbedOutcome::Error(error),
                },
            ));
        }
        let active_session = self
            .active_session_for_environment(environment, None)?
            .is_some();
        let outcome = match self.probe_ready_worktree(
            stream,
            environment,
            &inputs,
            current_branch,
            changed_paths.map(|count| count > 0),
            !active_session,
        ) {
            Ok(outcome) => outcome,
            Err(error) => ProbedOutcome::Error(error.to_string()),
        };
        Ok(self.record_git_observation(
            stream,
            CachedGitObservation {
                environment: Some(environment.clone()),
                outcome,
            },
        ))
    }

    /// Reads current code from the stream's recorded environment. No fetch or writes.
    /// Whether the stream has changes to `file` (from the repository's root)
    /// in `environment`: since the branch left its base, committed or not, or
    /// new. What Code's Branch view shows.
    pub(crate) fn changed_in_stream(
        &self,
        environment: &Environment,
        file: &str,
    ) -> Result<bool, CoreError> {
        let git = self.git()?;
        let path = Path::new(&environment.path);
        let reader = Reader {
            git: self.git()?,
            worktree: path,
        };
        let Some(head) = git.resolve_commit(path, "HEAD")? else {
            return Ok(true);
        };
        // The Branch lens's own reads, for this one file, so a file Branch
        // leaves out (such as one untracked with its content unchanged) isn't
        // changed here either.
        let merge_base = self.branch_base(&reader, environment, &head)?.commit;
        let git_dir = git.git_dir(path)?;
        let base = reader.branch_diff_base(environment, &git_dir, &merge_base)?;
        let revisions = [base.as_str()];
        let tracked = reader.tracked_in(&revisions, &[file])?;
        let untracked = reader.paths(&[
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            file,
        ])?;
        let files = reader.files(&revisions, tracked, &untracked)?;
        Ok(files.iter().any(|each| each.path == file))
    }

    pub fn stream_code(
        &self,
        stream_id: StreamId,
        scope: CodeScope,
    ) -> Result<Option<StreamCode>, CoreError> {
        let Some(environment) = self.code_checkout(stream_id)? else {
            return Ok(None);
        };
        let git = self.git()?;
        let path = Path::new(&environment.path);
        let reader = Reader {
            git: self.git()?,
            worktree: path,
        };
        let head = git
            .resolve_commit(path, "HEAD")?
            .ok_or_else(|| CoreError::invalid("The worktree has no commits."))?;
        let git_dir = git.git_dir(path)?;
        let operation_in_progress =
            crate::tools::git::Git::git_dir_has_operation_in_progress(&git_dir);
        let BranchBase {
            commit: merge_base,
            merged,
        } = self.branch_base(&reader, &environment, &head)?;
        let range = format!("{merge_base}..{head}");
        // A picked commit is read only once it's known to be in the history.
        let lens = reader.lens_revisions(&scope, &environment, &git_dir, &merge_base, &head)?;
        let revisions: Option<Vec<&str>> = lens
            .as_ref()
            .map(|lens| lens.iter().map(String::as_str).collect());
        let Shape {
            commits,
            untracked,
            staged,
            mut unstaged,
            tracked,
            unmerged,
        } = reader.shape(&range, &head, revisions.as_deref())?;
        unstaged.extend(untracked.iter().cloned());
        // Not `git diff HEAD`: a file staged, then put back as it was in the
        // worktree, matches HEAD there but is still in both lenses.
        let dirty: BTreeSet<String> = staged.union(&unstaged).cloned().collect();
        let count = |set: &BTreeSet<String>| u32::try_from(set.len()).unwrap_or(u32::MAX);
        let empty = BTreeSet::new();
        let mut last_turn = None;
        let current = matches!(
            scope,
            CodeScope::Branch | CodeScope::Uncommitted | CodeScope::Unstaged | CodeScope::Staged
        );
        let mut files = match (scope, tracked) {
            (CodeScope::LastTurn, _) => match self.last_turn(stream_id)? {
                Some((turn, files)) => {
                    last_turn = Some(turn);
                    files
                }
                None => Vec::new(),
            },
            (CodeScope::Commit { sha }, _) => {
                if !commits.iter().any(|commit| commit.sha == sha) {
                    return Err(CoreError::invalid(
                        "Choose a commit in this stream's history.",
                    ));
                }
                let parent = format!("{sha}^1");
                let revisions = [parent.as_str(), sha.as_str()];
                let tracked = reader.tracked(&revisions)?;
                reader.files(&revisions, tracked, &empty)?
            }
            (_, None) => Vec::new(),
            (scope, Some(tracked)) => {
                let shows_untracked = matches!(
                    scope,
                    CodeScope::Branch | CodeScope::Uncommitted | CodeScope::Unstaged
                );
                reader.files(
                    revisions.as_deref().unwrap_or_default(),
                    tracked,
                    if shows_untracked { &untracked } else { &empty },
                )?
            }
        };
        for file in &mut files {
            if current {
                file.conflicted |= unmerged.contains(&file.path);
                file.staging = staging(&file.path, &staged, &unstaged);
            }
        }
        let (open_comments, unlisted_comments) = self.attach_comments(stream_id, &mut files)?;
        let excluded_paths = self.code_excluded_paths(&environment, &files)?;
        Ok(Some(StreamCode {
            excluded_paths,
            branch: git.current_branch(path)?,
            base_branch: environment.base_ref,
            base_commit: merge_base,
            commits,
            uncommitted_files: count(&dirty),
            staged_files: count(&staged),
            unstaged_files: count(&unstaged),
            untracked_files: count(&untracked),
            files,
            last_turn,
            reviews: crate::code_reviews::list(&*self.lock()?, stream_id)?,
            open_comments,
            unlisted_comments,
            operation_in_progress,
            merged,
        }))
    }

    /// Puts each review comment on its file, anchored to this lens's lines,
    /// and counts the open ones across the stream. The comments on files the
    /// lens doesn't list come back apart.
    fn attach_comments(
        &self,
        stream_id: StreamId,
        files: &mut [CodeFile],
    ) -> Result<(u32, Vec<crate::review_comments::CodeComment>), CoreError> {
        let comments = {
            let conn = self.lock()?;
            crate::review_comments::stream_comments(&conn, stream_id)?
        };
        let open = comments
            .iter()
            .filter(|comment| comment.status == crate::review_comments::CommentStatus::Open)
            .count();
        for file in files.iter_mut() {
            let mut placed: Vec<_> = comments
                .iter()
                .filter(|comment| comment.path == file.path)
                .cloned()
                .collect();
            for comment in &mut placed {
                comment.anchor = crate::review_comments::anchor(file, comment);
            }
            file.comments = placed;
        }
        let unlisted = comments
            .into_iter()
            .filter(|comment| files.iter().all(|file| file.path != comment.path))
            .collect();
        Ok((u32::try_from(open).unwrap_or(u32::MAX), unlisted))
    }

    fn code_excluded_paths(
        &self,
        environment: &Environment,
        files: &[CodeFile],
    ) -> Result<Vec<String>, CoreError> {
        let patterns = {
            let conn = self.lock()?;
            let Some(repository_id) = environment.repository_id else {
                return Ok(Vec::new());
            };
            db::require_repository(&conn, repository_id)?.excluded_files
        };
        let globs = patterns
            .iter()
            .map(|pattern| {
                glob::Pattern::new(pattern).map_err(|error| CoreError::invalid(error.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(files
            .iter()
            .filter(|file| globs.iter().any(|glob| glob.matches(&file.path)))
            .map(|file| file.path.clone())
            .collect())
    }

    /// The latest turn, across the stream's sessions, whose recorded diff
    /// changed something, and its files.
    fn last_turn(
        &self,
        stream_id: StreamId,
    ) -> Result<Option<(CodeTurn, Vec<CodeFile>)>, CoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT i.session_id, s.title, i.completed_at, i.item_json, i.turn_id
             FROM session_items i JOIN sessions s ON s.id = i.session_id
             WHERE s.stream_id = ?1 AND json_extract(i.item_json, '$.type') = 'turn_diff'
               AND json_array_length(i.item_json, '$.changes') > 0
             ORDER BY i.completed_at DESC, i.seq DESC
             LIMIT 1",
        )?;
        let row = statement
            .query_map([stream_id], |row| {
                Ok((
                    row.get::<_, SessionId>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Timestamp>(2)?,
                    db::json_column(row, 3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .next()
            .transpose()?;
        let Some((session_id, session_title, completed_at, item, turn_id)) = row else {
            return Ok(None);
        };
        let prompt: Option<String> = conn
            .query_row(
                "SELECT json_extract(item_json, '$.text') FROM session_items
                 WHERE session_id = ?1 AND turn_id = ?2
                   AND json_extract(item_json, '$.type') = 'user_message'
                 ORDER BY seq LIMIT 1",
                rusqlite::params![session_id, turn_id],
                |row| row.get(0),
            )
            .optional()?;
        let SessionItem::TurnDiff { changes } = item else {
            return Ok(None);
        };
        let mut truncated = false;
        let files = changes
            .into_iter()
            .map(|change| {
                let diff = change.diff.unwrap_or_default();
                truncated |= diff.ends_with("\n…");
                let mut file = parse_file(change.path, &diff);
                file.is_new = change.kind == FileChangeKind::Add;
                file.additions = change.additions;
                file.deletions = change.deletions;
                file.binary = diff.is_empty() && change.kind != FileChangeKind::Delete;
                file
            })
            .collect();
        Ok(Some((
            CodeTurn {
                session_id,
                session_title,
                completed_at,
                prompt: prompt.unwrap_or_default(),
                truncated,
            },
            files,
        )))
    }
}

/// How much of an uncommitted path's change is staged.
fn staging(
    path: &str,
    staged: &BTreeSet<String>,
    unstaged: &BTreeSet<String>,
) -> Option<CodeStaging> {
    match (staged.contains(path), unstaged.contains(path)) {
        (true, true) => Some(CodeStaging::Partly),
        (true, false) => Some(CodeStaging::Staged),
        (false, true) => Some(CodeStaging::Unstaged),
        (false, false) => None,
    }
}

pub(crate) fn parse_file(file_path: String, patch: &str) -> CodeFile {
    let mut file = CodeFile {
        path: file_path,
        old_path: None,
        is_new: false,
        staging: None,
        binary: false,
        conflicted: false,
        additions: 0,
        deletions: 0,
        hunks: Vec::new(),
        comments: Vec::new(),
    };
    let mut old = 0_u32;
    let mut new = 0_u32;
    for line in patch.lines() {
        if line.starts_with("@@ ") {
            let mut ranges = line.split_whitespace().skip(1);
            old = range_start(ranges.next());
            new = range_start(ranges.next());
            file.hunks.push(CodeHunk {
                header: line.to_owned(),
                lines: Vec::new(),
            });
        } else if let Some(hunk) = file.hunks.last_mut() {
            let (kind, old_line, new_line) = match line.as_bytes().first() {
                Some(b'+') => {
                    file.additions += 1;
                    new += 1;
                    (DiffLineKind::Addition, None, Some(new - 1))
                }
                Some(b'-') => {
                    file.deletions += 1;
                    old += 1;
                    (DiffLineKind::Deletion, Some(old - 1), None)
                }
                Some(b' ') => {
                    old += 1;
                    new += 1;
                    (DiffLineKind::Context, Some(old - 1), Some(new - 1))
                }
                Some(b'\\') => (DiffLineKind::NoNewline, None, None),
                _ => continue,
            };
            hunk.lines.push(CodeLine {
                kind,
                old_line,
                new_line,
                text: line.get(1..).unwrap_or_default().to_owned(),
            });
        } else {
            file.is_new |= line.starts_with("new file mode ");
            file.binary |= line.starts_with("Binary files ");
        }
    }
    file
}

fn range_start(range: Option<&str>) -> u32 {
    range
        .and_then(|s| s.get(1..))
        .and_then(|s| s.split(',').next())
        .and_then(|s| s.parse().ok())
        .unwrap_or_default()
}

impl Core {
    /// Commits some of the stream's uncommitted files with the message given.
    /// Other changes, staged or not, stay as they were.
    pub(crate) fn commit_changes(
        &self,
        id: ActionId,
        stream_id: StreamId,
        paths: &[String],
        title: &str,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let (sha, files) = self.commit_paths(stream_id, paths, title, body)?;
        self.commit(id, |tx| {
            let stream = self.record_commit(tx, id, stream_id, &sha, title.trim(), files)?;
            Ok(ActionOutcome::ChangesCommitted { stream, sha })
        })
    }
}

/// A claimed, healthy stream checkout verified to be on its own branch.
pub(crate) struct ClaimedBranchCheckout<'a> {
    _preparing: crate::workspace::PreparingGuard<'a>,
    _claim: crate::sessions::EnvironmentClaim<'a>,
    pub(crate) environment: Environment,
    pub(crate) git: crate::tools::git::Git,
}

impl ClaimedBranchCheckout<'_> {
    pub(crate) fn path(&self) -> &Path {
        Path::new(&self.environment.path)
    }
}

/// A local Git commit produced by `commit_remaining`, waiting to be recorded
/// inside the parent action's `Core::commit` transaction.
pub(crate) struct CommittedChanges {
    pub(crate) sha: String,
    pub(crate) title: String,
    pub(crate) files: usize,
}

impl Core {
    /// Every file in `worktree` that differs from HEAD, untracked ones
    /// included.
    pub(crate) fn uncommitted_paths(&self, worktree: &Path) -> Result<BTreeSet<String>, CoreError> {
        let reader = Reader {
            git: self.git()?,
            worktree,
        };
        let mut changed =
            reader.paths(&["diff", "--no-renames", "--name-only", "-z", "HEAD", "--"])?;
        changed.extend(reader.paths(&["ls-files", "--others", "--exclude-standard", "-z"])?);
        Ok(changed)
    }

    /// Commits every uncommitted file, untracked ones included, for an action
    /// that records the commit inside its own `Core::commit` transaction.
    /// Returns `None` when there's nothing to commit. The caller holds the
    /// stream's preparation guard and environment claim.
    pub(crate) fn commit_remaining(
        &self,
        environment: &Environment,
        title: &str,
        body: &str,
    ) -> Result<Option<CommittedChanges>, CoreError> {
        let path = Path::new(&environment.path);
        let changed = self.uncommitted_paths(path)?;
        if changed.is_empty() {
            return Ok(None);
        }
        let title = title.trim();
        if title.is_empty() {
            return Err(CoreError::invalid("Give the commit a message."));
        }
        let paths: Vec<String> = changed.into_iter().collect();
        let (sha, files) = self.commit_paths_in(path, &paths, title, body)?;
        Ok(Some(CommittedChanges {
            sha,
            title: title.to_owned(),
            files,
        }))
    }

    /// Commits `paths` with the message given; returns the commit and how many files it has.
    fn commit_paths(
        &self,
        stream_id: StreamId,
        paths: &[String],
        title: &str,
        body: &str,
    ) -> Result<(String, usize), CoreError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CoreError::invalid("Give the commit a message."));
        }
        if paths.is_empty() {
            return Err(CoreError::invalid("Choose the files to commit."));
        }
        let _preparing = self.begin_preparing(stream_id)?;
        let environment = self.quiet_checkout(stream_id, "commit")?;
        let _claim = self.claim_environment(&environment, None)?;
        self.commit_paths_in(Path::new(&environment.path), paths, title, body)
    }

    /// The caller holds the stream's preparation guard and environment claim.
    pub(crate) fn commit_paths_in(
        &self,
        path: &Path,
        paths: &[String],
        title: &str,
        body: &str,
    ) -> Result<(String, usize), CoreError> {
        let reader = Reader {
            git: self.git()?,
            worktree: path,
        };
        let mut changed =
            reader.paths(&["diff", "--no-renames", "--name-only", "-z", "HEAD", "--"])?;
        changed.extend(reader.paths(&["ls-files", "--others", "--exclude-standard", "-z"])?);
        if let Some(unchanged) = paths.iter().find(|path| !changed.contains(*path)) {
            return Err(CoreError::invalid(format!(
                "{unchanged} has no changes to commit."
            )));
        }
        let files = paths.iter().map(String::as_str);
        // Work on a private copy while holding Git's real index lock. A rejected
        // hook must not replace partially staged content or stage new files.
        let index = IndexLock::acquire(&reader)?;
        // Add only what's in the index or untracked on disk: `git add` rejects
        // a path whose deletion is staged and whose file is gone (`git rm`, or
        // a rename's old path). A file `git rm --cached` left on disk, still as
        // it is in HEAD, isn't added either, or it would be tracked again. A
        // file written anew after its deletion was staged is added as usual.
        let mut deletions = vec![
            "diff",
            "--cached",
            "--no-renames",
            "--diff-filter=D",
            "--name-only",
            "-z",
            "HEAD",
            "--",
        ];
        deletions.extend(files.clone());
        let deleted = reader.paths_on(&index.path, &deletions)?;
        let mut known = vec![
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
        ];
        known.extend(files.clone());
        let known = reader.paths_on(&index.path, &known)?;
        let untracked: Vec<&str> = known
            .iter()
            .filter(|path| deleted.contains(*path))
            .map(String::as_str)
            .collect();
        let as_in_head = reader.unchanged_from_head(&untracked)?;
        let addable: Vec<&str> = known
            .iter()
            .filter(|path| !as_in_head.contains(*path))
            .map(String::as_str)
            .collect();
        if !addable.is_empty() {
            let mut add = vec!["add", "--all", "--"];
            add.extend(addable);
            let _added = reader.command_on(&index.path, &add).run()?;
        }
        // The private index now holds each chosen path as it should be
        // committed, or lacks it for a deletion. The commit is HEAD with those
        // paths taken from it. `commit --only` can't make it: it adds back any
        // chosen path still on disk.
        let mut staged = vec!["ls-files", "--stage", "-z", "--"];
        staged.extend(files.clone());
        let entries = reader.command_on(&index.path, &staged).run()?.stdout;
        let kept: BTreeSet<&str> = entries
            .split('\0')
            .filter_map(|entry| entry.split_once('\t'))
            .map(|(_, path)| path)
            .collect();
        let removed: BTreeSet<&str> = files.filter(|path| !kept.contains(path)).collect();
        // Starting from a copy keeps the stat info of unchanged entries, so
        // `git commit` doesn't rehash the whole worktree to refresh them.
        let _copied = std::fs::copy(&index.path, &index.commit)?;
        let _reset = reader
            .command_on(&index.commit, &["read-tree", "--reset", "HEAD"])
            .run()?;
        if !kept.is_empty() {
            let _kept = reader
                .command_on(&index.commit, &["update-index", "-z", "--index-info"])
                .stdin(entries.as_str())
                .run()?;
        }
        if !removed.is_empty() {
            let mut remove = vec!["update-index", "--force-remove", "--"];
            remove.extend(removed);
            let _removed = reader.command_on(&index.commit, &remove).run()?;
        }
        let mut message = vec!["commit", "--quiet", "--message", title];
        let body = body.trim();
        if !body.is_empty() {
            message.extend(["--message", body]);
        }
        let _committed = reader
            .commit_command(&message)
            .env("GIT_INDEX_FILE", index.commit.to_string_lossy())
            .run()?;
        index.publish()?;
        Ok((
            reader.read(&["rev-parse", "HEAD"])?.trim().to_owned(),
            paths.iter().collect::<BTreeSet<_>>().len(),
        ))
    }

    /// Commits the index as it stands, as the Staged lens shows it: `paths`
    /// is what was staged when the person chose to commit. Nothing is added,
    /// so edits made after staging, and anything unstaged, stay uncommitted.
    pub(crate) fn commit_staged(
        &self,
        id: ActionId,
        stream_id: StreamId,
        paths: &[String],
        title: &str,
        body: &str,
    ) -> Result<ActionOutcome, CoreError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CoreError::invalid("Give the commit a message."));
        }
        if paths.is_empty() {
            return Err(CoreError::invalid("Stage the files to commit first."));
        }
        let _preparing = self.begin_preparing(stream_id)?;
        let environment = self.quiet_checkout(stream_id, "commit")?;
        let _claim = self.claim_environment(&environment, None)?;
        let reader = Reader {
            git: self.git()?,
            worktree: Path::new(&environment.path),
        };
        let index = IndexLock::acquire(&reader)?;
        let staged = reader.paths(&[
            "diff",
            "--cached",
            "--no-renames",
            "--name-only",
            "-z",
            "HEAD",
            "--",
        ])?;
        if staged != paths.iter().cloned().collect::<BTreeSet<_>>() {
            return Err(CoreError::invalid(
                "What\u{2019}s staged has changed. Look it over again, then commit.",
            ));
        }
        let mut message = vec!["commit", "--quiet", "--message", title];
        let body = body.trim();
        if !body.is_empty() {
            message.extend(["--message", body]);
        }
        let _committed = reader
            .commit_command(&message)
            .env("GIT_INDEX_FILE", index.path.to_string_lossy())
            .run()?;
        index.publish()?;
        let sha = reader.read(&["rev-parse", "HEAD"])?.trim().to_owned();
        let files = paths.iter().collect::<BTreeSet<_>>().len();
        self.commit(id, |tx| {
            let stream = self.record_commit(tx, id, stream_id, &sha, title, files)?;
            Ok(ActionOutcome::ChangesCommitted { stream, sha })
        })
    }

    /// Records a commit just made in the stream's worktree inside the caller's transaction.
    pub(crate) fn record_commit(
        &self,
        tx: &rusqlite::Transaction<'_>,
        id: ActionId,
        stream_id: StreamId,
        sha: &str,
        title: &str,
        files: usize,
    ) -> Result<crate::domain::Stream, CoreError> {
        let stream = db::require_stream(tx, stream_id)?;
        db::insert_event(
            tx,
            &self.event(
                id,
                Some(stream_id),
                stream.repository_id,
                EventPayload::ChangesCommitted {
                    sha: sha.to_owned(),
                    title: title.to_owned(),
                    files: u32::try_from(files).unwrap_or(u32::MAX),
                },
            ),
        )?;
        Ok(stream)
    }
}

impl Core {
    /// Require a healthy checkout before claiming it for a mutation. An open
    /// terminal is fine; Git's index lock covers someone running Git there.
    fn quiet_checkout(&self, stream_id: StreamId, verb: &str) -> Result<Environment, CoreError> {
        let environment = self.code_checkout(stream_id)?.ok_or_else(|| {
            CoreError::invalid(format!("This stream has no worktree to {verb} in."))
        })?;
        Ok(environment)
    }

    /// Stages (or unstages) some of the stream's files. Unstaging keeps the
    /// changes in the worktree; a new file becomes untracked again.
    pub(crate) fn stage_files(
        &self,
        id: ActionId,
        stream_id: StreamId,
        paths: &[String],
        stage: bool,
    ) -> Result<ActionOutcome, CoreError> {
        let verb = if stage { "stage" } else { "unstage" };
        if paths.is_empty() {
            return Err(CoreError::invalid(format!("Choose the files to {verb}.")));
        }
        let _preparing = self.begin_preparing(stream_id)?;
        let environment = self.quiet_checkout(stream_id, verb)?;
        let _claim = self.claim_environment(&environment, None)?;
        let reader = Reader {
            git: self.git()?,
            worktree: Path::new(&environment.path),
        };
        let candidates = if stage {
            let mut unstaged =
                reader.paths(&["diff", "--no-renames", "--name-only", "-z", "--"])?;
            unstaged.extend(reader.paths(&["ls-files", "--others", "--exclude-standard", "-z"])?);
            unstaged
        } else {
            reader.paths(&[
                "diff",
                "--no-renames",
                "--name-only",
                "-z",
                "--cached",
                "HEAD",
                "--",
            ])?
        };
        if let Some(path) = paths.iter().find(|path| !candidates.contains(*path)) {
            return Err(CoreError::invalid(format!("{path} has nothing to {verb}.")));
        }
        let mut args = if stage {
            vec!["add", "--all", "--"]
        } else {
            vec!["restore", "--staged", "--"]
        };
        args.extend(paths.iter().map(String::as_str));
        let _done = reader.read(&args)?;
        self.commit(id, |_tx| Ok(ActionOutcome::StagingChanged { stream_id }))
    }
}

/// Git's index lock also holds the commit's replacement index.
/// Git uses a second lock for commands targeting this private index; publishing
/// it after success preserves unrelated entries without a rollback on failure.
struct IndexLock {
    index: PathBuf,
    path: PathBuf,
    /// A scratch index for building a commit, removed with the lock.
    commit: PathBuf,
}

impl IndexLock {
    fn acquire(reader: &Reader<'_>) -> Result<Self, CoreError> {
        let index = PathBuf::from(
            reader
                .read(&["rev-parse", "--path-format=absolute", "--git-path", "index"])?
                .trim(),
        );
        let path = index.with_extension("lock");
        let commit = index.with_extension("mergetray-commit");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        let lock = Self {
            index,
            path,
            commit,
        };
        let mut original = std::fs::File::open(&lock.index)?;
        let _copied = std::io::copy(&mut original, &mut file)?;
        // Git trusts an entry's cached stat only if the file is older than the
        // index. A fresh copy would hide edits made in the index's last second.
        file.set_modified(original.metadata()?.modified()?)?;
        Ok(lock)
    }

    fn publish(self) -> Result<(), CoreError> {
        Ok(std::fs::rename(&self.path, &self.index)?)
    }
}

impl Drop for IndexLock {
    fn drop(&mut self) {
        let _removed = std::fs::remove_file(&self.path);
        let _scratch = std::fs::remove_file(&self.commit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{Action, ActionOutcome, Actor, AttentionChange};
    use crate::tools::env::{PathSource, ToolPaths};

    fn test_core(dir: &Path) -> Core {
        let tools = ToolPaths::from_path_env("/usr/bin:/bin", PathSource::Fallback, None);
        let mut deps = crate::CoreDeps::system(tools, dir.join("worktrees"));
        deps.chats_root = dir.join("chats");
        Core::open_in_memory(deps).unwrap()
    }

    fn create_stream(core: &Core, title: &str) -> StreamId {
        let ActionOutcome::StreamCreated { stream } = core
            .dispatch(
                Actor::Human,
                Action::CreateStream {
                    title: title.to_owned(),
                    intent: String::new(),
                    repository_id: None,
                    parent_id: None,
                    source: None,
                    local_checkout: false,
                    kind: Some(crate::domain::StreamKind::Delivery),
                },
            )
            .unwrap()
        else {
            panic!("expected StreamCreated");
        };
        stream.id
    }

    #[test]
    fn local_git_cache_evicts_entries_when_streams_close_or_discard() {
        let dir = tempfile::tempdir().unwrap();
        let core = test_core(dir.path());

        let done_stream = create_stream(&core, "Done stream");
        let cancelled_stream = create_stream(&core, "Cancelled stream");
        let discarded_stream = create_stream(&core, "Discarded stream");
        let active_stream = create_stream(&core, "Active stream");

        for stream_id in [
            done_stream,
            cancelled_stream,
            discarded_stream,
            active_stream,
        ] {
            let _changed = core.record_git_observation(
                stream_id,
                CachedGitObservation {
                    environment: None,
                    outcome: ProbedOutcome::Empty,
                },
            );
            assert!(core.cached_git_observation(stream_id).is_some());
        }

        let _done = core
            .dispatch(
                Actor::Human,
                Action::SetAttention {
                    stream_id: done_stream,
                    change: AttentionChange::Done,
                },
            )
            .unwrap();
        assert!(core.cached_git_observation(done_stream).is_none());

        let _cancelled = core
            .dispatch(
                Actor::Human,
                Action::SetAttention {
                    stream_id: cancelled_stream,
                    change: AttentionChange::Cancelled,
                },
            )
            .unwrap();
        assert!(core.cached_git_observation(cancelled_stream).is_none());

        let _discarded = core
            .dispatch(
                Actor::Human,
                Action::DiscardStream {
                    stream_id: discarded_stream,
                },
            )
            .unwrap();
        assert!(core.cached_git_observation(discarded_stream).is_none());

        assert!(
            core.cached_git_observation(active_stream).is_some(),
            "active stream cache entry must remain untouched"
        );
    }

    #[test]
    fn detached_environment_inspection_caches_repository_removed_error() {
        let dir = tempfile::tempdir().unwrap();
        let core = test_core(dir.path());
        let stream_id = create_stream(&core, "Detached stream");
        let environment = Environment {
            id: crate::ids::EnvironmentId::generate(),
            stream_id,
            repository_id: None,
            kind: EnvironmentKind::Worktree,
            branch: "mergetray/detached-stream".to_owned(),
            path: dir.path().join("worktree").to_string_lossy().into_owned(),
            base_ref: "origin/main".to_owned(),
            base_commit: "0000000000000000000000000000000000000000".to_owned(),
            state: crate::domain::EnvironmentState::Retired,
            created_at: Timestamp::from_millis(1),
            retired_at: Some(Timestamp::from_millis(2)),
        };

        let changed = core
            .update_git_observation_from_inspection(
                stream_id,
                Some(&environment),
                None,
                Some(&EnvironmentHealth::Retired),
                None,
                None,
            )
            .unwrap();
        assert!(changed);

        let cached = core
            .cached_git_observation(stream_id)
            .expect("cached git observation");
        assert_eq!(
            cached.outcome,
            ProbedOutcome::Error("This stream's repository was removed.".to_owned())
        );
    }

    #[test]
    fn non_code_path_classification_distinguishes_docs_and_assets_from_code() {
        for non_code in [
            "README.md",
            "docs/guide.MD",
            "apps/docs/src/content/docs/workflows/run-a-workflow-in-a-stream.mdx",
            "notes.rst",
            "manual.adoc",
            "assets/screenshot.png",
            "media/demo.mp4",
            "fonts/inter.woff2",
            "docs/spec.pdf",
            ".DS_Store",
            "subdir/.DS_Store",
            "Thumbs.db",
            "LICENSE",
            "LICENSE.txt",
            "CHANGELOG",
        ] {
            assert!(is_non_code_path(non_code), "{non_code} should be non-code");
        }
        for code in [
            "src/main.rs",
            "code.ts",
            "apps/desktop/src/App.tsx",
            "Cargo.toml",
            "Cargo.lock",
            "package.json",
            "migrations/0041_test.sql",
            "Makefile",
            "Dockerfile",
            "CMakeLists.txt",
            "requirements.txt",
            "a.txt",
            ".github/workflows/ci.yml",
        ] {
            assert!(!is_non_code_path(code), "{code} should be code");
        }
    }
}
