import { expect, it } from "vitest";

import {
  addNode,
  disconnect,
  newNode,
  removeNode,
  setNodeStage,
  setPersonTask,
  type WorkflowDefinition,
} from "./model";
import { loopLimit, placeOf, removeParts, setLoopLimit } from "./placement";
import { summarize } from "../../components/workflow/nodes";

const limit = { maxRounds: 3, stopWithoutProgress: true };

function attached(): WorkflowDefinition {
  const place = (stage: "planning" | "local_review", startsStage: boolean) => ({
    stage,
    startsStage,
    automatic: false,
    whileChanged: false,
    timeLimitMinutes: null,
  });
  const check = {
    kind: "check" as const,
    checks: [{ id: "findings", label: "Address findings", fact: "findings_open" as const }],
  };
  return {
    id: "workflow",
    name: "Mine",
    repositoryIds: [],
    target: { kind: "trigger_stream" },
    failurePolicy: "keep_enabled",
    memoryEnabled: false,
    requiresReview: false,
    attached: {
      start: "planning",
      nodes: {
        planning: place("planning", true),
        check: place("local_review", true),
        fix: place("local_review", false),
      },
      loops: { "check:findings": limit },
      stateActions: [
        {
          id: "fix-checks",
          state: "pr_checks_failing",
          automatic: false,
          thenNode: "check",
          timeLimitMinutes: null,
          node: { ...newNode("agent_task"), id: "fix-checks", label: "Fix checks" },
        },
      ],
    },
    nodes: [
      { id: "planning", label: "Planning", body: { kind: "planning" } },
      { id: "check", label: "Clean?", body: check },
      { ...newNode("agent_task"), id: "fix" },
    ],
    edges: [{ id: "check:findings", from: "check", port: "findings", to: "fix" }],
  };
}

it("removes a step's place and its connections' limits with it", () => {
  const removed = removeNode(attached(), "check");
  expect(removed.attached?.nodes).not.toHaveProperty("check");
  expect(removed.attached?.loops).toEqual({});
  const parts = removeParts(attached(), [], ["check:findings"]);
  expect(parts.edges).toEqual([]);
  expect(parts.attached?.loops).toEqual({});
  expect(disconnect(attached(), "check", "findings").attached?.loops).toEqual({});
});

it("asks the person again when the step a loop goes to is removed", () => {
  const goes = setLoopLimit(attached(), "check:findings", { ...limit, onStop: "planning" });
  expect(loopLimit(goes, "check:findings")?.onStop).toBe("planning");
  expect(loopLimit(removeNode(goes, "planning"), "check:findings")).toEqual({
    ...limit,
    onStop: null,
  });
});

it("clears sessionFrom when the referenced step is removed", () => {
  const base = attached();
  const linked = {
    ...base,
    nodes: base.nodes.map((node) =>
      node.id === "fix" && node.body.kind === "agent_task"
        ? { ...node, body: { ...node.body, sessionFrom: "planning" } }
        : node,
    ),
  };
  const after = removeNode(linked, "planning");
  const fix = after.nodes.find((node) => node.id === "fix");
  expect(fix?.body.kind === "agent_task" ? fix.body.sessionFrom : undefined).toBeNull();
});

it("clears stateAction thenNode when the referenced flow step is removed", () => {
  const after = removeNode(attached(), "check");
  expect(after.attached?.stateActions[0]?.thenNode).toBeNull();
});

it("clears stateAction sessionFrom when the referenced flow step is removed", () => {
  const base = attached();
  if (!base.attached) throw new Error("expected attached workflow");
  const linked: WorkflowDefinition = {
    ...base,
    attached: {
      ...base.attached,
      stateActions: base.attached.stateActions.map((rule) =>
        rule.node.body.kind === "agent_task"
          ? { ...rule, node: { ...rule.node, body: { ...rule.node.body, sessionFrom: "fix" } } }
          : rule,
      ),
    },
  };
  const after = removeNode(linked, "fix");
  const rule = after.attached?.stateActions[0];
  expect(rule?.node.body.kind === "agent_task" ? rule.node.body.sessionFrom : undefined).toBeNull();
});

it("keeps Your turn task and stage aligned when adding or editing steps", () => {
  const base = attached();
  if (!base.attached) throw new Error("expected attached workflow");
  const withPr: WorkflowDefinition = {
    ...base,
    attached: {
      ...base.attached,
      nodes: {
        ...base.attached.nodes,
        prStep: {
          stage: "pull_request",
          startsStage: true,
          automatic: false,
          whileChanged: false,
          timeLimitMinutes: null,
        },
      },
    },
    nodes: [...base.nodes, { ...newNode("agent_task"), id: "prStep", label: "Open PR" }],
  };

  // Adding Your turn after a Pull request step defaults to respond_to_pull_request.
  const addedInPr = addNode(withPr, { ...newNode("your_turn"), id: "review-gh" }, "prStep");
  const reviewGh = addedInPr.nodes.find((node) => node.id === "review-gh");
  expect(reviewGh?.body).toEqual({ kind: "your_turn", task: "respond_to_pull_request" });
  expect(placeOf(addedInPr, "review-gh")?.stage).toBe("pull_request");

  // Moving a Pull request Your turn step before Pull request switches it to open_pull_request.
  const movedBefore = setNodeStage(addedInPr, "review-gh", "local_review");
  expect(movedBefore.nodes.find((node) => node.id === "review-gh")?.body).toEqual({
    kind: "your_turn",
    task: "open_pull_request",
  });
  expect(placeOf(movedBefore, "review-gh")?.stage).toBe("local_review");

  // Moving an open_pull_request step into Pull request switches it to respond_to_pull_request.
  const movedBack = setNodeStage(movedBefore, "review-gh", "pull_request");
  expect(movedBack.nodes.find((node) => node.id === "review-gh")?.body).toEqual({
    kind: "your_turn",
    task: "respond_to_pull_request",
  });
  expect(placeOf(movedBack, "review-gh")?.stage).toBe("pull_request");

  // Switching What you do to open_pull_request moves the step out of Pull request.
  const switchedToOpen = setPersonTask(movedBack, "review-gh", "open_pull_request");
  expect(switchedToOpen.nodes.find((node) => node.id === "review-gh")?.body).toEqual({
    kind: "your_turn",
    task: "open_pull_request",
  });
  expect(placeOf(switchedToOpen, "review-gh")?.stage).toBe("local_review");

  // Switching What you do to update_pull_request moves the step into Pull request.
  const switchedToUpdate = setPersonTask(switchedToOpen, "review-gh", "update_pull_request");
  expect(switchedToUpdate.nodes.find((node) => node.id === "review-gh")?.body).toEqual({
    kind: "your_turn",
    task: "update_pull_request",
  });
  expect(placeOf(switchedToUpdate, "review-gh")?.stage).toBe("pull_request");
});

it("describes each Your turn step by its actual task on the workflow canvas", () => {
  const names = { triggerNames: {}, taskNames: {} };
  expect(summarize({ kind: "your_turn", task: "open_pull_request" }, names)).toBe(
    "Open the pull request",
  );
  expect(summarize({ kind: "your_turn", task: "respond_to_pull_request" }, names)).toBe(
    "Respond to the pull request",
  );
  expect(summarize({ kind: "your_turn", task: "update_pull_request" }, names)).toBe(
    "Update the pull request",
  );
});
