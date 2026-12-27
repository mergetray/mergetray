//! Open/Done lifecycle apart from deferral. A stream's required work is its
//! work sub-streams and everything under them; PRs stacked on its own PR are
//! delivery dependents that don't keep its work open. Completion is guarded by
//! the same rule the status projection reports, and reopened work reopens the
//! done groups that require it. The one stream that closes on its own is an
//! Issue: once its last work closes and at least one Delivery under it was
//! resolved, automation archives it (`auto_close_issue_parent`).

use std::collections::HashMap;

use rusqlite::Connection;

use crate::actions::{Action, Actor, AttentionChange};
use crate::db;
use crate::domain::{Attention, ClosureReason, ParentRelation, Stream, StreamKind};
use crate::error::CoreError;
use crate::events::EventPayload;
use crate::ids::{ActionId, SessionId, StreamId};
use crate::pulls;
use crate::service::Core;
use crate::status::{CompletionBlocker, Progress};

/// One stream as the tree rules see it.
pub(crate) struct Node {
    pub id: StreamId,
    pub parent_id: Option<StreamId>,
    pub relation: ParentRelation,
    pub done: bool,
    /// Whether its PR merged, when it has one.
    pub pull_request_merged: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TreeProgress {
    pub work: Progress,
    pub stacked_pull_requests: Progress,
    pub delivery: Progress,
}

#[derive(Default)]
struct Subtree<'a> {
    root: Option<&'a Node>,
    remaining_children: usize,
    descendants: Progress,
    progress: TreeProgress,
}

fn add(progress: &mut Progress, below: Progress) {
    progress.total += below.total;
    progress.done += below.done;
}

/// Progress for every stream with descendants. Whether a descendant is
/// required work for an ancestor depends on the first link down from that
/// ancestor: under a work link everything is required, stacks included.
pub(crate) fn tree_progress(nodes: &[Node]) -> HashMap<StreamId, TreeProgress> {
    let mut subtrees: HashMap<_, Subtree<'_>> = HashMap::new();
    for node in nodes {
        if let Some(id) = node.parent_id {
            subtrees.entry(id).or_default().remaining_children += 1;
        }
    }
    if subtrees.is_empty() {
        return HashMap::new();
    }
    let mut ready = Vec::new();
    for node in nodes {
        if let Some(subtree) = subtrees.get_mut(&node.id) {
            subtree.root = Some(node);
        } else if node.parent_id.is_some() {
            ready.push(node);
        }
    }

    // Pass each completed subtree to its parent once. A corrupt cycle never becomes ready.
    let mut progress = HashMap::new();
    while let Some(node) = ready.pop() {
        let subtree = subtrees.remove(&node.id).unwrap_or_default();
        if subtree.root.is_some() {
            let _previous = progress.insert(node.id, subtree.progress);
        }
        let Some(parent) = node.parent_id.and_then(|id| subtrees.get_mut(&id)) else {
            continue;
        };
        let mut streams = subtree.descendants;
        streams.total += 1;
        streams.done += u32::from(node.done);
        let mut pulls = subtree.progress.delivery;
        if let Some(merged) = node.pull_request_merged {
            pulls.total += 1;
            pulls.done += u32::from(merged);
        }
        add(&mut parent.descendants, streams);
        add(&mut parent.progress.delivery, pulls);
        match node.relation {
            ParentRelation::Work => add(&mut parent.progress.work, streams),
            ParentRelation::Stack => add(&mut parent.progress.stacked_pull_requests, pulls),
        }
        parent.remaining_children -= 1;
        if parent.remaining_children == 0
            && let Some(root) = parent.root
        {
            ready.push(root);
        }
    }
    progress
}

fn open_required_work(conn: &Connection, stream_id: StreamId) -> Result<u32, CoreError> {
    let mut nodes: Vec<Node> = db::stream_descendants(conn, stream_id)?
        .into_iter()
        .map(|stream| Node {
            id: stream.id,
            parent_id: stream.parent_id,
            relation: stream.parent_relation,
            done: stream.attention == Attention::Done,
            pull_request_merged: None,
        })
        .collect();
    nodes.push(Node {
        id: stream_id,
        parent_id: None,
        relation: ParentRelation::Work,
        done: false,
        pull_request_merged: None,
    });
    let work = tree_progress(&nodes)
        .get(&stream_id)
        .map_or_default(|progress| progress.work);
    Ok(work.total - work.done)
}

/// How a stream relates to a parent, from stored PR observations: stacked
/// when its PR is based on the parent's PR branch in the same repository.
pub(crate) fn parent_relation(
    conn: &Connection,
    stream_id: StreamId,
    parent_id: Option<StreamId>,
) -> Result<ParentRelation, CoreError> {
    let Some(parent_id) = parent_id else {
        return Ok(ParentRelation::Work);
    };
    let (Some(pull), Some(base)) = (
        pulls::store::for_stream(conn, stream_id)?,
        pulls::store::for_stream(conn, parent_id)?,
    ) else {
        return Ok(ParentRelation::Work);
    };
    Ok(
        if pull.repo == base.repo && pull.snapshot.base_branch == base.snapshot.head_branch {
            ParentRelation::Stack
        } else {
            ParentRelation::Work
        },
    )
}

/// The conditions that refuse closing the stream, rechecked in the closing
/// transaction.
pub(crate) fn completion_blockers(
    conn: &Connection,
    stream_id: StreamId,
    exempt: Option<SessionId>,
) -> Result<Vec<CompletionBlocker>, CoreError> {
    let sessions = crate::sessions::store::sessions_for_stream(conn, stream_id, u32::MAX)?
        .into_iter()
        .filter(|session| session.ended_at.is_none())
        .map(|session| (session.id, session.state));
    Ok(crate::status::completion_blockers(
        sessions,
        open_required_work(conn, stream_id)?,
        exempt,
    ))
}

