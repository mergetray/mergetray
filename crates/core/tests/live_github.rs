//! Live checks against the real `gh` CLI. They need network access and a
//! signed-in `gh`, so they only run on request:
//! `cargo test -p mergetray-core --test live_github -- --ignored`

use mergetray_core::domain::{IssueRef, RepoRef};
use mergetray_core::pulls::Viewer;
use mergetray_core::time::Timestamp;
use mergetray_core::tools::env::ToolPaths;
use mergetray_core::tools::github::{GhCli, GitHub, SourceError};

fn gh() -> GhCli {
    let tools = ToolPaths::resolve();
    GhCli::new(tools.gh, tools.path_env)
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn fetches_a_public_issue() {
    let issue = IssueRef {
        repo: RepoRef::new("cli", "cli").unwrap(),
        number: 2,
    };
    let snapshot = gh().fetch_issue(&issue, Timestamp::from_millis(1)).unwrap();
    assert!(
        snapshot.url.ends_with("/cli/cli/issues/2"),
        "{}",
        snapshot.url
    );
    assert_ne!(snapshot.title, "");
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn refuses_a_pull_request_number() {
    // cli/cli#1 is a pull request; `gh issue view` returns it anyway.
    let issue = IssueRef {
        repo: RepoRef::new("cli", "cli").unwrap(),
        number: 1,
    };
    let error = gh()
        .fetch_issue(&issue, Timestamp::from_millis(1))
        .unwrap_err();
    assert!(
        matches!(error, SourceError::IsPullRequest { .. }),
        "{error:?}"
    );
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn reports_an_inaccessible_issue_without_inventing_details() {
    let issue = IssueRef {
        repo: RepoRef::new("cli", "cli").unwrap(),
        number: 999_999_999,
    };
    let error = gh()
        .fetch_issue(&issue, Timestamp::from_millis(1))
        .unwrap_err();
    assert!(
        matches!(error, SourceError::Inaccessible { .. }),
        "{error:?}"
    );
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn reads_a_default_branch() {
    let repo = RepoRef::new("cli", "cli").unwrap();
    assert_eq!(gh().default_branch(&repo).unwrap(), "trunk");
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn parses_real_pull_requests() {
    let repo = RepoRef::new("cli", "cli").unwrap();
    // A merged pull request with many check runs and reviews.
    let merged = gh()
        .fetch_pull_request(
            &repo,
            14_509,
            Some(&Viewer {
                login: "williammartin".to_owned(),
            }),
        )
        .unwrap();
    assert_eq!(
        merged.state,
        mergetray_core::pulls::PullRequestState::Merged
    );
    assert!(merged.viewer_is_author);
    assert!(merged.checks.passed > 0, "{:?}", merged.checks);
    assert!(
        merged.checks.runs.iter().any(|run| run.url.is_some()),
        "{:?}",
        merged.checks.runs
    );
    assert!(merged.merged_at.is_some());
    // Whatever is open right now parses too.
    let numbers = gh().find_pull_requests(&repo, &merged.head_branch).unwrap();
    assert!(numbers.contains(&14_509), "{numbers:?}");
    assert_eq!(
        gh().viewer_login().map(|login| !login.is_empty()).ok(),
        Some(true)
    );
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn reads_the_graphql_rate_limit() {
    let (remaining, limit) = gh().rate_limit().unwrap().unwrap();
    assert!(limit > 0 && remaining <= limit, "{remaining}/{limit}");
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn lists_open_pull_requests_and_teams() {
    // A busy repository: listing every field at once is too much for GitHub here.
    let repo = RepoRef::new("cli", "cli").unwrap();
    let viewer = Viewer {
        login: gh().viewer_login().unwrap(),
    };
    let open = gh().list_open_pull_requests(&repo).unwrap();
    assert!(!open.is_empty(), "cli/cli always has open pull requests");
    assert!(open.iter().all(|listing| !listing.head_sha.is_empty()));
    // A listing and a full fetch agree, so an unchanged listing means no news.
    let first = open.first().unwrap();
    let fetched = gh()
        .fetch_pull_request(&repo, first.number, Some(&viewer))
        .unwrap();
    assert!(first.matches(&fetched), "{first:?} vs {fetched:?}");
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn api_get_reuses_cached_response_on_not_modified() {
    let client = gh();
    let path = "repos/cli/cli/releases?per_page=1";
    let first = client.api_get(path).unwrap();
    assert!(first.is_array(), "{first:?}");
    let second = client.api_get(path).unwrap();
    assert_eq!(second, first);
}

#[test]
#[ignore = "needs network and a signed-in gh"]
fn probes_pull_requests_issues_and_lean_pr_reads() {
    let client = gh();
    let repo = RepoRef::new("cli", "cli").unwrap();
    let viewer = Viewer {
        login: client.viewer_login().unwrap(),
    };

    // Batched PR probe agrees with full fetch on an open PR.
    let open = client.list_open_pull_requests(&repo).unwrap();
    let sample_numbers: Vec<u32> = open.iter().take(3).map(|pr| pr.number).collect();
    assert!(!sample_numbers.is_empty());
    let probes = client
        .probe_pull_requests(&repo, &sample_numbers, Some(&viewer))
        .unwrap()
        .unwrap();
    assert_eq!(probes.len(), sample_numbers.len());
    let first_num = sample_numbers[0];
    let full = client
        .fetch_pull_request(&repo, first_num, Some(&viewer))
        .unwrap();
    assert_eq!(probes[&first_num].head_sha, full.head_sha);
    assert_eq!(probes[&first_num].updated_at, full.updated_at);

    // Lightweight title/body fetch agrees with full fetch.
    let text = client.fetch_pull_request_text(&repo, first_num).unwrap();
    assert_eq!(text.title, full.title);
    assert_eq!(text.body, full.body);

    // find_pull_requests_with_state returns state for a merged PR's branch.
    let merged = client.fetch_pull_request(&repo, 14_509, None).unwrap();
    let found = client
        .find_pull_requests_with_state(&repo, &merged.head_branch)
        .unwrap();
    assert!(
        found
            .iter()
            .any(|pr| pr.number == 14_509
                && pr.state == mergetray_core::pulls::PullRequestState::Merged),
        "{found:?}"
    );

    // Batched issue probe matches freshly fetched issue snapshot.
    let issue_ref = IssueRef {
        repo: repo.clone(),
        number: 11,
    };
    let issue_snap = client
        .fetch_issue(&issue_ref, Timestamp::from_millis(1))
        .unwrap();
    let issue_probes = client.probe_issues(&repo, &[4, 11]).unwrap().unwrap();
    assert_eq!(issue_probes.len(), 2);
    assert!(issue_probes[&11].matches(&issue_snap));
}
