import { describe, expect, it } from "vitest";
import type { InboxGroup } from "../bindings/InboxGroup";
import type { SessionActivity } from "../bindings/SessionActivity";
import type { StreamSummary } from "../bindings/StreamSummary";
import { angleOf, layoutLiveGraph, RING_RADIUS } from "./liveGraph";
import { stream } from "./streamFixture.test-support";

function summary(
  id: string,
  group: InboxGroup,
  options: {
    parent?: string;
    kind?: "issue" | "delivery";
    sessions?: SessionActivity[];
    done?: boolean;
  } = {},
): StreamSummary {
  const s = stream(id, options.parent === undefined ? {} : { parent: options.parent });
  s.stream.kind = options.kind ?? "delivery";
  s.status.group = group;
  s.status.execution = options.sessions ?? [];
  if (options.done === true) s.status.lifecycle = { ...s.status.lifecycle, state: "done" };
  return s;
}

function session(
  id: string,
  purpose: SessionActivity["purpose"] = null,
  state: SessionActivity["state"] = "working",
): SessionActivity {
  return { sessionId: id, provider: "codex", state, purpose, pullRequest: null };
}

const node = (graph: ReturnType<typeof layoutLiveGraph>, id: string) => {
  const found = graph.nodes.find((n) => n.id === id);
  if (found === undefined) throw new Error(`no node ${id}`);
  return found;
};

