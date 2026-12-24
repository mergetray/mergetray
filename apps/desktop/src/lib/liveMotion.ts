import type { LiveGraph } from "./liveGraph";

/**
 * Happening now's motion: springs that glide toward layout targets, and the
 * one-off effects a change between two layouts earns. Every effect here is
 * an observed change; nothing loops for decoration.
 */

/** Critically damped: about 400 ms to settle, never overshooting. */
const OMEGA = 12;

export interface SpringState {
  x: number;
  v: number;
}

/** One exact critically damped step, stable for any frame length. */
export function stepSpring(state: SpringState, target: number, dt: number): SpringState {
  const delta = state.x - target;
  const decay = Math.exp(-OMEGA * dt);
  const drift = state.v + OMEGA * delta;
  return {
    x: target + (delta + drift * dt) * decay,
    v: (state.v - OMEGA * drift * dt) * decay,
  };
}

/** True once a spring is close enough to stop drawing frames for it. */
export function springAtRest(state: SpringState, target: number): boolean {
  return Math.abs(state.x - target) < 0.05 && Math.abs(state.v) < 0.05;
}

export type LiveEffect =
  /** Arrived in Needs you: one ripple, then it settles. */
  | { kind: "ripple"; id: string }
  /** Checks finished: a green flash, or a red crack. */
  | { kind: "checks"; id: string; result: "pass" | "fail" }
  /** A running review session finished its turn, so its review posted: a pulse inward. */
  | { kind: "review"; id: string }
  /** Done: a flare before it fades. */
  | { kind: "flare"; id: string };

/** The effects that the change from one layout to the next earns. */
export function graphEffects(previous: LiveGraph | null, next: LiveGraph): LiveEffect[] {
  if (previous === null) return [];
  const before = new Map(previous.nodes.map((node) => [node.id, node]));
  const effects: LiveEffect[] = [];
  const present = new Set<string>();
  for (const node of next.nodes) {
    present.add(node.id);
    const old = before.get(node.id);
    if (node.ring === "needs_you" && old?.ring !== "needs_you")
      effects.push({ kind: "ripple", id: node.id });
    if (old === undefined) continue;
    if (node.pr !== null && old.pr?.number === node.pr.number) {
      if (node.pr.checks === "passing" && old.pr.checks !== "passing")
        effects.push({ kind: "checks", id: node.id, result: "pass" });
      if (node.pr.checks === "failing" && old.pr.checks !== "failing")
        effects.push({ kind: "checks", id: node.id, result: "fail" });
    }
    if (old.reviews.some((review) => node.reviewsFinished.includes(review)))
      effects.push({ kind: "review", id: node.id });
  }
  for (const node of previous.nodes)
    if (!present.has(node.id) && next.finished.has(node.id))
      effects.push({ kind: "flare", id: node.id });
  return effects;
}
