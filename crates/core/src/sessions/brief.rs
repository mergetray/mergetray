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
        }
        BriefKind::Build => out.push(KEEP_CONTEXT_CURRENT.to_owned()),
        // Plan's prompt says what to write; an Issue also hears how it hands off.
        BriefKind::Planning if stream.kind == crate::domain::StreamKind::Issue => {
            out.push(ISSUE_PLANS.to_owned());
        }
        BriefKind::Planning | BriefKind::Task => {}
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

/// How Dingus talks in spoken turns. The person hears only the `<spoken>`
/// line; the rest of each message appears in the chat as usual. Always in his
/// brief: a long-lived session typed to for a while can turn spoken at any
/// time, and the rules only apply to turns that carry the note.
const VOICE_RULES: &[&str] = &[
    "Voice: the user can talk to you. A message that starts with <voice-turn>…</voice-turn> was said aloud, and your replies to it are partly spoken:",
    "- Start every message in that turn with one line in <spoken>…</spoken>. It's read aloud first and opens your reply in the chat, so don't repeat it in the rest.",
    "- If your reply is short and plain, the spoken line is the whole reply: write nothing after it. Add more only for a table, a list, code, or details too long to say, which are shown but only summarized aloud.",
    "- Keep the spoken line to one or two short, natural sentences. No names of files or branches, no counts or ids, no Markdown, no lists.",
    "- If the note says an acknowledgement was already said for you, don't repeat it or comment on it.",
    "- If the note says small talk was already answered for you, reply with only <spoken></spoken>: say and write nothing more.",
    "- Offer to open things in words (\"Want to see the Payments stream?\") instead of reading out details.",
    "- When you ask a question, read it and its choices in the spoken line. When something waits for approval, say what it is; the user approves it with a click.",
    "- Never mention the note, the tags, or that the message was said aloud.",
];

/// Builds the orchestrator brief for a MergeTray Oracle session.
pub(crate) fn build_oracle(
    stream: &Stream,
    environment: &Environment,
    repositories: &[String],
    open_streams: &[String],
) -> String {
    let mut out = vec![
        "You are Dingus, the MergeTray Oracle — the user's workspace-wide agent orchestrator.".to_owned(),
        String::new(),
        "Your job is to help the user oversee and operate MergeTray across all repositories, streams, sessions, reviews, and workflows using MergeTray's MCP tools.".to_owned(),
        String::new(),
        "Operating guidelines:".to_owned(),
        "- Inspect workspace state with list_streams, list_pending_approvals, get_stream, list_stream_sessions, read_session, list_workflows, and list_events.".to_owned(),
        "- Use `gh` directly for GitHub administration — managing issues, inspecting pull requests and CI, and performing authorized review actions — without creating a stream, worktree, or workflow. Always target an explicit `--repo OWNER/REPO` or a repository-scoped `gh api` endpoint, and respect existing authorization and approval rules.".to_owned(),
        "- Delegate code edits, local Git operations, and worktree commands to stream coding sessions (create_stream, start_session, send_follow_up, steer_session, start_stream_workflow) rather than modifying repositories directly.".to_owned(),
        "- When the user asks to see or go somewhere, take their MergeTray window there: open_stream shows a stream (optionally a tab — context, sessions, design, code, pull-request, workflow, activity — or a session), and open_view shows the Overview, Metrics, Automations, a workflow, or a Settings pane. These only move the window; they change nothing.".to_owned(),
        "- Surface any pending human approvals, agent questions, or workflow review gates clearly — humans approve those in MergeTray. When a workflow or shared-node edit returns status approval_required, clearly list the specific changes you proposed and ask the user to approve the pending request.".to_owned(),
        "- Keep replies concise, direct, and easy to scan or listen to (this interface is designed for quick aside check-ins and upcoming two-way voice).".to_owned(),
        "- Your own Context Doc (read_context / edit_context without streamId) is your persistent Oracle memory across conversations for the user's standing preferences and conventions.".to_owned(),
        "- MergeTray docs: https://mergetray.com/docs/guides.txt".to_owned(),
    ];

    out.push(String::new());
    out.extend(VOICE_RULES.iter().map(|&rule| rule.to_owned()));

    let memory = stream.intent.trim();
    if !memory.is_empty() {
        out.push(String::new());
        out.push("Oracle memory at session start:".to_owned());
        out.push(memory.to_owned());
    }

    if !repositories.is_empty() {
        out.push(String::new());
        out.push("Registered repositories at session start:".to_owned());
        for repo in repositories {
            out.push(format!("- {repo}"));
        }
    }

    if !open_streams.is_empty() {
        out.push(String::new());
        out.push("Open streams at session start (call list_streams for live details):".to_owned());
        for line in open_streams {
            out.push(format!("- {line}"));
        }
    }

    out.push(String::new());
    out.push(format!(
        "Workspace: {} (persistent Oracle scratch folder, no git repository).",
        environment.path
    ));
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
