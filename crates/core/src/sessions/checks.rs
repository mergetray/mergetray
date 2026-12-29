//! Whether a turn's own transcript shows the repository's checks passing.
//!
//! MergeTray doesn't know a repository's checks, so it recognizes common ones
//! by name. Anything it can't be sure of doesn't count: being reminded to run
//! checks that did pass costs little, and a missing reminder hides broken work.

use std::collections::BTreeSet;

use super::{ItemStatus, SessionItem};

/// Programs that only check.
const CHECKERS: &[&str] = &[
    "eslint",
    "golangci-lint",
    "jest",
    "mypy",
    "phpunit",
    "pytest",
    "rspec",
    "tox",
    "tsc",
    "vitest",
];

/// Programs whose first argument says what they do.
const SUBCOMMANDS: &[&str] = &["biome", "cargo", "go", "ruff"];

/// Programs that run the targets they're given.
const TARGETS: &[&str] = &[
    "deno",
    "dotnet",
    "gradle",
    "gradlew",
    "just",
    "make",
    "mix",
    "mvn",
    "mvnw",
    "nx",
    "rake",
    "swift",
    "task",
    "turbo",
    "xcodebuild",
];

/// Package managers, which run the package's scripts.
const PACKAGES: &[&str] = &["bun", "npm", "pnpm", "yarn"];

/// Programs that run a script file.
const INTERPRETERS: &[&str] = &["bash", "node", "python", "python3", "sh", "zsh"];

/// Words that name a check in a script, target, or subcommand.
const NAMES: &[&str] = &[
    "build",
    "check",
    "clippy",
    "eslint",
    "jest",
    "lint",
    "mypy",
    "nextest",
    "pytest",
    "ruff",
    "test",
    "tsc",
    "typecheck",
    "verify",
    "vet",
    "vitest",
];

/// Flags whose value is the next word, so isn't what the program is to do.
const VALUE_FLAGS: &[&str] = &[
    "--cwd",
    "--dir",
    "--directory",
    "--filter",
    "--prefix",
    "--project",
    "--workspace",
    "-C",
    "-F",
    "-f",
    "-p",
    "-w",
];

/// Arguments with which a check only describes itself or compiles.
const INERT: &[&str] = &[
    "--dry-run",
    "--help",
    "--list",
    "--no-run",
    "--version",
    "-h",
];

/// Arguments with which a check edits what it checks, or the results it
/// compares with.
const EDITS: &[&str] = &[
    "--fix",
    "--snapshot-update",
    "--update",
    "--update-snapshots",
    "--updateSnapshot",
    "--write",
    "-u",
];

/// Programs that only read, unless they write to a file.
const READERS: &[&str] = &[
    "[", "cat", "cut", "date", "diff", "du", "echo", "false", "file", "find", "grep", "head", "jq",
    "ls", "nl", "printf", "pwd", "rg", "sed", "sleep", "sort", "stat", "tail", "test", "tr",
    "tree", "true", "type", "uniq", "wc", "which",
];

/// Arguments with which one of those edits, or runs something else.
const READER_EDITS: &[&str] = &["-delete", "-exec", "-execdir", "-ok", "-okdir"];

/// Git commands that leave the worktree's files alone.
const GIT_READS: &[&str] = &[
    "blame",
    "diff",
    "grep",
    "log",
    "ls-files",
    "merge-base",
    "rev-parse",
    "show",
    "status",
];

