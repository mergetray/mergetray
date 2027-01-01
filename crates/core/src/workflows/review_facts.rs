//! What an attached workflow knows about the review of a stream's code, and
//! when a loop stops.
//!
//! A review is clean when it finished, covers the code as it is now, and
//! didn't change code itself (in its own turn), with no finding left open,
//! nits included. Readiness counts open nits too, so the two agree.
//! These rules are the core's, so editing a workflow can't loosen them.

use std::path::Path;

use rusqlite::{Connection, params};

use super::attached::{StreamRun, StreamStep};
use super::{NodeBody, WorkflowEdge, WorkflowFact};
use crate::code_reviews::{self, ReviewKind};
use crate::error::CoreError;
use crate::ids::{ReviewCommentId, SessionId, StreamId};
use crate::pulls::{ChecksState, PullRequestSnapshot, PullRequestState};
use crate::readiness::{LocalReviewState, RuleId, pull_request_rule_holds};
use crate::review_comments::{self, CommentAuthor, CommentSeverity, CommentStatus};
use crate::service::Core;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReviewFacts {
    /// What still needs addressing: every open finding, nits included.
    pub open: Vec<ReviewCommentId>,
    /// An agent decided against fixing a blocking finding, and no person has
    /// agreed.
    pub refused: bool,
    /// A finished review by a session that changed no code covers the code
    /// as it is now.
    covered: bool,
    /// The pull request, if there is one.
    pull: Option<PullRequestSnapshot>,
    /// The branch has no commits past its base and no uncommitted changes,
    /// so there's nothing to open a pull request for.
    pub no_changes: bool,
}

impl WorkflowFact {
    /// The button's rule, for a fact about the pull request.
    const fn rule(self) -> Option<RuleId> {
        match self {
            Self::ReviewClean | Self::FindingsOpen => None,
            Self::CommentsOpen => Some(RuleId::PrReviewCommentsOpen),
            Self::ChangesRequested => Some(RuleId::PrChangesRequested),
            Self::ChecksFailing => Some(RuleId::PrChecksFailing),
            Self::Conflicts => Some(RuleId::PrConflicts),
        }
    }

    /// When several hold, the lowest is followed, as it is for the buttons.
    /// A clean review never hides a problem.
    fn priority(self) -> u8 {
        match self {
            Self::ReviewClean => u8::MAX,
            Self::FindingsOpen => RuleId::LocalCommentsOpen.priority(),
            Self::CommentsOpen | Self::ChangesRequested | Self::ChecksFailing | Self::Conflicts => {
                self.rule().map_or(u8::MAX, RuleId::priority)
            }
        }
    }
}

impl ReviewFacts {
    pub(super) fn holds(&self, fact: WorkflowFact) -> bool {
        match fact {
            WorkflowFact::ReviewClean => self.covered && self.open.is_empty() && !self.refused,
            WorkflowFact::FindingsOpen => !self.open.is_empty(),
            WorkflowFact::CommentsOpen
            | WorkflowFact::ChangesRequested
            | WorkflowFact::ChecksFailing
            | WorkflowFact::Conflicts => self.pull.as_ref().is_some_and(|pull| {
                fact.rule()
                    .is_some_and(|rule| pull_request_rule_holds(pull, rule))
            }),
        }
    }
}

/// Whether the review's session changed code in the review's own turn. What
/// it did in earlier turns, such as a follow-up a person asked for, is code
/// the review then looked at, not code it changed. A review with no turn
/// recorded counts every change the session made, as before.
fn changed_code(
    conn: &Connection,
    session_id: SessionId,
    turn_id: Option<&str>,
) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM session_items WHERE session_id = ?1
            AND json_extract(item_json, '$.type') = 'file_change'
            AND (?2 IS NULL OR turn_id = ?2))",
        params![session_id, turn_id],
        |row| row.get(0),
    )?)
}

impl Core {
    /// Reads the snapshot a check can use and why it still needs to wait, if it does.
    pub(super) fn check_pull(
        &self,
        stream_id: StreamId,
        body: &NodeBody,
    ) -> Result<(Option<PullRequestSnapshot>, Option<&'static str>), CoreError> {
        self.check_pull_with_head(stream_id, body, None, None, true)
    }

