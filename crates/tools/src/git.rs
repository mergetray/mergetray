//! Thin wrappers around the `git` CLI.
//!
//! Shelling out is deliberate: it matches how worktrees are most reliably
//! managed and respects the user's git configuration and credentials.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::process::{CommandOutput, Invocation, ToolError};
use mergetray_types::domain::RepoRef;

/// A `git` executable bound to the resolved `PATH`.
#[derive(Debug, Clone)]
pub struct Git {
    exe: PathBuf,
    path_env: String,
    isolate_config: bool,
}

impl Git {
    pub fn new(exe: &Path, path_env: &str) -> Self {
        Self::owned(exe.to_path_buf(), path_env.to_owned())
    }

    pub(crate) const fn owned(exe: PathBuf, path_env: String) -> Self {
        Self {
            exe,
            path_env,
            isolate_config: false,
        }
    }

    /// Ignores the user's global and system git config (for isolated tests).
    #[must_use]
    pub const fn with_isolated_config(mut self) -> Self {
        self.isolate_config = true;
        self
    }

    fn invocation(&self) -> Invocation {
        let invocation = Invocation::new(&self.exe, &self.path_env);
        if self.isolate_config {
            invocation
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env_remove("GIT_CONFIG_PARAMETERS")
        } else {
            invocation
        }
    }

    fn base(&self) -> Invocation {
        self.invocation()
            .env("GIT_CONFIG_COUNT", "2")
            .env("GIT_CONFIG_KEY_0", "core.hooksPath")
            .env("GIT_CONFIG_VALUE_0", "/dev/null")
            .env("GIT_CONFIG_KEY_1", "core.fsmonitor")
            .env("GIT_CONFIG_VALUE_1", "false")
    }

    pub fn command(&self, cwd: &Path) -> Invocation {
        self.base().cwd(cwd)
    }

    pub fn literal_paths(&self, cwd: &Path) -> Invocation {
        self.base()
            .arg("--literal-pathspecs")
            .arg("-C")
            .arg(cwd.to_string_lossy())
    }

    /// Explicit human-initiated commits still run configured commit hooks while
    /// keeping `core.fsmonitor` disabled.
    pub fn literal_paths_with_hooks(&self, cwd: &Path) -> Invocation {
        self.invocation()
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.fsmonitor")
            .env("GIT_CONFIG_VALUE_0", "false")
            .arg("--literal-pathspecs")
            .arg("-C")
            .arg(cwd.to_string_lossy())
    }

    fn in_repo(&self, repo: &Path) -> Invocation {
        self.base().arg("-C").arg(repo.to_string_lossy())
    }

    fn stdout(&self, repo: &Path, args: &[&str]) -> Result<String, ToolError> {
        let output = self.in_repo(repo).args(args.iter().copied()).run()?;
        // Git adds one line terminator. Any other whitespace may belong to a path.
        Ok(output
            .stdout
            .strip_suffix('\n')
            .unwrap_or(&output.stdout)
            .to_owned())
    }

    /// Quiet lookups return 1 with no diagnostic when the requested metadata is absent.
    fn lookup(&self, repo: &Path, args: &[&str]) -> Result<CommandOutput, ToolError> {
        let invocation = self.in_repo(repo).args(args.iter().copied());
        let output = invocation.output()?;
        if output.success || (output.code == Some(1) && output.stderr.trim().is_empty()) {
            Ok(output)
        } else {
            Err(ToolError::Failed {
                command: invocation.display(),
                code: output.code,
                stderr: output.stderr.trim().to_owned(),
            })
        }
    }

    /// The top-level directory of the working tree containing `path`.
    pub fn toplevel(&self, path: &Path) -> Result<PathBuf, ToolError> {
        self.stdout(path, &["rev-parse", "--show-toplevel"])
            .map(PathBuf::from)
    }

    /// Whether `path` is a linked worktree rather than a main checkout.
    pub fn is_linked_worktree(&self, path: &Path) -> Result<bool, ToolError> {
        let (git_dir, common_dir) = self.two_paths(path, "--git-dir", "--git-common-dir")?;
        Ok(git_dir != common_dir)
    }

    /// [`Self::toplevel`] and [`Self::common_dir`] from one git process.
    pub fn toplevel_and_common_dir(&self, path: &Path) -> Result<(PathBuf, String), ToolError> {
        let (toplevel, common_dir) = self.two_paths(path, "--show-toplevel", "--git-common-dir")?;
        Ok((PathBuf::from(toplevel), common_dir))
    }

    /// Resolves a worktree's top-level directory, shared common directory,
    /// private git directory, and modules path in a single `git rev-parse`
    /// call, falling back to individual lookups if any path contains a newline.
    pub fn worktree_inspection_paths(&self, path: &Path) -> Result<WorktreePaths, ToolError> {
        let ask = |flags: &[&str]| {
            let mut args = vec!["rev-parse", "--path-format=absolute"];
            args.extend(flags);
            self.stdout(path, &args)
        };
        let combined = ask(&[
            "--show-toplevel",
            "--git-common-dir",
            "--absolute-git-dir",
            "--git-path",
            "modules",
        ])?;
        let mut lines = combined.split('\n');
        if let (Some(toplevel), Some(common_dir), Some(git_dir), Some(modules_dir), None) = (
            lines.next(),
            lines.next(),
            lines.next(),
            lines.next(),
            lines.next(),
        ) {
            return Ok(WorktreePaths {
                toplevel: PathBuf::from(toplevel),
                common_dir: common_dir.to_owned(),
                git_dir: PathBuf::from(git_dir),
                modules_dir: PathBuf::from(modules_dir),
            });
        }
        Ok(WorktreePaths {
            toplevel: PathBuf::from(ask(&["--show-toplevel"])?),
            common_dir: ask(&["--git-common-dir"])?,
            git_dir: PathBuf::from(ask(&["--absolute-git-dir"])?),
            modules_dir: PathBuf::from(ask(&["--git-path", "modules"])?),
        })
    }

    /// Asks `rev-parse` for two absolute paths at once.
    fn two_paths(
        &self,
        repo: &Path,
        first: &str,
        second: &str,
    ) -> Result<(String, String), ToolError> {
        let ask = |flags: &[&str]| {
            let mut args = vec!["rev-parse", "--path-format=absolute"];
            args.extend(flags);
            self.stdout(repo, &args)
        };
        let both = ask(&[first, second])?;
        match both.split_once('\n') {
            Some((one, two)) if !two.contains('\n') => Ok((one.to_owned(), two.to_owned())),
            // A path with a newline in it makes the joint answer ambiguous.
            _ => Ok((ask(&[first])?, ask(&[second])?)),
        }
    }

    pub fn is_bare(&self, path: &Path) -> Result<bool, ToolError> {
        Ok(self.stdout(path, &["rev-parse", "--is-bare-repository"])? == "true")
    }

