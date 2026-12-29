import { describe, expect, it } from "vitest";
import type { ChecksState } from "../bindings/ChecksState";
import type { LiveGraph, LiveNode } from "./liveGraph";
import {
  graphEffects,
  inlineLabel,
  dragOrbit,
  orbitAngle,
  orbitMoving,
  releaseOrbit,
  restingOrbit,
  stepLabelFade,
  stepOrbit,
  stepSpring,
  type OrbitState,
} from "./liveMotion";

function liveNode(id: string, overrides: Partial<LiveNode> = {}): LiveNode {
  return {
    id,
    title: id,
    nextAction: "",
    ring: "working",
    kind: "delivery",
    angle: 0,
    size: 1,
    tether: null,
    parentId: null,
    spark: false,
    satellites: [],
    reviews: [],
    reviewsFinished: [],
    reviewers: [],
    pr: null,
    ...overrides,
  };
}

function graph(nodes: LiveNode[], finished: string[] = []): LiveGraph {
  return { nodes, finished: new Set(finished) };
}

const pr = (checks: ChecksState) => ({ number: 1, checks, progress: 0.5 });

describe("stepSpring", () => {
  it("settles on its target in about 400 ms without overshooting", () => {
    let state = { x: 0, v: 0 };
    let max = 0;
    for (let t = 0; t < 0.4; t += 1 / 60) {
      state = stepSpring(state, 100, 1 / 60);
      max = Math.max(max, state.x);
    }
    expect(state.x).toBeGreaterThan(95);
    expect(max).toBeLessThanOrEqual(100);
  });

  it("stays stable across a long frame", () => {
    const state = stepSpring({ x: 0, v: 0 }, 100, 2);
    expect(state.x).toBeCloseTo(100, 0);
  });
});

describe("graphEffects", () => {
  it("plays nothing on the first layout", () => {
    expect(graphEffects(null, graph([liveNode("a", { ring: "needs_you" })]))).toEqual([]);
  });

  it("ripples once when a stream arrives in Needs you", () => {
    const before = graph([liveNode("a", { ring: "working" })]);
    const after = graph([liveNode("a", { ring: "needs_you" })]);
    expect(graphEffects(before, after)).toEqual([{ kind: "ripple", id: "a" }]);
    expect(graphEffects(after, after)).toEqual([]);
  });

  it("flashes when checks pass or fail", () => {
    const pending = graph([liveNode("a", { pr: pr("pending") })]);
    expect(graphEffects(pending, graph([liveNode("a", { pr: pr("passing") })]))).toEqual([
      { kind: "checks", id: "a", result: "pass" },
    ]);
    expect(graphEffects(pending, graph([liveNode("a", { pr: pr("failing") })]))).toEqual([
      { kind: "checks", id: "a", result: "fail" },
    ]);
  });

  it("pulses inward when a running review session finishes its turn", () => {
    const before = graph([liveNode("a", { reviews: ["r"] })]);
    const after = graph([liveNode("a", { reviewsFinished: ["r"] })]);
    expect(graphEffects(before, after)).toEqual([{ kind: "review", id: "a" }]);
    // Staying finished is not another post.
    expect(graphEffects(after, after)).toEqual([]);
  });

  it("does not pulse when a review only pauses, fails or disappears", () => {
    const before = graph([liveNode("a", { reviews: ["r"] })]);
    // waiting_for_input, failed and interrupted are neither running nor finished.
    expect(graphEffects(before, graph([liveNode("a")]))).toEqual([]);
  });

  it("flares a stream that finished, but not one that only left", () => {
    const before = graph([liveNode("a"), liveNode("b")]);
    expect(graphEffects(before, graph([], ["a"]))).toEqual([{ kind: "flare", id: "a" }]);
  });
});

