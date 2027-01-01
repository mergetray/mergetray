//! Live progress of an agent writing a repository's design system, for the
//! Design canvas: one line for what it's doing now, from its latest
//! transcript item, and the components that have landed, read from the
//! `*.design.tsx` files actually in the checkout. A file counts once it reads
//! as a whole module, so a half-written one never shows.

use std::path::Path;

use serde::Serialize;

use crate::ids::SessionId;
use crate::sessions::{FileChangeKind, SessionItem, SessionState};

/// How the design-system session is getting on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignState {
    /// The agent is at work.
    Working,
    /// The agent is waiting on the person: an approval or an answer.
    Waiting,
    /// The agent is done, and the stream's server restarts to serve its work.
    Restarting,
    /// Done, and the server restarted.
    Done,
    /// It stopped without finishing.
    Failed,
}

/// One example of a landed component.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LandedExample {
    pub name: String,
    pub slug: String,
}

/// A component whose `*.design.tsx` is in the checkout, whole: the same
/// shape as an entry of `/mergetray/library.json`, without its props.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LandedComponent {
    pub name: String,
    pub folder: String,
    pub slug: String,
    /// The component's own file, from the repository's root.
    pub file: String,
    pub examples: Vec<LandedExample>,
}

/// What a design-system session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignWorkKind {
    /// Describing the components the repository already has.
    Describe,
    /// Writing a starter set of components.
    Create,
    /// Adding approved design tokens to the project's theme.
    Tokens,
}

/// What the canvas shows while an agent writes the design system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignProgress {
    pub session_id: SessionId,
    /// What it's doing: describing components, creating them, or adding tokens.
    pub kind: DesignWorkKind,
    pub state: DesignState,
    /// What it's doing now, in a few words.
    pub line: Option<String>,
    /// Why it stopped, when it failed.
    pub error: Option<String>,
    /// The components that have landed, in the order they did.
    pub landed: Vec<LandedComponent>,
}

/// The state to show for a session in `state`; `ended` when a person ended
/// it, `restart_pending` while its server is yet to restart.
pub(crate) fn state_of(state: SessionState, ended: bool, restart_pending: bool) -> DesignState {
    // Ended by a person while it was still at it.
    if ended && state.is_active() {
        return DesignState::Failed;
    }
    match state {
        SessionState::Failed | SessionState::Interrupted => DesignState::Failed,
        SessionState::WaitingForApproval | SessionState::WaitingForInput => DesignState::Waiting,
        SessionState::Starting | SessionState::Working => DesignState::Working,
        SessionState::Idle if restart_pending => DesignState::Restarting,
        SessionState::Idle => DesignState::Done,
    }
}

/// The longest line, in characters.
const LONGEST: usize = 60;

