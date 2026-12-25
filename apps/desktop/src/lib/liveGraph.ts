import type { AgentTaskKind } from "../bindings/AgentTaskKind";
import type { ChecksState } from "../bindings/ChecksState";
import type { InboxGroup } from "../bindings/InboxGroup";
import type { SessionActivity } from "../bindings/SessionActivity";
import type { StreamKind } from "../bindings/StreamKind";
import type { StreamSummary } from "../bindings/StreamSummary";

/**
 * Happening now: where each of your open streams sits around you.
 *
 * Readiness picks the ring (Needs you closest), and a hash of the stream's id
 * picks its angle, so a refetch or a reorder never moves anything. A change
 * in readiness moves a stream straight in or out along its own line. This is
 * the pure half: targets only. `liveMotion` glides toward them.
 */

/** Distance from you, as a fraction of the graph's half-size. */
export const RING_RADIUS: Record<InboxGroup, number> = {
  needs_you: 0.3,
  working: 0.56,
  waiting: 0.78,
  idle: 0.95,
};

/** Closest first: a lower number is more urgent. */
const RING_ORDER: Record<InboxGroup, number> = { needs_you: 0, working: 1, waiting: 2, idle: 3 };

const TAU = 2 * Math.PI;
/** How far a sub-stream may sit from its parent's angle, either way. */
const CHILD_SPREAD = 0.28;
/** The widest gap relaxation asks for between neighbours on a ring. */
const MAX_GAP: Record<InboxGroup, number> = {
  needs_you: 0.5,
  working: 0.32,
  waiting: 0.24,
  idle: 0.03,
};

const REVIEW_PURPOSES: ReadonlySet<AgentTaskKind> = new Set([
  "local_review",
  "review_pull_request",
]);

export interface LiveSatellite {
  id: string;
  /** Where it orbits, before the renderer turns it. */
  angle: number;
}

export interface LiveNode {
  id: string;
  title: string;
  nextAction: string;
  ring: InboxGroup;
  kind: StreamKind;
  /** Radians, 0 pointing right, growing clockwise on screen. */
  angle: number;
  /** A fraction of the half-size (see `RING_RADIUS`); unused while tethered. */
  radius: number;
  /** Relative node size: Issues are larger, idle dust smaller. */
  size: number;
  /** The Issue this Delivery sub-stream orbits on a short tether, if any. */
  tether: string | null;
  /** The parent stream when it is on the graph too. */
  parentId: string | null;
  /** Exactly one work session is running: the node itself comes alive. */
  spark: boolean;
  /** Two or more running work sessions: one satellite each. */
  satellites: LiveSatellite[];
  /** Running review sessions, drawn as marks on the rim. */
  reviews: string[];
  /**
   * Review sessions that finished their turn (`idle`). A running review that
   * shows up here next time has posted; one that pauses, fails or is
   * interrupted hasn't.
   */
  reviewsFinished: string[];
  /** Requested human reviewers' initials, on the rim. */
  reviewers: string[];
  pr: { number: number; checks: ChecksState; progress: number } | null;
}

export interface LiveGraph {
  nodes: LiveNode[];
  /** Streams in the input that are done, so a leaving node can flare. */
  finished: ReadonlySet<string>;
}

/** A stable angle in [0, 2π) from an id (FNV-1a). */
export function angleOf(id: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < id.length; i++) {
    hash ^= id.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return ((hash >>> 0) / 0x100000000) * TAU;
}

function running(session: SessionActivity): boolean {
  return session.state === "working" || session.state === "starting";
}

function isReview(session: SessionActivity): boolean {
  return session.purpose !== null && REVIEW_PURPOSES.has(session.purpose);
}

function wrap(angle: number): number {
  return ((angle % TAU) + TAU) % TAU;
}

/**
 * Moves streams on one ring as little as possible so neighbours are at least
 * a gap apart, keeping their order. Requiring `x[i+1] - x[i] >= gap` is the
 * same as requiring `x[i] - i * gap` to never decrease, so the least-squares
 * answer is an isotonic regression (pool adjacent violators). The circle is
 * cut at its widest gap, which no stream needs to cross.
 */
function relax(angles: Map<string, number>, ids: string[], maxGap: number): void {
  if (ids.length < 2) return;
  const gap = Math.min(maxGap, (0.9 * TAU) / ids.length);
  const sorted = [...ids].sort((a, b) => (angles.get(a) ?? 0) - (angles.get(b) ?? 0));
  const raw = sorted.map((id) => angles.get(id) ?? 0);
  let cut = 0;
  let widest = -1;
  raw.forEach((angle, i) => {
    const between = wrap((raw[(i + 1) % raw.length] ?? 0) - angle) || TAU;
    if (between > widest) {
      widest = between;
      cut = (i + 1) % raw.length;
    }
  });
  const order = [...sorted.slice(cut), ...sorted.slice(0, cut)];
  const first = angles.get(order[0] ?? "") ?? 0;
  const shifted = order.map((id, i) => {
    const angle = angles.get(id) ?? 0;
    return (angle < first ? angle + TAU : angle) - i * gap;
  });
  const blocks: { sum: number; count: number }[] = [];
  for (const value of shifted) {
    blocks.push({ sum: value, count: 1 });
    for (;;) {
      const last = blocks[blocks.length - 1];
      const before = blocks[blocks.length - 2];
      if (last === undefined || before === undefined) break;
      if (before.sum / before.count <= last.sum / last.count) break;
      blocks.pop();
      before.sum += last.sum;
      before.count += last.count;
    }
  }
  const fitted = blocks.flatMap((block) =>
    Array<number>(block.count).fill(block.sum / block.count),
  );
  // The ring closes: the last must stay a gap short of the first, one turn on.
  const span = (fitted[fitted.length - 1] ?? 0) - (fitted[0] ?? 0);
  const room = TAU - ids.length * gap;
  const mean = fitted.reduce((a, b) => a + b, 0) / fitted.length;
  const scale = span > room ? room / span : 1;
  order.forEach((id, i) => {
    angles.set(id, wrap(mean + ((fitted[i] ?? mean) - mean) * scale + i * gap));
  });
}

