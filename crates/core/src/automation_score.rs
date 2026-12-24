//! What a person keeps doing by hand that could run by itself, and the
//! Hands-off score: of the steps that could, how many did. Pure rules;
//! `metrics` reads the history they're applied to.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::actions::Action;
use crate::domain::text_enum;
use crate::ids::{RepositoryId, SessionId, StreamId, WorkflowId};
use crate::sessions::antigravity::split_simple_command;
use crate::time::Timestamp;

const DAY: i64 = 24 * 60 * 60 * 1000;
/// How far back a habit is looked for.
const HABIT_WINDOW: i64 = 30 * DAY;
const STEP_STREAMS: u32 = 5;
const COMMAND_APPROVALS: u32 = 10;
const COMMAND_SESSIONS: usize = 3;
/// Fewer steps than this are too few to score.
pub const MINIMUM_STEPS: u32 = 5;
const WAGYU: u32 = 80;
const A5_LEVEL: u32 = 8;

text_enum!(
    /// The grade for a score, lowest first.
    MeatCut {
        Shank => "shank",
        Chuck => "chuck",
        Sirloin => "sirloin",
        Ribeye => "ribeye",
        Wagyu => "wagyu",
    }
);

impl MeatCut {
    pub const fn of(score: u32) -> Self {
        match score {
            0..20 => Self::Shank,
            20..40 => Self::Chuck,
            40..60 => Self::Sirloin,
            60..WAGYU => Self::Ribeye,
            WAGYU.. => Self::Wagyu,
        }
    }
}

/// Of the steps that could run on their own, how many did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HandsOffScore {
    /// Steps that started on their own and succeeded.
    pub automatic: u32,
    /// Steps started by hand that could have started on their own.
    pub by_hand: u32,
    /// 0 to 100, or `None` with fewer than `minimum` steps.
    pub score: Option<u32>,
    pub cut: Option<MeatCut>,
    /// The BMS level within Wagyu, 1 to 12.
    pub level: Option<u32>,
    /// BMS 8 and up.
    pub a5: bool,
    pub minimum: u32,
}

impl HandsOffScore {
    pub fn of(automatic: u32, by_hand: u32) -> Self {
        let steps = automatic.saturating_add(by_hand);
        // Rounded down, so a score always sits in its cut.
        let score = (steps >= MINIMUM_STEPS)
            .then(|| automatic.saturating_mul(100).checked_div(steps))
            .flatten();
        let level = score.and_then(marbling_level);
        Self {
            automatic,
            by_hand,
            score,
            cut: score.map(MeatCut::of),
            level,
            a5: level.is_some_and(|level| level >= A5_LEVEL),
            minimum: MINIMUM_STEPS,
        }
    }
}

/// Spreads 80 to 100 over BMS 1 to 12.
fn marbling_level(score: u32) -> Option<u32> {
    score
        .checked_sub(WAGYU)
        .map(|above| above.saturating_mul(11) / 20 + 1)
}

/// Something a person keeps doing that MergeTray could take over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Suggestion {
    /// A workflow step they start by hand nearly every time.
    Step {
        /// Stable, for dismissing it.
        id: String,
        label: String,
        repository: Option<String>,
        /// Streams where they started it, of the `streams` that reached it.
        by_hand: u32,
        streams: u32,
        /// Makes it start on its own in new streams.
        accept: Box<Action>,
        /// Everything accepting changes, in plain words.
        effects: Vec<String>,
    },
    /// A routine command they always approve.
    Command {
        id: String,
        command: String,
        approvals: u32,
        sessions: u32,
    },
}

impl Suggestion {
    pub fn id(&self) -> &str {
        match self {
            Self::Step { id, .. } | Self::Command { id, .. } => id,
        }
    }
}

/// A step in a workflow, in one repository.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct StepKey {
    pub(crate) repository: Option<RepositoryId>,
    pub(crate) workflow: WorkflowId,
    pub(crate) node: String,
}

