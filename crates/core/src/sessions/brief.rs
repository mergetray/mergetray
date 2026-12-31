//! The brief: stream context MergeTray gives an agent when a session starts.

use crate::domain::{
    Environment, EnvironmentKind, LinkedSource, Stream, StreamLink, UNTITLED_STREAM,
};

const MAX_ISSUE_BODY_CHARS: usize = 3_000;

const MAX_ANCESTOR_INTENT_CHARS: usize = 500;

const PULL_REQUEST_FROM_BRANCH: &str = "If you open a pull request, open it from this branch.";

const CONTEXT_DOC: &str = "This stream has a context doc (not a repo file) managed with MergeTray's context tools. Read it with read_context before editing with edit_context.";

const PLAN_OR_BUILD: &str = "Decide from the person's message whether they want a plan or a change. If you're going to change code, call start_building before your first edit. If they asked for research or a plan, write it to the context doc and don't edit repository files.";

const ISSUE_PLANS: &str = "This is an Issue stream: it documents an issue or writes a plan, and never builds. Write findings and the plan to the context doc and don't edit repository files. Delivery sub-streams build it; create them with create_child_stream when the plan is ready.";

const KEEP_CONTEXT_CURRENT: &str = "Keep the context doc current with edit_context as scope, decisions, or the plan change; keep it short, not a log.";

/// Not for workflow steps, which finish when their turn ends and so can't watch.
const WATCH_DELEGATED_WORK: &str = "When you hand work to another session, stream, or workflow run, call watch_events on it and end your turn; MergeTray wakes you when something happens. Don't wait with repeated wait_for_events calls.";

/// What a session was started for, which decides what the brief asks of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BriefKind {
    /// A person's own message: the agent decides whether to plan or build.
    Chat,
    /// Plan's session, whose prompt says what to write.
    Planning,
    /// Started to build the stream's intent.
    Build,
    /// A review, workflow step, or other task with its own instructions.
    Task,
}

/// The first `max` characters of `text`, with `marker` after them if it was longer.
pub(crate) fn clip_with(text: &str, max: usize, marker: &str) -> String {
    let mut chars = text.chars();
    let mut clipped: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        clipped.push_str(marker);
    }
    clipped
}

pub(crate) fn clip(text: &str, max: usize) -> String {
    clip_with(text, max, " […]")
}

/// Builds the brief. Every fact comes from the stream's records; nothing is inferred.
pub(crate) fn build(
    stream: &Stream,
    ancestors: &[Stream],
    children: &[Stream],
    links: &[StreamLink],
    environment: &Environment,
    kind: BriefKind,
) -> String {
    let mut out = vec![
        format!(
            "You are working on a MergeTray stream: \"{}\".",
            stream.title
        ),
        String::new(),
    ];
    let intent = stream.intent.trim();
    if stream.title == UNTITLED_STREAM {
        out.push(
            "Once the user describes the work, choose a short title and set it with rename_stream."
                .to_owned(),
        );
    }
    out.push("MergeTray docs: https://mergetray.com/docs/guides.txt".to_owned());
    out.push(String::new());
    out.push(CONTEXT_DOC.to_owned());
    match kind {
        BriefKind::Chat => {
            out.push(
                if stream.kind == crate::domain::StreamKind::Issue {
                    ISSUE_PLANS
                } else {
                    PLAN_OR_BUILD
                }
                .to_owned(),
            );
            out.push(KEEP_CONTEXT_CURRENT.to_owned());
            out.push(WATCH_DELEGATED_WORK.to_owned());
        }
        BriefKind::Build => out.push(KEEP_CONTEXT_CURRENT.to_owned()),
        // Plan's prompt says what to write; an Issue also hears how it hands off.
        BriefKind::Planning => {
            if stream.kind == crate::domain::StreamKind::Issue {
                out.push(ISSUE_PLANS.to_owned());
            }
            out.push(WATCH_DELEGATED_WORK.to_owned());
        }
        BriefKind::Task => {}
    }
    if !intent.is_empty() {
        out.push(String::new());
        out.push("Context doc at session start:".to_owned());
        out.push(intent.to_owned());
    }

    if !ancestors.is_empty() {
        out.push(String::new());
        out.push("This stream is part of (outermost first):".to_owned());
        for ancestor in ancestors {
            let intent = ancestor.intent.trim();
            out.push(if intent.is_empty() {
                format!("- \"{}\"", ancestor.title)
            } else {
                format!(
                    "- \"{}\": {}",
                    ancestor.title,
                    clip(intent, MAX_ANCESTOR_INTENT_CHARS)
                )
            });
        }
    }

    if !children.is_empty() {
        out.push(String::new());
        out.push("Direct sub-streams at session start:".to_owned());
        for child in children {
            out.push(format!("- \"{}\" ({:?})", child.title, child.attention));
        }
        out.push("Use list_child_streams for the current list.".to_owned());
    }

    linked_issues(&mut out, links);

    let short_base: String = environment.base_commit.chars().take(7).collect();
    out.push(String::new());
    out.push(match environment.kind {
        EnvironmentKind::Standalone => format!(
            "Workspace: {} (persistent working folder, no git repository).",
            environment.path
        ),
        EnvironmentKind::Worktree => format!(
            "Workspace: {} (git worktree on branch {}, from {} {short_base}). {PULL_REQUEST_FROM_BRANCH}",
            environment.path, environment.branch, environment.base_ref
        ),
        EnvironmentKind::LocalCheckout => format!(
            "Workspace: {} (repository checkout on branch {}; don't switch branches unless asked).",
            environment.path, environment.branch
        ),
        EnvironmentKind::ExistingWorktree => format!(
            "Workspace: {} (existing git worktree on branch {}). {PULL_REQUEST_FROM_BRANCH}",
            environment.path, environment.branch
        ),
    });
    out.join("\n")
}

fn linked_issues(out: &mut Vec<String>, links: &[StreamLink]) {
    if links.is_empty() {
        return;
    }
    out.push(String::new());
    out.push("Linked issues:".to_owned());
    for link in links {
        let source = &link.source;
        let state = match source {
            LinkedSource::GithubIssue { snapshot, .. } => snapshot.state.to_lowercase(),
            LinkedSource::LinearIssue { snapshot, .. } => {
                format!("Linear, {}", snapshot.state.to_lowercase())
            }
        };
        out.push(format!(
            "- {}: {} ({state}, {})",
            source.reference(),
            source.title(),
            source.url()
        ));
        let body = source.body().trim();
        if !body.is_empty() {
            out.extend(
                clip(body, MAX_ISSUE_BODY_CHARS)
                    .lines()
                    .map(|line| format!("  > {line}")),
            );
        }
    }
    let closes: Vec<String> = links
        .iter()
        .map(|link| format!("Closes {}", link.source.reference()))
        .collect();
    let closes = closes.join(", ");
    out.push(format!(
        "If you open a pull request, include \"{closes}\" in its description."
    ));
}