describe("inlineLabel", () => {
  const plain = { detailed: false, highlighted: false, hovered: false };

  it("labels Needs you, and every stream in the full view", () => {
    expect(inlineLabel("needs_you", plain)).toBe("label");
    expect(inlineLabel("working", { ...plain, detailed: true })).toBe("label");
    expect(inlineLabel("idle", { ...plain, detailed: true })).toBe("label");
    expect(inlineLabel("working", plain)).toBe("none");
    expect(inlineLabel("idle", plain)).toBe("none");
  });

  it("marks a stream highlighted from the list", () => {
    expect(inlineLabel("idle", { ...plain, highlighted: true })).toBe("marked");
    expect(inlineLabel("waiting", { ...plain, highlighted: true })).toBe("marked");
  });

  it("never labels a hovered outer-orbit stream, even when Home links it back", () => {
    for (const ring of ["working", "waiting", "idle"] as const) {
      expect(inlineLabel(ring, { ...plain, hovered: true })).toBe("none");
      expect(inlineLabel(ring, { ...plain, hovered: true, highlighted: true })).toBe("none");
    }
  });

  it("keeps a hovered labelled stream's spot unmarked, so others stay put", () => {
    expect(inlineLabel("needs_you", { ...plain, hovered: true, highlighted: true })).toBe("label");
  });
});

describe("stepLabelFade", () => {
  it("hides a hovered label at once, on the first frame", () => {
    expect(stepLabelFade(1, true, 1 / 60, false)).toBe(0);
    expect(stepLabelFade(1, true, 0, false)).toBe(0);
  });

  it("fades a label back in when the hover ends", () => {
    let opacity = 0;
    opacity = stepLabelFade(opacity, false, 1 / 60, false);
    expect(opacity).toBeGreaterThan(0);
    expect(opacity).toBeLessThan(1);
    for (let i = 0; i < 30; i++) opacity = stepLabelFade(opacity, false, 1 / 60, false);
    expect(opacity).toBe(1);
  });

  it("returns at once with reduced motion", () => {
    expect(stepLabelFade(0, false, 1 / 60, true)).toBe(1);
  });
});

describe("stepOrbit", () => {
  const free = { paused: false, reducedMotion: false };
  const run = (state: OrbitState, seconds: number, how = free) => {
    let next = state;
    for (let t = 0; t < seconds; t += 1 / 60) next = stepOrbit(next, 1 / 60, how);
    return next;
  };

  // How far a ring has turned counter-clockwise: on a canvas, y points down,
  // so counter-clockwise on screen is a falling angle.
  const turned = (state: OrbitState, ring: "needs_you" | "working" | "waiting" | "idle") =>
    (2 * Math.PI - orbitAngle(state, ring)) % (2 * Math.PI);

  it("drifts counter-clockwise, a turn every few minutes, outer rings slower", () => {
    const state = run(restingOrbit(), 1);
    // Inner ring: a turn takes minutes, not seconds.
    expect(turned(state, "needs_you")).toBeGreaterThan((2 * Math.PI) / 600);
    expect(turned(state, "needs_you")).toBeLessThan((2 * Math.PI) / 60);
    expect(turned(state, "working")).toBeLessThan(turned(state, "needs_you"));
    expect(turned(state, "waiting")).toBeLessThan(turned(state, "working"));
    expect(turned(state, "idle")).toBeLessThan(turned(state, "waiting"));
  });

  it("stands still with reduced motion, and asks for no frames", () => {
    const how = { paused: false, reducedMotion: true };
    const start = run(restingOrbit(), 2);
    const after = run(start, 5, how);
    expect(after.phase).toEqual(start.phase);
    expect(after.speed).toBe(0);
    expect(orbitMoving(after, how)).toBe(false);
  });

  it("eases to a stop while paused, then asks for no frames", () => {
    const how = { paused: true, reducedMotion: false };
    const moving = run(restingOrbit(), 1);
    const oneFrame = stepOrbit(moving, 1 / 60, how);
    // Smooth, not a jolt: the first paused frame still drifts.
    expect(oneFrame.speed).toBeGreaterThan(0.5);
    expect(oneFrame.speed).toBeLessThan(1);
    const stopped = run(moving, 3, how);
    expect(stopped.speed).toBe(0);
    expect(run(stopped, 2, how).phase).toEqual(stopped.phase);
    expect(orbitMoving(stopped, how)).toBe(false);
  });

  it("eases back up when the pause ends", () => {
    const paused = run(restingOrbit(), 3, { paused: true, reducedMotion: false });
    expect(orbitMoving(paused, free)).toBe(true);
    const oneFrame = stepOrbit(paused, 1 / 60, free);
    expect(oneFrame.speed).toBeGreaterThan(0);
    expect(oneFrame.speed).toBeLessThan(0.5);
    expect(run(paused, 3).speed).toBe(1);
  });

  it("keeps phases within a turn", () => {
    const { phase } = run(restingOrbit(), 600);
    for (const value of Object.values(phase)) {
      expect(value).toBeGreaterThanOrEqual(0);
      expect(value).toBeLessThan(2 * Math.PI);
    }
  });
});