    pub(super) fn check_pull_with_head(
        &self,
        stream_id: StreamId,
        body: &NodeBody,
        checkout: Option<&crate::domain::Environment>,
        head: Option<&str>,
        allow_git: bool,
    ) -> Result<(Option<PullRequestSnapshot>, Option<&'static str>), CoreError> {
        let NodeBody::Check { checks } = body else {
            return Ok((None, None));
        };
        if !checks.iter().any(|check| check.fact.rule().is_some()) {
            return Ok((None, None));
        }
        let pull =
            crate::pulls::store::for_stream(&*self.lock()?, stream_id)?.map(|pull| pull.snapshot);
        let Some(open) = pull
            .as_ref()
            .filter(|pull| pull.state == PullRequestState::Open)
        else {
            return Ok((pull, None));
        };
        let owned;
        let environment = if let Some(environment) = checkout {
            Some(environment)
        } else if allow_git {
            owned = self.code_checkout(stream_id)?;
            owned.as_ref()
        } else {
            None
        };
        if let Some(environment) = environment
            && environment.branch == open.head_branch
        {
            let resolved_owned;
            let resolved = if let Some(sha) = head {
                Some(sha)
            } else if allow_git {
                resolved_owned = self
                    .git()?
                    .resolve_commit(Path::new(&environment.path), "HEAD")?;
                resolved_owned.as_deref()
            } else {
                None
            };
            if let Some(resolved) = resolved
                && resolved != open.head_sha.as_str()
            {
                return Ok((
                    pull,
                    Some("Waiting for GitHub to report on the current commit."),
                ));
            }
            if allow_git && resolved.is_none() {
                return Ok((
                    pull,
                    Some("Waiting for GitHub to report on the current commit."),
                ));
            }
        }
        let pending = open.checks.state == ChecksState::Pending
            && checks
                .iter()
                .any(|check| check.fact == WorkflowFact::ChecksFailing);
        Ok((
            pull,
            pending.then_some("Waiting for the pull request's checks to finish."),
        ))
    }

    pub(super) fn review_facts(
        &self,
        stream_id: StreamId,
        pull: Option<PullRequestSnapshot>,
    ) -> Result<ReviewFacts, CoreError> {
        let (code, _active) = self.local_change_facts_raw(stream_id)?;
        let current = code.is_some_and(|code| code.review == LocalReviewState::Current);
        let no_changes = code.is_some_and(|code| !code.has_commits && !code.dirty);
        let conn = self.lock()?;
        let reviewer = code_reviews::list(&conn, stream_id)?
            .into_iter()
            .rev()
            .find(|review| {
                review.kind == ReviewKind::Review && review.comments_cleared_at.is_none()
            })
            .map(|review| (review.session_id, review.turn_id));
        let independent = match reviewer {
            Some((session_id, turn_id)) => !changed_code(&conn, session_id, turn_id.as_deref())?,
            None => false,
        };
        let comments: Vec<_> = review_comments::stream_comments(&conn, stream_id)?
            .into_iter()
            .filter(|comment| {
                !matches!(comment.author, CommentAuthor::Github { .. }) || needs_addressing(comment)
            })
            .collect();
        Ok(ReviewFacts {
            refused: comments.iter().any(|comment| {
                comment.severity == Some(CommentSeverity::Blocking)
                    && comment.status == CommentStatus::WontFix
                    && comment.resolved_by != Some(CommentAuthor::Person)
            }),
            open: comments
                .into_iter()
                .filter(needs_addressing)
                .map(|comment| comment.id)
                .collect(),
            covered: current && independent,
            pull,
            no_changes,
        })
    }
}

/// An open comment this stream's review loop has to address. A GitHub thread
/// still open on GitHub is the pull request's comment rules' to follow; one
/// resolved there but reopened here is only seen here.
fn needs_addressing(comment: &review_comments::CodeComment) -> bool {
    comment.status == CommentStatus::Open
        && (!matches!(comment.author, CommentAuthor::Github { .. })
            || comment
                .github
                .as_ref()
                .is_some_and(|github| github.resolved))
}

fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The last step a person started, skipped, or chose, and every step since.
/// Doing that gives a loop a fresh count. The round it starts is the first.
fn since_person(steps: &[StreamStep]) -> &[StreamStep] {
    let start = steps
        .iter()
        .rposition(|step| !step.automatic)
        .unwrap_or_default();
    steps.get(start..).unwrap_or_default()
}