/// `text` on one line, cut with an ellipsis past [`LONGEST`].
fn short(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= LONGEST {
        return text;
    }
    let mut cut: String = text.chars().take(LONGEST.saturating_sub(1)).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

/// A path's last part: `button.tsx` for `/repo/src/button.tsx`.
fn base(path: &str) -> &str {
    let path = path.trim().trim_end_matches('/');
    path.rsplit('/').next().unwrap_or(path)
}

/// What the agent is doing, in a few words, from one transcript item; `None`
/// for an item that says nothing about it.
pub(crate) fn status_line(item: &SessionItem) -> Option<String> {
    match item {
        SessionItem::ToolCall { name, detail, .. } => tool_line(name, detail.as_deref()),
        SessionItem::Command {
            command,
            description,
            ..
        } => Some(command_line(command, description.as_deref())),
        SessionItem::FileChange { changes, .. } => changes.first().map(|change| {
            let doing = match change.kind {
                FileChangeKind::Add => "Writing",
                FileChangeKind::Update => "Editing",
                FileChangeKind::Delete => "Removing",
            };
            format!("{doing} {}", base(&change.path))
        }),
        SessionItem::AgentMessage { text, .. } => {
            // Its first sentence: up to a stop followed by a space or the end
            // of a line, so `Next.js` and `.mergetray/` stay whole.
            let text = text.trim();
            let letters: Vec<(usize, char)> = text.char_indices().collect();
            let end = letters
                .windows(2)
                .find(|pair| {
                    matches!(pair, [(_, stop), (_, after)] if (matches!(stop, '.' | '!' | '?') && after.is_whitespace()) || *stop == '\n')
                })
                .and_then(|pair| pair.first().map(|(at, _)| *at))
                .unwrap_or(text.len());
            let first = text
                .get(..end)
                .unwrap_or(text)
                .trim()
                .trim_end_matches(['.', '!', '?']);
            Some(short(first)).filter(|line| !line.is_empty())
        }
        SessionItem::Reasoning { .. } => Some("Thinking".to_owned()),
        SessionItem::Plan { .. } => Some("Planning".to_owned()),
        SessionItem::WebSearch { .. } => Some("Searching the web".to_owned()),
        SessionItem::Warning { .. }
        | SessionItem::UserMessage { .. }
        | SessionItem::TurnDiff { .. }
        | SessionItem::ToolImage { .. } => None,
    }
}

/// A tool by what it does. Agents name MergeTray's tools their own way
/// (`mcp__mergetray__restart_preview`), so only the tool's own name counts.
/// `None` for the agent's own bookkeeping, which says nothing of the work.
fn tool_line(name: &str, detail: Option<&str>) -> Option<String> {
    let own = name
        .rsplit("__")
        .next()
        .and_then(|rest| rest.rsplit('.').next())
        .unwrap_or(name);
    // A path the agent cut short says no file; its own notes aren't the repo's.
    let notes = detail.is_some_and(|detail| detail.contains("/.claude/"));
    let file = detail
        .filter(|detail| !detail.trim_end().ends_with('…'))
        .map(base)
        .filter(|file| !file.is_empty());
    let line = match own.to_lowercase().as_str() {
        "toolsearch" | "tool_search" => return None,
        "restart_preview" => "Restarting preview".to_owned(),
        // MergeTray's own tools, worded as the transcript words them.
        "read_context" => "Reading the context doc".to_owned(),
        "edit_context" => "Updating the context doc".to_owned(),
        "add_context_comment" => "Commenting on the context doc".to_owned(),
        "list_context_comments" => "Reading the context comments".to_owned(),
        "start_building" => "Starting the build".to_owned(),
        "get_stream" => "Checking the stream".to_owned(),
        "get_stream_git_status" => "Checking the stream's Git status".to_owned(),
        "get_pull_request" => "Checking the pull request".to_owned(),
        "list_review_comments" => "Reading the review comments".to_owned(),
        "update_review_comment" => "Updating a review comment".to_owned(),
        "read" | "view" | "read_file" | "open" if notes => "Reading its notes".to_owned(),
        "read" | "view" | "read_file" | "open" => file.map_or_else(
            || "Reading files".to_owned(),
            |file| format!("Reading {file}"),
        ),
        "write" | "edit" | "multiedit" | "create" | "str_replace" | "apply_patch"
        | "write_file" | "edit_file" => file.map_or_else(
            || "Writing files".to_owned(),
            |file| format!("Writing {file}"),
        ),
        "grep" | "glob" | "ls" | "search" | "find" | "list" | "list_files" => {
            "Looking through the repo".to_owned()
        }
        "bash" | "shell" | "run" => detail.map_or_else(
            || "Running a command".to_owned(),
            |command| command_line(command, None),
        ),
        "websearch" | "web_search" => "Searching the web".to_owned(),
        "webfetch" | "fetch" => "Reading a web page".to_owned(),
        "todowrite" | "update_plan" => "Planning".to_owned(),
        other => format!("Using {}", other.replace('_', " ")),
    };
    Some(line)
}

/// A command's text without the shell it's wrapped in: `bash -lc 'tsc'` as `tsc`.
fn unwrapped(command: &str) -> &str {
    let mut text = command.trim();
    for shell in ["/bin/bash", "/bin/zsh", "/bin/sh", "bash", "zsh", "sh"] {
        for flag in [" -lc ", " -c "] {
            if let Some(rest) = text
                .strip_prefix(shell)
                .and_then(|rest| rest.strip_prefix(flag))
            {
                text = rest.trim();
            }
        }
    }
    for quote in ['\'', '"'] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner.trim();
        }
    }
    text
}

/// One simple command in a shell line: its words, without redirects, the
/// files it writes, and the text a heredoc feeds it.
#[derive(Debug, Default)]
struct Step {
    words: Vec<String>,
    writes: Vec<String>,
    body: String,
}

/// Where a heredoc that starts on `line` ends: its delimiter.
fn heredoc_end(line: &str) -> Option<String> {
    let at = line
        .find("<<")
        .filter(|at| !line.get(*at..).is_some_and(|rest| rest.starts_with("<<<")))?;
    let rest = line
        .get(at.saturating_add(2)..)?
        .trim_start_matches('-')
        .trim_start();
    let end: String = rest
        .split_whitespace()
        .next()?
        .trim_matches(['\'', '"'])
        .chars()
        .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
        .collect();
    Some(end).filter(|end| !end.is_empty())
}

/// The steps of a shell command. A heredoc's lines are a file's contents
/// or a script's, not commands, so they're kept apart as its step's body.
fn steps(text: &str) -> Vec<Step> {
    let mut lines = text.lines();
    let mut out = Vec::new();
    while let Some(line) = lines.next() {
        let mut body = String::new();
        if let Some(end) = heredoc_end(line) {
            for inner in lines.by_ref() {
                if inner.trim() == end {
                    break;
                }
                body.push_str(inner);
                body.push('\n');
            }
        }
        let line = line.replace("&&", ";").replace("||", ";");
        for part in line.split([';', '|']) {
            let mut step = Step {
                body: body.clone(),
                ..Step::default()
            };
            let mut words = part
                .split_whitespace()
                .map(|word| word.trim_matches(['\'', '"']).to_owned());
            while let Some(word) = words.next() {
                if word == "<<" || word == "<<-" {
                    let _delimiter = words.next();
                    continue;
                }
                if word.starts_with("<<") {
                    continue;
                }
                let target = if word == ">" || word == ">>" {
                    words.next()
                } else if let Some(target) =
                    word.strip_prefix(">>").or_else(|| word.strip_prefix('>'))
                {
                    Some(target.to_owned())
                } else if word.split_once('>').is_some_and(|(fd, _)| {
                    fd.chars()
                        .all(|letter| letter.is_ascii_digit() || letter == '&')
                }) {
                    continue; // 2>/dev/null, 2>&1, &>log
                } else {
                    step.words.push(word);
                    continue;
                };
                if let Some(target) = target.filter(|target| {
                    !target.is_empty() && target != "/dev/null" && !target.starts_with('&')
                }) {
                    step.writes.push(target);
                }
            }
            out.push(step);
        }
    }
    out
}

