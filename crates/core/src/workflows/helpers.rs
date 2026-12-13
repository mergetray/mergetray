//! Workflow admission and task helpers.
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{RepositoryId, SessionId, StreamId};
use crate::sessions::store as session_store;
use crate::{Core, db};
use rusqlite::{Connection, OptionalExtension, params};
const MAX_REQUEST_ID_CHARS: usize = 100;
const MAX_MEMORY_CHARS: usize = 400;
pub(crate) fn check_request_id(request_id: &str) -> Result<&str, CoreError> {
    let request_id = request_id.trim();
    if request_id.is_empty() || request_id.chars().count() > MAX_REQUEST_ID_CHARS {
        return Err(CoreError::invalid(
            "A run request needs a short request id.",
        ));
    }
    Ok(request_id)
}

pub(crate) fn trigger_variables(
    conn: &Connection,
    trigger_id: crate::ids::TriggerId,
) -> Result<Option<Vec<crate::triggers::TriggerVariable>>, CoreError> {
    let Some(trigger) = crate::triggers::store::load(conn, trigger_id)? else {
        return Ok(None);
    };
    crate::triggers::offered(conn, &trigger).map(Some)
}

#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Unsupported readiness rules are rejected by this PR condition helper."
)]
pub(crate) fn condition_key(
    conn: &Connection,
    pull: &crate::pulls::PullRequest,
    rule: crate::readiness::RuleId,
) -> Result<String, CoreError> {
    use crate::readiness::RuleId;
    let pr = &pull.snapshot;
    let change = match rule {
        RuleId::PrConflicts => Some("conflicts_appeared"),
        RuleId::PrChecksFailing => Some("checks_failed"),
        RuleId::PrChangesRequested => Some("changes_requested"),
        RuleId::PrReviewRequestedFromYou => Some("viewer_review_requested"),
        RuleId::PrChangedSinceYourReview => None,
        _ => return Err(CoreError::invalid("Unsupported PR condition.")),
    };
    let occurrence: Option<String> = conn.query_row(
        "SELECT e.id FROM events e WHERE stream_id = ?1 AND kind = 'pull_request_changed'
         AND json_extract(payload_json, '$.number') = ?2 AND EXISTS
         (SELECT 1 FROM json_each(e.payload_json, '$.changes') c WHERE json_extract(c.value, '$.type') = ?3)
         ORDER BY recorded_sequence DESC LIMIT 1", params![pull.stream_id, pr.number, change], |row| row.get(0),
    ).optional()?;
    let facts = match rule {
        RuleId::PrConflicts => serde_json::json!({"base": pr.base_branch}),
        RuleId::PrChecksFailing => {
            let mut checks = pr.checks.clone();
            checks.failing.sort();
            checks
                .runs
                .retain(|check| check.state == crate::pulls::ChecksState::Failing);
            checks
                .runs
                .sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.url.cmp(&b.url)));
            serde_json::json!({"checks": [checks.failing, checks.runs]})
        }
        RuleId::PrChangesRequested => {
            let mut commits = pr.changes_requested_on.clone();
            let mut reviewers = pr.changes_requested_by.clone();
            let mut submitted = pr.changes_requested_at.clone();
            let mut threads: Vec<_> = pr
                .review_threads
                .iter()
                .map(|thread| (&thread.id, &thread.created_at))
                .collect();
            commits.sort();
            reviewers.sort();
            submitted.sort();
            threads.sort();
            serde_json::json!({"review": [commits, reviewers, submitted, threads]})
        }
        RuleId::PrReviewRequestedFromYou | RuleId::PrChangedSinceYourReview => {
            serde_json::json!({"yourReview": [pr.viewer_review, pr.viewer_reviewed_commit]})
        }
        _ => return Err(CoreError::invalid("Unsupported PR condition.")),
    };
    Ok(serde_json::to_string(
        &serde_json::json!({"condition": rule, "pullRequest": pr.url, "head": pr.head_sha, "occurrence": occurrence, "facts": facts}),
    )?)
}

pub(crate) fn merged_event_stream(
    conn: &Connection,
    event: &crate::events::Event,
    repository_id: RepositoryId,
) -> Result<StreamId, CoreError> {
    let stream_id = event
        .stream_id
        .ok_or_else(|| CoreError::invalid("The merge event has no stream."))?;
    let stream = db::require_stream(conn, stream_id)?;
    if stream.repository_id != event.repository_id || stream.repository_id != Some(repository_id) {
        return Err(CoreError::invalid(
            "The event stream no longer belongs to the rule repository.",
        ));
    }
    let pr = crate::pulls::store::for_stream(conn, stream_id)?
        .ok_or_else(|| CoreError::invalid("The event stream no longer has its pull request."))?;
    if !matches!(event.payload, EventPayload::PullRequestChanged { pull_request_id, number, .. } if pull_request_id == pr.id && number == pr.snapshot.number)
        || pr.snapshot.state != crate::pulls::PullRequestState::Merged
    {
        return Err(CoreError::invalid(
            "The attached pull request no longer matches the recorded merge.",
        ));
    }
    Ok(stream_id)
}

pub(crate) fn validate_memory(
    did: &str,
    takeaway: &str,
    learned: &str,
    next_step: Option<&str>,
) -> Result<(), CoreError> {
    if did.trim().is_empty()
        || [did, takeaway, learned, next_step.unwrap_or("")]
            .iter()
            .any(|value| value.chars().count() > MAX_MEMORY_CHARS)
    {
        return Err(CoreError::invalid(
            "Memory needs a short description of the work; each field may be at most 400 characters.",
        ));
    }
    Ok(())
}

impl Core {
    pub(crate) fn stop_run_session(&self, session_id: SessionId) -> Result<(), CoreError> {
        let session = session_store::require_session(&*self.lock()?, session_id)?;
        if session.state.is_active() {
            self.stop_turn(session_id)?;
        }
        Ok(())
    }
}
