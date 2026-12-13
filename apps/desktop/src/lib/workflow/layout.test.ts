import { describe, expect, it } from "vitest";

import { exampleWorkflows } from "../../api/mockWorkflowExamples";
import { layout } from "./layout";
import { connect, newNode, type WorkflowDefinition } from "./model";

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
});
