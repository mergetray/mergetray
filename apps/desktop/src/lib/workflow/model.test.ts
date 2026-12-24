import { describe, expect, it } from "vitest";

import type { PersonTask } from "../../bindings/PersonTask";

import {
  outputPorts,
  variablesBefore,
  updateNode,
  type WorkflowDefinition,
  type WorkflowNode,
} from "./model";

function definition(nodes: WorkflowNode[], edges: WorkflowDefinition["edges"]): WorkflowDefinition {
  return {
    id: "wf-1",
    name: "Test",
    repositoryIds: ["repo-1"],
    target: { kind: "new_stream" },
    failurePolicy: "pause_after_failures",
    requiresReview: false,
    memoryEnabled: true,
    nodes,
    edges,
  };
}

const trigger: WorkflowNode = {
  id: "t",
  label: "Nightly",
  body: {
    kind: "trigger",
    source: { kind: "schedule", schedule: { kind: "interval", minutes: 60 }, timeZone: "UTC" },
    bindings: ["issue_id"],
  },
};
const agent: WorkflowNode = {
  id: "a",
  label: "Check",
  body: {
    kind: "agent_task",
    taskDefinitionId: null,
    instructions: "Look at {{issue_id}}",
    executionPolicy: { kind: "ordinary" },
    model: null,
    effort: null,
    resultSchema: null,
    outputs: ["disposition"],
  },
};
const end: WorkflowNode = {
  id: "e",
  label: "Done",
  body: { kind: "end", outcome: "succeeded", resolveStream: true },
};

function edge(from: string, port: string, to: string) {
  return { id: `${from}:${port}->${to}`, from, port, to };
}

describe("variablesBefore", () => {
  it("collects bindings and outputs from every earlier step", () => {
    const review: WorkflowNode = {
      id: "r",
      label: "Review",
      body: {
        kind: "human_review",
        question: "Ship it?",
        choices: [
          { id: "choice-0", label: "Yes" },
          { id: "choice-1", label: "No" },
        ],
        answerVariable: "answer",
      },
    };
    const def = definition(
      [trigger, agent, review, end],
      [
        edge("t", "next", "a"),
        edge("a", "next", "r"),
        edge("r", "choice-0", "e"),
        edge("r", "choice-1", "e"),
      ],
    );
    expect(variablesBefore(def, "a")).toEqual(["issue_id"]);
    expect(variablesBefore(def, "e")).toEqual(["issue_id", "disposition", "answer"]);
  });
});

it("keeps review edges attached to their answer when choices are renamed, reordered, or removed", () => {
  const review: WorkflowNode = {
    id: "review",
    label: "Review",
    body: {
      kind: "human_review",
      question: "Ship?",
      answerVariable: null,
      choices: [
        { id: "approve", label: "Approve" },
        { id: "reject", label: "Reject" },
      ],
    },
  };
  const def = definition(
    [review, end],
    [edge("review", "approve", "e"), edge("review", "reject", "e")],
  );
  const changed = updateNode(def, "review", (node) => ({
    ...node,
    body: {
      kind: "human_review",
      question: "Ship?",
      answerVariable: null,
      choices: [
        { id: "reject", label: "" },
        { id: "approve", label: "Ship" },
      ],
    },
  }));
  expect(changed.edges).toEqual(def.edges);
  const removed = updateNode(changed, "review", (node) => ({
    ...node,
    body: {
      kind: "human_review",
      question: "Ship?",
      answerVariable: null,
      choices: [{ id: "reject", label: "Reject" }],
    },
  }));
  expect(removed.edges).toEqual([edge("review", "reject", "e")]);
});

describe("outputPorts", () => {
  it("gives pull request steps an optional Closed port", () => {
    const ids = (task: PersonTask) =>
      outputPorts({ kind: "your_turn", task }).map(({ id, required }) => [id, required]);
    expect(ids("respond_to_pull_request")).toEqual([
      ["merged", true],
      ["closed", false],
    ]);
    expect(ids("update_pull_request")).toEqual([
      ["next", true],
      ["closed", false],
    ]);
    expect(ids("open_pull_request")).toEqual([["next", true]]);
  });
});