describe("layoutLiveGraph", () => {
  it("keeps each stream's angle when the list is reordered", () => {
    const list = ["a", "b", "c", "d", "e"].map((id) => summary(id, "working"));
    const first = layoutLiveGraph(list);
    const second = layoutLiveGraph([...list].reverse());
    for (const id of ["a", "b", "c", "d", "e"])
      expect(node(second, id).angle).toBeCloseTo(node(first, id).angle, 10);
  });

  it("puts readiness on its ring, closest for Needs you", () => {
    const graph = layoutLiveGraph([
      summary("n", "needs_you"),
      summary("w", "working"),
      summary("t", "waiting"),
      summary("i", "idle"),
    ]);
    expect(node(graph, "n").radius).toBe(RING_RADIUS.needs_you);
    expect(node(graph, "w").radius).toBe(RING_RADIUS.working);
    expect(node(graph, "t").radius).toBe(RING_RADIUS.waiting);
    expect(node(graph, "i").radius).toBe(RING_RADIUS.idle);
    expect(RING_RADIUS.needs_you).toBeLessThan(RING_RADIUS.working);
    expect(RING_RADIUS.working).toBeLessThan(RING_RADIUS.waiting);
    expect(RING_RADIUS.waiting).toBeLessThan(RING_RADIUS.idle);
  });

  it("moves a stream straight along its line when readiness changes", () => {
    const others = ["p", "q", "r"].map((id) => summary(id, "waiting"));
    const before = layoutLiveGraph([summary("s", "working"), ...others]);
    const after = layoutLiveGraph([summary("s", "needs_you"), ...others]);
    expect(node(after, "s").angle).toBeCloseTo(node(before, "s").angle, 10);
    expect(node(after, "s").radius).toBeLessThan(node(before, "s").radius);
  });

  it("spreads streams that hash close together", () => {
    const list = Array.from({ length: 24 }, (_, i) => summary(`s${String(i)}`, "working"));
    const angles = layoutLiveGraph(list)
      .nodes.map((n) => n.angle)
      .sort((a, b) => a - b);
    const gaps = angles.map((a, i) => (angles[i + 1] ?? (angles[0] ?? 0) + 2 * Math.PI) - a);
    expect(Math.min(...gaps)).toBeGreaterThan((2 * Math.PI) / 24 / 2);
  });

  it("tethers Delivery sub-streams to their Issue", () => {
    const graph = layoutLiveGraph([
      summary("issue", "working", { kind: "issue" }),
      summary("child", "working", { parent: "issue" }),
      summary("calm", "waiting", { parent: "issue" }),
    ]);
    expect(node(graph, "issue").size).toBeGreaterThan(node(graph, "child").size);
    expect(node(graph, "child").tether).toBe("issue");
    expect(node(graph, "calm").tether).toBe("issue");
  });

  it("frees a sub-stream that needs you from an Issue farther out", () => {
    const graph = layoutLiveGraph([
      summary("issue", "waiting", { kind: "issue" }),
      summary("child", "needs_you", { parent: "issue" }),
    ]);
    const child = node(graph, "child");
    expect(child.tether).toBeNull();
    expect(child.parentId).toBe("issue");
    expect(child.radius).toBe(RING_RADIUS.needs_you);
    // It glides inward along roughly its Issue's line.
    const gap = Math.abs(child.angle - node(graph, "issue").angle);
    expect(Math.min(gap, 2 * Math.PI - gap)).toBeLessThan(0.6);
  });

  it("lists review sessions that finished their turn, not ones that paused", () => {
    const graph = layoutLiveGraph([
      summary("s", "waiting", {
        sessions: [
          session("done", "local_review", "idle"),
          session("asks", "review_pull_request", "waiting_for_input"),
          session("broke", "local_review", "failed"),
          session("work", null, "idle"),
        ],
      }),
    ]);
    expect(node(graph, "s").reviews).toEqual([]);
    expect(node(graph, "s").reviewsFinished).toEqual(["done"]);
  });

  it("places other sub-streams near their parent's angle", () => {
    const graph = layoutLiveGraph([
      summary("parent", "waiting"),
      summary("child", "working", { parent: "parent" }),
    ]);
    const child = node(graph, "child");
    expect(child.tether).toBeNull();
    const gap = Math.abs(child.angle - node(graph, "parent").angle);
    expect(Math.min(gap, 2 * Math.PI - gap)).toBeLessThan(0.6);
  });

  it("keeps one running work session inside the node", () => {
    const graph = layoutLiveGraph([summary("s", "working", { sessions: [session("one")] })]);
    expect(node(graph, "s").spark).toBe(true);
    expect(node(graph, "s").satellites).toEqual([]);
  });

  it("splits two or more running work sessions into satellites", () => {
    const graph = layoutLiveGraph([
      summary("s", "working", { sessions: [session("one"), session("two")] }),
    ]);
    expect(node(graph, "s").spark).toBe(false);
    expect(node(graph, "s").satellites.map((s) => s.id)).toEqual(["one", "two"]);
  });

  it("never splits review sessions, which run on the rim", () => {
    const graph = layoutLiveGraph([
      summary("s", "working", {
        sessions: [
          session("build"),
          session("review", "local_review"),
          session("pr-review", "review_pull_request"),
        ],
      }),
    ]);
    const s = node(graph, "s");
    expect(s.spark).toBe(true);
    expect(s.satellites).toEqual([]);
    expect(s.reviews).toEqual(["review", "pr-review"]);
  });

  it("ignores sessions that are not running", () => {
    const graph = layoutLiveGraph([
      summary("s", "needs_you", {
        sessions: [session("asks", null, "waiting_for_input"), session("rest", null, "idle")],
      }),
    ]);
    expect(node(graph, "s").spark).toBe(false);
  });

  it("leaves out done, snoozed and Team streams but remembers what finished", () => {
    const snoozed = summary("z", "working");
    snoozed.status.snooze = {
      ...snoozed.status.snooze,
      effective: {
        source: { id: "z", title: "z" },
        scope: "stream",
        snoozedAt: 0,
        wake: { kind: "time", at: 1 },
      },
    };
    const team = summary("t", "working");
    team.status.group = null;
    const graph = layoutLiveGraph([summary("d", "working", { done: true }), snoozed, team]);
    expect(graph.nodes).toEqual([]);
    expect(graph.finished.has("d")).toBe(true);
  });

  it("keeps angles in a stable range", () => {
    expect(angleOf("abc")).toBe(angleOf("abc"));
    expect(angleOf("abc")).toBeGreaterThanOrEqual(0);
    expect(angleOf("abc")).toBeLessThan(2 * Math.PI);
  });
});