impl StepKey {
    pub(crate) fn suggestion_id(&self) -> String {
        let repository = self
            .repository
            .map_or_else(|| "none".to_owned(), |id| id.to_string());
        format!("step:{repository}:{}:{}", self.workflow, self.node)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepStart {
    /// It started on its own and succeeded.
    Automatic,
    /// It started on its own and didn't finish, or hasn't yet.
    Unfinished,
    ByHand,
    Skipped,
}

/// How a step first went in one stream.
#[derive(Debug, Clone)]
pub(crate) struct StepFact {
    pub(crate) key: StepKey,
    pub(crate) stream: StreamId,
    pub(crate) at: Timestamp,
    pub(crate) start: StepStart,
}

/// What happened with a step over the habit window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StepHabit {
    pub(crate) by_hand: u32,
    pub(crate) skipped: u32,
    pub(crate) streams: u32,
}

impl StepHabit {
    /// Over the window ending at `at`. `facts` are one step's.
    pub(crate) fn at(facts: &[&StepFact], at: Timestamp) -> Self {
        let since = at.plus_millis(-HABIT_WINDOW);
        let mut habit = Self::default();
        for fact in facts.iter().filter(|fact| since < fact.at && fact.at <= at) {
            habit.streams = habit.streams.saturating_add(1);
            match fact.start {
                StepStart::ByHand => habit.by_hand = habit.by_hand.saturating_add(1),
                StepStart::Skipped => habit.skipped = habit.skipped.saturating_add(1),
                StepStart::Automatic | StepStart::Unfinished => {}
            }
        }
        habit
    }