/// Words that start a step without being what it runs.
const LEADING: &[&str] = &["do", "then", "else", "elif", "!", "time", "command"];
/// Programs that say nothing of the work: the shell's plumbing.
const PLUMBING: &[&str] = &[
    "done", "fi", "for", "while", "until", "if", "case", "esac", "echo", "printf", "cd", "set",
    "export", "source", ".", "true", "false", "sleep", "wc", "sort", "uniq", "cut", "tr", "xargs",
    "test", "[", "read", "mkdir", "touch", "pwd", "which", "clear",
];
const RUNNERS: &[&str] = &["pnpm", "npm", "yarn", "bun", "npx", "bunx", "pnpx"];
const READERS: &[&str] = &["cat", "head", "tail", "sed", "nl", "bat", "less", "more"];
const SEARCHERS: &[&str] = &["rg", "grep", "find", "ls", "fd", "tree", "ag"];
const INTERPRETERS: &[&str] = &["python", "python3", "node", "ruby", "perl", "bun", "deno"];

/// What one step does, from the program it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Doing {
    Writing(String),
    Editing(String),
    Types,
    Lint,
    Install,
    Fetch { routes: bool },
    Read(Option<String>),
    Search,
    Other(String),
}

/// A word that names a file: not a flag, a variable or a pattern.
fn file_like(word: &str) -> bool {
    !word.starts_with('-')
        && !word.contains(['$', '*', '{', '?'])
        && (word.contains('/') || word.contains('.'))
}

/// The file a script fed by a heredoc writes, if it writes one.
fn edited_by_script(body: &str) -> Option<String> {
    let writes = [
        "\"w\"",
        "'w'",
        ".write(",
        "write_text(",
        "writeFileSync(",
        "writeFile(",
    ]
    .iter()
    .any(|marker| body.contains(marker));
    if !writes {
        return None;
    }
    body.split(['"', '\''])
        .skip(1)
        .step_by(2)
        .find(|quoted| file_like(quoted) && !quoted.contains(' '))
        .map(|file| base(file).to_owned())
}

fn doing(step: &Step) -> Option<Doing> {
    if let Some(file) = step.writes.last() {
        return Some(Doing::Writing(base(file).to_owned()));
    }
    let mut words = step.words.iter().map(String::as_str).skip_while(|word| {
        LEADING.contains(word)
            || word.split_once('=').is_some_and(|(name, _)| {
                !name.is_empty()
                    && name
                        .chars()
                        .all(|letter| letter.is_alphanumeric() || letter == '_')
            })
    });
    let program = base(words.next()?).to_lowercase();
    let rest: Vec<&str> = words.collect();
    if PLUMBING.contains(&program.as_str()) {
        return None;
    }
    // What a package runner runs: `pnpm exec tsc`, `pnpm lint`, `npx eslint`.
    let (tool, after) = if RUNNERS.contains(&program.as_str()) {
        let mut after = rest.iter().copied().skip_while(|word| {
            word.starts_with('-') || ["exec", "run", "dlx", "x", "--"].contains(word)
        });
        (
            after.next().map_or_else(String::new, str::to_lowercase),
            after.collect::<Vec<_>>(),
        )
    } else {
        (program.clone(), rest.clone())
    };
    let tool = tool.as_str();
    if program == "tee" {
        return rest
            .iter()
            .rev()
            .find(|word| !word.starts_with('-'))
            .map(|file| Doing::Writing(base(file).to_owned()));
    }
    if INTERPRETERS.contains(&program.as_str())
        && let Some(file) = edited_by_script(&step.body)
    {
        return Some(Doing::Editing(file));
    }
    if ["tsc", "vue-tsc", "svelte-check"].contains(&tool)
        || ["typecheck", "type-check", "check-types", "types:check"]
            .iter()
            .any(|name| tool.contains(name))
    {
        return Some(Doing::Types);
    }
    if ["eslint", "biome", "oxlint", "stylelint", "lint"].contains(&tool)
        || tool.starts_with("lint:")
        || (tool == "next" && after.first() == Some(&"lint"))
    {
        return Some(Doing::Lint);
    }
    if RUNNERS.contains(&program.as_str()) && ["install", "i", "add", "ci"].contains(&tool) {
        return Some(Doing::Install);
    }
    if ["curl", "wget"].contains(&tool) {
        return Some(Doing::Fetch {
            routes: rest.iter().any(|word| word.contains("/mergetray")),
        });
    }
    if READERS.contains(&tool) {
        // With nothing named, it only filters what's piped to it. (`1,200p`
        // is a line range for sed, not a name.)
        let range = |word: &str| {
            word.chars()
                .all(|letter| letter.is_ascii_digit() || matches!(letter, ',' | 'p'))
        };
        if rest.iter().all(|word| word.starts_with('-') || range(word)) {
            return None;
        }
        return Some(Doing::Read(
            rest.iter()
                .find(|word| file_like(word))
                .map(|file| base(file).to_owned()),
        ));
    }
    if SEARCHERS.contains(&tool)
        || (tool == "git"
            && after
                .first()
                .is_some_and(|verb| ["ls-files", "grep"].contains(verb)))
    {
        return Some(Doing::Search);
    }
    Some(Doing::Other(program))
}

