import type { InboxGroup } from "../bindings/InboxGroup";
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

/**
 * A stream's inline label: "marked" draws it first and over others, "label"
 * draws it where it fits. Hover never adds a label, since its tooltip already
 * names the stream. Home links the hovered stream back as the highlight, so
 * a highlight on the hovered stream doesn't count either.
 */
export function inlineLabel(
  ring: InboxGroup,
  { detailed, highlighted, hovered }: { detailed: boolean; highlighted: boolean; hovered: boolean },
): "none" | "label" | "marked" {
  if (highlighted && !hovered) return "marked";
  return detailed || ring === "needs_you" ? "label" : "none";
}

/** How long a label takes to fade back in once its tooltip closes. */
const LABEL_FADE_S = 0.12;

/** A label's opacity: gone on the first frame of a hover, back in a quick fade. */
export function stepLabelFade(
  opacity: number,
  hovered: boolean,
  dt: number,
  instant: boolean,
): number {
  if (hovered) return 0;
  return instant ? 1 : Math.min(1, opacity + dt / LABEL_FADE_S);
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

/**
 * Seconds per turn around you, by ring. Slow enough to read as drift, and
 * slower further out, as orbits are. The rings turn counter-clockwise.
 */
export const ORBIT_PERIOD_S: Record<InboxGroup, number> = {
  needs_you: 180,
  working: 240,
  waiting: 300,
  idle: 420,
};

const TAU = 2 * Math.PI;
/** How quickly the drift eases to a stop under the pointer, or back up. */
const ORBIT_EASE_S = 0.4;
/** How long a flung spin takes to ease out. */
const FLING_EASE_S = 0.35;
/** The fastest a fling may turn the system, radians per second. */
const MAX_FLING = 4;
/** A pointer held this long before letting go flings nothing. */
const FLING_STALE_S = 0.08;

export interface OrbitState {
  /** Each ring's drift so far, in [0, 2π). */
  phase: Record<InboxGroup, number>;
  /** 0 stopped, 1 full drift. */
  speed: number;
  /** What dragging has turned the whole system by, in [0, 2π). */
  spin: number;
  /** A fling still carrying the spin on, radians per second. */
  spinVelocity: number;
}

export function restingOrbit(): OrbitState {
  return {
    phase: { needs_you: 0, working: 0, waiting: 0, idle: 0 },
    speed: 1,
    spin: 0,
    spinVelocity: 0,
  };
}

/** A ring's whole turn: its drift plus the system's spin. Add it to an angle on the ring. */
export function orbitAngle(state: OrbitState, ring: InboxGroup): number {
  return state.phase[ring] + state.spin;
}

interface OrbitConditions {
  /** The pointer is over the graph: hold still so streams are easy to hit. */
  paused: boolean;
  reducedMotion: boolean;
  /** The system is being spun by hand: it follows the pointer, not momentum. */
  dragging?: boolean;
}

function wrap(angle: number): number {
  return ((angle % TAU) + TAU) % TAU;
}

/**
 * One frame: rings drift at their pace, easing to a stop when paused, and a
 * fling eases out. Reduced motion has neither; only a drag turns the system.
 */
export function stepOrbit(
  state: OrbitState,
  dt: number,
  { paused, reducedMotion, dragging = false }: OrbitConditions,
): OrbitState {
  if (reducedMotion) return { ...state, speed: 0, spinVelocity: 0 };
  let { spin, spinVelocity } = state;
  if (!dragging && spinVelocity !== 0) {
    spin = wrap(spin + spinVelocity * dt);
    spinVelocity *= Math.exp(-dt / FLING_EASE_S);
    if (Math.abs(spinVelocity) < 0.01) spinVelocity = 0;
  }
  const target = paused ? 0 : 1;
  const eased = state.speed + (target - state.speed) * (1 - Math.exp(-dt / ORBIT_EASE_S));
  const speed = Math.abs(eased - target) < 0.002 ? target : eased;
  if (speed === 0) return { phase: state.phase, speed, spin, spinVelocity };
  const turn = (ring: InboxGroup) =>
    wrap(state.phase[ring] - (speed * dt * TAU) / ORBIT_PERIOD_S[ring]);
  return {
    phase: {
      needs_you: turn("needs_you"),
      working: turn("working"),
      waiting: turn("waiting"),
      idle: turn("idle"),
    },
    speed,
    spin,
    spinVelocity,
  };
}

/** Turns the system by a dragged angle, `dt` seconds after the last; tracks its speed for a fling. */
export function dragOrbit(
  state: OrbitState,
  delta: number,
  dt: number,
  reducedMotion: boolean,
): OrbitState {
  const measured = dt > 0 ? 0.5 * state.spinVelocity + 0.5 * (delta / dt) : state.spinVelocity;
  return {
    ...state,
    spin: wrap(state.spin + delta),
    spinVelocity: reducedMotion ? 0 : Math.max(-MAX_FLING, Math.min(MAX_FLING, measured)),
  };
}

/** Lets go of a drag `idle` seconds after the pointer last moved: a moving release flings. */
export function releaseOrbit(state: OrbitState, idle: number): OrbitState {
  return idle > FLING_STALE_S ? { ...state, spinVelocity: 0 } : state;
}

/** True while the orbit needs frames: drifting, easing to a stop, or flung. */
export function orbitMoving(
  state: OrbitState,
  { paused, reducedMotion, dragging = false }: OrbitConditions,
): boolean {
  if (reducedMotion) return false;
  return (!dragging && state.spinVelocity !== 0) || !(paused && state.speed === 0);
}
