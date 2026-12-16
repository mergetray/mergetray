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

fn capture(tools: &ToolPaths, path: &Path) -> Result<Snapshot, CoreError> {
    let temporary = tempfile::tempdir()?;
    let index = temporary.path().join("index");
    let original = git(tools, path)?
        .args(["rev-parse", "--path-format=absolute", "--git-path", "index"])
        .run()?
        .stdout;
    let original = Path::new(original.trim_end());
    if original.exists() {
        let _bytes = std::fs::copy(original, &index)?;
    }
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