/// The Issue that closing `closed` finished, if any: its nearest open
/// ancestor, past any already done (a stack under a done build still counts
/// as the Issue's work), when that is an Issue with no open work left, at
/// least one Delivery under it resolved, and nothing (no working or waiting
/// session) holding it open. A blocked Issue is skipped quietly; the person
/// archives it by hand.
pub(crate) fn auto_close_issue_parent(
    conn: &Connection,
    closed: StreamId,
) -> Result<Option<StreamId>, CoreError> {
    let mut below = db::require_stream(conn, closed)?;
    let mut seen = vec![closed];
    let parent = loop {
        let Some(parent_id) = below.parent_id else {
            return Ok(None);
        };
        if seen.contains(&parent_id) {
            return Ok(None);
        }
        seen.push(parent_id);
        let parent = db::require_stream(conn, parent_id)?;
        if parent.attention != Attention::Done {
            break parent;
        }
        below = parent;
    };
    if parent.kind != StreamKind::Issue {
        return Ok(None);
    }
    let parent_id = parent.id;
    let shipped = db::stream_descendants(conn, parent_id)?
        .iter()
        .any(|stream| {
            stream.kind == StreamKind::Delivery
                && stream.attention == Attention::Done
                && stream
                    .closure
                    .as_ref()
                    .is_some_and(|closure| closure.reason == Some(ClosureReason::Resolved))
        });
    if !shipped || open_required_work(conn, parent_id)? > 0 {
        return Ok(None);
    }
    let blockers = completion_blockers(conn, parent_id, None)?;
    if let Some(blocker) = blockers.first() {
        tracing::info!(
            stream_id = %parent_id,
            blocker = %blocker.message(),
            "issue left open after its builds closed"
        );
        return Ok(None);
    }
    Ok(Some(parent_id))
}

impl Core {
    /// After `closed` closes, archive the Issue it finished, as automation.
    /// That close is itself a Done dispatch, so it climbs to the next Issue.
    pub(crate) fn close_finished_issue(&self, closed: StreamId) {
        let parent = match self
            .lock()
            .and_then(|conn| auto_close_issue_parent(&conn, closed))
        {
            Ok(Some(parent)) => parent,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(stream_id = %closed, %error, "could not check the parent issue");
                return;
            }
        };
        if let Err(error) = self.dispatch(
            Actor::Automation,
            Action::SetAttention {
                stream_id: parent,
                change: AttentionChange::Done,
            },
        ) {
            tracing::warn!(stream_id = %parent, %error, "could not archive the finished issue");
        }
    }

    /// Recheck required open work for each ancestor after work reopens or
    /// changes parent relation. Stack predecessors stay done.
    pub(crate) fn reopen_work_ancestors(
        &self,
        tx: &Connection,
        id: ActionId,
        stream: &Stream,
    ) -> Result<(), CoreError> {
        let mut below = stream.clone();
        let mut seen = vec![stream.id];
        while let Some(parent_id) = below.parent_id {
            if seen.contains(&parent_id) {
                break;
            }
            seen.push(parent_id);
            let mut parent = db::require_stream(tx, parent_id)?;
            if parent.attention == Attention::Done && open_required_work(tx, parent_id)? > 0 {
                parent.attention = Attention::Active;
                parent.closure = None;
                parent.snoozed_until = None;
                parent.snoozed_at = None;
                parent.snooze_scope = None;
                parent.updated_at = self.now();
                db::update_stream(tx, &parent)?;
                crate::workflows::attached::resume_after_reopen(
                    tx,
                    Some(id),
                    &parent,
                    parent.updated_at,
                )?;
                db::insert_event(
                    tx,
                    &self.event(
                        id,
                        Some(parent.id),
                        parent.repository_id,
                        EventPayload::AttentionChanged {
                            from: Attention::Done,
                            to: Attention::Active,
                            snoozed_until: None,
                            scope: None,
                        },
                    ),
                )?;
            }
            below = parent;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(
        id: StreamId,
        parent_id: Option<StreamId>,
        relation: ParentRelation,
        done: bool,
        pull_request_merged: Option<bool>,
    ) -> Node {
        Node {
            id,
            parent_id,
            relation,
            done,
            pull_request_merged,
        }
    }

    #[test]
    fn stacks_are_required_inside_a_group_but_not_by_their_predecessor() {
        let [group, first, second, third, loose] = [(); 5].map(|()| StreamId::generate());
        let progress = tree_progress(&[
            node(group, None, ParentRelation::Work, false, None),
            node(first, Some(group), ParentRelation::Work, true, Some(true)),
            node(
                second,
                Some(first),
                ParentRelation::Stack,
                false,
                Some(false),
            ),
            node(
                third,
                Some(second),
                ParentRelation::Stack,
                false,
                Some(false),
            ),
            node(loose, Some(first), ParentRelation::Work, false, None),
        ]);
        let group = progress[&group];
        assert_eq!(group.work, Progress { done: 1, total: 4 });
        assert_eq!(group.stacked_pull_requests, Progress::default());
        assert_eq!(group.delivery, Progress { done: 1, total: 3 });
        let first = progress[&first];
        assert_eq!(first.work, Progress { done: 0, total: 1 });
        assert_eq!(first.stacked_pull_requests, Progress { done: 0, total: 2 });
        assert_eq!(first.delivery, Progress { done: 0, total: 2 });
        assert_eq!(progress[&second].stacked_pull_requests.total, 1);
        assert!(!progress.contains_key(&third));
    }
}
