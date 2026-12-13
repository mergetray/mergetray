import type { RuleId } from "../../bindings/RuleId";
import type { SharedNode } from "../../bindings/SharedNode";
import type { StateActionRule } from "../../bindings/StateActionRule";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";

interface StateOption {
  value: RuleId;
  label: string;
  group: "Your pull request" | "Teammate pull request" | "Before pull request";
}

export const STATE_ACTION_OPTIONS: readonly StateOption[] = [
  { value: "pr_conflicts", label: "Merge conflicts", group: "Your pull request" },
  { value: "pr_checks_failing", label: "Checks failing", group: "Your pull request" },
  { value: "pr_changes_requested", label: "Changes requested", group: "Your pull request" },
  { value: "pr_review_comments_open", label: "Review comments open", group: "Your pull request" },
  { value: "pr_merge_queue_rejected", label: "Merge queue rejected", group: "Your pull request" },
  { value: "pr_agent_review_needed", label: "PR agent review needed", group: "Your pull request" },
  {
    value: "pr_agent_re_review_needed",
    label: "PR agent re-review needed",
    group: "Your pull request",
  },
  {
    value: "pr_branch_update_available",
    label: "Branch update available",
    group: "Your pull request",
  },
  {
    value: "pr_review_requested_from_you",
    label: "Review requested from you",
    group: "Teammate pull request",
  },
  {
    value: "pr_changed_since_your_review",
    label: "PR changed since your review",
    group: "Teammate pull request",
  },
  { value: "pr_review_available", label: "PR ready for review", group: "Teammate pull request" },
  {
    value: "pr_re_review_available",
    label: "PR ready for re-review",
    group: "Teammate pull request",
  },
  { value: "local_comments_open", label: "Local comments open", group: "Before pull request" },
  {
    value: "local_review_available",
    label: "Local review available",
    group: "Before pull request",
  },
  {
    value: "local_re_review_available",
    label: "Local re-review available",
    group: "Before pull request",
  },
] as const;

export function stateActionLabel(state: RuleId): string {
  return STATE_ACTION_OPTIONS.find((option) => option.value === state)?.label ?? state;
}

function nextRuleId(definition: WorkflowDefinition, base: string): string {
  const used = new Set([
    ...definition.nodes.map((node) => node.id),
    ...(definition.attached?.stateActions.map((rule) => rule.id) ?? []),
  ]);
  const slug = base.replaceAll("_", "-");
  if (!used.has(slug)) return slug;
  for (let index = 2; ; index += 1) {
    const candidate = `${slug}-${String(index)}`;
    if (!used.has(candidate)) return candidate;
  }
}

export function addStateAction(
  definition: WorkflowDefinition,
  state: RuleId,
  shared?: SharedNode,
): WorkflowDefinition {
  const attached = definition.attached;
  if (attached === undefined) return definition;
  const id = nextRuleId(definition, state);
  const node: StateActionRule["node"] =
    shared !== undefined
      ? {
          id,
          label: shared.settings.name,
          shared: { nodeId: shared.id, revision: shared.revision, overrides: [] },
          body: {
            kind: "agent_task",
            ...(shared.settings.prompt === null ? {} : { prompt: shared.settings.prompt }),
            taskDefinitionId: shared.settings.taskDefinitionId,
            ...(shared.settings.purpose === null ? {} : { purpose: shared.settings.purpose }),
            instructions: shared.settings.instructions,
            ...(shared.settings.provider === null ? {} : { provider: shared.settings.provider }),
            continueSession: false,
            executionPolicy: shared.settings.executionPolicy,
            model: shared.settings.model,
            effort: shared.settings.effort,
            resultSchema: shared.settings.resultSchema,
            outputs: shared.settings.outputs,
          },
        }
      : {
          id,
          label: stateActionLabel(state),
          body: {
            kind: "agent_task",
            taskDefinitionId: null,
            instructions: "",
            continueSession: false,
            executionPolicy: { kind: "ordinary" },
            model: null,
            effort: null,
            resultSchema: null,
            outputs: [],
          },
        };
  const rule: StateActionRule = {
    id,
    state,
    automatic: false,
    thenNode: null,
    timeLimitMinutes: null,
    node,
  };
  return {
    ...definition,
    attached: {
      ...attached,
      stateActions: [...attached.stateActions, rule],
    },
  };
}

export function updateStateAction(
  definition: WorkflowDefinition,
  ruleId: string,
  change: Partial<StateActionRule>,
): WorkflowDefinition {
  const attached = definition.attached;
  if (attached === undefined) return definition;
  return {
    ...definition,
    attached: {
      ...attached,
      stateActions: attached.stateActions.map((rule) =>
        rule.id === ruleId ? { ...rule, ...change } : rule,
      ),
    },
  };
}

export function removeStateAction(
  definition: WorkflowDefinition,
  ruleId: string,
): WorkflowDefinition {
  const attached = definition.attached;
  if (attached === undefined) return definition;
  return {
    ...definition,
    attached: {
      ...attached,
      stateActions: attached.stateActions.filter((rule) => rule.id !== ruleId),
    },
  };
}

export function moveStateAction(
  definition: WorkflowDefinition,
  ruleId: string,
  direction: "up" | "down",
): WorkflowDefinition {
  const attached = definition.attached;
  if (attached === undefined) return definition;
  const index = attached.stateActions.findIndex((rule) => rule.id === ruleId);
  const target = direction === "up" ? index - 1 : index + 1;
  if (index < 0 || target < 0 || target >= attached.stateActions.length) return definition;
  const next = [...attached.stateActions];
  const [moved] = next.splice(index, 1);
  if (moved === undefined) return definition;
  next.splice(target, 0, moved);
  return {
    ...definition,
    attached: {
      ...attached,
      stateActions: next,
    },
  };
}

export function toggleFlowCanvas(
  definition: WorkflowDefinition,
  enabled: boolean,
): WorkflowDefinition {
  const attached = definition.attached;
  if (attached === undefined) return definition;
  if (!enabled) {
    return {
      ...definition,
      nodes: [],
      edges: [],
      attached: {
        ...attached,
        start: null,
        nodes: {},
        loops: {},
        stateActions: attached.stateActions.map((rule) => ({
          ...rule,
          thenNode: null,
          node:
            rule.node.body.kind === "agent_task" && rule.node.body.sessionFrom != null
              ? { ...rule.node, body: { ...rule.node.body, sessionFrom: null } }
              : rule.node,
        })),
      },
    };
  }
  if (definition.nodes.length > 0 && attached.start != null) return definition;
  return {
    ...definition,
    nodes: [{ id: "planning", label: "Planning", body: { kind: "planning" } }],
    edges: [],
    attached: {
      ...attached,
      start: "planning",
      nodes: {
        planning: {
          stage: "planning",
          startsStage: true,
          automatic: false,
          whileChanged: false,
          timeLimitMinutes: null,
        },
      },
      loops: {},
    },
  };
}
