import { useState } from "react";

import { useSharedNodes } from "../../api/queries";
import type { RuleId } from "../../bindings/RuleId";
import type { SharedNode } from "../../bindings/SharedNode";
import type { SharedNodeView } from "../../bindings/SharedNodeView";
import type { StateActionRule } from "../../bindings/StateActionRule";
import type { Workflow } from "../../bindings/Workflow";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import type { Problem } from "../../lib/workflow/model";
import {
  chooseAgent,
  copyForWorkflow,
  fillSharedDefinition,
  resetOverride,
  sharedCount,
} from "../../lib/workflow/shared";
import {
  addStateAction,
  moveStateAction,
  removeStateAction,
  STATE_ACTION_OPTIONS,
  stateActionLabel,
  updateStateAction,
} from "../../lib/workflow/stateActions";
import { Badge } from "../Badge";
import { Button } from "../Button";
import { ExecutionPolicyPicker } from "../ExecutionPolicyPicker";
import { Eyebrow } from "../Eyebrow";
import { Field } from "../Field";
import { ChevronIcon, PlusIcon } from "../Icons";
import { Menu } from "../Menu";
import { SegmentedControl } from "../SegmentedControl";
import { Select } from "../Select";
import { TextInput } from "../TextInput";
import { AgentFields, InstructionsField, PurposeField } from "./AgentFields";
import { SharedNodeDialog } from "./SharedNodeDialog";

/**
 * Dedicated State → Action list for an attached stream workflow.
 * Automatic rules run in list order, one at a time; manual rules surface as
 * choices in the stream header and Workflow tab whenever their state holds.
 */