describe("dragOrbit", () => {
  const free = { paused: true, reducedMotion: false };
  const run = (state: OrbitState, seconds: number, how: Parameters<typeof stepOrbit>[2] = free) => {
    let next = state;
    for (let t = 0; t < seconds; t += 1 / 60) next = stepOrbit(next, 1 / 60, how);
    return next;
  };
  /** Ten frames of dragging, `step` radians each. */
  const drag = (state: OrbitState, step: number, reducedMotion = false) => {
    let next = state;
    for (let i = 0; i < 10; i++) next = dragOrbit(next, step, 1 / 60, reducedMotion);
    return next;
  };

  it("turns every ring together by the dragged angle", () => {
    const start = run(restingOrbit(), 2, { paused: false, reducedMotion: false });
    const dragged = dragOrbit(start, 0.3, 1 / 60, false);
    for (const ring of ["needs_you", "working", "waiting", "idle"] as const)
      expect(orbitAngle(dragged, ring)).toBeCloseTo(orbitAngle(start, ring) + 0.3, 10);
  });

  it("holds still under the pointer while dragging: no momentum until let go", () => {
    const dragged = drag(restingOrbit(), 0.05);
    const held = run(dragged, 1, { ...free, dragging: true });
    expect(held.spin).toBe(dragged.spin);
  });

  it("carries a fast release on in the same direction, then eases out", () => {
    const released = releaseOrbit(drag(restingOrbit(), 0.05), 0);
    expect(orbitMoving(released, free)).toBe(true);
    const soon = run(released, 0.2);
    expect(soon.spin).toBeGreaterThan(released.spin);
    const settled = run(released, 4);
    expect(settled.spinVelocity).toBe(0);
    expect(orbitMoving(settled, free)).toBe(false);
    // A little momentum, not a spinner: well under a turn.
    expect(settled.spin - released.spin).toBeLessThan(Math.PI);
  });

  it("drops momentum when the pointer stopped before letting go", () => {
    const released = releaseOrbit(drag(restingOrbit(), 0.05), 0.3);
    expect(released.spinVelocity).toBe(0);
  });

  it("settles back into the drift after the momentum", () => {
    const after = run(releaseOrbit(drag(restingOrbit(), 0.05), 0), 4);
    const later = run(after, 1, { paused: false, reducedMotion: false });
    expect(orbitAngle(later, "working")).toBeLessThan(orbitAngle(after, "working"));
  });

  it("with reduced motion, follows the drag directly: no momentum, no drift", () => {
    const how = { paused: false, reducedMotion: true };
    const dragged = drag(run(restingOrbit(), 0, how), 0.05, true);
    expect(dragged.spin).toBeCloseTo(0.5, 10);
    const released = releaseOrbit(dragged, 0);
    expect(released.spinVelocity).toBe(0);
    expect(orbitMoving(released, how)).toBe(false);
    const after = run(released, 3, how);
    for (const ring of ["needs_you", "working", "waiting", "idle"] as const)
      expect(orbitAngle(after, ring)).toBe(orbitAngle(released, ring));
  });
});