    /// All values for a git config key, or empty if unset.
    fn config_values(&self, repo: &Path, key: &str) -> Result<Vec<String>, ToolError> {
        let output = self.lookup(repo, &["config", "--null", "--get-all", key])?;
        if !output.success {
            return Ok(Vec::new());
        }
        let raw = output.stdout.strip_suffix('\0').unwrap_or(&output.stdout);
        Ok(raw
            .split('\0')
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    /// The first URL of the `origin` remote, which Git uses for fetching.
    /// Read from config rather than `git remote get-url`, which applies
    /// `insteadOf` rewriting and could hide which GitHub repository the remote names.
    pub fn origin_url(&self, repo: &Path) -> Result<Option<String>, ToolError> {
        Ok(self
            .config_values(repo, "remote.origin.url")?
            .into_iter()
            .next())
    }

    /// The default branch as recorded locally by `refs/remotes/origin/HEAD`.
    ///
    /// This is set by `git clone` but may be absent for repositories created
    /// another way, in which case `None` is returned.
    pub fn origin_head_branch(&self, repo: &Path) -> Result<Option<String>, ToolError> {
        let output = self.lookup(
            repo,
            &["symbolic-ref", "--quiet", "refs/remotes/origin/HEAD"],
        )?;
        if !output.success {
            return Ok(None);
        }
        Ok(output
            .stdout
            .trim()
            .strip_prefix("refs/remotes/origin/")
            .filter(|branch| !branch.is_empty())
            .map(ToOwned::to_owned))
    }
}

/// Files a commit, merge, cherry-pick or rebase writes in a linked worktree's
/// own git dir. Each is granted with its `.lock` sibling.
const WORKTREE_STATE_FILES: &[&str] = &[
    "index",
    "HEAD",
    "ORIG_HEAD",
    "logs/HEAD",
    "COMMIT_EDITMSG",
    "SQUASH_MSG",
    "AUTO_MERGE",
    "MERGE_HEAD",
    "MERGE_MSG",
    "MERGE_MODE",
    "MERGE_AUTOSTASH",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
];

/// State directories rebase and the sequencer create in a linked worktree's
/// own git dir. Git doesn't read config from them.
const WORKTREE_STATE_DIRS: &[&str] = &["rebase-merge", "rebase-apply", "sequencer"];

impl Git {
    /// The shared git directory (for a worktree, the main clone's `.git`).
    pub fn common_dir(&self, repo: &Path) -> Result<String, ToolError> {
        self.stdout(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
    }

    /// Narrow writable paths inside the repository's git metadata so a sandboxed
    /// agent can commit on `worktree`'s branch without writing `config`, `hooks/`,
    /// other branches' refs, or the worktree's `commondir`, `gitdir` and
    /// `config.worktree`.
    pub fn worktree_commit_writable_roots(
        &self,
        worktree: &Path,
    ) -> Result<Vec<String>, ToolError> {
        let (git_dir, common_dir) = self.two_paths(worktree, "--git-dir", "--git-common-dir")?;
        let common_path = Path::new(&common_dir);
        let mut roots = vec![common_path.join("objects").to_string_lossy().into_owned()];
        // In a linked worktree, grant only the files commit, merge and rebase
        // write inside `.git/worktrees/<name>`, never the directory itself:
        // `commondir` there decides which config (and so which drivers and
        // hooks) git loads, and `gitdir` and `config.worktree` matter too.
        // The main clone's `.git` root is never granted.
        if git_dir != common_dir {
            let git_path = Path::new(&git_dir);
            let logs = git_path.join("logs");
            std::fs::create_dir_all(&logs).map_err(|error| ToolError::Output {
                program: "git".to_owned(),
                detail: format!("could not prepare {}: {error}", logs.display()),
            })?;
            for file in WORKTREE_STATE_FILES {
                let target = git_path.join(file);
                let mut lock = target.as_os_str().to_os_string();
                lock.push(".lock");
                roots.push(target.to_string_lossy().into_owned());
                roots.push(PathBuf::from(lock).to_string_lossy().into_owned());
            }
            for dir in WORKTREE_STATE_DIRS {
                roots.push(git_path.join(dir).to_string_lossy().into_owned());
            }
        }
        if let Some(branch) = self.current_branch(worktree)?
            && Path::new(&branch)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            for subdir in ["refs/heads", "logs/refs/heads"] {
                let target = common_path.join(subdir).join(&branch);
                if let Some(parent) = target.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| ToolError::Output {
                        program: "git".to_owned(),
                        detail: format!("could not prepare {}: {error}", parent.display()),
                    })?;
                }
                let mut lock = target.as_os_str().to_os_string();
                lock.push(".lock");
                roots.push(target.to_string_lossy().into_owned());
                roots.push(PathBuf::from(lock).to_string_lossy().into_owned());
            }
        }
        Ok(roots)
    }

    /// Fetches one branch from `origin` so new work starts from current code.
    pub fn fetch_origin_branch(&self, repo: &Path, branch: &str) -> Result<(), ToolError> {
        self.fetch_origin_branches(repo, &[branch])
    }

    /// Fetches one or more branches from `origin` in a single network call,
    /// deduplicating branch names and skipping tag auto-following.
    pub fn fetch_origin_branches(&self, repo: &Path, branches: &[&str]) -> Result<(), ToolError> {
        let mut refspecs = Vec::with_capacity(branches.len());
        let mut seen = HashSet::with_capacity(branches.len());
        for &branch in branches {
            let branch = check_branch_arg(branch)?;
            if seen.insert(branch) {
                refspecs.push(format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"));
            }
        }
        if refspecs.is_empty() {
            return Ok(());
        }
        let _output = self
            .in_repo(repo)
            .args(["fetch", "--quiet", "--no-tags", "origin", "--"])
            .args(refspecs.iter().map(String::as_str))
            .timeout(Duration::from_secs(120))
            .run()?;
        Ok(())
    }

    /// Resolves a revision to a full commit id, or `None` if it doesn't exist.
    pub fn resolve_commit(&self, repo: &Path, rev: &str) -> Result<Option<String>, ToolError> {
        let rev = check_ref_arg(rev, "revision")?;
        let output = self.lookup(
            repo,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &format!("{rev}^{{commit}}"),
            ],
        )?;
        Ok(output
            .success
            .then(|| output.stdout.trim().to_owned())
            .filter(|sha| !sha.is_empty()))
    }