/// Whether checks passed on what a turn's `items` left behind: at least one
/// ran since the last edit, or command that may have edited, and none is left
/// failing.
pub(crate) fn passed<'a>(items: impl IntoIterator<Item = &'a SessionItem>) -> bool {
    let mut any = false;
    let mut failing = BTreeSet::new();
    for item in items {
        if let SessionItem::FileChange {
            status: ItemStatus::Completed | ItemStatus::InProgress,
            ..
        } = item
        {
            any = false;
            failing.clear();
        }
        let SessionItem::Command {
            command,
            status,
            exit_code,
            ..
        } = item
        else {
            continue;
        };
        // Claude Code reports a failure in the status, without a code.
        let succeeded = *status == ItemStatus::Completed && exit_code.is_none_or(|code| code == 0);
        for step in steps(command) {
            match step.kind {
                Kind::Check { counts } if succeeded && step.reported => {
                    any |= counts;
                    let _was_failing = failing.remove(&step.key);
                }
                Kind::Check { .. } => {
                    let _new = failing.insert(step.key);
                }
                Kind::Reads => {}
                // One that was declined never ran.
                Kind::MayEdit => any &= *status == ItemStatus::Declined,
            }
        }
    }
    any && failing.is_empty()
}

/// What a command is to the checks around it.
#[derive(Clone, Copy)]
enum Kind {
    /// A check. Only one that `counts` shows the code works: a formatter's
    /// can fail, but passing says nothing about that.
    Check {
        counts: bool,
    },
    /// Leaves the worktree's files alone.
    Reads,
    MayEdit,
}

/// One command of a shell command line.
struct Step {
    kind: Kind,
    /// Where and how it ran: the folder, the environment, and the command.
    key: String,
    /// Whether the line succeeding means this ran and succeeded.
    reported: bool,
}

/// The commands a shell command line runs, in order.
fn steps(line: &str) -> Vec<Step> {
    let parts = split(line);
    // Folders and variables set earlier in the line, which later ones share.
    let mut context = String::new();
    let mut steps = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let written = part.words.join(" ");
        let start = part
            .words
            .iter()
            .position(|word| !matches!(word.as_str(), "env" | "time") && !assigns(word));
        let words: Vec<&str> = part
            .words
            .iter()
            .skip(start.unwrap_or(0))
            .map(String::as_str)
            .collect();
        let Some((program, args)) = words.split_first() else {
            continue;
        };
        if matches!(*program, "cd" | "export" | "set" | "unset") && !part.substitutes {
            context.push_str(&written);
            context.push('\n');
            continue;
        }
        let mut kind = kind(program, args);
        if part.substitutes || (part.writes && matches!(kind, Kind::Reads)) {
            kind = Kind::MayEdit;
        }
        // After `||` it may not have run. What follows it must be `&&` to the
        // end of the line, or something else decides how the line ends.
        let may_be_skipped = index
            .checked_sub(1)
            .and_then(|before| parts.get(before))
            .is_some_and(|before| before.then == Then::Or);
        let reported = !may_be_skipped
            && parts
                .iter()
                .skip(index)
                .all(|part| matches!(part.then, Then::And | Then::End));
        steps.push(Step {
            kind,
            key: format!("{context}{written}"),
            reported,
        });
    }
    steps
}

