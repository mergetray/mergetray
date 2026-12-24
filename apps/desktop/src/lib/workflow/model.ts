/** Presentation and local graph edits. Saved definitions and validation belong to the core. */
import { localTimeZone } from "../schedule";
import type { ReviewChoice } from "../../bindings/ReviewChoice";
import type { BranchCondition } from "../../bindings/BranchCondition";
import type { ConditionOperator } from "../../bindings/ConditionOperator";
import type { DirectActionKind } from "../../bindings/DirectActionKind";
import type { EndOutcome } from "../../bindings/EndOutcome";
import type { NodeBody } from "../../bindings/NodeBody";
import type { PersonTask } from "../../bindings/PersonTask";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowEdge } from "../../bindings/WorkflowEdge";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import type { WorkflowStage } from "../../bindings/WorkflowStage";
import { loopLimit, place, placeOf, prune, removeParts, setLoopLimit, setPlace } from "./placement";

export type {
  BranchCondition,
  ConditionOperator,
  DirectActionKind,
  EndOutcome,
  NodeBody,
  WorkflowDefinition,
  WorkflowNode,
};
export type { WorkflowTriggerSource as TriggerSource } from "../../bindings/WorkflowTriggerSource";
export type { WaitUntil } from "../../bindings/WaitUntil";
export type { WorkflowProblem as Problem } from "../../bindings/WorkflowProblem";
export type NodeId = WorkflowNode["id"];
export type NodeKind = NodeBody["kind"];

interface Port {
  id: string;
  label: string;
  /** A port a run must be able to follow. Optional ports fail the run when unconnected. */
  required: boolean;
  tone: "neutral" | "danger";
}

export const NODE_KIND_LABEL: Record<NodeKind, string> = {
  trigger: "Trigger",
  agent_task: "Agent task",
  direct_action: "Direct action",
  wait: "Wait",
  branch: "Branch",
  human_review: "Human review",
  planning: "Planning",
  check: "Check",
  your_turn: "Your turn",
  end: "End",
};

export const DIRECT_ACTION_LABEL: Record<DirectActionKind, string> = {
  mark_stream_done: "Mark stream done",
  retire_worktree: "Retire worktree",
  comment_on_pull_request: "Comment on pull request",
  request_review: "Request review",
};

export const OPERATOR_LABEL: Record<ConditionOperator, string> = {
  equals: "is",
  not_equals: "is not",
  is_set: "is set",
  is_not_set: "is not set",
  contains: "contains",
};

export const END_OUTCOME_LABEL: Record<EndOutcome, string> = {
  succeeded: "Succeeded",
  attention: "Needs attention",
  failed: "Failed",
};

export const PERSON_TASK_LABEL: Record<PersonTask, string> = {
  open_pull_request: "Open the pull request",
  respond_to_pull_request: "Respond to the pull request",
  update_pull_request: "Update the pull request",
};

/** A pull request closed without merging leaves through this port to an end, if it's connected. */
const closedPort: Port = { id: "closed", label: "Closed", required: false, tone: "neutral" };

/** The ports a step can leave through, in display order. */
export function outputPorts(body: NodeBody): Port[] {
  switch (body.kind) {
    case "trigger":
      return [{ id: "next", label: "Fired", required: true, tone: "neutral" }];
    case "agent_task":
      return [
        { id: "next", label: "Finished", required: true, tone: "neutral" },
        { id: "failed", label: "Failed", required: false, tone: "danger" },
      ];
    case "direct_action":
      return [
        { id: "next", label: "Done", required: true, tone: "neutral" },
        { id: "failed", label: "Failed", required: false, tone: "danger" },
      ];
    case "wait":
      return [{ id: "next", label: "Then", required: true, tone: "neutral" }];
    case "branch":
      return [
        ...body.conditions.map((condition) => ({
          id: condition.id,
          label: condition.label,
          required: true,
          tone: "neutral" as const,
        })),
        { id: "otherwise", label: "Otherwise", required: true, tone: "neutral" },
      ];
    case "human_review":
      return body.choices.map((choice) => ({
        id: choice.id,
        label: choice.label,
        required: true,
        tone: "neutral",
      }));
    case "check":
      return [
        ...body.checks.map(({ id, label }) => ({
          id,
          label,
          required: true,
          tone: "neutral" as const,
        })),
        { id: "otherwise", label: "Otherwise", required: true, tone: "neutral" },
      ];
    case "your_turn":
      return body.task === "respond_to_pull_request"
        ? [{ id: "merged", label: "Merged", required: true, tone: "neutral" }, closedPort]
        : body.task === "update_pull_request"
          ? [{ id: "next", label: "Done", required: true, tone: "neutral" }, closedPort]
          : [{ id: "next", label: "Done", required: true, tone: "neutral" }];
    case "planning":
      return [{ id: "build", label: "Build", required: true, tone: "neutral" }];
    case "end":
      return [];
  }
}

