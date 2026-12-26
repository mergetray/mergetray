import { describe, expect, it } from "vitest";

import { exampleWorkflows } from "../../api/mockWorkflowExamples";
import { layout } from "./layout";
import {
  connect,
  newNode,
  type NodeBody,
  type WorkflowDefinition,
  type WorkflowNode,
} from "./model";

/**
 * The shipped Manual and Semi-automatic graphs as the migrations leave them
 * (`0001_initial.sql` onward). Semi-automatic prepares the pull request first.
 */
function shippedWorkflow(preparesPr: boolean): WorkflowDefinition {
  const agent = (id: string): WorkflowNode => ({ ...newNode("agent_task"), id });
  const check: NodeBody = {
    kind: "check",
    checks: [
      { id: "clean", label: "Clean", fact: "review_clean" },
      { id: "findings", label: "Address findings", fact: "findings_open" },
    ],
  };
  const nodes: WorkflowNode[] = [
    { ...newNode("planning"), id: "planning" },
    agent("build"),
    agent("review"),
    { id: "check", label: "Is the review clean?", body: check },
    agent("fix"),
    ...(preparesPr ? [agent("prepare-pr")] : []),
    { id: "open-pr", label: "Open", body: { kind: "your_turn", task: "open_pull_request" } },
    {
      id: "respond",
      label: "Respond",
      body: { kind: "your_turn", task: "respond_to_pull_request" },
    },
    agent("pr-review"),
    { id: "pr-check", label: "Are the fixes clean?", body: check },
    agent("pr-fix"),
    { id: "update-pr", label: "Update", body: { kind: "your_turn", task: "update_pull_request" } },
    {
      id: "merged",
      label: "Merged",
      body: { kind: "end", outcome: "succeeded", resolveStream: true },
    },
  ];
  const edges: [string, string, string][] = [
    ["planning", "build", "build"],
    ["build", "next", "review"],
    ["review", "next", "check"],
    ["check", "clean", preparesPr ? "prepare-pr" : "open-pr"],
    ["check", "findings", "fix"],
    ["check", "otherwise", "review"],
    ["fix", "next", "review"],
    ...(preparesPr ? [["prepare-pr", "next", "open-pr"] satisfies [string, string, string]] : []),
    ["open-pr", "next", "respond"],
    ["respond", "merged", "merged"],
    ["pr-review", "next", "pr-check"],
    ["pr-check", "clean", "update-pr"],
    ["pr-check", "findings", "pr-fix"],
    ["pr-check", "otherwise", "pr-review"],
    ["pr-fix", "next", "pr-review"],
    ["update-pr", "next", "respond"],
  ];
  return {
    id: "wf",
    name: preparesPr ? "Semi-automatic" : "Manual",
    repositoryIds: [],
    target: { kind: "trigger_stream" },
    failurePolicy: "keep_enabled",
    memoryEnabled: false,
    requiresReview: false,
    nodes,
    edges: edges.map(([from, port, to]) => ({ id: `${from}:${port}`, from, port, to })),
  };
}

/** Pairs of steps whose cards overlap, given the size each was laid out with. */
function overlaps(
  definition: WorkflowDefinition,
  size: { width: number; height: number } | undefined,
): string[][] {
  const positions = size === undefined ? layout(definition) : layout(definition, () => size);
  const ids = definition.nodes.map((node) => node.id);
  // Without a size, the canvas card is 260 wide; heights vary but stay under 150.
  const width = size?.width ?? 260;
  const height = size?.height ?? 106;
  const found: string[][] = [];
  for (const [i, a] of ids.entries())
    for (const b of ids.slice(i + 1)) {
      const p = positions.get(a);
      const q = positions.get(b);
      if (p === undefined || q === undefined) continue;
      if (Math.abs(p.x - q.x) < width && Math.abs(p.y - q.y) < height) found.push([a, b]);
    }
  return found;
}

