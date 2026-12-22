//! Which streams have just started to need you, so the app can post a system
//! notification. Pure: it compares one list of stream summaries with the next
//! and changes nothing.

use std::collections::HashSet;

use crate::domain::{Attention, StreamOrigin};
use crate::ids::StreamId;
use crate::queries::StreamSummary;
use crate::readiness::{ReadinessCategory, ReadinessTarget, RuleId};
use crate::reading::ReadSource;
use crate::status::{InboxGroup, Involvement};

/// A stream that needs you now and didn't the last time anyone looked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsYou {
    pub stream_id: StreamId,
    pub title: String,
    pub next_action: String,
}

/// Why a stream needs you. A new reason counts as new, even without the
/// stream leaving Needs you in between.
#[derive(Debug, PartialEq, Eq, Hash)]
enum Reason {
    Readiness(RuleId, ReadinessTarget),
    Unread(ReadSource),
}

/// Remembers which streams needed you when it last looked.
#[derive(Debug, Default)]
pub struct NeedsYouWatch {
    /// `None` until the first look, which only sets the baseline, so opening
    /// the app doesn't announce everything already waiting.
    known: Option<HashSet<(StreamId, Reason)>>,
}

impl NeedsYouWatch {
    /// The streams in `streams` that newly need you, in list order. Only a
    /// stream's own signals count, so a parent isn't announced for a child.
    /// Snoozed, done and Team streams never are.
    pub fn observe(&mut self, streams: &[StreamSummary]) -> Vec<NeedsYou> {
        let mut needing = HashSet::new();
        let mut arrivals = Vec::new();
        for summary in active_streams(streams) {
            let mut next_action = None;
            // Planning is where a person's own streams wait between steps
            // they take themselves, so only an automation's stream announces it.
            let quiet_planning = summary.stream.origin != StreamOrigin::Automation;
            for (reason, label) in reasons(summary) {
                let expected =
                    quiet_planning && matches!(reason, Reason::Readiness(RuleId::Planning, _));
                let reason = (summary.stream.id, reason);
                if next_action.is_none()
                    && !expected
                    && self
                        .known
                        .as_ref()
                        .is_some_and(|known| !known.contains(&reason))
                {
                    next_action = Some(label);
                }
                let _new = needing.insert(reason);
            }
            if let Some(label) = next_action {
                arrivals.push(NeedsYou {
                    stream_id: summary.stream.id,
                    title: summary.stream.title.clone(),
                    next_action: label.to_owned(),
                });
            }
        }
        self.known = Some(needing);
        arrivals
    }
}

/// How many streams appear in the inbox Needs you group.
pub fn needs_you_count(streams: &[StreamSummary]) -> usize {
    streams
        .iter()
        .filter(|summary| {
            summary.status.in_inbox && summary.status.group == Some(InboxGroup::NeedsYou)
        })
        .count()
}

fn active_streams(streams: &[StreamSummary]) -> impl Iterator<Item = &StreamSummary> {
    streams.iter().filter(|summary| {
        summary.effective_attention == Attention::Active
            && summary.status.involvement == Involvement::Yours
            && summary.status.group == Some(InboxGroup::NeedsYou)
    })
}

fn reasons(summary: &StreamSummary) -> impl Iterator<Item = (Reason, &str)> {
    let readiness = &summary.readiness;
    (readiness.category == ReadinessCategory::NeedsYou
        && readiness.from_stream.is_none()
        && readiness.rule != RuleId::UnreadUpdates)
        .then(|| {
            (
                Reason::Readiness(readiness.rule, readiness.target.clone()),
                readiness.next_action.as_str(),
            )
        })
        .into_iter()
        .chain(summary.status.unread_sources.iter().map(|source| {
            let label = match source {
                ReadSource::SessionOutput { .. } => "Read agent output",
                ReadSource::PullRequestUpdate { .. } => "Read pull request updates",
            };
            (Reason::Unread(source.clone()), label)
        }))
}