/** Variables a step adds for the steps after it. */
function providedVariables(body: NodeBody): string[] {
  switch (body.kind) {
    case "trigger":
      return body.bindings;
    case "agent_task":
      return body.outputs;
    case "human_review":
      return body.answerVariable === null ? [] : [body.answerVariable];
    case "direct_action":
    case "wait":
    case "branch":
    case "planning":
    case "check":
    case "your_turn":
    case "end":
      return [];
  }
}

function predecessors(definition: WorkflowDefinition): Map<NodeId, NodeId[]> {
  const map = new Map<NodeId, NodeId[]>();
  for (const edge of definition.edges) {
    const list = map.get(edge.to) ?? [];
    list.push(edge.from);
    map.set(edge.to, list);
  }
  return map;
}

/** Every variable available to a step: what each step before it provides, in graph order. */
export function variablesBefore(definition: WorkflowDefinition, nodeId: NodeId): string[] {
  const incoming = predecessors(definition);
  const ancestors = new Set<NodeId>();
  const queue = [...(incoming.get(nodeId) ?? [])];
  while (queue.length > 0) {
    const current = queue.shift();
    if (current === undefined || ancestors.has(current)) continue;
    ancestors.add(current);
    queue.push(...(incoming.get(current) ?? []));
  }
  const variables: string[] = [];
  for (const node of definition.nodes) {
    if (!ancestors.has(node.id)) continue;
    for (const variable of providedVariables(node.body)) {
      if (!variables.includes(variable)) variables.push(variable);
    }
  }
  return variables;
}

let counter = 0;
function freshId(prefix: string): string {
  counter += 1;
  return `${prefix}-${Date.now().toString(36)}-${counter.toString(36)}`;
}

/** A new step of a kind with sensible defaults, not yet in any workflow. */
export function newNode(kind: NodeKind): WorkflowNode {
  const id = freshId(kind.replace("_", "-"));
  switch (kind) {
    case "trigger":
      return {
        id,
        label: "Trigger",
        body: {
          kind: "trigger",
          source: {
            kind: "schedule",
            schedule: {
              kind: "weekly",
              days: ["monday", "tuesday", "wednesday", "thursday", "friday"],
              time: "09:00",
            },
            timeZone: localTimeZone(),
          },
          bindings: [],
        },
      };
    case "agent_task":
      return {
        id,
        label: "Agent task",
        body: {
          kind: "agent_task",
          taskDefinitionId: null,
          instructions: "",
          executionPolicy: { kind: "ordinary" },
          model: null,
          effort: null,
          resultSchema: null,
          outputs: [],
        },
      };
    case "direct_action":
      return {
        id,
        label: "Mark stream done",
        body: { kind: "direct_action", action: "mark_stream_done" },
      };
    case "wait":
      return {
        id,
        label: "Wait",
        body: { kind: "wait", until: { kind: "duration", minutes: 30 } },
      };
    case "branch":
      return {
        id,
        label: "Branch",
        body: {
          kind: "branch",
          conditions: [
            { id: freshId("c"), label: "Yes", variable: "", operator: "equals", value: "" },
          ],
        },
      };
    case "human_review":
      return {
        id,
        label: "Human review",
        body: {
          kind: "human_review",
          question: "",
          choices: [newChoice("Approve"), newChoice("Reject")],
          answerVariable: "decision",
        },
      };
    case "planning":
      return { id, label: "Planning", body: { kind: "planning" } };
    case "check":
      return {
        id,
        label: "Is the review clean?",
        body: {
          kind: "check",
          checks: [
            { id: "clean", label: "Clean", fact: "review_clean" },
            { id: "findings", label: "Address findings", fact: "findings_open" },
          ],
        },
      };
    case "your_turn":
      return { id, label: "Your turn", body: { kind: "your_turn", task: "open_pull_request" } };
    case "end":
      return {
        id,
        label: "End",
        body: { kind: "end", outcome: "succeeded", resolveStream: false },
      };
  }
}

export function newChoice(label: string): ReviewChoice {
  return { id: freshId("choice"), label };
}

export function newCondition(label: string): BranchCondition {
  return { id: freshId("c"), label, variable: "", operator: "equals", value: "" };
}

