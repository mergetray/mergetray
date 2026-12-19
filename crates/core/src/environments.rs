//! Working environments: where a stream's worktree lives, what its branch is
//! called, and whether it is still healthy.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::domain::{Environment, EnvironmentKind, EnvironmentState, Repository, Stream};
use crate::tools::git::Git;

/// Prefix for branches MergeTray creates, so they are recognizable in any git tool.
const BRANCH_PREFIX: &str = "mergetray/";
const MAX_SLUG_CHARS: usize = 40;

/// Health of an environment's worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum EnvironmentHealth {
    Ready,
    /// Retired on purpose: the worktree was removed and the branch kept.
    Retired,
    /// The worktree directory is gone.
    Missing,
    /// The repository's registered clone is gone, so the worktree can't work.
    CloneMissing,
    /// Something is at the recorded path, but it isn't the worktree git knows.
    Unrecognized {
        detail: String,
    },
}

/// A stream-derived name segment: lowercase ASCII words joined by hyphens,
/// followed by a short piece of the stream id so names never collide.
pub(crate) fn stream_slug(stream: &Stream) -> String {
    let mut slug = String::new();
    for c in stream.title.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= MAX_SLUG_CHARS {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    let id = stream.id.to_string();
    let suffix: String = id
        .chars()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if slug.is_empty() {
        format!("stream-{suffix}")
    } else {
        format!("{slug}-{suffix}")
    }
}

pub(crate) fn branch_name(stream: &Stream) -> String {
    format!("{BRANCH_PREFIX}{}", stream_slug(stream))
}

/// `<root>/<owner>-<repo>/<slug>`: grouped by repository, unique per stream.
pub(crate) fn worktree_path(root: &Path, repository: &Repository, stream: &Stream) -> PathBuf {
    root.join(repository.repo.as_ref().map_or_else(
        || format!("local-{}", repository.id),
        |repo| format!("{}-{}", repo.owner, repo.name).to_ascii_lowercase(),
    ))
    .join(stream_slug(stream))
}

/// A stable, per-stream folder outside the git worktree inventory.
pub(crate) fn standalone_path(root: &Path, stream_id: crate::ids::StreamId) -> PathBuf {
    root.join(stream_id.to_string())
}

pub(crate) fn standalone_health(environment: &Environment) -> EnvironmentHealth {
    if environment.state == EnvironmentState::Retired {
        return EnvironmentHealth::Retired;
    }
    match std::fs::symlink_metadata(&environment.path) {
        Ok(metadata) if metadata.is_dir() => EnvironmentHealth::Ready,
        Ok(_) => EnvironmentHealth::Unrecognized {
            detail: "The working folder is not a regular directory.".to_owned(),
        },
        Err(_) => EnvironmentHealth::Missing,
    }
}

/// A quick check with no subprocesses, for lists and overviews.
pub(crate) fn quick_health(
    environment: &Environment,
    repository: Option<&Repository>,
) -> EnvironmentHealth {
    if environment.kind == EnvironmentKind::Standalone {
        return standalone_health(environment);
    }
    if environment.state == EnvironmentState::Retired {
        return EnvironmentHealth::Retired;
    }
    let Some(repository) = repository else {
        return EnvironmentHealth::CloneMissing;
    };
    if !Path::new(&repository.clone_path).exists() {
        EnvironmentHealth::CloneMissing
    } else if !Path::new(&environment.path).exists() {
        EnvironmentHealth::Missing
    } else {
        EnvironmentHealth::Ready
    }
}

/// A thorough check: the path must be a real directory inside the managed
/// root (unless it's a worktree made elsewhere), and git must still recognize
/// it as a worktree of the repository's clone.
pub(crate) fn inspect_health(
    git: Git<'_>,
    root: &Path,
    environment: &Environment,
    repository: &Repository,
) -> EnvironmentHealth {
    let quick = quick_health(environment, Some(repository));
    if quick != EnvironmentHealth::Ready {
        return quick;
    }
    let unrecognized = |detail: &str| EnvironmentHealth::Unrecognized {
        detail: detail.to_owned(),
    };
    let path = Path::new(&environment.path);
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => return unrecognized("The recorded path is not a regular directory."),
        Err(_missing) => return EnvironmentHealth::Missing,
    }
    if environment.kind == EnvironmentKind::LocalCheckout {
        let same = path
            .canonicalize()
            .ok()
            .zip(Path::new(&repository.clone_path).canonicalize().ok())
            .is_some_and(|(path, clone)| path == clone);
        if !same {
            return unrecognized("The recorded path is no longer the repository's folder.");
        }
        return match git.toplevel(path) {
            Ok(top) if top.canonicalize().is_ok_and(|top| top == path) => EnvironmentHealth::Ready,
            Ok(_) => unrecognized("The directory is not the top of a git worktree."),
            Err(error) => unrecognized(&error.to_string()),
        };
    }
    let Ok(real_path) = path.canonicalize() else {
        return unrecognized("The recorded path could not be resolved.");
    };
    // A worktree made elsewhere lives wherever it was made.
    if environment.kind == EnvironmentKind::Worktree {
        let Ok(real_root) = root.canonicalize() else {
            return unrecognized("The managed worktree folder could not be resolved.");
        };
        if !real_path.starts_with(&real_root) {
            return unrecognized(
                "The recorded path is outside MergeTray's managed worktree folder.",
            );
        }
    }
    let known = git
        .worktree_paths(Path::new(&repository.clone_path))
        .map(|paths| {
            paths
                .iter()
                .any(|known| known.canonicalize().is_ok_and(|known| known == real_path))
        });
    match known {
        Ok(true) => {}
        Ok(false) => {
            return unrecognized(
                "Git no longer recognizes this directory as a worktree of the repository.",
            );
        }
        Err(error) => return unrecognized(&error.to_string()),
    }
    let same_repository = git.common_dir(&real_path).and_then(|common| {
        git.common_dir(Path::new(&repository.clone_path))
            .map(|clone| common == clone)
    });
    match same_repository {
        Ok(true) => {}
        Ok(false) => return unrecognized("The directory now belongs to a different repository."),
        Err(error) => return unrecognized(&error.to_string()),
    }
    match git.toplevel(&real_path) {
        Ok(top) if top.canonicalize().is_ok_and(|top| top == real_path) => EnvironmentHealth::Ready,
        Ok(_) => unrecognized("The directory is not the top of a git worktree."),
        Err(error) => unrecognized(&error.to_string()),
    }
}

/// Reduces raw terminal output to readable lines: ANSI sequences removed and
/// carriage-return overwrites applied. Returns at most `max_lines` from the end.
pub(crate) fn readable_tail(bytes: &[u8], max_lines: usize) -> Vec<String> {
    // Carriage returns first (the ANSI stripper drops them), then escapes per line.
    let mut lines: Vec<String> = bytes
        .rsplit(|byte| *byte == b'\n')
        .map(|line| {
            let visible = line
                .split(|byte| *byte == b'\r')
                .rfind(|part| !part.is_empty())
                .unwrap_or_default();
            String::from_utf8_lossy(&strip_ansi_escapes::strip(visible))
                .trim_end()
                .to_owned()
        })
        .skip_while(String::is_empty)
        .take(max_lines)
        .collect();
    lines.reverse();
    lines
}
