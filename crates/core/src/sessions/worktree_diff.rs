//! Git snapshots use a private index, leaving the person's staging area alone.

use std::path::{Path, PathBuf};

use super::runtime::lock;
use super::{FileChangeKind, FileChangeSummary, diffs};
use crate::error::CoreError;
use crate::tools::{env::ToolPaths, process::Invocation};

impl super::runtime::SessionRuntime {
    pub(super) fn begin_turn_diff(
        &self,
        session: &super::Session,
        environment: &crate::domain::Environment,
        purpose: super::TurnPurpose,
    ) -> Result<(), CoreError> {
        if environment.repository_id.is_none() {
            return Ok(());
        }
        let baseline =
            capture(&self.tools, Path::new(&environment.path)).map_err(|error| error.to_string());
        if purpose == super::TurnPurpose::Task
            && session.task.as_ref().is_some_and(|task| {
                matches!(
                    task,
                    crate::prompts::AgentTask::LocalReview { .. }
                        | crate::prompts::AgentTask::AddressComments { .. }
                ) || !task.address_comment_ids().is_empty()
            })
        {
            let id = crate::ids::CodeReviewId::generate();
            let snapshot = baseline
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|snapshot| {
                    let _pinned = git(&self.tools, &snapshot.path)
                        .and_then(|command| {
                            command
                                .args([
                                    "update-ref",
                                    &format!("refs/mergetray/reviews/{id}"),
                                    &snapshot.tree,
                                ])
                                .run()
                                .map_err(CoreError::from)
                        })
                        .map_err(|error| error.to_string())?;
                    Ok((snapshot.tree.as_str(), snapshot.head.as_str()))
                });
            if let Some(mut conn) = self.writable()? {
                let tx = conn.transaction()?;
                crate::code_reviews::begin(&tx, session, id, snapshot, self.clock.now())?;
                tx.commit()?;
            }
        }
        let _previous = lock(&self.diff_baselines)?.insert(session.id, baseline);
        Ok(())
    }

    pub(super) fn finish_turn_diff(
        &self,
        session: &super::Session,
        turn_id: &str,
    ) -> Result<(), CoreError> {
        let baseline = lock(&self.diff_baselines)?.remove(&session.id);
        let Some(baseline) = baseline else {
            return Ok(());
        };
        let item = match baseline
            .and_then(|before| changes(&self.tools, &before).map_err(|error| error.to_string()))
        {
            Ok(changes) => super::SessionItem::TurnDiff { changes },
            Err(error) => super::SessionItem::ToolCall {
                name: "Read turn diff".to_owned(),
                status: super::ItemStatus::Failed,
                detail: Some(error),
            },
        };
        let record = super::SessionItemRecord {
            item_id: format!("mergetray-diff-{turn_id}"),
            turn_id: turn_id.to_owned(),
            item,
            completed_at: self.clock.now(),
        };
        let Some(conn) = self.writable()? else {
            return Ok(());
        };
        let promoted = Self::persist_item(&conn, session.id, &record)?;
        drop(conn);
        self.item_done(session.id, record);
        if promoted {
            self.changed(session.id);
        }
        Ok(())
    }
}

pub(super) struct Snapshot {
    path: PathBuf,
    tree: String,
    head: String,
}

fn git(tools: &ToolPaths, path: &Path) -> Result<Invocation, CoreError> {
    Ok(tools.git()?.command(path))
}

/// The tree of the worktree's current contents, uncommitted and untracked
/// files included: what a review's snapshot pins.
pub(crate) fn working_tree(tools: &ToolPaths, path: &Path) -> Result<String, CoreError> {
    Ok(capture(tools, path)?.tree)
}

fn copy_index(original: &Path, copy: &Path) -> Result<(), CoreError> {
    let mut source = match std::fs::File::open(original) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut destination = std::fs::File::create(copy)?;
    let _bytes = std::io::copy(&mut source, &mut destination)?;
    // Git trusts an entry's cached stat only if the file is older than the
    // index. A fresh copy would hide edits made in the index's last second.
    destination.set_modified(source.metadata()?.modified()?)?;
    Ok(())
}

