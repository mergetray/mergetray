import { expect, it } from "vitest";

import type { SharedNode } from "../../bindings/SharedNode";
import type { Workflow } from "../../bindings/Workflow";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import { applySharedNodeSave, chooseAgent, fillShared, resetOverride } from "./shared";

const shared: SharedNode = {
  id: "node",
  revision: 4,
  settings: {
    name: "Agent review",
    purpose: "local_review",
    provider: "codex",
    model: "large",
    effort: "high",
    instructions: "Review it.",
    prompt: null,
    taskDefinitionId: null,
    executionPolicy: { kind: "ordinary" },
    resultSchema: null,
    outputs: [],
  },
  createdAt: 0,
  updatedAt: 0,
};

function step(overrides: ("agent" | "model" | "effort" | "approval")[]): WorkflowNode {
  return {
    id: "review",
    label: "Old name",
    shared: { nodeId: "node", revision: 1, overrides },
    body: {
      kind: "agent_task",
      taskDefinitionId: null,
      instructions: "Old",
      continueSession: true,
      executionPolicy: { kind: "ordinary" },
      provider: "claude_code",
      model: "cheap",
      effort: "low",
      resultSchema: null,
      outputs: [],
    },
  };
}

it("doesn't give another agent the shared agent's model or effort", () => {
  const { body } = fillShared(step(["agent"]), shared);
  expect(body).toMatchObject({ provider: "claude_code", model: null, effort: null });

  // Overriding a Codex shared node to Default agent (null) also drops model and effort.
  const defaultAgentStep = step(["agent"]);
  if (defaultAgentStep.body.kind !== "agent_task") throw new Error("expected agent_task");
  const { body: defaultBody } = fillShared(
    { ...defaultAgentStep, body: { ...defaultAgentStep.body, provider: null } },
    shared,
  );
  expect(defaultBody).toMatchObject({ provider: null, model: null, effort: null });
});

it("drops the approval level when another agent is chosen here", () => {
  const linked = step([]);
  const approved = { ...linked, body: { ...linked.body, approvalLevel: "claude_auto" as const } };
  const codex = chooseAgent(approved, { provider: "codex", model: null, effort: null }, ["agent"]);
  expect(codex.shared?.overrides).toEqual(["agent"]);
  expect(codex.body).toMatchObject({ provider: "codex" });
  expect(codex.body).not.toHaveProperty("approvalLevel");

  // A model of the same agent keeps it.
  const model = chooseAgent(approved, { provider: "claude_code", model: "opus", effort: "low" }, [
    "model",
  ]);
  expect(model.body).toMatchObject({ approvalLevel: "claude_auto", model: "opus" });
});

it("inherits, overrides, and resets shared node approval levels", () => {
  const agyShared: SharedNode = {
    ...shared,
    settings: {
      ...shared.settings,
      provider: "antigravity",
      model: null,
      effort: null,
      approvalLevel: "antigravity_full_access",
    },
  };
  const filled = fillShared(step([]), agyShared);
  expect(filled.body).toMatchObject({
    provider: "antigravity",
    approvalLevel: "antigravity_full_access",
  });

  // Overriding approval keeps the override across fills and resets back to shared.
  const overridden = chooseAgent(
    filled,
    { provider: "antigravity", model: null, effort: null, approvalLevel: "antigravity_auto" },
    ["approval"],
  );
  expect(overridden.shared?.overrides).toEqual(["approval"]);
  expect(fillShared(overridden, agyShared).body).toMatchObject({
    approvalLevel: "antigravity_auto",
  });

  // Overriding to undefined (Agent default) also sticks until reset.
  const cleared = chooseAgent(
    filled,
    { provider: "antigravity", model: null, effort: null, approvalLevel: undefined },
    ["approval"],
  );
  expect(cleared.shared?.overrides).toEqual(["approval"]);
  expect(fillShared(cleared, agyShared).body).not.toHaveProperty("approvalLevel");

  const restored = resetOverride(cleared, "approval", agyShared);
  expect(restored.shared?.overrides).toEqual([]);
  expect(restored.body).toMatchObject({ approvalLevel: "antigravity_full_access" });

  // Switching agent drops both approvalLevel and any approval override.
  const switched = chooseAgent(overridden, { provider: "codex", model: null, effort: null }, [
    "agent",
  ]);
  expect(switched.shared?.overrides).toEqual(["agent"]);
  expect(switched.body).not.toHaveProperty("approvalLevel");
});

function workflow(revision: number, definition: WorkflowDefinition): Workflow {
  return {
    definition,
    revision,
    state: "enabled",
    stateReason: null,
    startedAt: null,
    createdAt: 0,
    updatedAt: 0,
  };
}

function definitionWith(name: string, nodes: WorkflowNode[]): WorkflowDefinition {
  return {
    id: "wf-1",
    name,
    repositoryIds: [],
    target: { kind: "new_stream" },
    failurePolicy: "pause_after_failures",
    memoryEnabled: false,
    requiresReview: false,
    overallDurationMinutes: null,
    nodes,
    edges: [],
  };
}

it("keeps an untouched workflow clean when a shared node is saved", () => {
  const updated = workflow(2, definitionWith("Manual", [fillShared(step([]), shared)]));
  expect(applySharedNodeSave(null, shared, updated)).toBeNull();
});

it("advances draft base revision when a shared-node save bumped the workflow", () => {
  const baseDef = definitionWith("Manual", [step([])]);
  const draftDef = definitionWith("Manual edited", [step(["model"])]);
  const updated = workflow(2, definitionWith("Manual", [fillShared(step([]), shared)]));

  const next = applySharedNodeSave(
    { base: workflow(1, baseDef), definition: draftDef },
    shared,
    updated,
  );
  expect(next?.base).toEqual(updated);
  expect(next?.definition.name).toBe("Manual edited");
  expect(next?.definition.nodes[0]?.shared?.revision).toBe(shared.revision);
  expect(next?.definition.nodes[0]?.body).toMatchObject({
    instructions: shared.settings.instructions,
    model: "cheap",
  });
});

it("does not hide a concurrent workflow edit from another editor", () => {
  const baseDef = definitionWith("Manual", [step([])]);
  const draftDef = definitionWith("Manual edited", [step([])]);
  // Another editor bumped 1 -> 2 before the shared-node save bumped 2 -> 3.
  const updated = workflow(
    3,
    definitionWith("Manual from elsewhere", [fillShared(step([]), shared)]),
  );

  const next = applySharedNodeSave(
    { base: workflow(1, baseDef), definition: draftDef },
    shared,
    updated,
  );
  expect(next?.base.revision).toBe(1);
  expect(next?.definition.nodes[0]?.shared?.revision).toBe(shared.revision);
});

it("fills base and draft without bumping revision when the workflow revision did not change", () => {
  const baseDef = definitionWith("Routine", [step([])]);
  const draftDef = definitionWith("Routine edited", [step([])]);

  const next = applySharedNodeSave(
    { base: workflow(1, baseDef), definition: draftDef },
    shared,
    undefined,
  );
  expect(next?.base.revision).toBe(1);
  expect(next?.base.definition.nodes[0]?.shared?.revision).toBe(shared.revision);
  expect(next?.definition.nodes[0]?.shared?.revision).toBe(shared.revision);
});