fn kind(program: &str, args: &[&str]) -> Kind {
    let name = program.rsplit('/').next().unwrap_or(program);
    let has = |list: &[&str]| args.iter().any(|arg| list.contains(arg));
    let does = positional(args);
    let first = does.first().copied().unwrap_or_default();
    if READERS.contains(&name) {
        let edits = has(READER_EDITS)
            || (name == "sort" && args.iter().any(|arg| arg.starts_with("-o")))
            || (name == "sed"
                && args
                    .iter()
                    .any(|arg| arg.starts_with("-i") || arg.starts_with("--in-place")));
        return if edits { Kind::MayEdit } else { Kind::Reads };
    }
    if name == "git" {
        return if GIT_READS.contains(&first) {
            Kind::Reads
        } else {
            Kind::MayEdit
        };
    }
    if has(EDITS) {
        return Kind::MayEdit;
    }
    if has(&["--check"]) && matches!((name, first), ("cargo", "fmt") | ("ruff", "format"))
        || (name == "prettier" && has(&["--check", "-c"]))
    {
        return Kind::Check { counts: false };
    }
    if has(INERT) {
        return Kind::MayEdit;
    }
    // Programs that run the command after them.
    let runs = match (name, first) {
        ("npx" | "bunx", _) => Some(0),
        ("uv" | "poetry", "run") | ("bundle" | "npm" | "pnpm" | "yarn", "exec") => Some(1),
        _ => None,
    };
    if let Some(skip) = runs {
        let Some(program) = does.get(skip).copied() else {
            return Kind::MayEdit;
        };
        // With its own flags, which `does` leaves out.
        let args = args.iter().skip_while(|arg| **arg != program).skip(1);
        return kind(program, &args.copied().collect::<Vec<_>>());
    }
    let checks = if CHECKERS.contains(&name) {
        true
    } else if SUBCOMMANDS.contains(&name) {
        names_check(first)
    } else if TARGETS.contains(&name) {
        does.iter().any(|target| names_check(target))
    } else if PACKAGES.contains(&name) {
        names_check(match first {
            "run" | "run-script" => does.get(1).copied().unwrap_or_default(),
            script => script,
        })
    } else if INTERPRETERS.contains(&name) {
        match args.first().copied() {
            Some("-m") => args.get(1).is_some_and(|module| names_check(module)),
            Some(script) => !script.starts_with('-') && names_check(file_name(script)),
            None => false,
        }
    } else {
        // A script of the repository's, such as `./scripts/check.sh`.
        program.contains('/') && names_check(name)
    };
    if checks {
        Kind::Check { counts: true }
    } else {
        Kind::MayEdit
    }
}

/// `args` without flags, the values of [`VALUE_FLAGS`], variables, and a
/// toolchain (`cargo +nightly`).
fn positional<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        if VALUE_FLAGS.contains(&arg) {
            let _value = args.next();
        } else if !arg.starts_with(['-', '+']) && !assigns(arg) {
            found.push(arg);
        }
    }
    found
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `word` sets a variable, like `CI=1`.
fn assigns(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

fn names_check(word: &str) -> bool {
    word.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| NAMES.contains(&part.to_ascii_lowercase().as_str()))
}

/// What joins a command to the next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Then {
    /// `&&`, which passes every failure on.
    And,
    /// `||`
    Or,
    /// `;`, `|`, `&`, or a new line.
    Other,
    End,
}

/// One command of a line, as the shell would split it.
struct Part {
    words: Vec<String>,
    /// Sends output to a file.
    writes: bool,
    /// Runs another command inside this one (`$(…)` or backquotes).
    substitutes: bool,
    then: Then,
}

