import { useLayoutEffect } from "react";
import { Handle, Position, useUpdateNodeInternals, type Node, type NodeProps } from "@xyflow/react";

import { PR_CONDITION_LABELS, PERSON_STARTED_RULE_LABELS } from "../../lib/prConditions";
import { describeSchedule, formatTimeZone } from "../../lib/schedule";
import {
  DIRECT_ACTION_LABEL,
  END_OUTCOME_LABEL,
  NODE_KIND_LABEL,
  OPERATOR_LABEL,
  PERSON_TASK_LABEL,
  outputPorts,
  type NodeBody,
  type TriggerSource,
  type WaitUntil,
  type WorkflowNode,
} from "../../lib/workflow/model";
import { WarningIcon } from "../Icons";

export interface StepData extends Record<string, unknown> {
  node: WorkflowNode;
  problems: string[];
  /** Named by the webhook trigger id, for the summary line. */
  triggerNames: Record<string, string>;
  taskNames: Record<string, string>;
  workflowNames?: Record<string, string>;
  workflowStepNames?: Record<string, Record<string, string>>;
  stepLabels: Record<string, string>;
  targetLabel: string;
}

export type StepNode = Node<StepData, "step">;

export function describeSource(
  source: TriggerSource,
  triggerNames: Record<string, string>,
): string {
  switch (source.kind) {
    case "schedule":
      return `${describeSchedule(source.schedule)} · ${formatTimeZone(source.timeZone)}`;
    case "pr_condition":
      return PR_CONDITION_LABELS[source.rule] ?? source.rule;
    case "merge_queue_rejected":
      return "When the merge queue rejects a pull request";
    case "pull_request_merged":
      return "When a pull request in the repository is merged";
    case "webhook":
      return source.triggerId === null
        ? "Webhook: choose a trigger"
        : `Webhook: ${triggerNames[source.triggerId] ?? "unknown trigger"}`;
    case "manual":
      return "Started by a person";
    case "person_started":
      return `A person starts it when: ${PERSON_STARTED_RULE_LABELS[source.rule] ?? source.rule}`;
  }
}

function describeWait(until: WaitUntil, triggerNames: Record<string, string>): string {
  switch (until.kind) {
    case "duration":
      return until.minutes >= 60 && until.minutes % 60 === 0
        ? `${until.minutes / 60} hour${until.minutes === 60 ? "" : "s"}`
        : `${until.minutes} minute${until.minutes === 1 ? "" : "s"}`;
    case "pr_condition":
      return `Until: ${PR_CONDITION_LABELS[until.rule] ?? until.rule}`;
    case "webhook":
      return until.triggerId === null
        ? "Until a webhook: choose a trigger"
        : `Until: ${triggerNames[until.triggerId] ?? "unknown trigger"}`;
  }
}

/** A line that says what the step does, from its settings. */
export function summarize(
  body: NodeBody,
  names: Pick<StepData, "triggerNames" | "taskNames" | "workflowNames" | "workflowStepNames">,
): string {
  switch (body.kind) {
    case "trigger":
      return describeSource(body.source, names.triggerNames);
    case "agent_task": {
      if (body.taskDefinitionId !== null) {
        return `Task: ${names.taskNames[body.taskDefinitionId] ?? "unknown task"}`;
      }
      const text = body.instructions.trim();
      return text === "" ? "No instructions yet" : text;
    }
    case "direct_action":
      return DIRECT_ACTION_LABEL[body.action];
    case "wait":
      return describeWait(body.until, names.triggerNames);
    case "branch":
      return body.conditions
        .map((condition) => {
          const operator = OPERATOR_LABEL[condition.operator];
          const needsValue = condition.operator !== "is_set" && condition.operator !== "is_not_set";
          return `${condition.variable || "?"} ${operator}${needsValue ? ` ${condition.value}` : ""}`;
        })
        .join(" · ");
    case "human_review":
      return body.question.trim() === "" ? "Ask a person" : body.question;
    case "planning":
      return "Waits while you plan";
    case "check":
      return body.checks.map((check) => check.label).join(" · ");
    case "your_turn":
      return PERSON_TASK_LABEL[body.task];
    case "end": {
      const handoff = body.handoff ?? null;
      let handoffText = "";
      if (handoff !== null) {
        if (handoff.kind === "repository_default") {
          handoffText = " · hands off to repository default";
        } else {
          const workflowName = names.workflowNames?.[handoff.workflowId] ?? "stream workflow";
          const nodeId = handoff.nodeId ?? null;
          const stepName =
            nodeId === null
              ? null
              : (names.workflowStepNames?.[handoff.workflowId]?.[nodeId] ?? "unknown step");
          handoffText =
            stepName === null
              ? ` · hands off to ${workflowName}`
              : ` · hands off to ${workflowName} at ${stepName}`;
        }
      }
      return `${END_OUTCOME_LABEL[body.outcome]}${body.resolveStream ? " · marks the stream done" : ""}${handoffText}`;
    }
  }
}

function StepCard({ id, data, selected }: NodeProps<StepNode>) {
  const { node, problems } = data;
  const ports = outputPorts(node.body);
  const updateNodeInternals = useUpdateNodeInternals();
  const portIds = JSON.stringify(ports.map((port) => port.id));
  useLayoutEffect(() => {
    updateNodeInternals(id);
  }, [id, portIds, updateNodeInternals]);
  const broken = problems.length > 0;
  return (
    <div
      className={[
        "workflow-step",
        selected ? "workflow-step-selected" : "",
        broken ? "workflow-step-broken" : "",
      ].join(" ")}
      data-kind={node.body.kind}
      title={problems.join("\n")}
    >
      {node.body.kind !== "trigger" && (
        <Handle type="target" position={Position.Top} className="workflow-handle" />
      )}
      <div className="workflow-step-head">
        <span className="workflow-step-kind">{NODE_KIND_LABEL[node.body.kind]}</span>
        {broken && (
          <span className="workflow-step-warning" aria-label="Has problems">
            <WarningIcon />
          </span>
        )}
      </div>
      <div className="workflow-step-label">{node.label}</div>
      <div className="workflow-step-summary">{summarize(node.body, data)}</div>
      {node.body.kind === "trigger" && (
        <div className="workflow-step-summary">{data.targetLabel}</div>
      )}
      {node.body.kind === "agent_task" && (
        <div className="workflow-step-summary">
          {node.body.sessionFrom != null
            ? node.body.sessionFrom === node.id
              ? "Same session across rounds"
              : `Session: ${data.stepLabels[node.body.sessionFrom] ?? "missing step"}`
            : node.body.continueSession === true
              ? "Continue latest session"
              : "Fresh session"}
        </div>
      )}
      {/* One way on (a trigger, a wait): just its handle on the card's bottom edge. */}
      {ports.length === 1 && ports[0] !== undefined && (
        <Handle
          type="source"
          position={Position.Bottom}
          id={ports[0].id}
          className="workflow-handle"
        />
      )}
      {/* More than one: a labelled row, each handle under its label. */}
      {ports.length > 1 && (
        <div className="workflow-ports">
          {ports.map((port) => (
            <div
              key={port.id}
              className={`workflow-port ${port.tone === "danger" ? "workflow-port-danger" : ""}`}
            >
              <span className="workflow-port-label">{port.label}</span>
              <Handle
                type="source"
                position={Position.Bottom}
                id={port.id}
                // Centred on its own cell, which positions it: under the port's label.
                className="workflow-handle"
              />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export const nodeTypes = { step: StepCard };
