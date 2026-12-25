import { describe, expect, it } from "vitest";
import type { ChecksState } from "../bindings/ChecksState";
import type { LiveGraph, LiveNode } from "./liveGraph";
import { graphEffects, stepSpring } from "./liveMotion";

function liveNode(id: string, overrides: Partial<LiveNode> = {}): LiveNode {
  return {
    id,
    title: id,
    nextAction: "",
    ring: "working",
    kind: "delivery",
    angle: 0,
    radius: 0.5,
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
