import type { AttachedNode } from "../../bindings/AttachedNode";
import type { AttachedWorkflow } from "../../bindings/AttachedWorkflow";
import type { LoopLimit } from "../../bindings/LoopLimit";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import type { WorkflowStage } from "../../bindings/WorkflowStage";

export const WORKFLOW_STAGE_LABELS: Record<WorkflowStage, string> = {
  planning: "Planning",
  build: "Build",
  local_review: "Local review",
  pull_request: "Pull request",
  review: "Review",
  done: "Done",
};

/**
 * A workflow attached to streams also stores each step's place and each
 * loop's limit. Every edit to its graph goes through here, so they stay in
 * step with it. Other workflows have neither.
 */
function update(
  definition: WorkflowDefinition,
  change: (attached: AttachedWorkflow) => AttachedWorkflow,
): WorkflowDefinition {
  const { attached } = definition;
  return attached ? { ...definition, attached: change(attached) } : definition;
}

/**
 * Drops places and limits whose step or connection is gone. A loop that went
 * to a removed step asks the person instead.
 */
export function prune(definition: WorkflowDefinition): WorkflowDefinition {
  const steps = new Set(definition.nodes.map((node) => node.id));
  const edges = new Set(definition.edges.map((edge) => edge.id));
  const cleaned = {
    ...definition,
    nodes: definition.nodes.map((node) =>
      node.body.kind === "agent_task" &&
      node.body.sessionFrom != null &&
      !steps.has(node.body.sessionFrom)
        ? { ...node, body: { ...node.body, sessionFrom: null } }
        : node,
    ),
  };
  return update(cleaned, (attached) => ({
    ...attached,
    nodes: Object.fromEntries(Object.entries(attached.nodes).filter(([id]) => steps.has(id))),
    loops: Object.fromEntries(
      Object.entries(attached.loops)
        .filter(([id]) => edges.has(id))
        .map(([id, limit]) => [
          id,
          limit.onStop == null || steps.has(limit.onStop) ? limit : { ...limit, onStop: null },
        ]),
    ),
    stateActions: attached.stateActions.map((rule) => {
      const clearThen = rule.thenNode != null && !steps.has(rule.thenNode);
      const clearSessionFrom =
        rule.node.body.kind === "agent_task" &&
        rule.node.body.sessionFrom != null &&
        !steps.has(rule.node.body.sessionFrom);
      if (!clearThen && !clearSessionFrom) return rule;
      return {
        ...rule,
        ...(clearThen ? { thenNode: null } : {}),
        node:
          clearSessionFrom && rule.node.body.kind === "agent_task"
            ? { ...rule.node, body: { ...rule.node.body, sessionFrom: null } }
            : rule.node,
      };
    }),
  }));
}

export function removeParts(
  definition: WorkflowDefinition,
  nodeIds: readonly string[],
  edgeIds: readonly string[],
): WorkflowDefinition {
  return prune({
    ...definition,
    nodes: definition.nodes.filter((node) => !nodeIds.includes(node.id)),
    edges: definition.edges.filter(
      (edge) =>
        !edgeIds.includes(edge.id) && !nodeIds.includes(edge.from) && !nodeIds.includes(edge.to),
    ),
  });
}

export function placeOf(definition: WorkflowDefinition, id: string): AttachedNode | null {
  return definition.attached?.nodes[id] ?? null;
}

/** Whether a step starts automatically without waiting for a person. */
export function startsItself(definition: WorkflowDefinition, id: string): boolean {
  return placeOf(definition, id)?.automatic === true;
}

/** Every step where it normally waits for the person, once each, in order. */
export function stopsForYou(definition: WorkflowDefinition): string[] {
  const stops = definition.nodes.filter(
    (node) => node.body.kind !== "end" && placeOf(definition, node.id)?.automatic === false,
  );
  return [...new Set(stops.map((node) => node.label))];
}

/** Puts a new step in the stage of the step it follows, or in Build. */
export function place(
  definition: WorkflowDefinition,
  node: WorkflowNode,
  after: string | null,
): WorkflowDefinition {
  return update(definition, (attached) => {
    const before = after === null ? undefined : attached.nodes[after]?.stage;
    const stage =
      node.body.kind === "end"
        ? "done"
        : before === undefined || before === "planning" || before === "done"
          ? "build"
          : before;
    const taken = Object.values(attached.nodes).some(
      (other) => other.stage === stage && other.startsStage,
    );
    return {
      ...attached,
      nodes: {
        ...attached.nodes,
        [node.id]: {
          stage,
          startsStage: !taken,
          // Nobody starts these. Anything else waits until someone chooses.
          automatic: node.body.kind === "check" || node.body.kind === "end",
          whileChanged: false,
          timeLimitMinutes: null,
        },
      },
    };
  });
}

/** Changes a step's place. Only one step starts each stage. */
export function setPlace(
  definition: WorkflowDefinition,
  id: string,
  change: Partial<AttachedNode>,
): WorkflowDefinition {
  return update(definition, (attached) => {
    const current = attached.nodes[id];
    if (current === undefined) return attached;
    const next = { ...current, ...change };
    return {
      ...attached,
      nodes: Object.fromEntries(
        Object.entries(attached.nodes).map(([other, its]) => [
          other,
          other === id
            ? next
            : next.startsStage && its.stage === next.stage
              ? { ...its, startsStage: false }
              : its,
        ]),
      ),
    };
  });
}

export function loopLimit(definition: WorkflowDefinition, edgeId: string): LoopLimit | null {
  return definition.attached?.loops[edgeId] ?? null;
}

export function setLoopLimit(
  definition: WorkflowDefinition,
  edgeId: string,
  limit: LoopLimit | null,
): WorkflowDefinition {
  return update(definition, (attached) => ({
    ...attached,
    loops: Object.fromEntries([
      ...Object.entries(attached.loops).filter(([id]) => id !== edgeId),
      ...(limit === null ? [] : [[edgeId, limit] as const]),
    ]),
  }));
}