export function StateActionsEditor({
  definition,
  problems,
  editable,
  onChange,
  onSharedNodeSaved,
}: {
  definition: WorkflowDefinition;
  problems: Problem[];
  editable: boolean;
  onChange: (definition: WorkflowDefinition) => void;
  onSharedNodeSaved?: (node: SharedNode, updatedWorkflows: readonly Workflow[]) => void;
}) {
  const sharedNodes = useSharedNodes().data ?? [];
  const rules = definition.attached?.stateActions ?? [];
  const [expandedId, setExpandedId] = useState<string | null>(rules[0]?.id ?? null);
  const [editingShared, setEditingShared] = useState<SharedNodeView | null>(null);

  const stateOptions = STATE_ACTION_OPTIONS.map((option) => ({
    value: option.value,
    label: `${option.group}: ${option.label}`,
  }));

  const flowTargets = definition.nodes.filter((node) => node.body.kind !== "planning");
  const flowLabel = (nodeId: string | null | undefined) =>
    nodeId == null ? null : (definition.nodes.find((node) => node.id === nodeId)?.label ?? nodeId);

  const addBlank = () => {
    const next = addStateAction(definition, "pr_checks_failing");
    const added = next.attached?.stateActions.at(-1);
    onChange(next);
    if (added !== undefined) setExpandedId(added.id);
  };

  const addFromShared = (shared: SharedNode) => {
    const defaultState: RuleId =
      shared.settings.purpose === "resolve_merge_conflicts"
        ? "pr_conflicts"
        : shared.settings.purpose === "fix_failing_checks"
          ? "pr_checks_failing"
          : shared.settings.purpose === "address_review"
            ? "pr_changes_requested"
            : shared.settings.purpose === "review_pull_request"
              ? "pr_review_requested_from_you"
              : shared.settings.purpose === "merge_base_branch" ||
                  shared.settings.purpose === "rebase_branch"
                ? "pr_branch_update_available"
                : shared.settings.purpose === "address_comments"
                  ? "local_comments_open"
                  : shared.settings.purpose === "local_review"
                    ? "local_review_available"
                    : "pr_checks_failing";
    const next = addStateAction(definition, defaultState, shared);
    const added = next.attached?.stateActions.at(-1);
    onChange(next);
    if (added !== undefined) setExpandedId(added.id);
  };

  const updateRuleNode = (rule: StateActionRule, change: (node: WorkflowNode) => WorkflowNode) => {
    onChange(updateStateAction(definition, rule.id, { node: change(rule.node) }));
  };

  return (
    <div className="state-actions-editor flex flex-col gap-4 overflow-y-auto p-6">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h2 className="text-base font-semibold">State actions</h2>
          <p className="text-sm text-[var(--text-muted)]">
            Actions that become available when a stream matches a state. Automatic rules run one at
            a time in this order; manual rules appear as choices.
          </p>
        </div>
        {editable && (
          <div className="flex flex-wrap items-center gap-2">
            {sharedNodes.length > 0 && (
              <Menu
                label="Add shared node"
                size="standard"
                items={sharedNodes.map((entry) => ({
                  label: entry.node.settings.name,
                  onSelect: () => {
                    addFromShared(entry.node);
                  },
                }))}
              />
            )}
            <Button variant="solid" size="standard" iconLeft={<PlusIcon />} onClick={addBlank}>
              Add state action
            </Button>
          </div>
        )}
      </header>

      {rules.length === 0 ? (
        <div className="rounded-lg border border-dashed border-[var(--border)] p-6 text-center">
          <p className="mb-3 text-sm text-[var(--text-muted)]">
            No state actions yet. Add one to handle PR checks, conflicts, reviews, or local review
            comments without wiring them into the flow graph.
          </p>
          {editable && (
            <Button variant="outline" size="standard" iconLeft={<PlusIcon />} onClick={addBlank}>
              Add state action
            </Button>
          )}
        </div>
      ) : (
        <ol className="flex flex-col gap-3">
          {rules.map((rule, index) => {
            const expanded = expandedId === rule.id;
            const ruleProblems = problems.filter((problem) => problem.nodeId === rule.id);
            const { body } = rule.node;
            const sharedView =
              rule.node.shared == null
                ? undefined
                : sharedNodes.find((entry) => entry.node.id === rule.node.shared?.nodeId);
            const thenLabel = flowLabel(rule.thenNode);

            return (
              <li
                key={rule.id}
                className="rounded-lg border border-[var(--border)] bg-[var(--surface)]"
              >
                <div className="flex flex-wrap items-center justify-between gap-2 px-4 py-3">
                  <button
                    type="button"
                    className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left"
                    aria-expanded={expanded}
                    onClick={() => {
                      setExpandedId(expanded ? null : rule.id);
                    }}
                  >
                    <ChevronIcon
                      className={`shrink-0 transition-transform ${expanded ? "rotate-90" : ""}`}
                    />
                    <span className="text-xs text-[var(--text-muted)]">{index + 1}.</span>
                    <span className="truncate font-medium">{rule.node.label}</span>
                    <Badge tone="muted">When: {stateActionLabel(rule.state)}</Badge>
                    <Badge tone={rule.automatic ? "accent" : "muted"}>
                      {rule.automatic ? "Automatic" : "Manual"}
                    </Badge>
                    {thenLabel !== null && <Badge tone="muted">Then → {thenLabel}</Badge>}
                    {rule.node.shared != null && <Badge tone="muted">Shared</Badge>}
                    {ruleProblems.length > 0 && (
                      <Badge tone="warning">{ruleProblems.length} to fix</Badge>
                    )}
                  </button>
                  {editable && (
                    <div className="flex shrink-0 items-center gap-1">
                      <Button
                        size="compact"
                        variant="ghost"
                        disabled={index === 0}
                        onClick={() => {
                          onChange(moveStateAction(definition, rule.id, "up"));
                        }}
                      >
                        Up
                      </Button>
                      <Button
                        size="compact"
                        variant="ghost"
                        disabled={index === rules.length - 1}
                        onClick={() => {
                          onChange(moveStateAction(definition, rule.id, "down"));
                        }}
                      >
                        Down
                      </Button>
                      <Button
                        size="compact"
                        variant="ghost"
                        className="text-[var(--danger)]"
                        onClick={() => {
                          onChange(removeStateAction(definition, rule.id));
                          if (expandedId === rule.id) setExpandedId(null);
                        }}
                      >
                        Remove
                      </Button>
                    </div>
                  )}
                </div>

                {expanded && (
                  <fieldset
                    disabled={!editable}
                    className="flex flex-col gap-4 border-t border-[var(--border)] px-4 py-4"
                  >
                    {ruleProblems.length > 0 && (
                      <ul className="flex flex-col gap-1 text-sm text-[var(--warning)]">
                        {ruleProblems.map((problem, problemIndex) => (
                          <li key={problemIndex}>{problem.message}</li>
                        ))}
                      </ul>
                    )}

                    <div className="grid gap-4 md:grid-cols-2">
                      <Field label="When" help="The stream state that activates this action.">
                        <Select
                          size="large"
                          label="When"
                          fill
                          value={rule.state}
                          options={stateOptions}
                          onChange={(value) => {
                            const matched = STATE_ACTION_OPTIONS.find(
                              (option) => option.value === value,
                            );
                            if (matched !== undefined) {
                              onChange(
                                updateStateAction(definition, rule.id, { state: matched.value }),
                              );
                            }
                          }}
                        />
                      </Field>

                      <Field
                        label="Mode"
                        help="Automatic rules run one at a time in list order while idle."
                      >
                        <SegmentedControl
                          label="Mode"
                          size="large"
                          fill
                          value={rule.automatic ? "automatic" : "manual"}
                          options={[
                            { value: "manual", label: "Manual" },
                            { value: "automatic", label: "Automatic" },
                          ]}
                          onChange={(mode) => {
                            onChange(
                              updateStateAction(definition, rule.id, {
                                automatic: mode === "automatic",
                              }),
                            );
                          }}
                        />
                      </Field>
                    </div>

                    {flowTargets.length > 0 && (
                      <Field
                        label="After it finishes"
                        help="Optional handoff into the flow graph after this action succeeds."
                      >
                        <Select
                          size="large"
                          label="After it finishes"
                          fill
                          value={rule.thenNode ?? ""}
                          options={[
                            { value: "", label: "Stay here" },
                            ...flowTargets.map((node) => ({ value: node.id, label: node.label })),
                          ]}
                          onChange={(target) => {
                            onChange(
                              updateStateAction(definition, rule.id, {
                                thenNode: target === "" ? null : target,
                              }),
                            );
                          }}
                        />
                      </Field>
                    )}

                    {body.kind === "agent_task" && rule.node.shared != null ? (
                      <div className="flex flex-col gap-3 rounded-md border border-[var(--border)] p-3">
                        {sharedView === undefined ? (
                          <p className="detail-empty">
                            This action’s shared node no longer exists.
                          </p>
                        ) : (
                          <>
                            <Eyebrow>{sharedCount(sharedView.usedBy)}</Eyebrow>
                            <p className="font-medium">{sharedView.node.settings.name}</p>
                            <AgentFields
                              value={{
                                provider: body.provider ?? null,
                                model: body.model,
                                effort: body.effort,
                                approvalLevel: body.approvalLevel,
                              }}
                              personStarted={!rule.automatic}
                              showApproval={body.executionPolicy.kind === "ordinary"}
                              overrides={rule.node.shared.overrides}
                              onChange={(choice, changed) => {
                                updateRuleNode(rule, (current) =>
                                  chooseAgent(current, choice, changed),
                                );
                              }}
                              onReset={(setting) => {
                                updateRuleNode(rule, (current) =>
                                  resetOverride(current, setting, sharedView.node),
                                );
                              }}
                            />
                            {body.taskDefinitionId === null && (
                              <Field label="Instructions">
                                <pre className="node-instructions">{body.instructions}</pre>
                              </Field>
                            )}
                          </>
                        )}
                        <div className="flex flex-wrap gap-2">
                          {sharedView !== undefined && (
                            <Button
                              variant="outline"
                              size="compact"
                              onClick={() => {
                                setEditingShared(sharedView);
                              }}
                            >
                              Edit shared node
                            </Button>
                          )}
                          <Button
                            variant="outline"
                            size="compact"
                            onClick={() => {
                              updateRuleNode(rule, copyForWorkflow);
                            }}
                          >
                            Make a workflow-only copy
                          </Button>
                        </div>
                      </div>
                    ) : body.kind === "agent_task" ? (
                      <div className="flex flex-col gap-3">
                        <Field label="Action label" help="Shown on the button in the stream.">
                          <TextInput
                            label="Action label"
                            value={rule.node.label}
                            onChange={(label) => {
                              updateRuleNode(rule, (current) => ({ ...current, label }));
                            }}
                          />
                        </Field>
                        <PurposeField
                          value={body.purpose ?? null}
                          onChange={(purpose) => {
                            updateRuleNode(rule, (current) =>
                              current.body.kind === "agent_task"
                                ? { ...current, body: { ...current.body, purpose } }
                                : current,
                            );
                          }}
                        />
                        <AgentFields
                          value={{
                            provider: body.provider ?? null,
                            model: body.model,
                            effort: body.effort,
                            approvalLevel: body.approvalLevel,
                          }}
                          personStarted={!rule.automatic}
                          showApproval={body.executionPolicy.kind === "ordinary"}
                          onChange={(choice) => {
                            updateRuleNode(rule, (current) => {
                              if (current.body.kind !== "agent_task") return current;
                              const nextBody = {
                                ...current.body,
                                provider: choice.provider,
                                model: choice.model,
                                effort: choice.effort,
                              };
                              if (choice.approvalLevel === undefined) delete nextBody.approvalLevel;
                              else nextBody.approvalLevel = choice.approvalLevel;
                              return { ...current, body: nextBody };
                            });
                          }}
                        />
                        <ExecutionPolicyPicker
                          value={body.executionPolicy}
                          onChange={(executionPolicy) => {
                            updateRuleNode(rule, (current) => {
                              if (current.body.kind !== "agent_task") return current;
                              const nextBody = { ...current.body, executionPolicy };
                              if (executionPolicy.kind === "observation") {
                                delete nextBody.approvalLevel;
                              }
                              return { ...current, body: nextBody };
                            });
                          }}
                        />
                        <InstructionsField
                          value={body.instructions}
                          onChange={(instructions) => {
                            updateRuleNode(rule, (current) =>
                              current.body.kind === "agent_task"
                                ? { ...current, body: { ...current.body, instructions } }
                                : current,
                            );
                          }}
                        />
                      </div>
                    ) : null}
                  </fieldset>
                )}
              </li>
            );
          })}
        </ol>
      )}

      {editingShared !== null && (
        <SharedNodeDialog
          view={editingShared}
          onClose={() => {
            setEditingShared(null);
          }}
          onSaved={(saved, updatedWorkflows) => {
            if (onSharedNodeSaved) {
              onSharedNodeSaved(saved, updatedWorkflows);
            } else {
              onChange(fillSharedDefinition(definition, saved));
            }
          }}
        />
      )}
    </div>
  );
}