    /// Resolves `HEAD` to its full commit and tree ids in one call, or `(None, None)`
    /// when `HEAD` is unborn.
    pub fn resolve_head_and_tree(
        &self,
        repo: &Path,
    ) -> Result<(Option<String>, Option<String>), ToolError> {
        let output = self.lookup(
            repo,
            &["rev-parse", "--quiet", "HEAD^{commit}", "HEAD^{tree}"],
        )?;
        if !output.success {
            return Ok((None, None));
        }
        let mut lines = output
            .stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty());
        let head = lines.next().map(str::to_owned);
        let tree = lines.next().map(str::to_owned);
        Ok((head, tree))
    }

    pub fn branch_exists(&self, repo: &Path, branch: &str) -> Result<bool, ToolError> {
        let branch = check_branch_arg(branch)?;
        let output = self.lookup(
            repo,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                "--",
                &format!("refs/heads/{branch}"),
            ],
        )?;
        Ok(output.success)
    }

    /// Adds a worktree on a new branch. `--no-track` keeps the branch from
    /// adopting the base (for example `origin/main`) as its upstream.
    pub fn add_worktree_new_branch(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
        base: &str,
    ) -> Result<(), ToolError> {
        let branch = check_branch_arg(branch)?;
        let base = check_ref_arg(base, "base revision")?;
        let _output = self
            .in_repo(repo)
            .args([
                "worktree",
                "add",
                "--quiet",
                "--no-track",
                "-b",
                branch,
                "--",
            ])
            .arg(path.to_string_lossy())
            .arg(base)
            .timeout(Duration::from_secs(120))
            .run()?;
        Ok(())
    }

    /// Makes `upstream` (such as `origin/feature`) the branch's upstream, so
    /// `git pull` and `git push` in its worktree go where the pull request is.
    pub fn set_upstream(&self, repo: &Path, branch: &str, upstream: &str) -> Result<(), ToolError> {
        let branch = check_branch_arg(branch)?;
        let upstream = check_ref_arg(upstream, "upstream ref")?;
        let _output = self
            .in_repo(repo)
            .args([
                "branch",
                "--quiet",
                &format!("--set-upstream-to={upstream}"),
                "--",
                branch,
            ])
            .run()?;
        Ok(())
    }

    /// Update the checked-out branch from its configured upstream without merging.
    pub fn push(&self, worktree: &Path, branch: &str, set_upstream: bool) -> Result<(), ToolError> {
        let branch = check_branch_arg(branch)?;
        let refspec = format!("refs/heads/{branch}");
        let mut command = self.in_repo(worktree).args(["push", "--quiet"]);
        if set_upstream {
            command = command.arg("--set-upstream");
        }
        let _pushed = command
            .args(["origin", "--", &refspec])
            .timeout(Duration::from_secs(120))
            .run()?;
        Ok(())
    }

    fn upstream_tracking_ref(
        &self,
        worktree: &Path,
        branch: &str,
        remote: &str,
        merge: &str,
    ) -> Result<Option<String>, ToolError> {
        let full_branch_ref = format!("refs/heads/{branch}");
        let pattern = if branch.contains(['*', '?', '[']) {
            "refs/heads"
        } else {
            full_branch_ref.as_str()
        };
        let listing = self.stdout(
            worktree,
            &["for-each-ref", "--format=%(refname)%00%(upstream)", pattern],
        )?;
        for line in listing.lines() {
            if let Some((refname, upstream)) = line.split_once('\0')
                && refname == full_branch_ref
                && upstream.starts_with("refs/remotes/")
            {
                return Ok(Some(upstream.to_owned()));
            }
        }
        if let Some(remote_branch) = merge.strip_prefix("refs/heads/")
            && !self
                .config_values(worktree, &format!("remote.{remote}.url"))?
                .is_empty()
        {
            return Ok(Some(format!("refs/remotes/{remote}/{remote_branch}")));
        }
        Ok(None)
    }

    fn upstream_pull_target(&self, worktree: &Path) -> Result<Option<(String, String)>, ToolError> {
        let Some(branch) = self.current_branch(worktree)? else {
            return Ok(None);
        };
        let Some(remote) = self
            .config_values(worktree, &format!("branch.{branch}.remote"))?
            .pop()
        else {
            return Ok(None);
        };
        if remote == "." {
            return Ok(None);
        }
        let mut merges = self.config_values(worktree, &format!("branch.{branch}.merge"))?;
        if merges.len() != 1 {
            return Ok(None);
        }
        let Some(merge) = merges.pop() else {
            return Ok(None);
        };
        let refspec = match self.upstream_tracking_ref(worktree, &branch, &remote, &merge)? {
            Some(tracking_ref) => format!("+{merge}:{tracking_ref}"),
            None => merge,
        };
        Ok(Some((remote, refspec)))
    }

    pub fn pull_fast_forward(&self, worktree: &Path) -> Result<(), ToolError> {
        let mut command = self
            .in_repo(worktree)
            .args(["pull", "--ff-only", "--no-tags"]);
        if let Some((remote, refspec)) = self.upstream_pull_target(worktree)? {
            let remote = check_ref_arg(&remote, "remote")?;
            let refspec = check_ref_arg(&refspec, "refspec")?;
            command = command.args([remote, refspec]);
        }
        let _output = command.timeout(Duration::from_secs(120)).run()?;
        Ok(())
    }

    /// Adds a worktree for an existing branch.
    pub fn add_worktree_existing_branch(
        &self,
        repo: &Path,
        path: &Path,
        branch: &str,
    ) -> Result<(), ToolError> {
        let branch = check_branch_arg(branch)?;
        let _output = self
            .in_repo(repo)
            .args(["worktree", "add", "--quiet", "--"])
            .arg(path.to_string_lossy())
            .arg(branch)
            .timeout(Duration::from_secs(120))
            .run()?;
        Ok(())
    }

    /// Removes a worktree. When `force` is false, git refuses if it has changes.
    pub fn remove_worktree(&self, repo: &Path, path: &Path, force: bool) -> Result<(), ToolError> {
        let mut command = self.in_repo(repo).args(["worktree", "remove"]);
        if force {
            command = command.arg("--force");
        }
        let _output = command.arg("--").arg(path.to_string_lossy()).run()?;
        Ok(())
    }

    /// Finds the common ancestor commit of two revisions.
    pub fn merge_base(&self, repo: &Path, a: &str, b: &str) -> Result<String, ToolError> {
        let a = check_ref_arg(a, "revision")?;
        let b = check_ref_arg(b, "revision")?;
        Ok(self
            .stdout(repo, &["merge-base", "--end-of-options", a, b])?
            .trim()
            .to_owned())
    }

    /// Whether `ancestor` is an ancestor of (or the same commit as) `descendant`.
    pub fn is_ancestor(
        &self,
        repo: &Path,
        ancestor: &str,
        descendant: &str,
    ) -> Result<bool, ToolError> {
        let ancestor = check_ref_arg(ancestor, "revision")?;
        let descendant = check_ref_arg(descendant, "revision")?;
        let output = self.lookup(
            repo,
            &[
                "merge-base",
                "--is-ancestor",
                "--end-of-options",
                ancestor,
                descendant,
            ],
        )?;
        Ok(output.success)
    }

    /// Forgets worktrees whose directories no longer exist.
    pub fn prune_worktrees(&self, repo: &Path) -> Result<(), ToolError> {
        let _output = self.in_repo(repo).args(["worktree", "prune"]).run()?;
        Ok(())
    }

    /// Every worktree git knows about for `repo`, the main checkout first.
    pub fn worktrees(&self, repo: &Path) -> Result<Vec<GitWorktree>, ToolError> {
        let listing = self.stdout(repo, &["worktree", "list", "--porcelain", "-z"])?;
        Ok(parse_worktree_list(&listing))
    }

    /// Paths of every worktree git knows about for `repo`.
    pub fn worktree_paths(&self, repo: &Path) -> Result<Vec<PathBuf>, ToolError> {
        Ok(self
            .worktrees(repo)?
            .into_iter()
            .map(|tree| tree.path)
            .collect())
    }

    /// Number of changed paths, counting untracked files.
    pub fn changed_paths(&self, worktree: &Path) -> Result<u32, ToolError> {
        let status = self.stdout(
            worktree,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ],
        )?;
        Ok(
            u32::try_from(status.lines().filter(|line| !line.is_empty()).count())
                .unwrap_or(u32::MAX),
        )
    }

    /// Categorized uncommitted paths in a worktree (staged, unstaged, untracked, conflicted).
    pub fn worktree_status(&self, worktree: &Path) -> Result<WorktreeStatus, ToolError> {
        let output = self
            .command(worktree)
            .args([
                "--no-optional-locks",
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--ignore-submodules=none",
            ])
            .run()?;
        Ok(parse_worktree_status(&output.stdout))
    }

    /// These index flags can hide edits from `git status`, so a clean status
    /// cannot establish that removing the worktree preserves its files.
    pub fn has_hidden_index_entries(&self, worktree: &Path) -> Result<bool, ToolError> {
        let files = self.stdout(worktree, &["ls-files", "-v", "-z"])?;
        Ok(files.split('\0').any(|file| {
            file.starts_with("S ") || file.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        }))
    }

    /// Checks both hidden index flags (`assume-unchanged` / `skip-worktree`)
    /// and submodule gitlinks (`160000`) in a single `git ls-files` pass.
    pub fn worktree_index_flags(&self, worktree: &Path) -> Result<WorktreeIndexFlags, ToolError> {
        let files = self.stdout(worktree, &["ls-files", "-v", "--stage", "-z"])?;
        let mut flags = WorktreeIndexFlags {
            has_hidden_entries: false,
            has_submodules: false,
        };
        for entry in files.split('\0') {
            if entry.is_empty() {
                continue;
            }
            if !flags.has_hidden_entries
                && (entry.starts_with("S ")
                    || entry.as_bytes().first().is_some_and(u8::is_ascii_lowercase))
            {
                flags.has_hidden_entries = true;
            }
            if !flags.has_submodules
                && entry
                    .get(2..)
                    .is_some_and(|rest| rest.starts_with("160000 "))
            {
                flags.has_submodules = true;
            }
            if flags.has_hidden_entries && flags.has_submodules {
                break;
            }
        }
        Ok(flags)
    }

    /// Submodule repositories can contain commits the worktree's branch won't preserve.
    pub fn has_submodules(&self, worktree: &Path) -> Result<bool, ToolError> {
        let modules = self.stdout(
            worktree,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "modules",
            ],
        )?;
        if Path::new(&modules).exists() {
            return Ok(true);
        }
        let files = self.stdout(worktree, &["ls-files", "--stage", "-z"])?;
        Ok(files.split('\0').any(|file| file.starts_with("160000 ")))
    }

    /// The worktree's own git directory.
    pub fn git_dir(&self, worktree: &Path) -> Result<PathBuf, ToolError> {
        self.stdout(worktree, &["rev-parse", "--absolute-git-dir"])
            .map(PathBuf::from)
    }

    /// Whether the given git directory has an unfinished merge, rebase,
    /// cherry-pick, revert, sequencer, or bisect operation.
    #[must_use]
    pub fn git_dir_has_operation_in_progress(git_dir: &Path) -> bool {
        [
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "rebase-merge",
            "rebase-apply",
            "sequencer",
            "BISECT_LOG",
        ]
        .iter()
        .any(|name| git_dir.join(name).exists())
    }

    /// A clean index can still have unfinished work, including an autostash
    /// stored only in this worktree's private git directory.
    pub fn has_operation_in_progress(&self, worktree: &Path) -> Result<bool, ToolError> {
        let git_dir = self.git_dir(worktree)?;
        Ok(Self::git_dir_has_operation_in_progress(&git_dir))
    }

    /// Whether `repo` knows any remote branch, so commits can be compared
    /// with what was pushed.
    pub fn has_remote_refs(&self, repo: &Path) -> Result<bool, ToolError> {
        Ok(!self
            .stdout(
                repo,
                &[
                    "for-each-ref",
                    "--count=1",
                    "--format=%(refname)",
                    "refs/remotes",
                ],
            )?
            .trim()
            .is_empty())
    }

    /// `git rev-list --count` with the given arguments.
    pub fn count_commits(&self, repo: &Path, args: &[&str]) -> Result<u32, ToolError> {
        let mut full = vec!["rev-list", "--count"];
        full.extend_from_slice(args);
        let count = self.stdout(repo, &full)?;
        count.parse().map_err(|_parse| ToolError::Output {
            program: "git rev-list".to_owned(),
            detail: format!("expected a number, got {count:?}"),
        })
    }

    /// Whether tracked files in `repo` differ from HEAD, staged or not.
    /// Untracked files don't count.
    pub fn has_tracked_changes(&self, repo: &Path) -> Result<bool, ToolError> {
        Ok(!self
            .stdout(
                repo,
                &[
                    "--no-optional-locks",
                    "status",
                    "--porcelain",
                    "--untracked-files=no",
                    "--ignore-submodules=none",
                ],
            )?
            .trim()
            .is_empty())
    }

    /// Untracked files in `repo` that aren't ignored.
    pub fn untracked_paths(&self, repo: &Path) -> Result<HashSet<String>, ToolError> {
        let files = self.stdout(repo, &["ls-files", "--others", "--exclude-standard", "-z"])?;
        Ok(files
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    /// The files `branch` changed since it left `into`: what merging it
    /// would write.
    pub fn changed_paths_between(
        &self,
        repo: &Path,
        into: &str,
        branch: &str,
    ) -> Result<Vec<String>, ToolError> {
        let into = check_ref_arg(into, "revision")?;
        let branch = check_ref_arg(branch, "revision")?;
        let range = format!("{into}...{branch}");
        let files = self.stdout(
            repo,
            &[
                "diff",
                "--name-only",
                "--no-renames",
                "-z",
                "--end-of-options",
                &range,
                "--",
            ],
        )?;
        Ok(files
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(ToOwned::to_owned)
            .collect())
    }

    /// The files merging `branch` into `into` would conflict in, worked out
    /// without touching any checkout. Empty when it merges cleanly.
    pub fn merge_conflicts(
        &self,
        repo: &Path,
        into: &str,
        branch: &str,
    ) -> Result<Vec<String>, ToolError> {
        let into = check_ref_arg(into, "revision")?;
        let branch = check_ref_arg(branch, "revision")?;
        let invocation = self.in_repo(repo).args([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
            into,
            branch,
        ]);
        let output = invocation.output()?;
        match output.code {
            Some(0) => Ok(Vec::new()),
            // The written tree, then each conflicted file.
            Some(1) => Ok(output
                .stdout
                .split('\0')
                .skip(1)
                .filter(|path| !path.is_empty())
                .map(ToOwned::to_owned)
                .collect()),
            code => Err(ToolError::Failed {
                command: invocation.display(),
                code,
                stderr: output.stderr.trim().to_owned(),
            }),
        }
    }

    /// Merges `branch` into the branch checked out in `repo`: a fast-forward
    /// when it can be, otherwise a merge commit. A merge that stops partway
    /// is aborted, so the checkout is left as it was.
    pub fn merge_branch(&self, repo: &Path, branch: &str) -> Result<(), ToolError> {
        let branch = check_ref_arg(branch, "branch")?;
        let merged = self
            .in_repo(repo)
            .args(["merge", "--ff", "--no-edit", "--quiet", branch])
            .run();
        if merged.is_err()
            && self
                .git_dir(repo)
                .is_ok_and(|dir| dir.join("MERGE_HEAD").exists())
        {
            let _aborted = self.in_repo(repo).args(["merge", "--abort"]).run();
        }
        merged.map(|_output| ())
    }

    /// The branch checked out in `worktree`, or `None` when HEAD is detached.
    pub fn current_branch(&self, worktree: &Path) -> Result<Option<String>, ToolError> {
        let output = self.lookup(worktree, &["symbolic-ref", "--quiet", "HEAD"])?;
        Ok(output
            .success
            .then_some(output.stdout.trim())
            .and_then(|branch| branch.strip_prefix("refs/heads/"))
            .map(ToOwned::to_owned))
    }
}

/// Rejects revision or ref arguments that could be parsed as git options or
/// contain control characters.
pub fn check_ref_arg<'a>(arg: &'a str, what: &str) -> Result<&'a str, ToolError> {
    if arg.is_empty() || arg.starts_with('-') || arg.bytes().any(|byte| byte < 0x20 || byte == 0x7f)
    {
        return Err(ToolError::Output {
            program: "git".to_owned(),
            detail: format!("invalid {what}: {arg:?}"),
        });
    }
    Ok(arg)
}