/// A command by what it does: the file it writes, the check it runs, else
/// the agent's own words for it, else what it reads or looks through.
fn command_line(command: &str, description: Option<&str>) -> String {
    let done: Vec<Doing> = steps(unwrapped(command)).iter().filter_map(doing).collect();
    let any = |wanted: &dyn Fn(&Doing) -> bool| done.iter().any(wanted);
    if let Some(changed) = done.iter().rev().find_map(|each| match each {
        Doing::Writing(file) => Some(format!("Writing {file}")),
        Doing::Editing(file) => Some(format!("Editing {file}")),
        Doing::Types
        | Doing::Lint
        | Doing::Install
        | Doing::Fetch { .. }
        | Doing::Read(_)
        | Doing::Search
        | Doing::Other(_) => None,
    }) {
        return changed;
    }
    if any(&|each| *each == Doing::Types) {
        return "Checking types".to_owned();
    }
    if any(&|each| *each == Doing::Lint) {
        return "Linting".to_owned();
    }
    if any(&|each| *each == Doing::Install) {
        return "Installing packages".to_owned();
    }
    if any(&|each| *each == Doing::Fetch { routes: true }) {
        return "Checking routes".to_owned();
    }
    if any(&|each| *each == Doing::Fetch { routes: false }) {
        return "Checking the page".to_owned();
    }
    if let Some(said) = description.map(str::trim).filter(|said| !said.is_empty()) {
        return short(said);
    }
    if let Some(file) = done.iter().rev().find_map(|each| match each {
        Doing::Read(Some(file)) => Some(file),
        Doing::Read(None)
        | Doing::Writing(_)
        | Doing::Editing(_)
        | Doing::Types
        | Doing::Lint
        | Doing::Install
        | Doing::Fetch { .. }
        | Doing::Search
        | Doing::Other(_) => None,
    }) {
        return format!("Reading {file}");
    }
    if any(&|each| matches!(each, Doing::Read(None))) {
        return "Reading files".to_owned();
    }
    if any(&|each| *each == Doing::Search) {
        return "Looking through the repo".to_owned();
    }
    done.iter()
        .find_map(|each| match each {
            Doing::Other(program) => Some(format!("Running {program}")),
            Doing::Writing(_)
            | Doing::Editing(_)
            | Doing::Types
            | Doing::Lint
            | Doing::Install
            | Doing::Fetch { .. }
            | Doing::Read(_)
            | Doing::Search => None,
        })
        .unwrap_or_else(|| "Running a command".to_owned())
}

/// The quoted value after `key:` in `text`.
fn quoted(text: &str, key: &str) -> Option<String> {
    text.match_indices(key).find_map(|(at, _)| {
        let rest = text.get(at.saturating_add(key.len())..)?.trim_start();
        let rest = rest.strip_prefix(':')?.trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|quote| matches!(quote, '"' | '\'' | '`'))?;
        let body = rest.get(quote.len_utf8()..)?;
        body.find(quote)
            .and_then(|end| body.get(..end))
            .map(str::to_owned)
    })
}

/// `WithIcon` as `with-icon`, `StatusDot` as `status-dot`.
fn kebab(name: &str) -> String {
    let letters: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (at, letter) in letters.iter().enumerate() {
        let before = at.checked_sub(1).and_then(|before| letters.get(before));
        let after = letters.get(at.saturating_add(1));
        let starts_word = letter.is_uppercase()
            && before.is_some_and(|before| {
                before.is_lowercase()
                    || before.is_ascii_digit()
                    || (before.is_uppercase() && after.is_some_and(|after| after.is_lowercase()))
            });
        if starts_word || (matches!(letter, '_' | ' ') && !out.is_empty()) {
            out.push('-');
        }
        if letter.is_alphanumeric() || *letter == '-' {
            out.extend(letter.to_lowercase());
        }
    }
    out
}

/// The component a `*.design.tsx` file describes, at `relative` from the
/// repository's root; `None` until the file reads as a whole module.
pub(crate) fn read_design_file(relative: &str, source: &str) -> Option<LandedComponent> {
    // Whole: every string, comment, bracket and JSX element closes, and it
    // doesn't end on something waiting for more, such as an arrow's body.
    if !crate::module_complete::is_whole_module(source) {
        return None;
    }
    let meta = source
        .find("export const meta")
        .and_then(|at| source.get(at..))?;
    // Only meta's own lines, up to the next export.
    let meta = meta
        .get(1..)
        .and_then(|rest| rest.find("\nexport "))
        .and_then(|until| meta.get(..until.saturating_add(1)))
        .unwrap_or(meta);
    let name = quoted(meta, "component").filter(|name| !name.is_empty())?;
    let examples: Vec<LandedExample> = source
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let rest = line
                .strip_prefix("export const ")
                .or_else(|| line.strip_prefix("export function "))?;
            let example: String = rest
                .chars()
                .take_while(|letter| letter.is_alphanumeric() || *letter == '_')
                .collect();
            example
                .chars()
                .next()
                .is_some_and(char::is_uppercase)
                .then(|| LandedExample {
                    slug: kebab(&example),
                    name: example,
                })
        })
        .collect();
    if examples.is_empty() {
        return None;
    }
    let path = Path::new(relative);
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|folder| folder.to_str())
        .unwrap_or_default()
        .to_owned();
    let file = quoted(meta, "file")
        .filter(|file| !file.is_empty())
        .unwrap_or_else(|| relative.replacen(".design.", ".", 1));
    Some(LandedComponent {
        slug: kebab(&name),
        name,
        folder,
        file,
        examples,
    })
}