/// Why following `edge` again would go past its loop's limit, if it would.
/// `earlier` is every step before the check that's choosing it, which found
/// `open`.
pub(super) fn loop_stop(
    run: &StreamRun,
    earlier: &[StreamStep],
    edge: &WorkflowEdge,
    open: &[ReviewCommentId],
) -> Option<String> {
    let attached = run.definition.attached.as_ref()?;
    let limit = attached.loops.get(&edge.id)?;
    let looped_ports: std::collections::HashSet<&str> = run
        .definition
        .edges
        .iter()
        .filter(|candidate| {
            candidate.from == edge.from && attached.loops.contains_key(&candidate.id)
        })
        .map(|candidate| candidate.port.as_str())
        .collect();
    let recent = since_person(earlier);
    // Leaving the check through a non-looped exit (such as `clean`) finishes
    // that loop cycle, so later rework starts with a fresh count.
    let cycle = recent
        .iter()
        .rposition(|step| {
            step.node_id == edge.from
                && step
                    .port
                    .as_deref()
                    .is_some_and(|port| !looped_ports.contains(port))
        })
        .map_or(recent, |pos| recent.get(pos + 1..).unwrap_or_default());
    let checks: Vec<&StreamStep> = cycle
        .iter()
        .filter(|step| step.node_id == edge.from && step.port.is_some())
        .collect();
    let about_pull = run.definition.nodes.iter().any(|node| {
        node.id == edge.from
            && matches!(&node.body, NodeBody::Check { checks } if checks.iter().any(
                |check| check.id == edge.port && check.fact.rule().is_some()))
    });
    let remaining = if about_pull {
        "The pull request still needs work.".to_owned()
    } else if open.is_empty() {
        "The review still isn't clean.".to_owned()
    } else {
        format!(
            "{} {}.",
            counted(open.len(), "finding", "findings"),
            if open.len() == 1 { "remains" } else { "remain" }
        )
    };
    if limit.stop_without_progress
        && !about_pull
        && let Some((last, before)) = checks.split_last()
    {
        if !last.findings.is_empty() && last.findings.iter().all(|id| open.contains(id)) {
            return Some(format!(
                "Stopped: the last round made no progress. {remaining}"
            ));
        }
        let came_back = open.iter().any(|id| {
            !last.findings.contains(id) && before.iter().any(|check| check.findings.contains(id))
        });
        if came_back {
            return Some(format!("Stopped: a fixed finding came back. {remaining}"));
        }
    }
    let rounds = checks
        .iter()
        .filter(|step| step.port.as_deref() == Some(&edge.port))
        .count();
    let most = usize::try_from(limit.max_rounds).unwrap_or(usize::MAX);
    (rounds >= most).then(|| {
        format!(
            "Stopped after {}. {remaining}",
            counted(rounds, "round", "rounds")
        )
    })
}