/// Rejects branch names that could inject git options, refspecs, or invalid ref syntax.
pub fn check_branch_arg(branch: &str) -> Result<&str, ToolError> {
    let branch = check_ref_arg(branch, "branch")?;
    if branch.contains("..")
        || branch.contains("@{")
        || branch
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, ':' | '?' | '*' | '[' | '\\' | '~' | '^'))
    {
        return Err(ToolError::Output {
            program: "git".to_owned(),
            detail: format!("invalid branch: {branch:?}"),
        });
    }
    Ok(branch)
}

/// Absolute paths for a worktree resolved in a single `git rev-parse` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreePaths {
    pub toplevel: PathBuf,
    pub common_dir: String,
    pub git_dir: PathBuf,
    pub modules_dir: PathBuf,
}

/// Index flags that can hide edits or unpreserved submodule commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorktreeIndexFlags {
    pub has_hidden_entries: bool,
    pub has_submodules: bool,
}

/// Categorized uncommitted file paths in a Git worktree.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WorktreeStatus {
    pub staged: Vec<String>,
    pub unstaged: Vec<String>,
    pub untracked: Vec<String>,
    pub conflicted: Vec<String>,
}

impl WorktreeStatus {
    pub fn is_dirty(&self) -> bool {
        !self.staged.is_empty()
            || !self.unstaged.is_empty()
            || !self.untracked.is_empty()
            || !self.conflicted.is_empty()
    }
}