    /// Started by hand in enough streams, and skipped in fewer than 1 in 10.
    pub(crate) const fn is_suggested(self) -> bool {
        self.by_hand >= STEP_STREAMS && self.skipped.saturating_mul(10) < self.streams
    }
}

/// Keeps how each step first went in each stream, so review loops and retries
/// don't add up. A step someone skipped and later started was started.
pub(crate) fn first_starts(mut facts: Vec<StepFact>) -> Vec<StepFact> {
    facts.sort_by_key(|fact| (fact.start == StepStart::Skipped, fact.at));
    let mut seen = HashSet::new();
    facts.retain(|fact| seen.insert((fact.stream, fact.key.node.clone())));
    facts
}

/// The score for the steps `in_period`. One started by hand counts only when
/// it was already worth suggesting, so nobody is marked down for something
/// the screen hadn't pointed out. `countable` leaves out steps that can't be
/// automatic and ones whose suggestion was dismissed.
pub(crate) fn score(
    facts: &[StepFact],
    in_period: impl Fn(Timestamp) -> bool,
    countable: impl Fn(&StepKey) -> bool,
) -> HandsOffScore {
    let mut by_step: HashMap<&StepKey, Vec<&StepFact>> = HashMap::new();
    for fact in facts {
        by_step.entry(&fact.key).or_default().push(fact);
    }
    let (mut automatic, mut by_hand) = (0_u32, 0_u32);
    for (key, facts) in by_step {
        if !countable(key) {
            continue;
        }
        for fact in facts.iter().filter(|fact| in_period(fact.at)) {
            match fact.start {
                StepStart::Automatic => automatic = automatic.saturating_add(1),
                StepStart::ByHand if StepHabit::at(&facts, fact.at).is_suggested() => {
                    by_hand = by_hand.saturating_add(1);
                }
                StepStart::ByHand | StepStart::Unfinished | StepStart::Skipped => {}
            }
        }
    }
    HandsOffScore::of(automatic, by_hand)
}

/// A command a person approved or declined.
#[derive(Debug, Clone)]
pub(crate) struct CommandFact {
    pub(crate) session: SessionId,
    pub(crate) command: String,
    pub(crate) accepted: bool,
    pub(crate) at: Timestamp,
}

/// Routine commands always approved over the window ending `now`, most
/// approved first.
pub(crate) fn command_suggestions(facts: &[CommandFact], now: Timestamp) -> Vec<Suggestion> {
    #[derive(Default)]
    struct Tally {
        approvals: u32,
        declined: bool,
        sessions: HashSet<SessionId>,
    }
    let since = now.plus_millis(-HABIT_WINDOW);
    let mut tallies: HashMap<String, Tally> = HashMap::new();
    for fact in facts
        .iter()
        .filter(|fact| since < fact.at && fact.at <= now)
    {
        let Some(command) = routine_command(&fact.command) else {
            continue;
        };
        let tally = tallies.entry(command).or_default();
        if fact.accepted {
            tally.approvals = tally.approvals.saturating_add(1);
            let _new = tally.sessions.insert(fact.session);
        } else {
            tally.declined = true;
        }
    }
    let mut found: Vec<(String, Tally)> = tallies
        .into_iter()
        .filter(|(_, tally)| {
            !tally.declined
                && tally.approvals >= COMMAND_APPROVALS
                && tally.sessions.len() >= COMMAND_SESSIONS
        })
        .collect();
    found.sort_by(|(a, x), (b, y)| y.approvals.cmp(&x.approvals).then_with(|| a.cmp(b)));
    found
        .into_iter()
        .map(|(command, tally)| Suggestion::Command {
            id: format!("command:{command}"),
            command,
            approvals: tally.approvals,
            sessions: u32::try_from(tally.sessions.len()).unwrap_or(u32::MAX),
        })
        .collect()
}

/// What to call a test, lint, build, or read-only command, whatever its other
/// arguments, or `None` for anything else. An allow-list: a command it doesn't
/// know, chains, or redirects is never suggested.
fn routine_command(command: &str) -> Option<String> {
    let mut words = split_simple_command(command.trim())?;
    // Codex reports commands as its shell runs them.
    if let [shell, flag, script] = words.as_slice()
        && matches!(flag.as_str(), "-c" | "-lc")
        && Path::new(shell)
            .file_name()
            .is_some_and(|name| name == "sh" || name == "bash" || name == "zsh")
    {
        words = split_simple_command(script)?;
    }
    // These make an otherwise harmless command write files or run others.
    if words.iter().any(|word| {
        let flag = word.split('=').next().unwrap_or_default();
        matches!(
            flag,
            "--fix" | "--write" | "--output" | "--ext-diff" | "--pre" | "--config"
        )
    }) {
        return None;
    }
    let mut words = words.iter().map(String::as_str);
    let program = words.next()?;
    let sub = words.next().unwrap_or_default();
    let script = words.next().unwrap_or_default();
    let is_script = |name: &str| matches!(name, "test" | "lint" | "build" | "typecheck" | "check");
    match program {
        "ls" | "cat" | "pwd" | "head" | "tail" | "wc" | "grep" | "rg" | "pytest" | "vitest"
        | "jest" | "eslint" | "tsc" | "mypy" => Some(program.to_owned()),
        "npm" | "pnpm" | "yarn" | "bun" if sub == "run" && is_script(script) => {
            Some(format!("{program} run {script}"))
        }
        "npm" | "pnpm" | "yarn" | "bun" if is_script(sub) => Some(format!("{program} {sub}")),
        "cargo" if matches!(sub, "test" | "nextest" | "check" | "clippy" | "build") => {
            Some(format!("cargo {sub}"))
        }
        "go" if matches!(sub, "test" | "vet" | "build") => Some(format!("go {sub}")),
        "swift" if matches!(sub, "test" | "build") => Some(format!("swift {sub}")),
        "ruff" if sub == "check" => Some("ruff check".to_owned()),
        "git"
            if matches!(
                sub,
                "status" | "diff" | "log" | "show" | "blame" | "rev-parse" | "ls-files"
            ) =>
        {
            Some(format!("git {sub}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = Timestamp::from_millis(100 * DAY);

    fn key() -> StepKey {
        StepKey {
            repository: None,
            workflow: WorkflowId::generate(),
            node: "review".to_owned(),
        }
    }

    fn step(key: &StepKey, at: Timestamp, start: StepStart) -> StepFact {
        StepFact {
            key: key.clone(),
            stream: StreamId::generate(),
            at,
            start,
        }
    }

    fn steps(key: &StepKey, start: StepStart, count: usize) -> Vec<StepFact> {
        (0..count).map(|_| step(key, NOW, start)).collect()
    }

    fn suggested(facts: &[StepFact]) -> bool {
        let facts: Vec<&StepFact> = facts.iter().collect();
        StepHabit::at(&facts, NOW).is_suggested()
    }

    #[test]
    fn cuts_change_at_their_edges() {
        for (score, cut) in [
            (0, MeatCut::Shank),
            (19, MeatCut::Shank),
            (20, MeatCut::Chuck),
            (39, MeatCut::Chuck),
            (40, MeatCut::Sirloin),
            (59, MeatCut::Sirloin),
            (60, MeatCut::Ribeye),
            (79, MeatCut::Ribeye),
            (80, MeatCut::Wagyu),
            (100, MeatCut::Wagyu),
        ] {
            assert_eq!(MeatCut::of(score), cut, "{score}");
        }
    }

    #[test]
    fn wagyu_is_marbled_from_one_to_twelve_and_a5_starts_at_93() {
        for (score, level, a5) in [
            (79, None, false),
            (80, Some(1), false),
            (92, Some(7), false),
            (93, Some(8), true),
            (99, Some(11), true),
            (100, Some(12), true),
        ] {
            let graded = HandsOffScore::of(score, 100 - score);
            assert_eq!((graded.level, graded.a5), (level, a5), "{score}");
        }
    }

    #[test]
    fn a_score_needs_five_steps_and_rounds_down() {
        assert_eq!(HandsOffScore::of(4, 0).score, None);
        assert_eq!(HandsOffScore::of(4, 0).cut, None);
        assert_eq!(HandsOffScore::of(5, 0).score, Some(100));
        assert_eq!(HandsOffScore::of(799, 201).score, Some(79));
    }

    #[test]
    fn a_step_is_suggested_after_five_streams_with_fewer_than_one_in_ten_skipped() {
        let key = key();
        assert!(!suggested(&steps(&key, StepStart::ByHand, 4)));
        assert!(suggested(&steps(&key, StepStart::ByHand, 5)));

        let mut one_in_ten = steps(&key, StepStart::ByHand, 9);
        one_in_ten.extend(steps(&key, StepStart::Skipped, 1));
        assert!(!suggested(&one_in_ten));
        one_in_ten.extend(steps(&key, StepStart::ByHand, 1));
        assert!(suggested(&one_in_ten));
    }

    #[test]
    fn a_habit_covers_thirty_days() {
        let key = key();
        let mut facts = steps(&key, StepStart::ByHand, 4);
        facts.push(step(
            &key,
            NOW.plus_millis(-HABIT_WINDOW),
            StepStart::ByHand,
        ));
        assert!(!suggested(&facts));
        facts.push(step(
            &key,
            NOW.plus_millis(1 - HABIT_WINDOW),
            StepStart::ByHand,
        ));
        assert!(suggested(&facts));
    }

    #[test]
    fn steps_by_hand_count_only_once_they_were_worth_suggesting() {
        let key = key();
        let mut facts: Vec<StepFact> = (0..7)
            .map(|day| step(&key, NOW.plus_millis((day - 7) * DAY), StepStart::ByHand))
            .collect();
        facts.extend(steps(&key, StepStart::Automatic, 7));
        facts.extend(steps(&key, StepStart::Unfinished, 3));
        let graded = score(&facts, |_| true, |_| true);
        assert_eq!((graded.automatic, graded.by_hand), (7, 3));
        assert_eq!(graded.score, Some(70));
        assert_eq!(score(&facts, |_| true, |_| false).score, None);
        assert_eq!(score(&facts, |at| at < NOW, |_| true).automatic, 0);
    }

    #[test]
    fn a_loop_counts_once_by_how_it_first_started() {
        let key = key();
        let stream = StreamId::generate();
        let at = |minutes: i64, start| StepFact {
            stream,
            ..step(&key, NOW.plus_millis(minutes), start)
        };
        let first = first_starts(vec![
            at(3, StepStart::Automatic),
            at(2, StepStart::ByHand),
            at(1, StepStart::Skipped),
        ]);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].start, StepStart::ByHand);
    }

    fn commands(command: &str, accepted: bool, count: usize, sessions: usize) -> Vec<CommandFact> {
        let sessions: Vec<_> = (0..sessions).map(|_| SessionId::generate()).collect();
        sessions
            .iter()
            .cycle()
            .take(count)
            .map(|session| CommandFact {
                session: *session,
                command: command.to_owned(),
                accepted,
                at: NOW,
            })
            .collect()
    }

    #[test]
    fn a_command_needs_ten_approvals_in_three_sessions_and_no_decline() {
        let found = |facts: &[CommandFact]| command_suggestions(facts, NOW).len();
        assert_eq!(found(&commands("pnpm test", true, 9, 3)), 0);
        assert_eq!(found(&commands("pnpm test", true, 10, 2)), 0);
        let mut facts = commands("pnpm test", true, 10, 3);
        assert_eq!(
            command_suggestions(&facts, NOW),
            [Suggestion::Command {
                id: "command:pnpm test".to_owned(),
                command: "pnpm test".to_owned(),
                approvals: 10,
                sessions: 3,
            }]
        );
        facts.extend(commands("pnpm test src/a.test.ts", false, 1, 1));
        assert_eq!(found(&facts), 0);
    }

    #[test]
    fn only_routine_commands_are_suggested() {
        for (command, name) in [
            ("pnpm test src/a.test.ts", "pnpm test"),
            ("npm run lint", "npm run lint"),
            ("cargo clippy --workspace", "cargo clippy"),
            ("git status --short", "git status"),
            ("/bin/zsh -lc 'cargo test -p core'", "cargo test"),
            ("rg -n needle src", "rg"),
        ] {
            assert_eq!(routine_command(command).as_deref(), Some(name), "{command}");
        }
        for command in [
            "",
            "rm -rf target",
            "git push",
            "git commit -m test",
            "gh pr merge 1",
            "pnpm run deploy",
            "pnpm install",
            "cargo publish",
            "cargo test && rm -rf /",
            "cat a > b",
            "bash -c 'git push'",
            "eslint --fix src",
            "git diff --output=x",
            "./cargo test",
            "sudo cargo test",
            "curl https://example.com",
        ] {
            assert_eq!(routine_command(command), None, "{command}");
        }
    }
}
