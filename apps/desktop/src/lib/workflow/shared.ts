import type { ApprovalLevel } from "../../bindings/ApprovalLevel";
import type { NodeBody } from "../../bindings/NodeBody";
import type { NodeSetting } from "../../bindings/NodeSetting";
import type { SessionProvider } from "../../bindings/SessionProvider";
import type { SharedNode } from "../../bindings/SharedNode";
import type { SharedNodeUse } from "../../bindings/SharedNodeUse";
import type { Workflow } from "../../bindings/Workflow";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";

export const SETTING_LABEL: Record<NodeSetting, string> = {
  agent: "Agent",
  model: "Model",
  effort: "Effort",
  approval: "Approval",
};

/**
 * A step with its shared node's current settings, except what it overrides.
 * Matches the core's `shared_nodes::fill`.
 */
export function fillShared(step: WorkflowNode, node: SharedNode): WorkflowNode {
  const { shared: link, body } = step;
  if (link?.nodeId !== node.id || body.kind !== "agent_task") return step;
  const { name, prompt, purpose, approvalLevel: sharedApproval, ...settings } = node.settings;
  const own = (setting: NodeSetting) => link.overrides.includes(setting);
  const provider = own("agent") ? (body.provider ?? null) : settings.provider;
  const sameAgent = (provider ?? "codex") === (settings.provider ?? "codex");
  const sameExplicitAgent = provider !== null && provider === settings.provider;
  const base = { ...body, ...settings };
  if (prompt === null) delete base.prompt;
  else base.prompt = prompt;
  const approvalLevel = own("approval")
    ? body.approvalLevel
    : sameExplicitAgent
      ? sharedApproval
      : undefined;
  if (approvalLevel === undefined) delete base.approvalLevel;
  else base.approvalLevel = approvalLevel;
  return {
    ...step,
    label: name,
    shared: { ...link, revision: node.revision },
    body: {
      ...base,
      purpose,
      provider,
      model: own("model") ? body.model : sameAgent ? settings.model : null,
      effort: own("effort") ? body.effort : sameAgent ? settings.effort : null,
    },
  };
}

/** Fills every step and state action rule in a workflow definition that links to this shared node. */
export function fillSharedDefinition(
  definition: WorkflowDefinition,
  node: SharedNode,
): WorkflowDefinition {
  return {
    ...definition,
    nodes: definition.nodes.map((step) => fillShared(step, node)),
    ...(definition.attached === undefined
      ? {}
      : {
          attached: {
            ...definition.attached,
            stateActions: definition.attached.stateActions.map((rule) => ({
              ...rule,
              node: fillShared(rule.node, node),
            })),
          },
        }),
  };
}

interface WorkflowDraft {
  base: Workflow;
  definition: WorkflowDefinition;
}

/**
 * Reconciles an open workflow draft after saving a shared node from its editor.
 * Keeps an untouched workflow clean, fills the updated node into the draft, and
 * advances `base` only when the save bumped this workflow from `base.revision`
 * (so a real concurrent edit from another editor is still caught).
 */
export function applySharedNodeSave(
  draft: WorkflowDraft | null,
  node: SharedNode,
  updatedWorkflow?: Workflow,
): WorkflowDraft | null {
  if (draft === null) return null;
  const base =
    updatedWorkflow?.revision === draft.base.revision + 1
      ? updatedWorkflow
      : {
          ...draft.base,
          definition: fillSharedDefinition(draft.base.definition, node),
        };
  return {
    base,
    definition: fillSharedDefinition(draft.definition, node),
  };
}

/** Changes one setting here, so it stops following the shared node. */
function override(step: WorkflowNode, settings: readonly NodeSetting[]): WorkflowNode {
  if (!step.shared) return step;
  const overrides = [...new Set([...step.shared.overrides, ...settings])];
  return { ...step, shared: { ...step.shared, overrides } };
}

/** An approval level belongs to one agent, so another agent drops it. */
function keepApproval(before: WorkflowNode, after: WorkflowNode): WorkflowNode {
  const { body } = after;
  if (
    before.body.kind !== "agent_task" ||
    body.kind !== "agent_task" ||
    (before.body.provider ?? null) === (body.provider ?? null)
  )
    return after;
  const next: NodeBody = { ...body };
  delete next.approvalLevel;
  const result: WorkflowNode = { ...after, body: next };
  if (after.shared != null) {
    result.shared = {
      ...after.shared,
      overrides: after.shared.overrides.filter((setting) => setting !== "approval"),
    };
  }
  return result;
}

/** Chooses the agent, model, effort or approval here, so they stop following the shared node. */
export function chooseAgent(
  step: WorkflowNode,
  choice: {
    provider: SessionProvider | null;
    model: string | null;
    effort: string | null;
    approvalLevel?: ApprovalLevel | undefined;
  },
  changed: readonly NodeSetting[],
): WorkflowNode {
  if (step.body.kind !== "agent_task") return step;
  const nextBody: Extract<NodeBody, { kind: "agent_task" }> = {
    ...step.body,
    provider: choice.provider,
    model: choice.model,
    effort: choice.effort,
  };
  if (changed.includes("approval")) {
    if (choice.approvalLevel === undefined) delete nextBody.approvalLevel;
    else nextBody.approvalLevel = choice.approvalLevel;
  }
  return keepApproval(step, override({ ...step, body: nextBody }, changed));
}

export function resetOverride(
  step: WorkflowNode,
  setting: NodeSetting,
  node: SharedNode,
): WorkflowNode {
  if (!step.shared) return step;
  const overrides = step.shared.overrides.filter((own) => own !== setting);
  return keepApproval(step, fillShared({ ...step, shared: { ...step.shared, overrides } }, node));
}

/** The same step, no longer linked, so all of it can be changed here. */
export function copyForWorkflow(step: WorkflowNode): WorkflowNode {
  return { ...step, shared: null };
}

function workflows(uses: readonly SharedNodeUse[]): string {
  const count = new Set(uses.map((use) => use.workflowId)).size;
  return count === 1 ? "1 workflow" : `${String(count)} workflows`;
}

/** Where a node is used and overridden, counting each workflow once. */
export function nodeUse(usedBy: readonly SharedNodeUse[]) {
  const overridden = usedBy.filter((use) => use.overrides.length > 0);
  return {
    used: usedBy.length === 0 ? "Not used yet" : `Used in ${workflows(usedBy)}`,
    overridden: overridden.length === 0 ? null : `Overridden in ${workflows(overridden)}`,
  };
}

export function sharedCount(usedBy: readonly SharedNodeUse[]): string {
  return `Shared · used in ${workflows(usedBy)}`;
}
