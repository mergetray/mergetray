//! Scheduling and run metadata shared by workflow steps.
use crate::domain::text_enum;
use crate::ids::{RepositoryId, StreamId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
/// An occurrence older than this when it could run is skipped, not run late.
pub const CATCH_UP_WINDOW_MILLIS: i64 = 12 * 60 * 60 * 1000;
/// A run still going after this long (waiting included) is interrupted.
pub const RUN_DEADLINE_MILLIS: i64 = 2 * 60 * 60 * 1000;
/// Failed runs in a row that pause a workflow.
pub const FAILURES_BEFORE_PAUSE: usize = 3;
pub const MEMORY_LIMIT: usize = 10;

/// What a run's session may do: Codex's settings for every MergeTray session.
pub const RUN_PERMISSIONS: &str = "Codex in the stream's worktree: workspace-write sandbox, \
                                   asks before anything outside it (automatic review first)";

text_enum!(
    /// A day of the week, for weekly schedules.
    Weekday {
        Monday => "monday",
        Tuesday => "tuesday",
        Wednesday => "wednesday",
        Thursday => "thursday",
        Friday => "friday",
        Saturday => "saturday",
        Sunday => "sunday",
    }
);

impl Weekday {
    pub const ALL: [Self; 7] = [
        Self::Monday,
        Self::Tuesday,
        Self::Wednesday,
        Self::Thursday,
        Self::Friday,
        Self::Saturday,
        Self::Sunday,
    ];

    pub(crate) const fn civil(self) -> jiff::civil::Weekday {
        match self {
            Self::Monday => jiff::civil::Weekday::Monday,
            Self::Tuesday => jiff::civil::Weekday::Tuesday,
            Self::Wednesday => jiff::civil::Weekday::Wednesday,
            Self::Thursday => jiff::civil::Weekday::Thursday,
            Self::Friday => jiff::civil::Weekday::Friday,
            Self::Saturday => jiff::civil::Weekday::Saturday,
            Self::Sunday => jiff::civil::Weekday::Sunday,
        }
    }
}

/// When a workflow runs. Times are local to the definition's time zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Schedule {
    /// Once, on `date` (YYYY-MM-DD) at `time` (HH:MM).
    Once { date: String, time: String },
    /// Every `minutes`, counted from when the definition was saved.
    Interval { minutes: u32 },
    /// On the chosen days at `time` (HH:MM). All seven days is daily.
    Weekly { days: Vec<Weekday>, time: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "scope",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum EventFilter {
    Repository {
        repository_id: RepositoryId,
    },
    Stream {
        stream_id: StreamId,
    },
    /// Matched deliveries to one trigger.
    Trigger {
        trigger_id: crate::ids::TriggerId,
    },
}

text_enum!(
    /// What started a run.
    RunTrigger {
        Scheduled => "scheduled",
        Event => "event",
        Manual => "manual",
        /// A person retried an earlier run.
        Retry => "retry",
    }
);

text_enum!(
    /// Why a running run is being stopped.
    StopRequest {
        Cancel => "cancel",
        Deadline => "deadline",
    }
);