/// Parses `git status --porcelain=v1 -z` output into sorted path lists.
pub(crate) fn parse_worktree_status(raw: &str) -> WorktreeStatus {
    let mut status = WorktreeStatus::default();
    let mut entries = raw.split('\0');
    while let Some(entry) = entries.next() {
        if entry.len() < 4 {
            continue;
        }
        let Some(code) = entry.get(..2) else {
            continue;
        };
        let Some(path) = entry.get(3..) else {
            continue;
        };
        let mut chars = code.chars();
        let index = chars.next().unwrap_or(' ');
        let worktree = chars.next().unwrap_or(' ');
        // Renames and copies emit the original path as a second NUL-terminated entry.
        if matches!(index, 'R' | 'C') {
            let _origin = entries.next();
        }
        if matches!(code, "DD" | "AU" | "UD" | "UA" | "DU" | "AA" | "UU") {
            status.conflicted.push(path.to_owned());
        } else if code == "??" {
            status.untracked.push(path.to_owned());
        } else if code != "!!" {
            if index != ' ' {
                status.staged.push(path.to_owned());
            }
            if worktree != ' ' {
                status.unstaged.push(path.to_owned());
            }
        }
    }
    status.staged.sort();
    status.unstaged.sort();
    status.untracked.sort();
    status.conflicted.sort();
    status
}

/// One entry of `git worktree list --porcelain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitWorktree {
    pub path: PathBuf,
    /// The checked-out branch, `None` when detached (or bare).
    pub branch: Option<String>,
    /// Git's record remains but the folder is gone (`git worktree prune` removes it).
    pub prunable: bool,
    /// The reason Git keeps this worktree from being moved, removed, or pruned.
    pub locked: Option<String>,
    /// The repository's own checkout, listed first.
    pub main: bool,
}

fn parse_worktree_list(listing: &str) -> Vec<GitWorktree> {
    let mut worktrees: Vec<GitWorktree> = Vec::new();
    for line in listing.split('\0') {
        if let Some(path) = line.strip_prefix("worktree ") {
            worktrees.push(GitWorktree {
                path: PathBuf::from(path),
                branch: None,
                prunable: false,
                locked: None,
                main: worktrees.is_empty(),
            });
        } else if let Some(current) = worktrees.last_mut() {
            if let Some(branch) = line.strip_prefix("branch ") {
                current.branch = Some(
                    branch
                        .strip_prefix("refs/heads/")
                        .unwrap_or(branch)
                        .to_owned(),
                );
            } else if line == "prunable" || line.starts_with("prunable ") {
                current.prunable = true;
            } else if line == "locked" || line.starts_with("locked ") {
                current.locked = Some(line.strip_prefix("locked ").unwrap_or("").to_owned());
            }
        }
    }
    worktrees
}