/** Adds a step. `after` is the step it follows, if it's known. */
export function addNode(
  definition: WorkflowDefinition,
  node: WorkflowNode,
  after: NodeId | null = null,
): WorkflowDefinition {
  const placed = place({ ...definition, nodes: [...definition.nodes, node] }, node, after);
  if (
    node.body.kind === "your_turn" &&
    node.body.task === "open_pull_request" &&
    placeOf(placed, node.id)?.stage === "pull_request"
  ) {
    return updateNode(placed, node.id, (current) => ({
      ...current,
      body: { kind: "your_turn", task: "respond_to_pull_request" },
    }));
  }
  return placed;
}

/** Moves a step to a different stage, keeping Your turn tasks aligned with the stage. */
export function setNodeStage(
  definition: WorkflowDefinition,
  nodeId: NodeId,
  stage: WorkflowStage,
): WorkflowDefinition {
  const moved = setPlace(definition, nodeId, { stage, startsStage: false });
  const node = moved.nodes.find((candidate) => candidate.id === nodeId);
  if (node?.body.kind !== "your_turn") return moved;
  if (stage === "pull_request" && node.body.task === "open_pull_request") {
    return updateNode(moved, nodeId, (current) => ({
      ...current,
      body: { kind: "your_turn", task: "respond_to_pull_request" },
    }));
  }
  if (stage !== "pull_request" && node.body.task !== "open_pull_request") {
    return updateNode(moved, nodeId, (current) => ({
      ...current,
      body: { kind: "your_turn", task: "open_pull_request" },
    }));
  }
  return moved;
}

/** Changes a Your turn step's task, keeping its stage aligned with the task. */
export function setPersonTask(
  definition: WorkflowDefinition,
  nodeId: NodeId,
  task: PersonTask,
): WorkflowDefinition {
  const updated = updateNode(definition, nodeId, (current) => ({
    ...current,
    body: { kind: "your_turn", task },
  }));
  const currentPlace = placeOf(updated, nodeId);
  if (currentPlace === null) return updated;
  const targetStage: WorkflowStage | null =
    task === "open_pull_request"
      ? currentPlace.stage === "pull_request"
        ? "local_review"
        : null
      : currentPlace.stage !== "pull_request"
        ? "pull_request"
        : null;
  if (targetStage === null) return updated;
  const taken = Object.entries(updated.attached?.nodes ?? {}).some(
    ([otherId, other]) => otherId !== nodeId && other.stage === targetStage && other.startsStage,
  );
  return setPlace(updated, nodeId, { stage: targetStage, startsStage: !taken });
}

export function removeNode(definition: WorkflowDefinition, nodeId: NodeId): WorkflowDefinition {
  return removeParts(definition, [nodeId], []);
}

export function updateNode(
  definition: WorkflowDefinition,
  nodeId: NodeId,
  update: (node: WorkflowNode) => WorkflowNode,
): WorkflowDefinition {
  const next = {
    ...definition,
    nodes: definition.nodes.map((node) => (node.id === nodeId ? update(node) : node)),
  };
  // Ports can disappear when conditions or choices change; drop their edges.
  const byId = new Map(next.nodes.map((node) => [node.id, node]));
  return prune({
    ...next,
    edges: next.edges.filter((edge) => {
      const source = byId.get(edge.from);
      return source !== undefined && outputPorts(source.body).some((port) => port.id === edge.port);
    }),
  });
}

/** Lead a port to a step, replacing whatever it led to before. */
export function connect(
  definition: WorkflowDefinition,
  from: NodeId,
  port: string,
  to: NodeId,
): WorkflowDefinition {
  const leads = (edge: WorkflowEdge) => edge.from === from && edge.port === port;
  const replaced = definition.edges.find(leads);
  const edge = { id: `${from}:${port}->${to}`, from, port, to };
  const next = {
    ...definition,
    edges: [...definition.edges.filter((other) => !leads(other)), edge],
  };
  // A redrawn loop keeps its limit.
  const limit = replaced === undefined ? null : loopLimit(definition, replaced.id);
  return prune(limit === null ? next : setLoopLimit(next, edge.id, limit));
}

export function disconnect(
  definition: WorkflowDefinition,
  from: NodeId,
  port: string,
): WorkflowDefinition {
  return prune({
    ...definition,
    edges: definition.edges.filter((edge) => !(edge.from === from && edge.port === port)),
  });
}

/** What can be added. An attached workflow has Planning already, and no trigger. */
export function addableKinds(definition: WorkflowDefinition): NodeKind[] {
  if (definition.attached) return ["agent_task", "check", "your_turn", "direct_action", "end"];
  const kinds: NodeKind[] = [
    "agent_task",
    "direct_action",
    "branch",
    "wait",
    "human_review",
    "end",
  ];
  return definition.nodes.some((node) => node.body.kind === "trigger")
    ? kinds
    : ["trigger", ...kinds];
}
