import { describe, expect, it } from "vitest";

import type { SharedNode } from "../../bindings/SharedNode";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import {
  addStateAction,
  moveStateAction,
  removeStateAction,
  stateActionLabel,
  toggleFlowCanvas,
  updateStateAction,
} from "./stateActions";

function baseWorkflow(): WorkflowDefinition {
  return {
    id: "00000000-0000-7002-8000-000000000099",
    name: "Test",
    repositoryIds: [],
    target: { kind: "trigger_stream" },
    failurePolicy: "keep_enabled",
    memoryEnabled: false,
    requiresReview: false,
    attached: {
      start: null,
      nodes: {},
      loops: {},
      stateActions: [],
    },
    nodes: [],
    edges: [],
  };
}

const sampleShared: SharedNode = {
  id: "00000000-0000-7004-8000-000000000011",
  revision: 2,
  settings: {
    name: "Fix failing checks",
    purpose: "fix_failing_checks",
    provider: "codex",
    model: null,
    effort: null,
    instructions: "Fix the checks.",
    prompt: null,
    taskDefinitionId: null,
    executionPolicy: { kind: "ordinary" },
    resultSchema: null,
    outputs: [],
  },
  createdAt: 0,
  updatedAt: 0,
};

describe("stateActions helpers", () => {
  it("adds inline and shared-node state actions, reorders, updates, and removes them", () => {
    let def = addStateAction(baseWorkflow(), "pr_conflicts");
    def = addStateAction(def, "pr_checks_failing", sampleShared);
    const rules = def.attached?.stateActions ?? [];
    expect(rules).toHaveLength(2);
    expect(rules[0]?.state).toBe("pr_conflicts");
    expect(rules[1]?.node.label).toBe("Fix failing checks");
    expect(rules[1]?.node.shared?.nodeId).toBe(sampleShared.id);
    expect(stateActionLabel("pr_conflicts")).toBe("Merge conflicts");

    // Reorder second rule up to first position.
    const secondId = rules[1]?.id ?? "";
    def = moveStateAction(def, secondId, "up");
    expect(def.attached?.stateActions.map((r) => r.id)[0]).toBe(secondId);

    // Toggle automatic mode and update thenNode.
    def = updateStateAction(def, secondId, { automatic: true, thenNode: "pr-review" });
    expect(def.attached?.stateActions[0]?.automatic).toBe(true);
    expect(def.attached?.stateActions[0]?.thenNode).toBe("pr-review");

    // Remove rule.
    def = removeStateAction(def, secondId);
    expect(def.attached?.stateActions).toHaveLength(1);
  });

  it("adds and clears the optional Flow canvas cleanly", () => {
    let def = addStateAction(baseWorkflow(), "pr_conflicts");
    expect(def.attached?.start).toBeNull();
    expect(def.nodes).toHaveLength(0);

    def = toggleFlowCanvas(def, true);
    expect(def.attached?.start).toBe("planning");
    expect(def.nodes.map((n) => n.id)).toContain("planning");

    const rule = def.attached?.stateActions[0];
    if (rule?.node.body.kind === "agent_task") {
      def = updateStateAction(def, rule.id, {
        thenNode: "planning",
        node: { ...rule.node, body: { ...rule.node.body, sessionFrom: "planning" } },
      });
    }

    def = toggleFlowCanvas(def, false);
    expect(def.attached?.start).toBeNull();
    expect(def.nodes).toHaveLength(0);
    expect(def.edges).toHaveLength(0);
    expect(def.attached?.stateActions[0]?.thenNode).toBeNull();
    const afterRule = def.attached?.stateActions[0];
    expect(
      afterRule?.node.body.kind === "agent_task" ? afterRule.node.body.sessionFrom : undefined,
    ).toBeNull();
  });
});