describe("layout", () => {
  it("survives a loop", () => {
    const trigger = newNode("trigger");
    const agent = newNode("agent_task");
    const wait = newNode("wait");
    let definition: WorkflowDefinition = {
      id: "wf",
      name: "Test",
      repositoryIds: ["repo"],
      target: { kind: "new_stream" },
      failurePolicy: "pause_after_failures",
      requiresReview: false,
      memoryEnabled: true,
      nodes: [trigger, agent, wait],
      edges: [],
    };
    definition = connect(definition, trigger.id, "next", agent.id);
    definition = connect(definition, agent.id, "next", wait.id);
    definition = connect(definition, wait.id, "next", agent.id);
    expect(layout(definition).size).toBe(3);
  });

  it("spaces rows by the size it is given", () => {
    const trigger = newNode("trigger");
    const agent = newNode("agent_task");
    let definition: WorkflowDefinition = {
      id: "wf",
      name: "Test",
      repositoryIds: ["repo"],
      target: { kind: "new_stream" },
      failurePolicy: "pause_after_failures",
      requiresReview: false,
      memoryEnabled: true,
      nodes: [trigger, agent],
      edges: [],
    };
    definition = connect(definition, trigger.id, "next", agent.id);
    const rowGap = (positions: ReturnType<typeof layout>) =>
      (positions.get(agent.id)?.y ?? Number.NaN) - (positions.get(trigger.id)?.y ?? Number.NaN);
    const compact = layout(definition, () => ({ width: 260, height: 56 }));
    // Each row is the card plus the same gap between ranks.
    expect(rowGap(compact)).toBeLessThan(rowGap(layout(definition)));
    expect(rowGap(compact)).toBe(56 + 72);
  });

  it("spaces a row's steps by the width it is given", () => {
    const agent = newNode("agent_task");
    const finished = newNode("wait");
    const failed = newNode("wait");
    let definition: WorkflowDefinition = {
      id: "wf",
      name: "Test",
      repositoryIds: ["repo"],
      target: { kind: "new_stream" },
      failurePolicy: "pause_after_failures",
      requiresReview: false,
      memoryEnabled: true,
      nodes: [agent, finished, failed],
      edges: [],
    };
    definition = connect(definition, agent.id, "next", finished.id);
    definition = connect(definition, agent.id, "failed", failed.id);
    const positions = layout(definition, () => ({ width: 400, height: 56 }));
    const at = (id: string) => positions.get(id) ?? { x: Number.NaN, y: Number.NaN };
    expect(at(failed.id).y).toBe(at(finished.id).y);
    // The card's width plus the gap between steps, not the editor card's width.
    expect(at(failed.id).x - at(finished.id).x).toBe(400 + 64);
  });

  it("keeps what leaves a port on that port's side", () => {
    const definition = exampleWorkflows("repo").find((w) => w.name === "Triggered AI ready");
    if (definition === undefined) throw new Error("missing example");
    const positions = layout(definition);
    const x = (id: string) => positions.get(id)?.x ?? Number.NaN;
    // Finished (left) leads on; Failed (right) and Otherwise (right) go to Blocked.
    expect(x("issue-blocked")).toBeGreaterThan(x("issue-wait-review"));
    expect(x("issue-blocked")).toBeGreaterThan(x("issue-branch"));
    // The main path stays one column, each step under the one before it.
    expect(x("issue-branch")).toBe(x("issue-implement"));
    expect(x("issue-address")).toBe(x("issue-wait-review"));
  });

  it.each([
    ["Semi-automatic", true],
    ["Manual", false],
  ])("keeps the %s workflow's steps apart", (_name, preparesPr) => {
    const definition = shippedWorkflow(preparesPr);
    expect(overlaps(definition, undefined)).toEqual([]);
    // The size the stream's attached workflow view lays out with.
    expect(overlaps(definition, { width: 280, height: 56 })).toEqual([]);
  });

  it("keeps a step with nothing above it clear of its row", () => {
    const a = newNode("agent_task");
    const b = newNode("wait");
    const c = newNode("wait");
    const d = newNode("agent_task");
    // Like the pull request's re-review: entered only by loops from below.
    const reReview = newNode("agent_task");
    const fix = newNode("agent_task");
    let definition: WorkflowDefinition = {
      id: "wf",
      name: "Test",
      repositoryIds: ["repo"],
      target: { kind: "new_stream" },
      failurePolicy: "pause_after_failures",
      requiresReview: false,
      memoryEnabled: true,
      nodes: [a, b, c, d, reReview, fix],
      edges: [],
    };
    definition = connect(definition, a.id, "next", b.id);
    definition = connect(definition, a.id, "failed", c.id);
    definition = connect(definition, b.id, "next", d.id);
    definition = connect(definition, reReview.id, "next", d.id);
    definition = connect(definition, reReview.id, "failed", fix.id);
    definition = connect(definition, fix.id, "next", reReview.id);
    const size = { width: 260, height: 56 };
    const positions = layout(definition, () => size);
    const y = (id: string) => positions.get(id)?.y ?? Number.NaN;
    expect(y(reReview.id)).toBe(y(b.id));
    expect(overlaps(definition, size)).toEqual([]);
  });

  it("keeps a loop's entry on its side of a row whose parents moved", () => {
    // A staircase of Failed branches: each row above is moved further right
    // than dagre put it, so its children's handles move with it.
    const steps = Array.from({ length: 8 }, () => newNode("agent_task"));
    const finished = Array.from({ length: 7 }, () => newNode("wait"));
    // Like the pull request's re-review: entered only by a loop from below, and
    // feeding the rightmost step of the row beneath, so dagre puts it on the right.
    const reReview = newNode("agent_task");
    const fix = newNode("agent_task");
    let definition: WorkflowDefinition = {
      id: "wf",
      name: "Test",
      repositoryIds: ["repo"],
      target: { kind: "new_stream" },
      failurePolicy: "pause_after_failures",
      requiresReview: false,
      memoryEnabled: true,
      nodes: [...steps, ...finished, reReview, fix],
      edges: [],
    };
    for (const [i, done] of finished.entries()) {
      const step = steps[i];
      const next = steps[i + 1];
      if (step === undefined || next === undefined) throw new Error("missing step");
      definition = connect(definition, step.id, "next", done.id);
      definition = connect(definition, step.id, "failed", next.id);
    }
    const last = steps[7];
    const beside = steps[6];
    if (last === undefined || beside === undefined) throw new Error("missing step");
    definition = connect(definition, reReview.id, "next", last.id);
    definition = connect(definition, reReview.id, "failed", fix.id);
    definition = connect(definition, fix.id, "next", reReview.id);
    const size = { width: 260, height: 56 };
    const positions = layout(definition, () => size);
    const at = (id: string) => positions.get(id) ?? { x: Number.NaN, y: Number.NaN };
    expect(at(reReview.id).y).toBe(at(beside.id).y);
    expect(at(reReview.id).x).toBeGreaterThan(at(beside.id).x);
    expect(overlaps(definition, size)).toEqual([]);
  });
});