fn capture(tools: &ToolPaths, path: &Path) -> Result<Snapshot, CoreError> {
    let temporary = tempfile::tempdir()?;
    let index = temporary.path().join("index");
    let original = git(tools, path)?
        .args(["rev-parse", "--path-format=absolute", "--git-path", "index"])
        .run()?
        .stdout;
    let original = Path::new(original.trim_end());
    copy_index(original, &index)?;
    let invocation = git(tools, path)?.env("GIT_INDEX_FILE", index.to_string_lossy());
    // Snapshot actual contents without changing the person's index flags.
    let entries = invocation
        .clone()
        .args(["ls-files", "-v", "-z"])
        .run()?
        .stdout;
    let assumed: String = entries
        .split('\0')
        .filter_map(|entry| entry.strip_prefix("h "))
        .flat_map(|path| [path, "\0"])
        .collect();
    if !assumed.is_empty() {
        let _updated = invocation
            .clone()
            .args(["update-index", "--no-assume-unchanged", "-z", "--stdin"])
            .stdin(assumed)
            .run()?;
    }
    let _staged = invocation.clone().args(["add", "--all", "--", "."]).run()?;
    let tree = invocation.arg("write-tree").run()?.stdout.trim().to_owned();
    let head = git(tools, path)?
        .args(["rev-parse", "HEAD"])
        .run()?
        .stdout
        .trim()
        .to_owned();
    Ok(Snapshot {
        path: path.to_owned(),
        tree,
        head,
    })
}

fn changes(tools: &ToolPaths, before: &Snapshot) -> Result<Vec<FileChangeSummary>, CoreError> {
    let after = capture(tools, &before.path)?;
    let baseline = merge_baseline(tools, before, &after)?;
    let baseline = crate::tools::git::check_ref_arg(&baseline, "revision")?;
    let after_tree = crate::tools::git::check_ref_arg(&after.tree, "tree")?;
    let invocation = git(tools, &before.path)?.args([
        "--literal-pathspecs",
        "diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
    ]);
    let stats = invocation
        .clone()
        .args([
            "--numstat",
            "-z",
            "--end-of-options",
            baseline,
            after_tree,
            "--",
        ])
        .run()?
        .stdout;
    stats
        .split('\0')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut fields = line.splitn(3, '\t');
            let count = |value: Option<&str>| -> Result<u32, CoreError> {
                match value {
                    Some("-") => Ok(0), // Binary files have no line counts.
                    Some(value) => value.parse().map_err(|error| {
                        CoreError::invalid(format!("Invalid Git diff count: {error}"))
                    }),
                    None => Err(CoreError::invalid("Missing Git diff count")),
                }
            };
            let additions = count(fields.next())?;
            let deletions = count(fields.next())?;
            let path = fields
                .next()
                .ok_or_else(|| CoreError::invalid("Missing Git diff path"))?;
            let diff = invocation
                .clone()
                .args([
                    "--patch",
                    "--end-of-options",
                    baseline,
                    after_tree,
                    "--",
                    path,
                ])
                .run()?
                .stdout;
            let kind = if diff.lines().any(|line| line.starts_with("new file mode ")) {
                FileChangeKind::Add
            } else if diff
                .lines()
                .any(|line| line.starts_with("deleted file mode "))
            {
                FileChangeKind::Delete
            } else {
                FileChangeKind::Update
            };
            Ok(FileChangeSummary {
                path: path.to_owned(),
                kind,
                additions,
                deletions,
                diff: diffs::keep(&diff),
            })
        })
        .collect()
}

