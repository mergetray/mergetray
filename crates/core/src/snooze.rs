//! Snoozes as an overlay on the stream tree. Each stream stores only its own
//! snooze; a branch snooze defers the streams under it too, without touching
//! their records, so their own snoozes survive the branch waking. Whether a
//! snooze still holds is decided when asked, from the time and from activity.

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::domain::{Attention, SnoozeScope, Stream};
use crate::error::CoreError;
use crate::ids::StreamId;
use crate::readiness::StreamRef;
use crate::status::{Snooze, SnoozeStatus, WakeCondition};
use crate::time::Timestamp;

/// Event kinds that count as new activity and wake a snooze until activity.
/// Automation findings wake their stream explicitly; routine unreviewed
/// automation turns are not activity.
/// Keep the predicate aligned with the `events_stream_wake` partial index.
const LAST_WAKE: &str = "(SELECT MAX(e.occurred_at) FROM events e WHERE e.stream_id = streams.id
    AND e.kind IN ('pull_request_attached', 'pull_request_changed', 'session_turn_finished',
        'approval_requested', 'session_needs_you', 'session_failed')
)";

/// One stream's snooze inputs.
#[derive(Debug, Clone)]
pub(crate) struct Node {
    pub id: StreamId,
    pub parent_id: Option<StreamId>,
    pub title: String,
    pub attention: Attention,
    pub snoozed_until: Option<Timestamp>,
    pub snoozed_at: Option<Timestamp>,
    pub scope: Option<SnoozeScope>,
    pub woken_at: Option<Timestamp>,
    /// Its latest qualifying activity.
    pub last_wake: Option<Timestamp>,
}

/// Every stream's snooze status at `now`, with one query.
pub(crate) fn load(
    conn: &Connection,
    now: Timestamp,
) -> Result<HashMap<StreamId, SnoozeStatus>, CoreError> {
    let (nodes, activity_snooze_days) = query_nodes(conn, "SELECT {COLUMNS} FROM streams", [])?;
    Ok(resolve(&nodes, now, activity_snooze_days))
}

/// The ids in the tree `?1` belongs to: its root and everything under it, and
/// its own ancestors even if containment loops.
const TREE: &str = "WITH RECURSIVE up(id, parent_id) AS (
        SELECT id, parent_id FROM streams WHERE id = ?1
        UNION SELECT s.id, s.parent_id FROM streams s JOIN up ON s.id = up.parent_id
    ), tree(id) AS (
        SELECT id FROM up WHERE parent_id IS NULL
        UNION SELECT s.id FROM streams s JOIN tree ON s.parent_id = tree.id
    ), members(id) AS (SELECT id FROM tree UNION SELECT id FROM up)";

/// The ids in the union of whole trees containing the stream ids in `?1` (JSON array).
const TREES: &str = "WITH RECURSIVE up(id, parent_id) AS (
        SELECT id, parent_id FROM streams WHERE id IN (SELECT value FROM json_each(?1))
        UNION SELECT s.id, s.parent_id FROM streams s JOIN up ON s.id = up.parent_id
    ), tree(id) AS (
        SELECT id FROM up WHERE parent_id IS NULL
        UNION SELECT s.id FROM streams s JOIN tree ON s.parent_id = tree.id
    ), members(id) AS (SELECT id FROM tree UNION SELECT id FROM up)";

/// Every stream in the tree `stream_id` belongs to; empty if it doesn't exist.
pub(crate) fn tree(conn: &Connection, stream_id: StreamId) -> Result<Vec<StreamId>, CoreError> {
    let mut statement = conn.prepare_cached(&format!("{TREE} SELECT id FROM members"))?;
    Ok(statement
        .query_map([stream_id], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?)
}

/// Snooze statuses for the tree `stream_id` belongs to, from its root down:
/// all that one stream's snoozes, and its ancestors', can depend on.
pub(crate) fn load_tree(
    conn: &Connection,
    now: Timestamp,
    stream_id: StreamId,
) -> Result<HashMap<StreamId, SnoozeStatus>, CoreError> {
    let (nodes, activity_snooze_days) = query_nodes(
        conn,
        &format!("{TREE} SELECT {{COLUMNS}} FROM streams WHERE id IN (SELECT id FROM members)"),
        [stream_id],
    )?;
    Ok(resolve(&nodes, now, activity_snooze_days))
}

/// Every stream id and snooze status for the union of whole trees containing `stream_ids`.
pub(crate) fn load_trees(
    conn: &Connection,
    now: Timestamp,
    stream_ids: &[StreamId],
) -> Result<(Vec<StreamId>, HashMap<StreamId, SnoozeStatus>), CoreError> {
    if stream_ids.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }
    let ids_json = serde_json::to_string(stream_ids)?;
    let (nodes, activity_snooze_days) = query_nodes(
        conn,
        &format!("{TREES} SELECT {{COLUMNS}} FROM streams WHERE id IN (SELECT id FROM members)"),
        [ids_json],
    )?;
    let scope = nodes.iter().map(|node| node.id).collect();
    Ok((scope, resolve(&nodes, now, activity_snooze_days)))
}

