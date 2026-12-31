//! When to check GitHub again. Pure rules, so polling is fast where it matters
//! (what you're looking at, checks running, recent changes) and slow elsewhere.

use crate::time::Timestamp;

use super::{ChecksState, Mergeability};

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;

const FOCUSED: i64 = 10 * SECOND;
/// How often a pull request is checked just after an action on it, while
/// GitHub settles its checks, reviewers, auto-merge and queue.
pub(crate) const FOLLOW_UP: i64 = 2 * SECOND;
/// How long after an action that lasts.
pub(crate) const FOLLOW_UP_WINDOW: i64 = 20 * SECOND;
const HOT: i64 = 15 * SECOND;
pub(crate) const WARM: i64 = MINUTE;
const COLD: i64 = 5 * MINUTE;
/// How often each repository's open pull requests are listed, to find new ones
/// and notice changes. One request per repository covers all of them.
pub(crate) const LISTING: i64 = MINUTE;
/// How often a linked issue on a stream out of view is checked for comments.
pub(crate) const ISSUE: i64 = 10 * MINUTE;
/// How long after a session's activity sync looks through it for pull
/// requests it opened. Older ones are found by the repository listing.
pub(crate) const SESSION_EVIDENCE: i64 = 60 * MINUTE;
/// How long after a change a pull request stays "hot".
const RECENT: i64 = 10 * MINUTE;
/// How long after a change it stays "warm".
const LATELY: i64 = 60 * MINUTE;
/// Below this share of the rate-limit budget, every interval is stretched.
const LOW_BUDGET_PERCENT: u64 = 10;
const LOW_BUDGET_FACTOR: i64 = 4;

/// Facts that decide how soon something should be checked.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Heat {
    /// The person is looking at this stream right now.
    pub focused: bool,
    /// When this was last seen changing (or created).
    pub last_change: Option<Timestamp>,
    /// When someone last acted on it here (opened, pushed, merged...).
    pub acted: Option<Timestamp>,
}

/// Whether an action at `acted` is still being followed up at `now`.
pub(crate) fn following_up(acted: Timestamp, now: Timestamp) -> bool {
    now.as_millis() - acted.as_millis() < FOLLOW_UP_WINDOW
}

fn by_recency(heat: Heat, now: Timestamp) -> i64 {
    match heat.last_change {
        Some(changed) if now.as_millis() - changed.as_millis() < RECENT => HOT,
        Some(changed) if now.as_millis() - changed.as_millis() < LATELY => WARM,
        _ => COLD,
    }
}

/// Milliseconds until an open pull request should be checked again.
pub(crate) fn pull_request_interval(
    checks_state: ChecksState,
    mergeable: Mergeability,
    heat: Heat,
    now: Timestamp,
) -> i64 {
    if heat.acted.is_some_and(|acted| following_up(acted, now)) {
        return FOLLOW_UP;
    }
    if heat.focused {
        return FOCUSED;
    }
    // Things GitHub is still working out settle soon; watch them closely.
    if checks_state == ChecksState::Pending || mergeable == Mergeability::Unknown {
        return HOT;
    }
    by_recency(heat, now)
}

/// Milliseconds until a stream's branch should be checked for a new pull request.
/// `last_change` here is recent session activity: an agent may have just opened one.
pub(crate) fn discovery_interval(heat: Heat, now: Timestamp) -> i64 {
    if heat.focused {
        return FOCUSED;
    }
    by_recency(heat, now)
}

/// Stretches an interval when the GitHub rate-limit budget runs low.
pub(crate) fn with_budget(interval: i64, remaining: Option<(u64, u64)>) -> i64 {
    match remaining {
        Some((remaining, limit)) if limit > 0 && remaining * 100 < limit * LOW_BUDGET_PERCENT => {
            interval * LOW_BUDGET_FACTOR
        }
        _ => interval,
    }
}
