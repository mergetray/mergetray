//! Whether a turn's own transcript shows the repository's checks passing.
//!
//! MergeTray doesn't know a repository's checks, so it recognizes common ones
//! by name. Anything it can't be sure of doesn't count: being reminded to run
//! checks that did pass costs little, and a missing reminder hides broken work.

use std::collections::BTreeSet;

use super::{ItemStatus, SessionItem};

/// Programs that only check.
const CHECKERS: &[&str] = &[
    "biome",
    "eslint",
    "golangci-lint",
    "jest",
    "mypy",
    "phpunit",
    "pytest",
    "rspec",
    "ruff",
    "tox",
    "tsc",
    "vitest",
];

/// Programs that check when an argument names a check.
const RUNNERS: &[&str] = &[
    "bash",
    "bun",
    "bunx",
    "bundle",
    "cargo",
    "deno",
    "dotnet",
    "go",
    "gradle",
    "gradlew",
    "just",
    "make",
    "mix",
    "mvn",
    "mvnw",
    "node",
    "npm",
    "npx",
    "nx",
    "pnpm",
    "poetry",
    "python",
    "python3",
    "rake",
    "sh",
    "swift",
    "task",
    "turbo",
    "uv",
    "xcodebuild",
    "yarn",
    "zsh",
];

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

/// Arguments with which a check only describes itself or compiles.
const INERT: &[&str] = &[
    "--help",
    "-h",
    "--version",
    "--list",
    "--no-run",
    "--dry-run",
];

/// Whether checks passed on what a turn's `items` left behind: since its last
/// file edit at least one ran, and none is left failing. Edits commands make
/// aren't seen.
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
        let (checks, hidden) = checks_in(command);
        // Claude Code reports a failure in the status, without a code.
        let succeeded = *status == ItemStatus::Completed && exit_code.is_none_or(|code| code == 0);
        for check in checks {
            if succeeded && !hidden {
                any = true;
                let _was_failing = failing.remove(&check);
            } else {
                let _new = failing.insert(check);
            }
        }
    }
    any && failing.is_empty()
}

/// The checks a shell command runs, and whether the shell can hide that one
/// failed: only `&&` passes every failure on.
fn checks_in(command: &str) -> (Vec<String>, bool) {
    let command = command.trim().replace("2>&1", " ").replace("&&", "\0");
    let hides = ['|', ';', '&', '\n'];
    let checks = command
        .split(|c| c == '\0' || hides.contains(&c))
        .filter_map(check)
        .collect();
    (checks, command.contains(hides))
}

/// `command` with its spacing evened out, if it's a check.
fn check(command: &str) -> Option<String> {
    let mut words = command
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'']))
        .skip_while(|word| matches!(*word, "env" | "time") || word.contains('='));
    let program = words.next()?;
    let args: Vec<&str> = words.collect();
    if args.iter().any(|arg| INERT.contains(arg)) {
        return None;
    }
    let name = program.rsplit('/').next()?;
    let checks = CHECKERS.contains(&name)
        || (RUNNERS.contains(&name)
            && args
                .iter()
                .any(|arg| !arg.starts_with('-') && names_check(arg)))
        // A script of the repository's, such as `./scripts/check.sh`.
        || (program.contains('/') && names_check(name));
    checks.then(|| format!("{program} {}", args.join(" ")))
}

fn names_check(word: &str) -> bool {
    word.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| NAMES.contains(&part.to_ascii_lowercase().as_str()))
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
            "pnpm install",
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
}