/// Splits a line into commands, minding quotes. It isn't a whole shell: what
/// it doesn't know, such as `if`, reads as a program nobody recognizes.
fn split(line: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut part = Part::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    // The next word is where output goes.
    let mut target = false;
    // What ends the command being run inside this one, and how many
    // parentheses are open in it. All of it belongs to this command.
    let mut inside: Option<(char, u32)> = None;
    let mut chars = line.trim().chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        if let Some((end, open)) = &mut inside {
            match c {
                '(' => *open = open.saturating_add(1),
                ')' => *open = open.saturating_sub(1),
                _ => {}
            }
            if c == *end && (c == '`' || *open == 0) {
                inside = None;
            }
            word.get_or_insert_default().push(c);
            continue;
        }
        if quote != Some('\'') && (c == '`' || (c == '$' && next == Some('('))) {
            part.substitutes = true;
            inside = Some((if c == '`' { c } else { ')' }, 0));
            word.get_or_insert_default().push(c);
            continue;
        }
        match (quote, c) {
            (Some(open), _) if c == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                let _started = word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => {
                if let Some(escaped) = chars.next().filter(|escaped| *escaped != '\n') {
                    word.get_or_insert_default().push(escaped);
                }
            }
            (None, '>') => {
                // A number right before it says which output: `2>`.
                let output = word
                    .take_if(|word| word.chars().all(|c| c.is_ascii_digit()))
                    .is_some();
                if !output {
                    part.end_word(&mut word, &mut target);
                }
                target = true;
                while chars
                    .next_if(|next| matches!(next, '>' | '&' | '|'))
                    .is_some()
                {}
            }
            // `&>` sends both outputs.
            (None, '&') if next == Some('>') => {}
            (None, '&' | '|' | ';' | '\n') => {
                part.end_word(&mut word, &mut target);
                let twice = chars.next_if_eq(&c).is_some();
                part.then = match (c, twice) {
                    ('&', true) => Then::And,
                    ('|', true) => Then::Or,
                    _ => Then::Other,
                };
                parts.push(std::mem::replace(&mut part, Part::new()));
            }
            (None, c) if c.is_whitespace() => part.end_word(&mut word, &mut target),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    part.end_word(&mut word, &mut target);
    parts.push(part);
    parts
}

impl Part {
    fn new() -> Self {
        Self {
            words: Vec::new(),
            writes: false,
            substitutes: false,
            then: Then::End,
        }
    }

    fn end_word(&mut self, word: &mut Option<String>, target: &mut bool) {
        let Some(word) = word.take() else {
            return;
        };
        if std::mem::take(target) {
            // `2>&1` goes to another output, not a file.
            let nowhere = word == "/dev/null" || word.chars().all(|c| c.is_ascii_digit());
            self.writes |= !nowhere;
        } else {
            self.words.push(word);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::ItemStatus;

    fn ran(command: &str, status: ItemStatus, exit_code: Option<i32>) -> SessionItem {
        SessionItem::Command {
            command: command.to_owned(),
            description: None,
            cwd: "/w".to_owned(),
            status,
            exit_code,
            output: String::new(),
            output_truncated: false,
        }
    }

    fn ok(command: &str) -> SessionItem {
        ran(command, ItemStatus::Completed, Some(0))
    }

    fn edit(status: ItemStatus) -> SessionItem {
        SessionItem::FileChange {
            changes: Vec::new(),
            status,
        }
    }

    #[test]
    fn a_check_that_passed_counts() {
        for command in [
            "cargo test -p core",
            "cargo +nightly clippy --all-targets",
            "cd apps/desktop && pnpm test",
            "pnpm --filter desktop run type-check",
            "RUST_BACKTRACE=1 cargo nextest run",
            "npx tsc --noEmit",
            "./scripts/check.sh --changed",
            "bash scripts/test.sh",
            "python3 -m pytest tests",
            "/usr/bin/make lint",
            "go vet ./...",
            "uv run pytest -q",
            "npm run test -- --watch=false",
            "make -C app test",
            "./node_modules/.bin/eslint .",
            "cd app; cargo test",
            "cat input | cargo test",
        ] {
            assert!(passed(&[ok(command)]), "{command}");
        }
        // Claude Code doesn't report exit codes, only whether it failed.
        assert!(passed(&[ran("cargo test", ItemStatus::Completed, None)]));
    }

    #[test]
    fn other_commands_do_not_count() {
        assert!(!passed(&[]));
        for command in [
            "git status",
            "cat src/test.rs",
            "ls ./tests",
            "cargo fmt",
            "cargo test --help",
            "echo cargo test",
            "echo $(cargo test)",
            "pnpm install",
            "python3 -c 'print(\"test\")'",
            "npm install --offline --save-dev vitest",
            "node -e 'test()'",
            "cargo run --bin check",
            "make -C build clean",
            "test -f Cargo.toml",
            "git commit -m 'cargo test'",
            "echo \"done; cargo test\"",
            // Formatting alone says nothing about whether the code works.
            "cargo fmt --check",
            // These change what they check.
            "cargo clippy --fix",
            "eslint --fix .",
            // These write the results they compare with.
            "jest -u",
            "npx vitest run --update",
            "npm test -- -u",
            "pytest --snapshot-update",
            // What runs inside another command can fail unseen.
            "echo $(true; cargo test)",
            "echo \"$(true && (cd app; cargo test))\"",
            "echo `true; cargo test`",
        ] {
            assert!(!passed(&[ok(command)]), "{command}");
        }
    }

    #[test]
    fn a_check_that_failed_or_never_finished_does_not_count() {
        for (status, code) in [
            (ItemStatus::Completed, Some(101)),
            (ItemStatus::Failed, None),
            (ItemStatus::Declined, None),
            (ItemStatus::InProgress, None),
        ] {
            assert!(!passed(&[ran("cargo test", status, code)]), "{status:?}");
        }
        // One failing check isn't made up for by another passing.
        let failed = ran("cargo clippy", ItemStatus::Failed, None);
        assert!(!passed(&[failed.clone(), ok("cargo test")]));
        assert!(!passed(&[ok("cargo test"), failed.clone()]));
        // Running it again, passing, does.
        assert!(passed(&[failed, ok("cargo clippy")]));
    }

    #[test]
    fn a_check_whose_result_the_shell_hides_does_not_count() {
        for command in [
            "cargo test | tail -20",
            "cargo test || true",
            "cargo test; echo done",
            "cargo test &",
            "cargo test\necho done",
            "ls missing || cargo test",
        ] {
            assert!(!passed(&[ok(command)]), "{command}");
            assert!(!passed(&[ok(command), ok("cargo check")]), "{command}");
        }
        assert!(passed(&[ok("cargo test 2>&1")]));
    }

    #[test]
    fn a_later_edit_needs_checks_again() {
        let check = ok("cargo test");
        assert!(!passed(&[check.clone(), edit(ItemStatus::Completed)]));
        assert!(passed(&[edit(ItemStatus::Completed), check.clone()]));
        // An edit that failed changed nothing.
        assert!(passed(&[check, edit(ItemStatus::Failed)]));
        // What failed before the edit no longer matters.
        let failed = ran("cargo clippy", ItemStatus::Failed, None);
        assert!(passed(&[
            failed,
            edit(ItemStatus::Completed),
            ok("cargo test")
        ]));
    }

    #[test]
    fn a_command_that_may_have_edited_needs_checks_again() {
        let check = ok("cargo test");
        for command in [
            "printf broken > src/lib.rs",
            "cargo fmt",
            "sed -i '' s/a/b/ src/lib.rs",
            "git checkout src/lib.rs",
            "python3 fix.py",
            "echo $(python3 fix.py)",
            "find . -name '*.rs' -delete",
            "sort -o names.txt names.txt",
        ] {
            assert!(!passed(&[check.clone(), ok(command)]), "{command}");
            assert!(passed(&[ok(command), check.clone()]), "{command}");
            assert!(
                !passed(&[ok(&format!("cargo test && {command}"))]),
                "{command}"
            );
            assert!(
                passed(&[ok(&format!("{command} && cargo test"))]),
                "{command}"
            );
        }
        // One that was declined didn't run.
        let declined = ran("cargo fmt", ItemStatus::Declined, None);
        assert!(passed(&[check.clone(), declined]));
        for command in [
            "git status && git diff --stat",
            "grep -rn \"a\\|b; c\" src | head -5",
            "ls missing 2>/dev/null",
            "sed -n 1,20p src/lib.rs",
            "find . -name '*.rs'",
            "cargo fmt --check",
            "npx prettier --check .",
            "grep -o name Cargo.toml",
        ] {
            assert!(passed(&[check.clone(), ok(command)]), "{command}");
        }
        // A formatter that found something to fix is a check that failed.
        let unformatted = ran("cargo fmt --check", ItemStatus::Failed, None);
        assert!(!passed(&[check, unformatted]));
    }

    #[test]
    fn the_same_check_elsewhere_does_not_make_up_for_a_failure() {
        let failed = |command| ran(command, ItemStatus::Failed, None);
        for (first, second) in [
            ("cd packages/a && npm test", "cd packages/b && npm test"),
            ("CI=1 npm test", "npm test"),
            ("export CI=1 && npm test", "npm test"),
        ] {
            assert!(!passed(&[failed(first), ok(second)]), "{first}, {second}");
            assert!(passed(&[failed(first), ok(second), ok(first)]), "{first}");
        }
    }
}