/// Parses a GitHub remote URL into its owner and repository name.
///
/// Accepts HTTPS (`https://github.com/o/r.git`), SCP-style SSH
/// (`git@github.com:o/r.git`), and `ssh://` URLs.
pub fn parse_github_remote(url: &str) -> Option<RepoRef> {
    let url = url.trim();
    let path = if let Some(rest) = url.strip_prefix("git@github.com:") {
        rest
    } else {
        let without_scheme = ["https://", "http://", "ssh://", "git://"]
            .iter()
            .find_map(|scheme| url.strip_prefix(scheme))?;
        let (authority, path) = without_scheme.split_once('/')?;
        let host = authority.rsplit('@').next()?;
        let host = host.split(':').next()?;
        if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("www.github.com")
        {
            return None;
        }
        path
    };
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, name) = path.split_once('/')?;
    RepoRef::new(owner, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_git(path_env: &str) -> Git {
        Git::new(Path::new("git"), path_env).with_isolated_config()
    }

    #[test]
    fn combined_path_lookups_match_the_single_ones() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        // A newline is legal in a path and is also what separates git's answers.
        for name in ["plain", "with space", "line\nbreak"] {
            let clone = dir.path().join(name);
            let worktree = dir.path().join(format!("{name} worktree"));
            let _init = git
                .base()
                .args(["init", "-q", "-b", "main"])
                .arg(clone.to_string_lossy())
                .run()?;
            let _commit = git
                .in_repo(&clone)
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
                .args(["commit", "-q", "--allow-empty", "-m", "init"])
                .run()?;
            let _worktree = git
                .in_repo(&clone)
                .args(["worktree", "add", "-q", "-b", "other"])
                .arg(worktree.to_string_lossy())
                .run()?;
            for path in [&clone, &worktree] {
                assert_eq!(
                    git.toplevel_and_common_dir(path)?,
                    (git.toplevel(path)?, git.common_dir(path)?),
                );
                let inspected = git.worktree_inspection_paths(path)?;
                assert_eq!(inspected.toplevel, git.toplevel(path)?);
                assert_eq!(inspected.common_dir, git.common_dir(path)?);
                assert_eq!(inspected.git_dir, git.git_dir(path)?);
                assert_eq!(
                    inspected.modules_dir,
                    PathBuf::from(git.stdout(
                        path,
                        &[
                            "rev-parse",
                            "--path-format=absolute",
                            "--git-path",
                            "modules",
                        ],
                    )?),
                );
            }
            assert!(!git.is_linked_worktree(&clone)?);
            assert!(git.is_linked_worktree(&worktree)?);
        }
        assert!(git.toplevel_and_common_dir(dir.path()).is_err());
        assert!(git.worktree_inspection_paths(dir.path()).is_err());
        Ok(())
    }

    #[test]
    fn worktree_index_flags_detect_hidden_entries_and_submodules()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);

        let repo = dir.path().join("repo");
        let _init = git
            .base()
            .args(["init", "-q", "-b", "main"])
            .arg(repo.to_string_lossy())
            .run()?;
        assert_eq!(
            git.worktree_index_flags(&repo)?,
            WorktreeIndexFlags {
                has_hidden_entries: false,
                has_submodules: false,
            }
        );

        std::fs::write(repo.join("a.txt"), "hello\n")?;
        std::fs::write(repo.join("b.txt"), "world\n")?;
        let _add = git.in_repo(&repo).args(["add", "a.txt", "b.txt"]).run()?;
        let _commit = git
            .in_repo(&repo)
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["commit", "-q", "-m", "init"])
            .run()?;
        assert_eq!(
            git.worktree_index_flags(&repo)?,
            WorktreeIndexFlags {
                has_hidden_entries: false,
                has_submodules: false,
            }
        );

        let _assume = git
            .in_repo(&repo)
            .args(["update-index", "--assume-unchanged", "a.txt"])
            .run()?;
        assert_eq!(
            git.worktree_index_flags(&repo)?,
            WorktreeIndexFlags {
                has_hidden_entries: true,
                has_submodules: false,
            }
        );
        let _clear = git
            .in_repo(&repo)
            .args(["update-index", "--no-assume-unchanged", "a.txt"])
            .run()?;

        let _skip = git
            .in_repo(&repo)
            .args(["update-index", "--skip-worktree", "b.txt"])
            .run()?;
        assert_eq!(
            git.worktree_index_flags(&repo)?,
            WorktreeIndexFlags {
                has_hidden_entries: true,
                has_submodules: false,
            }
        );

        // Add a gitlink (mode 160000) directly to the index to verify submodule detection
        // alongside skip-worktree without requiring network or file-protocol submodule clone.
        let head = git.stdout(&repo, &["rev-parse", "HEAD"])?;
        let _gitlink = git
            .in_repo(&repo)
            .args([
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("160000,{head},deps/sub"),
            ])
            .run()?;
        assert_eq!(
            git.worktree_index_flags(&repo)?,
            WorktreeIndexFlags {
                has_hidden_entries: true,
                has_submodules: true,
            }
        );

        let _unskip = git
            .in_repo(&repo)
            .args(["update-index", "--no-skip-worktree", "b.txt"])
            .run()?;
        assert_eq!(
            git.worktree_index_flags(&repo)?,
            WorktreeIndexFlags {
                has_hidden_entries: false,
                has_submodules: true,
            }
        );
        Ok(())
    }

    #[test]
    fn optional_lookups_distinguish_missing_metadata_from_git_failures()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        let repo = dir.path();
        let _init = git.in_repo(repo).args(["init", "-q", "-b", "main"]).run()?;
        assert_eq!(git.origin_url(repo)?, None);
        assert_eq!(git.origin_head_branch(repo)?, None);
        assert_eq!(git.current_branch(repo)?.as_deref(), Some("main"));
        assert_eq!(git.resolve_commit(repo, "missing")?, None);
        assert!(!git.branch_exists(repo, "missing")?);

        std::fs::write(repo.join(".git/HEAD"), "broken\n")?;
        let head_error = git.current_branch(repo).err();
        let origin_head_error = git.origin_head_branch(repo).err();
        std::fs::write(repo.join(".git/HEAD"), format!("{}\n", "1".repeat(40)))?;
        assert_eq!(git.current_branch(repo)?, None);

        std::fs::write(
            repo.join(".git/refs/heads/broken"),
            format!("{}\n", "1".repeat(40)),
        )?;
        let branch_error = git.branch_exists(repo, "broken").err();
        std::fs::write(repo.join(".git/refs/heads/broken"), "broken\n")?;
        let commit_error = git.resolve_commit(repo, "broken").err();
        let diagnostics = [
            (head_error, "not a git repository"),
            (origin_head_error, "not a git repository"),
            (branch_error, "bad ref"),
            (commit_error, "ignoring broken ref"),
        ];
        for (error, expected) in diagnostics {
            let error = error.unwrap();
            assert!(error.to_string().contains(expected), "{error}");
        }
        Ok(())
    }

    #[test]
    fn git_calls_ignore_repo_hooks_and_fsmonitor() -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::write_executable;

        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo)?;
        let _init = git
            .in_repo(&repo)
            .args(["init", "-q", "-b", "main"])
            .run()?;
        let _email = git
            .in_repo(&repo)
            .args(["config", "user.email", "test@example.com"])
            .run()?;
        let _name = git
            .in_repo(&repo)
            .args(["config", "user.name", "Test"])
            .run()?;
        std::fs::write(repo.join("a.txt"), "hello\n")?;
        let _add = git.in_repo(&repo).args(["add", "a.txt"]).run()?;
        let _commit = git
            .in_repo(&repo)
            .args(["commit", "-q", "-m", "init"])
            .run()?;

        let fsmonitor_marker = dir.path().join("fsmonitor-ran");
        let hook_marker = dir.path().join("hook-ran");
        let _fsmonitor = git
            .in_repo(&repo)
            .args([
                "config",
                "core.fsmonitor",
                &format!("touch '{}'", fsmonitor_marker.display()),
            ])
            .run()?;
        let hook_path = repo.join(".git/hooks/post-checkout");
        write_executable(
            &hook_path,
            format!("#!/bin/sh\ntouch '{}'\n", hook_marker.display()),
        )?;

        let _changed = git.changed_paths(&repo)?;
        let wt = dir.path().join("wt");
        git.add_worktree_new_branch(&repo, &wt, "mergetray/test", "HEAD")?;

        assert!(
            !fsmonitor_marker.exists(),
            "core.fsmonitor ran during MergeTray git call"
        );
        assert!(
            !hook_marker.exists(),
            "post-checkout hook ran during MergeTray git call"
        );
        Ok(())
    }

    #[test]
    fn worktree_commit_writable_roots_narrows_git_dir_and_handles_packed_refs()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo)?;
        let _init = git
            .in_repo(&repo)
            .args(["init", "-q", "-b", "main"])
            .run()?;
        let _email = git
            .in_repo(&repo)
            .args(["config", "user.email", "test@example.com"])
            .run()?;
        let _name = git
            .in_repo(&repo)
            .args(["config", "user.name", "Test"])
            .run()?;
        std::fs::write(repo.join("a.txt"), "hello\n")?;
        let _add = git.in_repo(&repo).args(["add", "a.txt"]).run()?;
        let _commit = git
            .in_repo(&repo)
            .args(["commit", "-q", "-m", "init"])
            .run()?;
        let _other = git
            .in_repo(&repo)
            .args(["branch", "mergetray/other"])
            .run()?;

        let wt = dir.path().join("wt");
        git.add_worktree_new_branch(&repo, &wt, "mergetray/mine", "HEAD")?;
        let _packed = git.in_repo(&repo).args(["pack-refs", "--all"]).run()?;
        let common = repo.join(".git").canonicalize()?;
        assert!(!common.join("refs/heads/mergetray").exists());

        let roots: Vec<PathBuf> = git
            .worktree_commit_writable_roots(&wt)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert!(!roots.contains(&common));
        assert!(!roots.contains(&common.join("config")));
        assert!(!roots.contains(&common.join("hooks")));
        assert!(!roots.contains(&common.join("refs/heads/mergetray/other")));
        assert!(roots.contains(&common.join("objects")));
        // The per-worktree git dir is not granted whole: `commondir` decides which
        // config git loads, and `gitdir`/`config.worktree` must stay read-only too.
        let wt_git = common.join("worktrees/wt");
        assert!(!roots.contains(&wt_git));
        for protected in ["commondir", "gitdir", "config.worktree"] {
            let path = wt_git.join(protected);
            assert!(
                !roots.iter().any(|root| path.starts_with(root)),
                "{protected} is writable through {roots:?}"
            );
        }
        for file in ["index", "index.lock", "HEAD", "HEAD.lock", "COMMIT_EDITMSG"] {
            assert!(roots.contains(&wt_git.join(file)), "missing {file}");
        }
        assert!(roots.contains(&wt_git.join("logs/HEAD")));
        assert!(wt_git.join("logs").is_dir());
        assert!(roots.contains(&common.join("refs/heads/mergetray/mine")));
        assert!(roots.contains(&common.join("refs/heads/mergetray/mine.lock")));
        assert!(roots.contains(&common.join("logs/refs/heads/mergetray/mine")));
        assert!(roots.contains(&common.join("logs/refs/heads/mergetray/mine.lock")));
        assert!(common.join("refs/heads/mergetray").is_dir());

        // Detached HEAD omits branch ref/log roots.
        let _detach = git
            .in_repo(&wt)
            .args(["checkout", "-q", "--detach", "HEAD"])
            .run()?;
        let detached_roots: Vec<PathBuf> = git
            .worktree_commit_writable_roots(&wt)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert!(detached_roots.contains(&common.join("objects")));
        assert!(detached_roots.contains(&wt_git.join("index")));
        assert!(
            !detached_roots
                .iter()
                .any(|root| root.starts_with(common.join("refs"))
                    || root.starts_with(common.join("logs"))),
            "detached HEAD granted branch refs: {detached_roots:?}"
        );

        // Main checkout never exposes the main `.git` root itself.
        let main_roots: Vec<PathBuf> = git
            .worktree_commit_writable_roots(&repo)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert!(!main_roots.contains(&common));
        assert!(main_roots.contains(&common.join("objects")));
        assert!(main_roots.contains(&common.join("refs/heads/main")));
        Ok(())
    }

    fn init_origin_and_clone(
        dir: &Path,
        git: &Git,
    ) -> Result<(PathBuf, PathBuf, PathBuf), Box<dyn std::error::Error>> {
        let origin = dir.join("origin.git");
        let seed = dir.join("seed");
        let clone = dir.join("clone");
        let _bare = git
            .base()
            .args(["init", "--bare", "-q", "-b", "main"])
            .arg(origin.to_string_lossy())
            .run()?;
        let _seed_clone = git
            .base()
            .args(["clone", "-q"])
            .arg(origin.to_string_lossy())
            .arg(seed.to_string_lossy())
            .run()?;
        for (key, value) in [("user.email", "test@example.com"), ("user.name", "Test")] {
            let _cfg = git.in_repo(&seed).args(["config", key, value]).run()?;
        }
        std::fs::write(seed.join("a.txt"), "v1\n")?;
        let _add = git.in_repo(&seed).args(["add", "a.txt"]).run()?;
        let _commit = git
            .in_repo(&seed)
            .args(["commit", "-q", "-m", "init"])
            .run()?;
        let _push = git
            .in_repo(&seed)
            .args(["push", "-q", "origin", "main"])
            .run()?;
        let _clone = git
            .base()
            .args(["clone", "-q"])
            .arg(origin.to_string_lossy())
            .arg(clone.to_string_lossy())
            .run()?;
        for (key, value) in [("user.email", "test@example.com"), ("user.name", "Test")] {
            let _cfg = git.in_repo(&clone).args(["config", key, value]).run()?;
        }
        Ok((origin, seed, clone))
    }

    fn commit_file(
        git: &Git,
        repo: &Path,
        file: &str,
        content: &str,
        message: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        std::fs::write(repo.join(file), content)?;
        let _add = git.in_repo(repo).args(["add", file]).run()?;
        let _commit = git
            .in_repo(repo)
            .args(["commit", "-q", "-m", message])
            .run()?;
        Ok(git.resolve_commit(repo, "HEAD")?.unwrap())
    }

    #[test]
    fn pull_fast_forward_scopes_fetch_to_upstream_without_tags()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        let (origin, seed, clone) = init_origin_and_clone(dir.path(), &git)?;

        // Track origin/main from a differently named local branch (`experiment`).
        let _switch = git
            .in_repo(&clone)
            .args(["switch", "-q", "-c", "experiment", "--track", "origin/main"])
            .run()?;

        let _co_u = git
            .in_repo(&seed)
            .args(["checkout", "-q", "-b", "unrelated"])
            .run()?;
        let _u_tip = commit_file(&git, &seed, "u.txt", "u\n", "unrelated")?;
        let _push_u = git
            .in_repo(&seed)
            .args(["push", "-q", "origin", "unrelated"])
            .run()?;

        let _co_m = git.in_repo(&seed).args(["checkout", "-q", "main"]).run()?;
        let main_v2 = commit_file(&git, &seed, "a.txt", "v2\n", "main v2")?;
        let _tag = git
            .in_repo(&seed)
            .args(["tag", "-a", "v1.0", "-m", "release"])
            .run()?;
        let _push_m = git
            .in_repo(&seed)
            .args(["push", "-q", "origin", "main", "v1.0"])
            .run()?;

        git.pull_fast_forward(&clone)?;
        assert_eq!(git.resolve_commit(&clone, "HEAD")?, Some(main_v2.clone()));
        assert_eq!(
            git.resolve_commit(&clone, "refs/remotes/origin/main")?,
            Some(main_v2)
        );
        assert_eq!(
            git.resolve_commit(&clone, "refs/remotes/origin/unrelated")?,
            None
        );
        assert_eq!(git.resolve_commit(&clone, "refs/tags/v1.0")?, None);

        // Single-branch clone worktree on a separately fetched branch still updates its tracking ref.
        let single_clone = dir.path().join("single-clone");
        let _sc = git
            .base()
            .args(["clone", "--single-branch", "-q"])
            .arg(origin.to_string_lossy())
            .arg(single_clone.to_string_lossy())
            .run()?;
        let _co_feat = git
            .in_repo(&seed)
            .args(["checkout", "-q", "-b", "feat"])
            .run()?;
        let _f1 = commit_file(&git, &seed, "f.txt", "f1\n", "feat 1")?;
        let _push_f1 = git
            .in_repo(&seed)
            .args(["push", "-q", "origin", "feat"])
            .run()?;
        git.fetch_origin_branch(&single_clone, "feat")?;
        let wt = dir.path().join("single-wt");
        git.add_worktree_new_branch(&single_clone, &wt, "feat", "refs/remotes/origin/feat")?;
        let _remote_cfg = git
            .in_repo(&wt)
            .args(["config", "branch.feat.remote", "origin"])
            .run()?;
        let _merge_cfg = git
            .in_repo(&wt)
            .args(["config", "branch.feat.merge", "refs/heads/feat"])
            .run()?;
        let feat_v2 = commit_file(&git, &seed, "f.txt", "f2\n", "feat 2")?;
        let _push_f2 = git
            .in_repo(&seed)
            .args(["push", "-q", "origin", "feat"])
            .run()?;
        git.pull_fast_forward(&wt)?;
        assert_eq!(git.resolve_commit(&wt, "HEAD")?, Some(feat_v2.clone()));
        assert_eq!(
            git.resolve_commit(&wt, "refs/remotes/origin/feat")?,
            Some(feat_v2)
        );
        assert_eq!(
            git.resolve_commit(&wt, "refs/remotes/origin/unrelated")?,
            None
        );
        Ok(())
    }

    #[test]
    fn git_ref_arguments_reject_option_injection() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        let bare = dir.path().join("origin.git");
        std::fs::create_dir_all(&bare)?;
        let _bare_init = git.in_repo(&bare).args(["init", "--bare", "-q"]).run()?;

        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo)?;
        let _init = git
            .in_repo(&repo)
            .args(["init", "-q", "-b", "main"])
            .run()?;
        let _email = git
            .in_repo(&repo)
            .args(["config", "user.email", "test@example.com"])
            .run()?;
        let _name = git
            .in_repo(&repo)
            .args(["config", "user.name", "Test"])
            .run()?;
        std::fs::write(repo.join("a.txt"), "hello\n")?;
        let _add = git.in_repo(&repo).args(["add", "a.txt"]).run()?;
        let _commit = git
            .in_repo(&repo)
            .args(["commit", "-q", "-m", "init"])
            .run()?;
        let _remote = git
            .in_repo(&repo)
            .args(["remote", "add", "origin", &bare.to_string_lossy()])
            .run()?;
        git.push(&repo, "main", true)?;

        // Option-shaped refs must be rejected instead of interpreted as git flags.
        let marker = dir.path().join("injected-ran");
        let exec_flag = format!("--receive-pack=touch '{}'", marker.display());
        assert!(git.push(&repo, &exec_flag, false).is_err());
        assert!(
            !marker.exists(),
            "git push executed injected --receive-pack flag"
        );
        assert!(git.push(&repo, "--delete", false).is_err());
        assert!(git.fetch_origin_branch(&repo, "--all").is_err());
        assert!(
            git.fetch_origin_branch(&repo, "main:refs/heads/pwn")
                .is_err()
        );
        assert!(git.resolve_commit(&repo, "--git-dir").is_err());
        assert!(git.branch_exists(&repo, "--all").is_err());

        let wt = dir.path().join("wt-injected");
        assert!(
            git.add_worktree_new_branch(&repo, &wt, "--force", "HEAD")
                .is_err()
        );
        assert!(
            git.add_worktree_new_branch(&repo, &wt, "safe-branch", "--detach")
                .is_err()
        );
        assert!(
            git.add_worktree_existing_branch(&repo, &wt, "--detach")
                .is_err()
        );
        assert!(!wt.exists(), "injected worktree flag created a worktree");

        assert!(git.set_upstream(&repo, "--delete", "origin/main").is_err());
        assert!(git.set_upstream(&repo, "main", "--all").is_err());
        assert!(git.merge_base(&repo, "--all", "HEAD").is_err());
        assert!(git.merge_base(&repo, "HEAD", "--all").is_err());

        // Legitimate branches and revisions continue to work.
        assert!(git.branch_exists(&repo, "main")?);
        assert!(git.resolve_commit(&repo, "HEAD")?.is_some());
        git.fetch_origin_branch(&repo, "main")?;
        git.set_upstream(&repo, "main", "origin/main")?;
        let wt_ok = dir.path().join("wt-ok");
        git.add_worktree_new_branch(&repo, &wt_ok, "mergetray/safe", "HEAD")?;
        git.remove_worktree(&repo, &wt_ok, false)?;
        git.add_worktree_existing_branch(&repo, &wt_ok, "mergetray/safe")?;
        git.remove_worktree(&repo, &wt_ok, false)?;
        Ok(())
    }

    #[test]
    fn remove_worktree_requires_force_when_dirty() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path_env = std::env::var("PATH")?;
        let git = test_git(&path_env);
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo)?;
        let _init = git
            .in_repo(&repo)
            .args(["init", "-q", "-b", "main"])
            .run()?;
        let _name = git
            .in_repo(&repo)
            .args(["config", "user.name", "Test"])
            .run()?;
        let _email = git
            .in_repo(&repo)
            .args(["config", "user.email", "test@example.com"])
            .run()?;
        std::fs::write(repo.join("README.md"), "hi\n")?;
        let _add = git.in_repo(&repo).args(["add", "README.md"]).run()?;
        let _commit = git
            .in_repo(&repo)
            .args(["commit", "-q", "-m", "initial"])
            .run()?;

        let wt = dir.path().join("wt-dirty");
        git.add_worktree_new_branch(&repo, &wt, "mergetray/dirty", "HEAD")?;
        std::fs::write(wt.join("untracked.txt"), "discard me")?;

        assert!(git.remove_worktree(&repo, &wt, false).is_err());
        assert!(wt.join("untracked.txt").exists());

        git.remove_worktree(&repo, &wt, true)?;
        assert!(!wt.exists());
        assert!(git.branch_exists(&repo, "mergetray/dirty")?);
        Ok(())
    }

    #[test]
    fn isolated_git_config_ignores_global_signing_hooks_and_use_config_only()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::test_support::write_executable;

        let dir = tempfile::tempdir()?;
        let hostile_home = dir.path().join("home");
        let global_hooks = dir.path().join("global-hooks");
        std::fs::create_dir_all(&hostile_home)?;
        std::fs::create_dir_all(&global_hooks)?;

        let pre_commit = global_hooks.join("pre-commit");
        write_executable(
            &pre_commit,
            "#!/bin/sh\necho 'hostile global hook ran' >&2\nexit 1\n",
        )?;

        std::fs::write(
            hostile_home.join(".gitconfig"),
            format!(
                "[commit]\n\tgpgsign = true\n[tag]\n\tgpgSign = true\n[gpg]\n\tprogram = /usr/bin/false\n[user]\n\tuseConfigOnly = true\n[core]\n\thooksPath = {}\n",
                global_hooks.display()
            ),
        )?;

        let path_env = std::env::var("PATH")?;
        let isolated = Git::new(Path::new("git"), &path_env).with_isolated_config();
        let unisolated = Git::new(Path::new("git"), &path_env);

        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo)?;
        let _init = isolated
            .in_repo(&repo)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["init", "-q", "-b", "main"])
            .run()?;
        let _name = isolated
            .in_repo(&repo)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["config", "user.name", "Test"])
            .run()?;
        let _email = isolated
            .in_repo(&repo)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["config", "user.email", "test@example.com"])
            .run()?;

        std::fs::write(repo.join("a.txt"), "one\n")?;
        let _add = isolated
            .in_repo(&repo)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["add", "a.txt"])
            .run()?;

        // Sanity check: unisolated git reads HOME/.gitconfig and fails on the hostile config.
        let unisolated_commit = unisolated
            .literal_paths_with_hooks(&repo)
            .env_remove("GIT_CONFIG_GLOBAL")
            .env("HOME", hostile_home.to_string_lossy())
            .args(["commit", "-q", "-m", "blocked by global config"])
            .run();
        assert!(
            unisolated_commit.is_err(),
            "expected unisolated git to honor hostile HOME/.gitconfig"
        );

        // Isolated git ignores HOME/.gitconfig for both regular and hook-enabled commits and tags.
        let _commit = isolated
            .literal_paths_with_hooks(&repo)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["commit", "-q", "-m", "isolated commit"])
            .run()?;
        let _tag = isolated
            .in_repo(&repo)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["tag", "-a", "v1.0", "-m", "isolated tag"])
            .run()?;

        // Even without local user.name/email, useConfigOnly from HOME/.gitconfig does not apply.
        let repo_no_user = dir.path().join("repo-no-user");
        std::fs::create_dir(&repo_no_user)?;
        let _init_no_user = isolated
            .in_repo(&repo_no_user)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["init", "-q", "-b", "main"])
            .run()?;
        let use_config_only = isolated
            .in_repo(&repo_no_user)
            .env("HOME", hostile_home.to_string_lossy())
            .args(["config", "--get", "user.useConfigOnly"])
            .output()?;
        assert!(
            !use_config_only.success,
            "isolated git read user.useConfigOnly from HOME/.gitconfig: {:?}",
            use_config_only.stdout
        );
        Ok(())
    }

    #[test]
    fn parse_worktree_status_categorizes_porcelain_z_entries_and_renames() {
        let raw = concat!(
            "M  staged only.rs\0",
            " M unstaged.rs\0",
            "MM both.rs\0",
            "R  new name.rs\0old name.rs\0",
            "C  copied.rs\0source.rs\0",
            "?? untracked dir/file.txt\0",
            "UU conflict.rs\0",
            "AA added_both.rs\0",
        );
        let status = parse_worktree_status(raw);
        assert_eq!(
            status,
            WorktreeStatus {
                staged: vec![
                    "both.rs".to_owned(),
                    "copied.rs".to_owned(),
                    "new name.rs".to_owned(),
                    "staged only.rs".to_owned(),
                ],
                unstaged: vec!["both.rs".to_owned(), "unstaged.rs".to_owned()],
                untracked: vec!["untracked dir/file.txt".to_owned()],
                conflicted: vec!["added_both.rs".to_owned(), "conflict.rs".to_owned()],
            }
        );
        assert!(status.is_dirty());
        assert_eq!(parse_worktree_status(""), WorktreeStatus::default());
        assert!(!WorktreeStatus::default().is_dirty());
    }
}