/// Every landed component in the checkout at `root`, in the order they landed.
pub(crate) fn landed(root: &Path) -> Vec<LandedComponent> {
    let mut files = Vec::new();
    crate::design_sniff::walk(root, 0, &mut files);
    let mut found: Vec<(std::time::SystemTime, String, LandedComponent)> = files
        .into_iter()
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".design.tsx") || name.ends_with(".design.jsx"))
        })
        .filter_map(|path| {
            let relative = path
                .strip_prefix(root)
                .ok()?
                .iter()
                .filter_map(|part| part.to_str())
                .collect::<Vec<_>>()
                .join("/");
            let source = std::fs::read_to_string(&path).ok()?;
            let landed_at = std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()?;
            let component = read_design_file(&relative, &source)?;
            Some((landed_at, relative, component))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    found
        .into_iter()
        .map(|(_, _, component)| component)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use crate::sessions::{FileChangeSummary, ItemStatus};

    use super::*;

    fn tool(name: &str, detail: &str) -> SessionItem {
        SessionItem::ToolCall {
            name: name.to_owned(),
            status: ItemStatus::Completed,
            detail: Some(detail.to_owned()),
        }
    }

    fn command(text: &str, description: Option<&str>) -> SessionItem {
        SessionItem::Command {
            command: text.to_owned(),
            description: description.map(str::to_owned),
            cwd: "/repo".to_owned(),
            status: ItemStatus::Completed,
            exit_code: Some(0),
            output: String::new(),
            output_truncated: false,
        }
    }

    fn change(path: &str, kind: FileChangeKind) -> SessionItem {
        SessionItem::FileChange {
            changes: vec![FileChangeSummary {
                path: path.to_owned(),
                kind,
                additions: 10,
                deletions: 0,
                diff: None,
            }],
            status: ItemStatus::Completed,
        }
    }

    fn line(item: &SessionItem) -> Option<String> {
        status_line(item)
    }

    #[test]
    fn a_tool_call_reads_as_what_it_does_to_which_file() {
        assert_eq!(
            line(&tool("Read", "/repo/src/components/ui/button.tsx")).as_deref(),
            Some("Reading button.tsx")
        );
        for writer in ["Write", "Edit", "MultiEdit", "write", "edit"] {
            assert_eq!(
                line(&tool(writer, "/repo/src/components/ui/card.design.tsx")).as_deref(),
                Some("Writing card.design.tsx"),
                "{writer}"
            );
        }
        for search in ["Grep", "Glob", "LS", "search"] {
            assert_eq!(
                line(&tool(search, "**/*.tsx")).as_deref(),
                Some("Looking through the repo"),
                "{search}"
            );
        }
    }

    #[test]
    fn restarting_the_preview_reads_as_that_from_any_agent() {
        for name in [
            "restart_preview",
            "mcp__mergetray__restart_preview",
            "mergetray.restart_preview",
        ] {
            assert_eq!(
                line(&tool(name, "")).as_deref(),
                Some("Restarting preview"),
                "{name}"
            );
        }
    }

    #[test]
    fn another_tool_reads_as_its_own_name_in_words() {
        assert_eq!(
            line(&tool("mcp__linear__create_issue", "")).as_deref(),
            Some("Using create issue")
        );
    }

    #[test]
    fn mergetrays_own_tools_read_as_what_they_do_from_any_agent() {
        for (name, expected) in [
            ("mcp__mergetray__read_context", "Reading the context doc"),
            ("mergetray.edit_context", "Updating the context doc"),
            ("add_context_comment", "Commenting on the context doc"),
            (
                "mcp__mergetray__list_context_comments",
                "Reading the context comments",
            ),
            ("mcp__mergetray__start_building", "Starting the build"),
            ("mcp__mergetray__get_stream", "Checking the stream"),
            (
                "mcp__mergetray__get_stream_git_status",
                "Checking the stream's Git status",
            ),
            (
                "mcp__mergetray__get_pull_request",
                "Checking the pull request",
            ),
            (
                "mcp__mergetray__list_review_comments",
                "Reading the review comments",
            ),
            (
                "mcp__mergetray__update_review_comment",
                "Updating a review comment",
            ),
        ] {
            assert_eq!(line(&tool(name, "")).as_deref(), Some(expected), "{name}");
        }
    }

    #[test]
    fn a_command_reads_as_what_it_checks_or_reads() {
        for (text, expected) in [
            ("pnpm exec tsc --noEmit", "Checking types"),
            ("bash -lc 'pnpm typecheck'", "Checking types"),
            ("pnpm exec eslint src/components/ui", "Linting"),
            (
                "curl -s http://127.0.0.1:3000/mergetray/library.json",
                "Checking routes",
            ),
            ("curl -sI http://127.0.0.1:3000/", "Checking the page"),
            (
                "sed -n '1,200p' src/components/ui/button.tsx",
                "Reading button.tsx",
            ),
            (
                "bash -lc \"cat src/components/ui/badge.tsx\"",
                "Reading badge.tsx",
            ),
            ("cd /repo && rg -n cva src", "Looking through the repo"),
            ("ls src/components/ui | head", "Looking through the repo"),
            ("pnpm install", "Installing packages"),
        ] {
            assert_eq!(
                line(&command(text, None)).as_deref(),
                Some(expected),
                "{text}"
            );
        }
    }

    // Commands as Claude Code ran them in real design-system sessions.
    #[test]
    fn a_file_written_with_a_heredoc_reads_as_writing_it_not_as_its_contents() {
        let written = "cat > src/components/ui/card.design.tsx <<'EOF'\nimport type { Meta } from \"../../../.mergetray/types\"\nimport { Badge } from \"./badge\"\n\nexport const meta: Meta = { component: \"Card\", props: {} }\n// grep, ls and eslint in the body say nothing\nexport const Default = () => <Card>Pass 12</Card>\nEOF\n. /tmp/mt-register.sh && register CardDesign ui \"@/components/ui/card.design\"; grep -n \"ui:\" .mergetray/library.ts";
        assert_eq!(
            line(&command(written, None)).as_deref(),
            Some("Writing card.design.tsx")
        );
        let appended = "cat <<\"EOF\" >> .mergetray/library.ts\nexport {}\nEOF";
        assert_eq!(
            line(&command(appended, None)).as_deref(),
            Some("Writing library.ts")
        );
        assert_eq!(
            line(&command(
                "printf '%s' x | tee src/components/ui/tabs.design.tsx",
                None
            ))
            .as_deref(),
            Some("Writing tabs.design.tsx")
        );
    }

    #[test]
    fn a_config_file_named_after_a_tool_isnt_that_tool_running() {
        // Reading eslint.config.mjs is reading, not linting.
        let reading = "ls node_modules/next/dist/docs/ node_modules/next/dist/docs/*; grep -ril \"generateStaticParams\" node_modules/next/dist/docs | head; cat tsconfig.json eslint.config.mjs; cat src/lib/utils.ts";
        assert_eq!(
            line(&command(reading, None)).as_deref(),
            Some("Reading utils.ts")
        );
        assert_eq!(
            line(&command(reading, Some("Inspect Next docs and configs"))).as_deref(),
            Some("Inspect Next docs and configs")
        );
        assert_eq!(
            line(&command("pnpm lint && pnpm exec tsc --noEmit", None)).as_deref(),
            Some("Checking types")
        );
        assert_eq!(
            line(&command("npx next lint", None)).as_deref(),
            Some("Linting")
        );
    }

    #[test]
    fn redirects_loops_and_echoes_are_not_what_a_command_does() {
        assert_eq!(
            line(&command("git ls-files | grep -v '^public/' && cat package.json next.config.* tsconfig.json components.json 2>/dev/null", None)).as_deref(),
            Some("Reading package.json")
        );
        assert_eq!(
            line(&command("for f in src/components/ui/*.tsx; do echo \"=== $f\"; cat $f; done; ls node_modules >/dev/null && echo has_nm", None)).as_deref(),
            Some("Reading files")
        );
        assert_eq!(
            line(&command("echo done", None)).as_deref(),
            Some("Running a command")
        );
    }

    #[test]
    fn a_script_that_edits_a_file_reads_as_editing_it() {
        let script = "python3 - <<'EOF'\nimport re\np=\".mergetray/library.ts\"\ns=open(p).read()\nopen(p, \"w\").write(s)\nEOF";
        assert_eq!(
            line(&command(script, None)).as_deref(),
            Some("Editing library.ts")
        );
    }

    #[test]
    fn the_agents_own_bookkeeping_says_nothing() {
        assert_eq!(
            line(&tool(
                "ToolSearch",
                "select:mcp__mergetray__restart_preview"
            )),
            None
        );
        assert_eq!(
            line(&tool(
                "Read",
                "/Users/me/.claude/projects/-Users-me-repo/7932d…"
            ))
            .as_deref(),
            Some("Reading its notes")
        );
    }

    #[test]
    fn an_unknown_command_reads_as_the_agents_own_words_or_its_program() {
        assert_eq!(
            line(&command(
                "node scripts/x.mjs",
                Some("Generate the icon list")
            ))
            .as_deref(),
            Some("Generate the icon list")
        );
        assert_eq!(
            line(&command("node scripts/x.mjs", None)).as_deref(),
            Some("Running node")
        );
    }

    #[test]
    fn a_file_change_reads_as_writing_editing_or_removing_it() {
        assert_eq!(
            line(&change(
                "src/components/ui/card.design.tsx",
                FileChangeKind::Add
            ))
            .as_deref(),
            Some("Writing card.design.tsx")
        );
        assert_eq!(
            line(&change(".mergetray/library.ts", FileChangeKind::Update)).as_deref(),
            Some("Editing library.ts")
        );
        assert_eq!(
            line(&change("old.tsx", FileChangeKind::Delete)).as_deref(),
            Some("Removing old.tsx")
        );
    }

    #[test]
    fn a_message_reads_as_its_first_sentence_kept_short() {
        assert_eq!(
            line(&SessionItem::AgentMessage {
                text: "I'll look at the ui folder first. Then the rest.".to_owned(),
                final_answer: false,
            })
            .as_deref(),
            Some("I'll look at the ui folder first")
        );
        let long = line(&SessionItem::AgentMessage {
            text: "word ".repeat(40),
            final_answer: false,
        })
        .unwrap();
        assert!(long.chars().count() <= 60 && long.ends_with('…'), "{long}");
        // A dot inside a name or path doesn't end the sentence.
        assert_eq!(
            line(&SessionItem::AgentMessage {
                text: "Reading the Next.js docs first. Then `.mergetray/`.".to_owned(),
                final_answer: false,
            })
            .as_deref(),
            Some("Reading the Next.js docs first")
        );
        assert_eq!(
            line(&SessionItem::Reasoning {
                summary: "Hmm".to_owned()
            })
            .as_deref(),
            Some("Thinking")
        );
    }

    #[test]
    fn items_that_say_nothing_about_the_work_have_no_line() {
        assert_eq!(
            line(&SessionItem::UserMessage {
                text: "go".to_owned()
            }),
            None
        );
        assert_eq!(
            line(&SessionItem::TurnDiff {
                changes: Vec::new()
            }),
            None
        );
    }

    #[test]
    fn the_state_follows_the_session_then_the_restart() {
        use DesignState::{Done, Failed, Restarting, Waiting, Working};
        assert_eq!(state_of(SessionState::Starting, false, true), Working);
        assert_eq!(state_of(SessionState::Working, false, true), Working);
        assert_eq!(
            state_of(SessionState::WaitingForApproval, false, true),
            Waiting
        );
        assert_eq!(
            state_of(SessionState::WaitingForInput, false, true),
            Waiting
        );
        assert_eq!(state_of(SessionState::Idle, false, true), Restarting);
        assert_eq!(state_of(SessionState::Idle, false, false), Done);
        assert_eq!(state_of(SessionState::Failed, false, false), Failed);
        assert_eq!(state_of(SessionState::Interrupted, false, false), Failed);
        // Ended by a person while it worked: it didn't finish.
        assert_eq!(state_of(SessionState::Working, true, false), Failed);
        assert_eq!(state_of(SessionState::Idle, true, false), Done);
    }

    const BUTTON: &str = r#"import { Button } from "./button";
import type { Meta } from "../../../.mergetray/types";

export const meta: Meta = {
  component: "Button",
  file: "src/components/ui/button.tsx",
  props: { variant: { type: "select", options: ["default", "outline"], default: "default" } },
};

export const Default = () => <Button>Launch</Button>;
export const WithIcon = () => <Button variant="outline">Don't wait (2)</Button>;
"#;

    #[test]
    fn a_whole_design_file_is_a_landed_component() {
        let found = read_design_file("src/components/ui/button.design.tsx", BUTTON).unwrap();
        assert_eq!(
            found,
            LandedComponent {
                name: "Button".to_owned(),
                folder: "ui".to_owned(),
                slug: "button".to_owned(),
                file: "src/components/ui/button.tsx".to_owned(),
                examples: vec![
                    LandedExample {
                        name: "Default".to_owned(),
                        slug: "default".to_owned()
                    },
                    LandedExample {
                        name: "WithIcon".to_owned(),
                        slug: "with-icon".to_owned()
                    },
                ],
            }
        );
    }

    #[test]
    fn a_half_written_design_file_has_not_landed() {
        // Cut anywhere before the end: inside meta, between examples' brackets.
        for cut in [
            40,
            BUTTON.find("props").unwrap(),
            BUTTON.find("<Button>").unwrap(),
        ] {
            assert_eq!(
                read_design_file(
                    "src/components/ui/button.design.tsx",
                    BUTTON.get(..cut).unwrap()
                ),
                None,
                "cut at {cut}"
            );
        }
        // Meta with no example yet, or no meta at all.
        let meta_only = BUTTON
            .get(..BUTTON.find("export const Default").unwrap())
            .unwrap();
        assert_eq!(read_design_file("a/button.design.tsx", meta_only), None);
        assert_eq!(read_design_file("a/button.design.tsx", ""), None);
    }

    const META: &str = "export const meta = { component: \"Button\", props: {} };\n";

    fn lands(body: &str) -> bool {
        read_design_file(
            "src/components/ui/button.design.tsx",
            &format!("{META}{body}"),
        )
        .is_some()
    }

    #[test]
    fn an_unclosed_jsx_element_has_not_landed() {
        assert!(!lands("export const Default = () => <Button>"));
        assert!(!lands("export const Default = () => <Button>Launch"));
        assert!(!lands(
            "export const Default = () => <Button>Launch</Button"
        ));
        assert!(!lands(
            "export const Default = () => <Card><Button>Go</Button>"
        ));
        assert!(lands(
            "export const Default = () => <Card><Button>Go</Button></Card>"
        ));
        assert!(lands("export const Default = () => <><Button /></>;"));
    }

    #[test]
    fn a_whole_module_with_a_trailing_comment_has_landed() {
        assert!(lands(
            "export const Default = () => <Button>Launch</Button>;\n// finished\n"
        ));
        assert!(lands(
            "export const Default = () => <Button>Launch</Button>;\n/* the end ( { */\n"
        ));
    }

    #[test]
    fn jsx_text_may_hold_unmatched_brackets_and_apostrophes() {
        assert!(lands(
            "export const Default = () => <Button>Don't wait (2</Button>;\n"
        ));
        assert!(lands(
            "export const Default = () => <Button title=\"it's {\">Go ] }</Button>"
        ));
        assert!(lands(
            "export const Default = () => (\n  <Button onClick={() => alert(\"(\")}>{\"}\"} [</Button>\n);\n"
        ));
        assert!(lands(
            "export const Default = () => <Button>{`a ${\"b\"} c`}</Button>;\n"
        ));
        assert!(lands(
            "const pattern = /[\"'(]/g;\nexport const Default = () => <Button>{1 / 2}</Button>;\n"
        ));
        // A generic arrow's `<T,>` is no tag.
        assert!(lands(
            "export const Default = <T,>(value: T) => <Button>{String(value)}</Button>;\n"
        ));
        assert!(lands(
            "export function Default() {\n  const items: Array<string> = [];\n  return items.length < 2 ? <Button /> : null;\n}\n"
        ));
        // Nor is `<T extends ...>`.
        assert!(lands(
            "export const Default = <T extends unknown>(value: T) => <Button>{String(value)}</Button>;\n"
        ));
        assert!(lands(
            "export const Default = <T extends Record<string, number>>(value: T) => <Button />;\n"
        ));
        // An attribute named `extends` is still a tag.
        assert!(!lands(
            "export const Default = () => <Button extends=\"x\">"
        ));
    }

    #[test]
    fn a_module_without_semicolons_may_end_on_a_type() {
        assert!(lands(
            "export const Default = () => <Button />\nexport const sizes = [\"sm\", \"lg\"] as const\n"
        ));
        assert!(lands(
            "export const Default = () => <Button />\nexport const options = { size: \"sm\" } as const"
        ));
        assert!(lands(
            "export const Default = () => <Button />\ntype P = ComponentProps<typeof Button>\n"
        ));
        assert!(lands(
            "export const Default = () => <Button />\ntype P = Partial<ComponentProps<typeof Button>>\n"
        ));
        assert!(!lands(
            "export const Default = () => <Button />\nexport const sizes = [\"sm\"] as\n"
        ));
        assert!(!lands(
            "export const Default = () => <Button />\nconst big = sizes.length >\n"
        ));
        assert!(!lands(
            "export const Default = () => <Button />\nconst a = b < c\nconst big = d >\n"
        ));
    }

    #[test]
    fn a_file_cut_off_partway_has_not_landed() {
        for body in [
            "export const Default = () => <Button label=\"Laun",
            "export const Default = () => <Button>{\"Laun",
            "export const Default = () => <Button>{`Launch ${count",
            "export const Default = () => <Button>{`Launch`}</Button>;\nconst x = `a",
            "export const Default = () => <Button>Go</Button>;\n/* still writing",
            "export const Default = () => <Button variant",
            "export const Default = () => <Button variant=\"outline\"",
            "export const Default = () => <Button />;\nexport const WithIcon = () =>",
            "export const Default = () => <Button />;\nexport const WithIcon =",
            "export const Default = () => <Button />;\nconst list = [1,",
            "export const Default = () => <Button />;\nexport const WithIcon",
            "export const Default = () => <Button onClick={() => go(",
            "export const Default = () => <Button />;\nconst x = 'it",
        ] {
            assert!(!lands(body), "landed: {body}");
        }
    }

    #[test]
    fn a_design_file_without_its_components_path_names_the_file_beside_it() {
        let source = "export const meta = { component: \"StatusDot\", props: {} };\nexport function Live() { return <StatusDot />; }\n";
        let found = read_design_file("src/components/status-dot.design.tsx", source).unwrap();
        assert_eq!(found.slug, "status-dot");
        assert_eq!(found.folder, "components");
        assert_eq!(found.file, "src/components/status-dot.tsx");
        assert_eq!(found.examples[0].slug, "live");
    }

    fn checkout(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("mergetray-progress-{}-{name}", std::process::id()));
        let _gone = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("src/components/ui")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/lib")).unwrap();
        root
    }

    fn put(root: &Path, relative: &str, source: &str, at: u64) {
        let path = root.join(relative);
        std::fs::write(&path, source).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + at))
            .unwrap();
    }

    #[test]
    fn the_checkout_counts_whole_design_files_in_the_order_they_landed() {
        let root = checkout("order");
        put(
            &root,
            "src/components/ui/card.design.tsx",
            &BUTTON.replace("Button", "Card").replace("button", "card"),
            2,
        );
        put(&root, "src/components/ui/button.design.tsx", BUTTON, 1);
        // Still being written, and someone else's.
        put(
            &root,
            "src/components/ui/badge.design.tsx",
            BUTTON.get(..120).unwrap(),
            3,
        );
        put(&root, "node_modules/lib/x.design.tsx", BUTTON, 0);
        put(
            &root,
            "src/components/ui/button.tsx",
            "export function Button() {}",
            0,
        );
        let names: Vec<String> = landed(&root).into_iter().map(|each| each.name).collect();
        assert_eq!(names, ["Button", "Card"]);

        // The rest of the file arrives: it lands, last.
        put(
            &root,
            "src/components/ui/badge.design.tsx",
            &BUTTON.replace("Button", "Badge").replace("button", "badge"),
            3,
        );
        let names: Vec<String> = landed(&root).into_iter().map(|each| each.name).collect();
        assert_eq!(names, ["Button", "Card", "Badge"]);
        let _gone = std::fs::remove_dir_all(&root);
    }
}