fn query_nodes<P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> Result<(Vec<Node>, u32), CoreError> {
    let activity_snooze_days: u32 = conn
        .prepare_cached("SELECT activity_snooze_days FROM settings WHERE id = 1")?
        .query_row([], |row| row.get(0))?;
    // Skip per-stream wake-event probes unless this stream is activity-snoozed
    // or a branch activity-snooze exists anywhere in the database.
    let columns = format!(
        "id, parent_id, title, attention, snoozed_until, snoozed_at, snooze_scope, woken_at,
         CASE
             WHEN (attention = 'snoozed' AND snoozed_until IS NULL AND snoozed_at IS NOT NULL)
                  OR EXISTS (
                      SELECT 1 FROM streams b
                      WHERE b.attention = 'snoozed'
                        AND b.snooze_scope = 'branch'
                        AND b.snoozed_until IS NULL
                        AND b.snoozed_at IS NOT NULL
                  )
             THEN {LAST_WAKE}
         END"
    );
    let mut statement = conn.prepare_cached(&sql.replace("{COLUMNS}", &columns))?;
    let nodes = statement
        .query_map(params, |row| {
            Ok(Node {
                id: row.get(0)?,
                parent_id: row.get(1)?,
                title: row.get(2)?,
                attention: row.get(3)?,
                snoozed_until: row.get(4)?,
                snoozed_at: row.get(5)?,
                scope: row.get(6)?,
                woken_at: row.get(7)?,
                last_wake: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((nodes, activity_snooze_days))
}

/// Each open stream's own and inherited snoozes that still hold. A snooze
/// that began before the stream was last woken no longer defers it.
pub(crate) fn resolve(
    nodes: &[Node],
    now: Timestamp,
    activity_snooze_days: u32,
) -> HashMap<StreamId, SnoozeStatus> {
    let by_id: HashMap<StreamId, &Node> = nodes.iter().map(|node| (node.id, node)).collect();
    let ancestors = |node: &Node| {
        let mut chain = Vec::new();
        let mut seen = HashSet::from([node.id]);
        let mut cursor = node.parent_id;
        while let Some(id) = cursor {
            // Defensive: containment must be a tree.
            let Some(parent) = by_id.get(&id).filter(|_| seen.insert(id)) else {
                break;
            };
            chain.push(*parent);
            cursor = parent.parent_id;
        }
        chain
    };
    // Activity anywhere under a stream wakes its branch snooze.
    let mut branch_wake: HashMap<StreamId, Timestamp> = HashMap::new();
    if nodes.iter().any(|node| {
        node.attention == Attention::Snoozed
            && node.scope == Some(SnoozeScope::Branch)
            && node.snoozed_until.is_none()
            && node.snoozed_at.is_some()
    }) {
        for node in nodes {
            let Some(at) = node.last_wake else { continue };
            for holder in std::iter::once(node).chain(ancestors(node)) {
                let latest = branch_wake.entry(holder.id).or_insert(at);
                *latest = (*latest).max(at);
            }
        }
    }
    let held: HashMap<StreamId, Snooze> = nodes
        .iter()
        .filter_map(|node| {
            let scope = node.scope.unwrap_or(SnoozeScope::Stream);
            let activity = match scope {
                SnoozeScope::Stream => node.last_wake,
                SnoozeScope::Branch => branch_wake.get(&node.id).copied(),
            };
            holding(node, scope, activity, now, activity_snooze_days).map(|s| (node.id, s))
        })
        .collect();
    let has_held_branch = held
        .values()
        .any(|snooze| snooze.scope == SnoozeScope::Branch);
    let defers =
        |node: &Node, snooze: &Snooze| node.woken_at.is_none_or(|woken| snooze.snoozed_at > woken);
    nodes
        .iter()
        .filter(|node| node.attention != Attention::Done)
        .map(|node| {
            let own = held.get(&node.id).cloned();
            let inherited: Vec<Snooze> = if has_held_branch {
                ancestors(node)
                    .into_iter()
                    .filter_map(|ancestor| held.get(&ancestor.id))
                    .filter(|snooze| snooze.scope == SnoozeScope::Branch && defers(node, snooze))
                    .cloned()
                    .collect()
            } else {
                Vec::new()
            };
            let effective = own
                .iter()
                .filter(|snooze| defers(node, snooze))
                .chain(&inherited)
                .fold(None::<&Snooze>, |latest, snooze| match latest {
                    Some(latest) if latest.wake.wakes_at() >= snooze.wake.wakes_at() => {
                        Some(latest)
                    }
                    _ => Some(snooze),
                })
                .cloned();
            (
                node.id,
                SnoozeStatus {
                    effective,
                    own,
                    inherited,
                },
            )
        })
        .collect()
}

/// The stream's own snooze, if it hasn't ended by time or `activity`.
fn holding(
    node: &Node,
    scope: SnoozeScope,
    activity: Option<Timestamp>,
    now: Timestamp,
    activity_snooze_days: u32,
) -> Option<Snooze> {
    if node.attention != Attention::Snoozed {
        return None;
    }
    let snoozed_at = node.snoozed_at?;
    let wake = if let Some(at) = node.snoozed_until {
        WakeCondition::Time { at }
    } else if activity.is_some_and(|at| at > snoozed_at) {
        return None;
    } else {
        WakeCondition::Activity {
            fallback_at: snoozed_at
                .plus_millis(i64::from(activity_snooze_days).saturating_mul(86_400_000)),
        }
    };
    (wake.wakes_at() > now).then(|| Snooze {
        source: StreamRef {
            id: node.id,
            title: node.title.clone(),
        },
        scope,
        snoozed_at,
        wake,
    })
}

/// Attention as the person sees it: done, deferred by a snooze, or active.
pub(crate) fn effective_attention(stream: &Stream, status: Option<&SnoozeStatus>) -> Attention {
    if stream.attention == Attention::Done {
        Attention::Done
    } else if status.is_some_and(|status| status.effective.is_some()) {
        Attention::Snoozed
    } else {
        Attention::Active
    }
}

/// Brings `stream` back to the person's attention from a snooze or done:
/// clears its own snooze, except a branch snooze that still defers open
/// streams under it, and stops earlier snoozes from deferring it. Returns the
/// attention it had as the person saw it, or `None` when nothing it shows
/// changes, as for a woken stream whose branch snooze is kept for the rest.
pub(crate) fn wake(
    stream: &mut Stream,
    status: Option<&SnoozeStatus>,
    open_below: bool,
    now: Timestamp,
) -> Option<Attention> {
    let from = effective_attention(stream, status);
    let keeps_branch = stream.attention == Attention::Snoozed
        && open_below
        && status
            .and_then(|status| status.own.as_ref())
            .is_some_and(|own| own.scope == SnoozeScope::Branch);
    if from == Attention::Active && (stream.attention == Attention::Active || keeps_branch) {
        return None;
    }
    if !keeps_branch {
        stream.attention = Attention::Active;
        stream.closure = None;
        stream.snoozed_until = None;
        stream.snoozed_at = None;
        stream.snooze_scope = None;
    }
    stream.woken_at = Some(now);
    stream.updated_at = now;
    Some(if from == Attention::Active {
        Attention::Snoozed
    } else {
        from
    })
}

/// A finished result brings its stream back through its own or inherited snooze.
pub(crate) fn wake_for_result(
    conn: &Connection,
    id: StreamId,
    now: Timestamp,
    action_id: Option<crate::ids::ActionId>,
) -> Result<(), CoreError> {
    let mut stream = crate::db::require_stream(conn, id)?;
    let snoozes = load_tree(conn, now, id)?;
    if let Some(from) = wake(
        &mut stream,
        snoozes.get(&id),
        crate::db::stream_has_open_descendants(conn, id)?,
        now,
    ) {
        crate::db::update_stream(conn, &stream)?;
        if from == Attention::Done {
            crate::workflows::attached::resume_after_reopen(conn, action_id, &stream, now)?;
        }
        crate::db::insert_event(
            conn,
            &crate::events::Event {
                id: crate::ids::EventId::generate(),
                stream_id: Some(id),
                repository_id: stream.repository_id,
                action_id,
                occurred_at: now,
                payload: crate::events::EventPayload::AttentionChanged {
                    from,
                    to: Attention::Active,
                    snoozed_until: None,
                    scope: None,
                },
            },
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;

    fn node(id: StreamId, parent_id: Option<StreamId>) -> Node {
        Node {
            id,
            parent_id,
            title: String::new(),
            attention: Attention::Active,
            snoozed_until: None,
            snoozed_at: None,
            scope: None,
            woken_at: None,
            last_wake: None,
        }
    }

    fn snoozed(mut node: Node, until: Option<i64>, scope: SnoozeScope) -> Node {
        node.attention = Attention::Snoozed;
        node.snoozed_until = until.map(Timestamp::from_millis);
        node.snoozed_at = Some(Timestamp::from_millis(0));
        node.scope = Some(scope);
        node
    }

    #[test]
    fn a_cycle_in_containment_does_not_loop() {
        let (a, b) = (StreamId::generate(), StreamId::generate());
        let nodes = [
            snoozed(node(a, Some(b)), Some(HOUR), SnoozeScope::Branch),
            node(b, Some(a)),
        ];
        let resolved = resolve(&nodes, Timestamp::from_millis(1), 7);
        assert_eq!(resolved[&b].effective.as_ref().unwrap().source.id, a);
    }
}
