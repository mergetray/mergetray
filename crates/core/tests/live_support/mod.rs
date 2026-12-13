//! Shared setup for the live tests (`live_codex`, `live_claude`, `live_pi`).

use std::path::{Path, PathBuf};
use std::process::Command;

use mergetray_core::domain::{IssueRef, IssueSnapshot, RepoRef};
use mergetray_core::pulls::{ListedPullRequest, PullRequestSnapshot, Viewer};
use mergetray_core::time::Timestamp;
use mergetray_core::tools::github::{GitHub, SourceError};

#[derive(Debug)]
pub(crate) struct NoGitHub;

impl GitHub for NoGitHub {
    fn fetch_issue(&self, issue: &IssueRef, _now: Timestamp) -> Result<IssueSnapshot, SourceError> {
        Err(SourceError::Inaccessible {
            reference: issue.to_string(),
            detail: "offline".to_owned(),
        })
    }

    fn default_branch(&self, _repo: &RepoRef) -> Result<String, SourceError> {
        Ok("main".to_owned())
    }

    fn viewer_login(&self) -> Result<String, SourceError> {
        Ok("tester".to_owned())
    }

    fn find_pull_requests(&self, _repo: &RepoRef, _branch: &str) -> Result<Vec<u32>, SourceError> {
        Ok(Vec::new())
    }

    fn fetch_pull_request(
        &self,
        repo: &RepoRef,
        number: u32,
        _viewer: Option<&Viewer>,
    ) -> Result<PullRequestSnapshot, SourceError> {
        Err(SourceError::Inaccessible {
            reference: format!("{repo}#{number}"),
            detail: "offline".to_owned(),
        })
    }

    fn list_open_pull_requests(
        &self,
        _repo: &RepoRef,
    ) -> Result<Vec<ListedPullRequest>, SourceError> {
        Ok(Vec::new())
    }
}

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    #[expect(
        clippy::disallowed_methods,
        reason = "Build git fixtures independently of the application wrapper"
    )]
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A clone whose GitHub-looking origin is rewritten to a local bare repository.
pub(crate) fn make_clone(root: &Path) -> PathBuf {
    let (origin, seed, clone) = (
        root.join("origin.git"),
        root.join("seed"),
        root.join("clone"),
    );
    let _out = git(
        root,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    let _out = git(root, &["init", "-q", "-b", "main", seed.to_str().unwrap()]);
    let _out = git(&seed, &["commit", "-q", "--allow-empty", "-m", "initial"]);
    let _out = git(&seed, &["push", "-q", origin.to_str().unwrap(), "main"]);
    let _out = git(
        root,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let url = "https://github.com/acme/live-test";
    let _out = git(&clone, &["config", "remote.origin.url", url]);
    let _out = git(
        &clone,
        &[
            "config",
            &format!("url.{}.insteadOf", origin.display()),
            url,
        ],
    );
    clone
}