function initials(login: string): string {
  return login.slice(0, 2).toUpperCase();
}

/** Lays out your open, unsnoozed streams. Done ones are only remembered. */
export function layoutLiveGraph(streams: readonly StreamSummary[]): LiveGraph {
  const finished = new Set<string>();
  const shown: StreamSummary[] = [];
  for (const summary of streams) {
    if (summary.status.lifecycle.state === "done") finished.add(summary.stream.id);
    else if (summary.status.group !== null && summary.status.snooze.effective === null)
      shown.push(summary);
  }
  const byId = new Map(shown.map((s) => [s.stream.id, s]));
  const parentOf = (s: StreamSummary) =>
    s.stream.parentId !== null && byId.has(s.stream.parentId) ? s.stream.parentId : null;
  // A sub-stream rides its Issue's tether unless it is more urgent than the
  // Issue: then it breaks free to its own, closer ring, so what needs you is
  // never drawn farther out than its readiness says.
  const tetherOf = (s: StreamSummary) => {
    const parent = parentOf(s);
    const issue = parent === null ? undefined : byId.get(parent);
    if (parent === null || issue?.stream.kind !== "issue") return null;
    const urgency = RING_ORDER[s.status.group ?? "idle"];
    return urgency < RING_ORDER[issue.status.group ?? "idle"] ? null : parent;
  };

  // Base angles: roots hash, sub-streams lean toward their parent's angle.
  const base = new Map<string, number>();
  const baseOf = (s: StreamSummary, depth = 0): number => {
    const known = base.get(s.stream.id);
    if (known !== undefined) return known;
    const parent = parentOf(s);
    const parentSummary = parent === null ? undefined : byId.get(parent);
    const angle =
      parentSummary === undefined || depth > 32
        ? angleOf(s.stream.id)
        : wrap(
            baseOf(parentSummary, depth + 1) +
              (angleOf(s.stream.id) / TAU - 0.5) * 2 * CHILD_SPREAD,
          );
    base.set(s.stream.id, angle);
    return angle;
  };
  for (const s of shown) baseOf(s);

  const angles = new Map(base);
  const rings = new Map<InboxGroup, string[]>();
  for (const s of shown) {
    if (tetherOf(s) !== null) continue;
    const ring = s.status.group ?? "idle";
    rings.set(ring, [...(rings.get(ring) ?? []), s.stream.id]);
  }
  for (const [ring, ids] of rings) relax(angles, ids, MAX_GAP[ring]);

  // Tethered sub-streams share their Issue's orbit evenly, in hash order.
  const orbiting = new Map<string, string[]>();
  for (const s of shown) {
    const tether = tetherOf(s);
    if (tether !== null) orbiting.set(tether, [...(orbiting.get(tether) ?? []), s.stream.id]);
  }
  for (const children of orbiting.values()) {
    const sorted = [...children].sort((a, b) => angleOf(a) - angleOf(b));
    const start = angleOf(sorted[0] ?? "");
    sorted.forEach((id, i) => angles.set(id, wrap(start + (i * TAU) / sorted.length)));
  }

  const nodes = shown.map((s): LiveNode => {
    const id = s.stream.id;
    const ring = s.status.group ?? "idle";
    const live = s.status.execution.filter(running);
    const work = live.filter((session) => !isReview(session));
    const tether = tetherOf(s);
    const pr = s.status.pullRequest;
    const total = pr === null ? 0 : pr.checks.passed + pr.checks.failed + pr.checks.pending;
    return {
      id,
      title: s.stream.title,
      nextAction: s.readiness.nextAction,
      ring,
      kind: s.stream.kind,
      angle: angles.get(id) ?? 0,
      radius: RING_RADIUS[ring],
      size:
        (s.stream.kind === "issue" ? 1.5 : tether === null ? 1 : 0.8) * (ring === "idle" ? 0.5 : 1),
      tether,
      parentId: parentOf(s),
      spark: work.length === 1,
      satellites:
        work.length < 2
          ? []
          : work.map((session, i) => ({
              id: session.sessionId,
              angle: wrap(angleOf(id) + (i * TAU) / work.length),
            })),
      reviews: live.filter(isReview).map((session) => session.sessionId),
      reviewsFinished: s.status.execution
        .filter((session) => isReview(session) && session.state === "idle")
        .map((session) => session.sessionId),
      reviewers: pr === null ? [] : pr.reviewRequestedFrom.map(initials),
      pr:
        pr?.state !== "open"
          ? null
          : {
              number: pr.number,
              checks: pr.checks.state,
              progress: total === 0 ? 0 : pr.checks.passed / total,
            },
    };
  });
  return { nodes, finished };
}