/// The connection a check follows: the most urgent fact that holds, and the
/// first listed of any that tie.
pub(super) fn chosen_port<'a>(body: &'a NodeBody, facts: &ReviewFacts) -> Option<&'a str> {
    let NodeBody::Check { checks } = body else {
        return None;
    };
    Some(
        checks
            .iter()
            .filter(|check| facts.holds(check.fact))
            .min_by_key(|check| check.fact.priority())
            .map_or("otherwise", |check| check.id.as_str()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::ReviewCommentId;
    use crate::review_comments::{CodeComment, CommentSide, GithubCommentLink};
    use crate::time::Timestamp;

    fn comment(
        author: CommentAuthor,
        status: CommentStatus,
        resolved_on_github: Option<bool>,
    ) -> CodeComment {
        CodeComment {
            id: ReviewCommentId::generate(),
            path: "a.rs".to_owned(),
            side: CommentSide::New,
            line: 1,
            line_text: String::new(),
            anchor: None,
            author,
            severity: None,
            review_id: None,
            body: "Look here.".to_owned(),
            edited: false,
            status,
            resolved_by: None,
            fixing_by: None,
            created_at: Timestamp::from_millis(0),
            replies: Vec::new(),
            github: resolved_on_github.map(|resolved| GithubCommentLink {
                thread_id: "PRRT_1".to_owned(),
                url: None,
                resolved,
                outdated: false,
                pending_sync: false,
                pending_status: None,
            }),
        }
    }

    #[test]
    fn github_threads_reopened_here_still_need_addressing() {
        let github = || CommentAuthor::Github {
            login: "mona".to_owned(),
            is_bot: false,
        };
        // Open on GitHub: the pull request's comment rules cover it.
        assert!(!needs_addressing(&comment(
            github(),
            CommentStatus::Open,
            Some(false)
        )));
        // Resolved on GitHub but reopened here: nothing else would see it.
        assert!(needs_addressing(&comment(
            github(),
            CommentStatus::Open,
            Some(true)
        )));
        assert!(!needs_addressing(&comment(
            github(),
            CommentStatus::Resolved,
            Some(true)
        )));
        assert!(needs_addressing(&comment(
            CommentAuthor::Person,
            CommentStatus::Open,
            None
        )));
        assert!(!needs_addressing(&comment(
            CommentAuthor::Person,
            CommentStatus::Resolved,
            None
        )));
    }

    /// A review that edits in its own turn changed code; edits the session
    /// made in an earlier turn are code it then reviewed.
    #[test]
    fn only_a_reviews_own_turn_counts_as_it_changing_code() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE session_items (session_id TEXT, item_id TEXT, turn_id TEXT,
                seq INTEGER, item_json TEXT, completed_at INTEGER);",
        )
        .unwrap();
        let session = SessionId::generate();
        let item = |id: &str, turn: &str, kind: &str| {
            let _rows = conn
                .execute(
                    "INSERT INTO session_items VALUES (?1, ?2, ?3, 0, ?4, 0)",
                    params![session, id, turn, format!("{{\"type\":\"{kind}\"}}")],
                )
                .unwrap();
        };
        item("edit", "follow-up", "file_change");
        item("reply", "review", "agent_message");
        assert!(!changed_code(&conn, session, Some("review")).unwrap());
        // Without a turn, any change the session made counts, as before.
        assert!(changed_code(&conn, session, None).unwrap());
        item("fix", "review", "file_change");
        assert!(changed_code(&conn, session, Some("review")).unwrap());
    }

    fn check_loop_run() -> (StreamRun, WorkflowEdge) {
        use crate::ids::StreamRunId;
        use crate::workflows::attached::ApprovedWorkflow;
        use crate::workflows::{
            AttachedNode, AttachedWorkflow, FactCheck, LoopLimit, WorkflowDefinition,
            WorkflowTarget,
        };

        let limit = LoopLimit {
            max_rounds: 2,
            stop_without_progress: true,
            on_stop: None,
        };
        let attached = AttachedWorkflow {
            start: Some("check".to_owned()),
            nodes: std::collections::BTreeMap::from([(
                "check".to_owned(),
                AttachedNode {
                    stage: crate::stream_workflow::WorkflowStage::LocalReview,
                    starts_stage: true,
                    automatic: true,
                    while_changed: false,
                    time_limit_minutes: None,
                },
            )]),
            loops: std::collections::BTreeMap::from([
                ("check:findings".to_owned(), limit.clone()),
                ("check:otherwise".to_owned(), limit),
            ]),
            state_actions: Vec::new(),
        };
        let edge = |port: &str, to: &str| WorkflowEdge {
            id: format!("check:{port}"),
            from: "check".to_owned(),
            port: port.to_owned(),
            to: to.to_owned(),
        };
        let findings_edge = edge("findings", "fix");
        let definition = WorkflowDefinition {
            id: crate::ids::WorkflowId::generate(),
            name: "Loop".to_owned(),
            repository_ids: Vec::new(),
            target: WorkflowTarget::TriggerStream,
            failure_policy: crate::workflows::WorkflowFailurePolicy::KeepEnabled,
            memory_enabled: false,
            requires_review: false,
            overall_duration_minutes: None,
            attached: Some(attached),
            nodes: vec![crate::workflows::WorkflowNode {
                id: "check".to_owned(),
                label: "Is the review clean?".to_owned(),
                max_iterations: None,
                shared: None,
                body: NodeBody::Check {
                    checks: vec![
                        FactCheck {
                            id: "clean".to_owned(),
                            label: "Clean".to_owned(),
                            fact: WorkflowFact::ReviewClean,
                        },
                        FactCheck {
                            id: "findings".to_owned(),
                            label: "Findings".to_owned(),
                            fact: WorkflowFact::FindingsOpen,
                        },
                    ],
                },
            }],
            edges: vec![
                edge("clean", "open-pr"),
                findings_edge.clone(),
                edge("otherwise", "review"),
            ],
        };
        let mut run = StreamRun::new(
            StreamId::generate(),
            ApprovedWorkflow {
                revision: 1,
                definition,
            },
            Some("check"),
            Timestamp::from_millis(0),
        );
        run.id = StreamRunId::generate();
        (run, findings_edge)
    }

    #[test]
    fn loop_stop_resets_round_count_and_returned_findings_after_clean_exit() {
        use crate::workflows::attached::StreamStepStatus;

        let (run, findings_edge) = check_loop_run();
        let check_step = |visit: u32, port: &str, findings: Vec<ReviewCommentId>| StreamStep {
            node_id: "check".to_owned(),
            visit,
            status: StreamStepStatus::Succeeded,
            automatic: true,
            session_id: None,
            previous_turn_id: None,
            port: Some(port.to_owned()),
            findings,
            detail: None,
            started_at: Timestamp::from_millis(i64::from(visit)),
            finished_at: Some(Timestamp::from_millis(i64::from(visit))),
        };
        let (f1, f2, f3) = (
            ReviewCommentId::generate(),
            ReviewCommentId::generate(),
            ReviewCommentId::generate(),
        );

        let before_clean = vec![
            check_step(1, "findings", vec![f1]),
            check_step(2, "findings", vec![f2]),
        ];
        assert!(loop_stop(&run, &before_clean, &findings_edge, &[f3]).is_some());

        let mut after_clean = before_clean;
        after_clean.push(check_step(3, "clean", Vec::new()));
        after_clean.push(check_step(4, "otherwise", Vec::new()));
        assert_eq!(loop_stop(&run, &after_clean, &findings_edge, &[f1]), None);
    }
}