/// Bring incoming merge parents into the baseline without counting their edits.
/// Keep our side of conflicts so the diff still includes their resolution.
fn merge_baseline(
    tools: &ToolPaths,
    before: &Snapshot,
    after: &Snapshot,
) -> Result<String, CoreError> {
    let before_head = crate::tools::git::check_ref_arg(&before.head, "commit")?;
    let after_head = crate::tools::git::check_ref_arg(&after.head, "commit")?;
    let invocation = git(tools, &before.path)?;
    let merges = invocation
        .clone()
        .args([
            "rev-list",
            "--first-parent",
            "--merges",
            "--reverse",
            "--parents",
            "--end-of-options",
            &format!("{before_head}..{after_head}"),
            "--",
        ])
        .run()?
        .stdout;
    let mut incoming: Vec<String> = merges
        .lines()
        .flat_map(|line| line.split_whitespace().skip(2).map(str::to_owned))
        .collect();
    let merge_head = invocation
        .clone()
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "MERGE_HEAD",
        ])
        .run()?
        .stdout;
    let merge_head = Path::new(merge_head.trim_end());
    if merge_head.exists() {
        incoming.extend(
            std::fs::read_to_string(merge_head)?
                .lines()
                .map(str::to_owned),
        );
    }
    let mut tree = before.tree.clone();
    for parent in incoming {
        let parent = crate::tools::git::check_ref_arg(&parent, "parent commit")?;
        let current_tree = crate::tools::git::check_ref_arg(&tree, "tree")?;
        let base = invocation
            .clone()
            .args(["merge-base", "--end-of-options", before_head, parent])
            .run()?
            .stdout;
        let base = crate::tools::git::check_ref_arg(base.trim(), "merge base")?;
        invocation
            .clone()
            .args([
                "merge-tree",
                "--write-tree",
                "--no-messages",
                "-Xours",
                &format!("--merge-base={base}"),
                "--end-of-options",
                current_tree,
                parent,
            ])
            .run()?
            .stdout
            .trim()
            .clone_into(&mut tree);
    }
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::tools::env::PathSource;

    fn test_tools() -> ToolPaths {
        let path_env = std::env::var("PATH").unwrap_or_default();
        let mut tools = ToolPaths::from_path_env(&path_env, PathSource::Fallback, None);
        tools.isolate_git_config();
        tools
    }

    fn set_mtime(path: &Path, time: SystemTime) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    fn run_git(tools: &ToolPaths, repo: &Path, args: &[&str]) {
        let _output = git(tools, repo)
            .unwrap()
            .args(args.iter().copied())
            .run()
            .unwrap();
    }

    fn git_stdout(tools: &ToolPaths, repo: &Path, args: &[&str]) -> String {
        git(tools, repo)
            .unwrap()
            .args(args.iter().copied())
            .run()
            .unwrap()
            .stdout
    }

    #[test]
    fn copy_index_preserves_mtime_and_handles_missing_index() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        let fresh = dir.path().join("fresh");
        copy_index(&original, &fresh).unwrap();
        assert!(!fresh.exists());

        let past = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        std::fs::write(&original, b"index-bytes").unwrap();
        set_mtime(&original, past);
        let expected_mtime = std::fs::metadata(&original).unwrap().modified().unwrap();

        copy_index(&original, &fresh).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"index-bytes");
        assert_eq!(
            std::fs::metadata(&fresh).unwrap().modified().unwrap(),
            expected_mtime
        );
    }

    #[test]
    fn capture_detects_same_second_same_size_edits() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let tools = test_tools();

        run_git(&tools, repo, &["init", "-q", "-b", "main"]);
        run_git(&tools, repo, &["config", "user.email", "test@example.com"]);
        run_git(&tools, repo, &["config", "user.name", "Test"]);
        // Modifying mtime updates ctime; disabling trustctime isolates the
        // same-second mtime + same-size racy-git check deterministically.
        run_git(&tools, repo, &["config", "core.trustctime", "false"]);

        let racy_mtime = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let removed = repo.join("removed.ts");
        let assumed = repo.join("assumed.ts");
        std::fs::write(&removed, "keep\nremove\n").unwrap();
        std::fs::write(&assumed, "base\n").unwrap();
        set_mtime(&removed, racy_mtime);
        set_mtime(&assumed, racy_mtime);
        run_git(&tools, repo, &["add", "."]);
        run_git(&tools, repo, &["commit", "-q", "-m", "base"]);

        let index = repo.join(".git/index");
        set_mtime(&index, racy_mtime);
        let before = capture(&tools, repo).unwrap();

        // Overwrite in-place to the same byte length with the index's mtime.
        std::fs::write(&removed, "prefix\nkeep\n").unwrap();
        set_mtime(&removed, racy_mtime);

        let tree = working_tree(&tools, repo).unwrap();
        assert_eq!(
            git_stdout(&tools, repo, &["show", &format!("{tree}:removed.ts")]),
            "prefix\nkeep\n"
        );
        let diff = changes(&tools, &before).unwrap();
        assert_eq!(diff.len(), 1);
        assert_eq!(diff[0].path, "removed.ts");
        assert!(diff[0].diff.as_deref().unwrap().contains("\n-remove\n"));

        // Also cover the path where capture clears assume-unchanged flags.
        run_git(
            &tools,
            repo,
            &["update-index", "--assume-unchanged", "assumed.ts"],
        );
        set_mtime(&index, racy_mtime);
        std::fs::write(&removed, "second\nkeep\n").unwrap();
        std::fs::write(&assumed, "edit\n").unwrap();
        set_mtime(&removed, racy_mtime);
        set_mtime(&assumed, racy_mtime);

        let tree = working_tree(&tools, repo).unwrap();
        assert_eq!(
            git_stdout(&tools, repo, &["show", &format!("{tree}:removed.ts")]),
            "second\nkeep\n"
        );
        assert_eq!(
            git_stdout(&tools, repo, &["show", &format!("{tree}:assumed.ts")]),
            "edit\n"
        );
        assert_eq!(
            git_stdout(&tools, repo, &["ls-files", "-v", "-z", "--", "assumed.ts"]),
            "h assumed.ts\0"
        );
    }
}
