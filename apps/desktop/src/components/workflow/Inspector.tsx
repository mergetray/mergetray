import { AgentFields, InstructionsField, PurposeField } from "./AgentFields";
import { SharedStep } from "./SharedStep";
import { PlaceFields } from "./PlaceFields";
import type { PersonTask } from "../../bindings/PersonTask";
import { addFact, FACT_LABEL, isFact, removeFact, unusedFacts } from "../../lib/workflow/facts";
import { useId, useMemo, useState } from "react";
import type { AttachedWorkflowSummary } from "../../bindings/AttachedWorkflowSummary";
import type { SharedNode } from "../../bindings/SharedNode";
import type { StreamSummary } from "../../bindings/StreamSummary";
import type { Workflow } from "../../bindings/Workflow";
import type { RepositoryView } from "../../bindings/RepositoryView";
import type { RuleId } from "../../bindings/RuleId";
import type { Schedule } from "../../bindings/Schedule";
import type { TriggerSummary } from "../../bindings/TriggerSummary";
import type { Weekday } from "../../bindings/Weekday";
import { WEEKDAYS, localTimeZone, todayLocal, knownTimeZones } from "../../lib/schedule";
import { PR_CONDITION_LABELS, PERSON_STARTED_RULE_LABELS } from "../../lib/prConditions";
import { repositoryLabel } from "../../lib/repository";
import { automateTab } from "../../lib/workflow/automate";
import {
  DIRECT_ACTION_LABEL,
  END_OUTCOME_LABEL,
  NODE_KIND_LABEL,
  OPERATOR_LABEL,
  PERSON_TASK_LABEL,
  newCondition,
  newChoice,
  setPersonTask,
  updateNode,
  variablesBefore,
  type BranchCondition,
  type ConditionOperator,
  type DirectActionKind,
  type EndOutcome,
  type NodeBody,
  type NodeId,
  type Problem,
  type TriggerSource,
  type WaitUntil,
  type WorkflowDefinition,
  type WorkflowNode,
} from "../../lib/workflow/model";
import { Button } from "../Button";
import { Disclosure } from "../Disclosure";
import { Checkbox } from "../Checkbox";
import { Eyebrow } from "../Eyebrow";
import { ExecutionPolicyPicker } from "../ExecutionPolicyPicker";
import { Field } from "../Field";
import { Select } from "../Select";
import { TextArea } from "../TextArea";
import { TextInput } from "../TextInput";

const PR_RULES = Object.entries(PR_CONDITION_LABELS).map(([value, label]) => ({ value, label }));

function isRuleId(value: string): value is RuleId {
  return value in PR_CONDITION_LABELS;
}

function isOperator(value: string): value is ConditionOperator {
  return value in OPERATOR_LABEL;
}

function isDirectAction(value: string): value is DirectActionKind {
  return value in DIRECT_ACTION_LABEL;
}

function isOutcome(value: string): value is EndOutcome {
  return value in END_OUTCOME_LABEL;
}

function listText(items: string[]): string {
  return items.join(", ");
}

function parseList(text: string): string[] {
  return text
    .split(/[,\n]/)
    .map((item) => item.trim())
    .filter((item) => item !== "");
}

/** Keep separators while typing; the definition receives the parsed variables immediately. */
function VariableInput({
  value,
  onChange,
  disabled = false,
}: {
  value: string[];
  onChange: (value: string[]) => void;
  disabled?: boolean;
}) {
  const [input, setInput] = useState({ value, text: listText(value) });
  return (
    <TextInput
      label="Provides"
      mono
      fill
      disabled={disabled}
      value={input.value === value ? input.text : listText(value)}
      onChange={(text) => {
        const value = parseList(text);
        setInput({ text, value });
        onChange(value);
      }}
    />
  );
}

/** Top-level property names from schema text, or null when it is not an object schema. */
function schemaOutputs(text: string): string[] | null {
  try {
    const parsed: unknown = JSON.parse(text);
    if (typeof parsed !== "object" || parsed === null || !("properties" in parsed)) return null;
    const { properties } = parsed;
    if (typeof properties !== "object" || properties === null) return null;
    return Object.keys(properties);
  } catch {
    return null;
  }
}

function isPersonTask(value: string): value is PersonTask {
  return Object.keys(PERSON_TASK_LABEL).includes(value);
}

interface InspectorProps {
  definition: WorkflowDefinition;
  selectedId: NodeId | null;
  problems: Problem[];
  repositories: RepositoryView[];
  streams: StreamSummary[];
  triggers: TriggerSummary[];
  attachedWorkflows?: AttachedWorkflowSummary[];
  onChange: (definition: WorkflowDefinition) => void;
  onDelete: (id: NodeId) => void;
  onSharedNodeSaved?: (node: SharedNode, updatedWorkflows: readonly Workflow[]) => void;
}

/** The right-hand pane: the selected step's settings, or the workflow's own. */
export function Inspector(props: InspectorProps) {
  const { definition, selectedId, problems } = props;
  const node = definition.nodes.find((candidate) => candidate.id === selectedId);
  if (node === undefined) return <WorkflowSettings {...props} />;
  const own = problems.filter((problem) => problem.nodeId === node.id);
  const setBody = (body: NodeBody) => {
    props.onChange(updateNode(definition, node.id, (current) => ({ ...current, body })));
  };
  return (
    <div className="workflow-inspector" data-kind={node.body.kind}>
      <div className="workflow-pane-title">
        <span className="workflow-palette-dot" />
        <Eyebrow>{NODE_KIND_LABEL[node.body.kind]}</Eyebrow>
      </div>
      {!node.shared && (
        <Field label="Name">
          <TextInput
            label="Step name"
            value={node.label}
            onChange={(label) => {
              props.onChange(updateNode(definition, node.id, (current) => ({ ...current, label })));
            }}
            fill
          />
        </Field>
      )}
      <StepFields key={node.id} node={node} setBody={setBody} {...props} />
      <PlaceFields node={node} definition={definition} onChange={props.onChange} />
      {!definition.attached &&
        node.body.kind !== "agent_task" &&
        node.body.kind !== "trigger" &&
        node.body.kind !== "end" && (
          <Field
            label="Iteration limit"
            help="Maximum runs of this step, including the first; blank is unlimited."
          >
            <TextInput
              label="Iteration limit"
              type="number"
              min={1}
              step={1}
              value={node.maxIterations?.toString() ?? ""}
              onChange={(value) => {
                const limit = Number(value);
                if (value === "" || (Number.isInteger(limit) && limit > 0)) {
                  props.onChange(
                    updateNode(definition, node.id, (current) => ({
                      ...current,
                      maxIterations: value === "" ? null : limit,
                    })),
                  );
                }
              }}
              fill
            />
          </Field>
        )}
      {own.length > 0 && (
        <ul className="workflow-problems">
          {own.map((problem) => (
            <li key={problem.message}>{problem.message}</li>
          ))}
        </ul>
      )}
      {node.body.kind !== "planning" && (
        <div className="mt-auto pt-3">
          <Button
            variant="ghost"
            size="compact"
            className="text-[var(--danger)]"
            onClick={() => {
              props.onDelete(node.id);
            }}
          >
            Remove step
          </Button>
        </div>
      )}
    </div>
  );
}

function WorkflowSettings({
  definition,
  problems,
  repositories,
  streams,
  onChange,
}: InspectorProps) {
  const routine = automateTab(definition) === "routines";
  const general = problems.filter((problem) => problem.nodeId === null);
  const steps = problems.filter((problem) => problem.nodeId !== null);
  const names = new Map(definition.nodes.map((node) => [node.id, node.label]));
  const personStarted = definition.nodes.some(
    (node) => node.body.kind === "trigger" && node.body.source.kind === "person_started",
  );
  const repositoryNames = new Map(
    repositories.map(({ repository }) => [repository.id, repositoryLabel(repository)]),
  );
  for (const id of definition.repositoryIds) {
    if (!repositoryNames.has(id)) repositoryNames.set(id, "Repository unavailable");
  }
  return (
    <div className="workflow-inspector">
      <TextInput
        label={routine ? "Routine name" : "Workflow name"}
        fill
        value={definition.name}
        onChange={(name) => {
          onChange({ ...definition, name });
        }}
      />
      <fieldset className="flex min-w-0 flex-col gap-1">
        <legend>Repositories</legend>
        {personStarted && (
          <p className="text-[var(--text-muted)]">Clear all to allow any repository.</p>
        )}
        {repositoryNames.size === 0 && (
          <p className="text-[var(--text-muted)]">No repositories registered.</p>
        )}
        <div className="flex max-h-40 flex-col gap-1 overflow-y-auto p-1">
          {[...repositoryNames].map(([id, name]) => (
            <Checkbox
              key={id}
              label={name}
              checked={definition.repositoryIds.includes(id)}
              onChange={(checked) => {
                onChange({
                  ...definition,
                  repositoryIds: checked
                    ? [...definition.repositoryIds, id]
                    : definition.repositoryIds.filter((selected) => selected !== id),
                });
              }}
            />
          ))}
        </div>
      </fieldset>
      {!routine && (
        <Field label="Where runs work" help="A run owns one stream for its whole life.">
          <Select
            label="Where runs work"
            fill
            value={
              definition.target.kind === "stream"
                ? definition.target.streamId
                : definition.target.kind
            }
            options={[
              ...(definition.target.kind === "new_stream"
                ? [{ value: "new_stream", label: "A new stream per run" }]
                : []),
              { value: "trigger_stream", label: "The triggering or selected stream" },
              ...streams
                .filter(
                  ({ stream }) =>
                    (definition.target.kind === "stream" &&
                      stream.id === definition.target.streamId) ||
                    (definition.repositoryIds.length === 1 &&
                      stream.repositoryId === definition.repositoryIds[0]),
                )
                .map(({ stream }) => ({ value: stream.id, label: stream.title })),
            ]}
            onChange={(kind) => {
              onChange({
                ...definition,
                target:
                  kind === "new_stream" || kind === "trigger_stream"
                    ? { kind }
                    : { kind: "stream", streamId: kind },
              });
            }}
          />
        </Field>
      )}
      <Disclosure title="Advanced">
        <div className="flex flex-col gap-4">
          <Field
            label="Overall duration"
            help="Minutes from the first enabled run, including waits and pauses. Leave blank for no time limit."
          >
            <TextInput
              label="Overall duration in minutes"
              type="number"
              min={1}
              step={1}
              value={definition.overallDurationMinutes?.toString() ?? ""}
              onChange={(value) => {
                const minutes = Number(value);
                if (value === "" || (Number.isInteger(minutes) && minutes > 0)) {
                  onChange({
                    ...definition,
                    overallDurationMinutes: value === "" ? null : minutes,
                  });
                }
              }}
              fill
            />
          </Field>
          <Checkbox
            label="Use workflow memory"
            description="Share notes between runs in the same repository."
            checked={definition.memoryEnabled}
            onChange={(memoryEnabled) => {
              onChange({ ...definition, memoryEnabled });
            }}
          />
          <Field
            label="After unsuccessful runs"
            help={
              personStarted
                ? "Unsuccessful runs do not pause person-started workflows."
                : "Automatic workflows can pause after repeated failures."
            }
          >
            <Select
              label="Failure policy"
              disabled={personStarted}
              fill
              value={personStarted ? "keep_enabled" : definition.failurePolicy}
              options={[
                { value: "pause_after_failures", label: "Pause after 3 unsuccessful runs" },
                { value: "keep_enabled", label: "Keep enabled" },
                {
                  value: "retry_until_deadline",
                  label: "Retry on the schedule until the deadline",
                },
              ]}
              onChange={(value) => {
                if (
                  value === "pause_after_failures" ||
                  value === "keep_enabled" ||
                  value === "retry_until_deadline"
                )
                  onChange({ ...definition, failurePolicy: value });
              }}
            />
          </Field>
          <Checkbox
            label="Require review of finished runs"
            checked={definition.requiresReview}
            onChange={(requiresReview) => {
              onChange({ ...definition, requiresReview });
            }}
          />
        </div>
      </Disclosure>
      <Eyebrow as="div" className="mt-2">
        {problems.length === 0 ? "Ready" : `${problems.length} to fix`}
      </Eyebrow>
      {problems.length === 0 ? (
        <p className="text-[var(--text-muted)]">
          Every step connects, every path reaches an end, and every variable is provided.
        </p>
      ) : (
        <ul className="workflow-problems">
          {general.map((problem) => (
            <li key={problem.message}>{problem.message}</li>
          ))}
          {steps.map((problem) => (
            <li key={`${problem.nodeId ?? ""}:${problem.message}`}>
              <span className="font-medium">{names.get(problem.nodeId ?? "") ?? "Step"}:</span>{" "}
              {problem.message}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Variables({ definition, nodeId }: { definition: WorkflowDefinition; nodeId: NodeId }) {
  const variables = variablesBefore(definition, nodeId);
  return (
    <div className="flex flex-col gap-1">
      <span className="font-medium">Variables from earlier steps</span>
      {variables.length === 0 ? (
        <span className="text-[var(--text-muted)]">None yet.</span>
      ) : (
        <div className="flex flex-wrap gap-1">
          {variables.map((variable) => (
            <code key={variable} className="workflow-variable">{`{{${variable}}}`}</code>
          ))}
        </div>
      )}
    </div>
  );
}

function StepFields({
  node,
  setBody,
  ...props
}: InspectorProps & { node: WorkflowNode; setBody: (body: NodeBody) => void }) {
  const { body } = node;
  switch (body.kind) {
    case "trigger":
      return (
        <TriggerFields
          routine={automateTab(props.definition) === "routines"}
          source={body.source}
          bindings={body.bindings}
          triggers={props.triggers}
          onChange={(source, bindings) => {
            setBody({ kind: "trigger", source, bindings });
          }}
        />
      );
    case "agent_task": {
      const personStarted = props.definition.nodes.some(
        (node) => node.body.kind === "trigger" && node.body.source.kind === "person_started",
      );
      const attached = props.definition.attached !== undefined;
      const sessionSteps = props.definition.nodes.filter(
        (candidate) => candidate.body.kind === "planning" || candidate.body.kind === "agent_task",
      );
      const sessionValue =
        body.sessionFrom != null
          ? `step:${body.sessionFrom}`
          : personStarted && body.continueSession == null
            ? "settings"
            : body.continueSession === true
              ? "continue"
              : "fresh";
      const missingSessionStep =
        body.sessionFrom != null &&
        !sessionSteps.some((candidate) => candidate.id === body.sessionFrom);
      const derived = body.resultSchema === null ? null : schemaOutputs(body.resultSchema);
      return (
        <>
          {node.shared ? (
            <SharedStep
              node={node}
              personStarted={personStarted}
              definition={props.definition}
              onChange={props.onChange}
              {...(props.onSharedNodeSaved === undefined
                ? {}
                : { onSharedNodeSaved: props.onSharedNodeSaved })}
            />
          ) : (
            <>
              <PurposeField
                value={body.purpose ?? null}
                onChange={(purpose) => {
                  setBody({ ...body, purpose });
                }}
              />
              <AgentFields
                value={{
                  provider: body.provider ?? null,
                  model: body.model,
                  effort: body.effort,
                  approvalLevel: body.approvalLevel,
                }}
                personStarted={personStarted}
                showApproval={body.executionPolicy.kind === "ordinary"}
                onChange={(choice) => {
                  const next = {
                    ...body,
                    provider: choice.provider,
                    model: choice.model,
                    effort: choice.effort,
                  };
                  if (choice.approvalLevel === undefined) delete next.approvalLevel;
                  else next.approvalLevel = choice.approvalLevel;
                  setBody(next);
                }}
              />
              {body.taskDefinitionId === null && (
                <InstructionsField
                  value={body.instructions}
                  onChange={(instructions) => {
                    setBody({ ...body, instructions });
                  }}
                />
              )}
            </>
          )}
          <Variables definition={props.definition} nodeId={node.id} />
          <Field
            label="Session"
            help={
              attached
                ? "Starts a fresh session if that step has no compatible session yet."
                : personStarted
                  ? "Reuse skips incompatible, ended, and terminal sessions."
                  : "Continues the chosen session when its permissions match, or starts fresh."
            }
          >
            <Select
              label="Session"
              fill
              value={sessionValue}
              options={[
                ...(personStarted
                  ? [{ value: "settings", label: "Use Task sessions setting" }]
                  : []),
                { value: "fresh", label: "Start a fresh session" },
                ...(!attached
                  ? [
                      {
                        value: "continue",
                        label: personStarted
                          ? "Reuse a compatible session"
                          : "Continue the latest session",
                      },
                    ]
                  : []),
                ...sessionSteps.map((candidate) => ({
                  value: `step:${candidate.id}`,
                  label:
                    candidate.id === node.id
                      ? "Same session across rounds"
                      : `Same session as ${candidate.label}`,
                })),
                ...(missingSessionStep && body.sessionFrom != null
                  ? [{ value: `step:${body.sessionFrom}`, label: "Removed step (unavailable)" }]
                  : []),
              ]}
              onChange={(value) => {
                if (value.startsWith("step:")) {
                  setBody({
                    ...body,
                    continueSession: false,
                    sessionFrom: value.slice("step:".length),
                  });
                } else {
                  setBody({
                    ...body,
                    continueSession: value === "settings" ? null : value === "continue",
                    sessionFrom: null,
                  });
                }
              }}
            />
          </Field>
          <Disclosure title="Advanced">
            <div className="flex flex-col gap-4">
              {!node.shared && body.taskDefinitionId === null && (
                <ExecutionPolicyPicker
                  value={body.executionPolicy}
                  onChange={(executionPolicy) => {
                    const next = { ...body, executionPolicy };
                    if (executionPolicy.kind === "observation") delete next.approvalLevel;
                    setBody(next);
                  }}
                />
              )}
              {!node.shared && (
                <>
                  <Checkbox
                    label="Structured result"
                    description="The agent answers with JSON matching a schema. Its top-level keys become variables."
                    checked={body.resultSchema !== null}
                    onChange={(checked) => {
                      setBody({
                        ...body,
                        resultSchema: checked
                          ? JSON.stringify(
                              {
                                type: "object",
                                properties: { ok: { type: "boolean" } },
                                required: ["ok"],
                                additionalProperties: false,
                              },
                              null,
                              2,
                            )
                          : null,
                        outputs: checked ? ["ok"] : [],
                      });
                    }}
                  />
                  {body.resultSchema !== null && (
                    <Field
                      label="Result schema"
                      {...(derived === null ? { error: "Not an object schema." } : {})}
                    >
                      <TextArea
                        label="Result schema"
                        mono
                        rows={8}
                        value={body.resultSchema}
                        onChange={(resultSchema) => {
                          const outputs = schemaOutputs(resultSchema);
                          setBody({ ...body, resultSchema, outputs: outputs ?? body.outputs });
                        }}
                      />
                    </Field>
                  )}
                  <Field
                    label="Provides"
                    help={
                      body.resultSchema === null
                        ? "Variables later steps can use, if this step sets any."
                        : "From the schema's top-level keys."
                    }
                  >
                    <VariableInput
                      disabled={body.resultSchema !== null && derived !== null}
                      value={body.outputs}
                      onChange={(outputs) => {
                        setBody({ ...body, outputs });
                      }}
                    />
                  </Field>
                </>
              )}
              <Field
                label="Iteration limit"
                help="Maximum runs of this step, including the first; blank is unlimited."
              >
                <TextInput
                  label="Iteration limit"
                  type="number"
                  min={1}
                  step={1}
                  value={node.maxIterations?.toString() ?? ""}
                  onChange={(value) => {
                    const limit = Number(value);
                    if (value === "" || (Number.isInteger(limit) && limit > 0)) {
                      props.onChange(
                        updateNode(props.definition, node.id, (current) => ({
                          ...current,
                          maxIterations: value === "" ? null : limit,
                        })),
                      );
                    }
                  }}
                  fill
                />
              </Field>
            </div>
          </Disclosure>
        </>
      );
    }
    case "direct_action":
      return (
        <Field label="Action" help="A closed set of things MergeTray does itself.">
          <Select
            label="Action"
            fill
            value={body.action}
            options={Object.entries(DIRECT_ACTION_LABEL).map(([value, label]) => ({
              value,
              label,
            }))}
            onChange={(action) => {
              if (isDirectAction(action)) setBody({ kind: "direct_action", action });
            }}
          />
        </Field>
      );
    case "wait":
      return (
        <WaitFields
          until={body.until}
          triggers={props.triggers}
          onChange={(until) => {
            setBody({ kind: "wait", until });
          }}
        />
      );
    case "branch":
      return (
        <>
          <Variables definition={props.definition} nodeId={node.id} />
          <div className="flex flex-col gap-3">
            {body.conditions.map((condition, index) => (
              <ConditionFields
                key={condition.id}
                condition={condition}
                variables={variablesBefore(props.definition, node.id)}
                onChange={(next) => {
                  setBody({
                    ...body,
                    conditions: body.conditions.map((c, i) => (i === index ? next : c)),
                  });
                }}
                onRemove={() => {
                  setBody({ ...body, conditions: body.conditions.filter((_, i) => i !== index) });
                }}
              />
            ))}
          </div>
          <Button
            variant="outline"
            size="compact"
            onClick={() => {
              setBody({
                ...body,
                conditions: [
                  ...body.conditions,
                  newCondition(`Path ${body.conditions.length + 1}`),
                ],
              });
            }}
          >
            Add condition
          </Button>
          <p className="text-[var(--text-muted)]">
            Conditions are checked in order. “Otherwise” is where runs go when none match.
          </p>
        </>
      );
    case "human_review":
      return (
        <>
          <Field label="Question">
            <TextArea
              label="Question"
              rows={3}
              value={body.question}
              onChange={(question) => {
                setBody({ ...body, question });
              }}
            />
          </Field>
          <Field label="Choices" help="Each answer becomes a path out of this step.">
            {body.choices.map((choice, index) => (
              <div key={choice.id} className="flex gap-2">
                <TextInput
                  label={`Choice ${String(index + 1)}`}
                  value={choice.label}
                  onChange={(label) => {
                    setBody({
                      ...body,
                      choices: body.choices.map((current) =>
                        current.id === choice.id ? { ...current, label } : current,
                      ),
                    });
                  }}
                />
                <Button
                  variant="ghost"
                  size="large"
                  title="Remove choice"
                  onClick={() => {
                    setBody({
                      ...body,
                      choices: body.choices.filter((current) => current.id !== choice.id),
                    });
                  }}
                >
                  ×
                </Button>
              </div>
            ))}
            <Button
              size="compact"
              onClick={() => {
                setBody({ ...body, choices: [...body.choices, newChoice("")] });
              }}
            >
              Add choice
            </Button>
          </Field>
          <Field label="Save the answer as" optional>
            <TextInput
              label="Answer variable"
              mono
              fill
              value={body.answerVariable ?? ""}
              onChange={(value) => {
                setBody({ ...body, answerVariable: value.trim() === "" ? null : value.trim() });
              }}
            />
          </Field>
        </>
      );
    case "your_turn":
      return (
        <Field label="What you do">
          <Select
            label="What you do"
            fill
            value={body.task}
            options={Object.entries(PERSON_TASK_LABEL).map(([value, label]) => ({ value, label }))}
            onChange={(task) => {
              if (isPersonTask(task))
                props.onChange(setPersonTask(props.definition, node.id, task));
            }}
          />
        </Field>
      );
    case "check":
      return (
        <>
          <p className="detail-empty">
            If several are true, it follows the most urgent. If none are, it follows Otherwise.
          </p>
          <ul className="node-uses">
            {body.checks.map((check) => (
              <li key={check.id}>
                <span>{FACT_LABEL[check.fact]}</span>
                <Button
                  variant="link"
                  size="compact"
                  title={`Remove ${FACT_LABEL[check.fact]}`}
                  onClick={() => {
                    setBody({ ...body, checks: removeFact(body.checks, check.id) });
                  }}
                >
                  Remove
                </Button>
              </li>
            ))}
          </ul>
          {unusedFacts(body.checks).length > 0 && (
            <Select
              size="large"
              label="Add a condition"
              fill
              value=""
              options={[
                { value: "", label: "Add a condition" },
                ...unusedFacts(body.checks).map((fact) => ({
                  value: fact,
                  label: FACT_LABEL[fact],
                })),
              ]}
              onChange={(fact) => {
                if (isFact(fact)) setBody({ ...body, checks: addFact(body.checks, fact) });
              }}
            />
          )}
        </>
      );
    case "planning":
      return null;
    case "end": {
      const handoff = body.handoff ?? null;
      const handoffValue =
        handoff === null
          ? ""
          : handoff.kind === "repository_default"
            ? "repository_default"
            : handoff.workflowId;
      const enabledStreamWorkflows = (props.attachedWorkflows ?? []).filter(
        (workflow) =>
          workflow.approvedRevision !== null &&
          props.definition.repositoryIds.every((repoId) => workflow.availableFor.includes(repoId)),
      );
      const selectedWorkflow =
        handoff?.kind === "workflow"
          ? enabledStreamWorkflows.find((workflow) => workflow.definition.id === handoff.workflowId)
          : undefined;
      const missingWorkflowId =
        handoff?.kind === "workflow" && selectedWorkflow === undefined ? handoff.workflowId : null;
      const handoffSteps = selectedWorkflow?.handoffSteps ?? [];
      const handoffNodeId = handoff?.kind === "workflow" ? (handoff.nodeId ?? "") : "";
      const missingNodeId =
        handoff?.kind === "workflow" &&
        handoffNodeId !== "" &&
        !handoffSteps.some((step) => step.id === handoffNodeId)
          ? handoffNodeId
          : null;
      return (
        <>
          <Field label="Outcome">
            <Select
              label="Outcome"
              fill
              value={body.outcome}
              options={Object.entries(END_OUTCOME_LABEL).map(([value, label]) => ({
                value,
                label,
              }))}
              onChange={(outcome) => {
                if (isOutcome(outcome)) setBody({ ...body, outcome });
              }}
            />
          </Field>
          {props.definition.attached == null && (
            <Field
              label="Hand off to stream workflow"
              help="Attach a stream workflow when this routine ends so work continues there."
            >
              <Select
                label="Hand off to stream workflow"
                fill
                value={handoffValue}
                options={[
                  { value: "", label: "None (just end)" },
                  { value: "repository_default", label: "Repository’s default workflow" },
                  ...(missingWorkflowId !== null
                    ? [{ value: missingWorkflowId, label: "Unavailable workflow" }]
                    : []),
                  ...enabledStreamWorkflows.map((workflow) => ({
                    value: workflow.definition.id,
                    label: workflow.definition.name,
                  })),
                ]}
                onChange={(value) => {
                  if (value === "") {
                    setBody({ ...body, handoff: null });
                  } else if (value === "repository_default") {
                    setBody({
                      ...body,
                      handoff: { kind: "repository_default" },
                      resolveStream: false,
                    });
                  } else {
                    setBody({
                      ...body,
                      handoff: { kind: "workflow", workflowId: value },
                      resolveStream: false,
                    });
                  }
                }}
              />
            </Field>
          )}
          {props.definition.attached == null && handoff?.kind === "workflow" && (
            <Field
              label="Start at step"
              help="Leave automatic to start from the stream’s stage, or jump straight to a step."
            >
              <Select
                label="Start at step"
                fill
                value={handoffNodeId}
                options={[
                  { value: "", label: "Automatic (stream stage)" },
                  ...(missingNodeId !== null
                    ? [{ value: missingNodeId, label: "Unavailable step" }]
                    : []),
                  ...handoffSteps.map((step) => ({
                    value: step.id,
                    label: step.label,
                  })),
                ]}
                onChange={(value) => {
                  setBody({
                    ...body,
                    handoff:
                      value === ""
                        ? { kind: "workflow", workflowId: handoff.workflowId }
                        : { kind: "workflow", workflowId: handoff.workflowId, nodeId: value },
                  });
                }}
              />
            </Field>
          )}
          <Checkbox
            label="Mark the stream done"
            description={
              handoff !== null
                ? "Disabled while handing off to a stream workflow."
                : "Uses the ordinary completion guards; a working session or open sub-stream blocks it."
            }
            disabled={handoff !== null}
            checked={body.resolveStream}
            onChange={(resolveStream) => {
              setBody({ ...body, resolveStream });
            }}
          />
        </>
      );
    }
  }
}

function TriggerFields({
  routine,
  source,
  bindings,
  triggers,
  onChange,
}: {
  routine: boolean;
  source: TriggerSource;
  bindings: string[];
  triggers: TriggerSummary[];
  onChange: (source: TriggerSource, bindings: string[]) => void;
}) {
  return (
    <>
      <Field label={routine ? "What starts this routine?" : "Starts when"}>
        <Select
          label={routine ? "What starts this routine?" : "Trigger kind"}
          fill
          value={source.kind}
          options={[
            { value: "schedule", label: "On a schedule" },
            { value: "pull_request_merged", label: "A pull request is merged" },
            { value: "merge_queue_rejected", label: "The merge queue rejects a pull request" },
            { value: "pr_condition", label: "A pull request condition holds" },
            { value: "webhook", label: "A webhook trigger fires" },
            { value: "manual", label: "A person starts it" },
            { value: "person_started", label: "A person starts it when a rule holds" },
          ].filter(({ value }) => !routine || value !== "person_started")}
          onChange={(kind) => {
            switch (kind) {
              case "schedule":
                onChange(
                  { kind, schedule: { kind: "interval", minutes: 60 }, timeZone: localTimeZone() },
                  [],
                );
                break;
              case "pull_request_merged":
                onChange({ kind }, ["pull_request_url", "merge_sha"]);
                break;
              case "merge_queue_rejected":
                onChange({ kind }, [
                  "pull_request_number",
                  "pull_request_url",
                  "head_sha",
                  "merge_queue_reason",
                ]);
                break;
              case "pr_condition":
                onChange({ kind, rule: "pr_conflicts" }, ["pull_request_url"]);
                break;
              case "webhook":
                onChange({ kind, triggerId: null }, []);
                break;
              case "person_started":
                onChange({ kind, rule: "pr_conflicts" }, []);
                break;
              case "manual":
                onChange({ kind }, []);
                break;
              default:
                break;
            }
          }}
        />
      </Field>
      {source.kind === "schedule" && (
        <ScheduleFields
          schedule={source.schedule}
          timeZone={source.timeZone}
          onChange={(schedule, timeZone) => {
            onChange({ kind: "schedule", schedule, timeZone }, bindings);
          }}
        />
      )}
      {source.kind === "pr_condition" && (
        <Field label="Condition">
          <Select
            label="Condition"
            fill
            value={source.rule}
            options={PR_RULES}
            onChange={(rule) => {
              if (isRuleId(rule)) onChange({ kind: "pr_condition", rule }, bindings);
            }}
          />
        </Field>
      )}
      {source.kind === "person_started" && (
        <Field
          label="Readiness rule"
          help="An enabled workflow appears as a button in matching streams."
        >
          <Select
            label="Readiness rule"
            fill
            value={source.rule}
            options={Object.entries(PERSON_STARTED_RULE_LABELS).map(([value, label]) => ({
              value,
              label,
            }))}
            onChange={(value) => {
              const rule = Object.keys(PERSON_STARTED_RULE_LABELS).find(
                (rule): rule is RuleId => rule === value,
              );
              if (rule !== undefined) onChange({ kind: "person_started", rule }, []);
            }}
          />
        </Field>
      )}
      {source.kind === "webhook" && (
        <Field label="Trigger" help="From the Triggers library. Its bindings become variables.">
          <Select
            label="Webhook trigger"
            fill
            value={source.triggerId ?? ""}
            options={[
              { value: "", label: "Choose a trigger" },
              ...triggers.map((summary) => ({
                value: summary.trigger.id,
                label: summary.trigger.definition.name,
              })),
            ]}
            onChange={(triggerId) => {
              const chosen = triggers.find((summary) => summary.trigger.id === triggerId);
              onChange(
                { kind: "webhook", triggerId: triggerId === "" ? null : triggerId },
                chosen ? chosen.variables.map((variable) => variable.name) : [],
              );
            }}
          />
        </Field>
      )}
      <Field label="Provides" help="Variables every later step can use.">
        <VariableInput
          value={bindings}
          onChange={(bindings) => {
            onChange(source, bindings);
          }}
        />
      </Field>
    </>
  );
}

function ScheduleFields({
  schedule,
  timeZone,
  onChange,
}: {
  schedule: Schedule;
  timeZone: string;
  onChange: (schedule: Schedule, timeZone: string) => void;
}) {
  const zoneListId = useId();
  const zones = useMemo(() => knownTimeZones(), []);
  return (
    <>
      <Field label="Repeat">
        <Select
          label="Repeat"
          fill
          value={schedule.kind}
          options={[
            { value: "interval", label: "Every so many minutes" },
            { value: "weekly", label: "On chosen days" },
            { value: "once", label: "Once" },
          ]}
          onChange={(kind) => {
            switch (kind) {
              case "interval":
                onChange({ kind, minutes: 60 }, timeZone);
                break;
              case "weekly":
                onChange(
                  {
                    kind,
                    days: ["monday", "tuesday", "wednesday", "thursday", "friday"],
                    time: "09:00",
                  },
                  timeZone,
                );
                break;
              case "once":
                onChange({ kind, date: todayLocal(), time: "09:00" }, timeZone);
                break;
              default:
                break;
            }
          }}
        />
      </Field>
      {schedule.kind === "interval" && (
        <Field label="Minutes">
          <TextInput
            label="Minutes"
            type="number"
            min={1}
            fill
            value={String(schedule.minutes)}
            onChange={(text) => {
              const minutes = Number.parseInt(text, 10);
              if (Number.isFinite(minutes) && minutes > 0)
                onChange({ ...schedule, minutes }, timeZone);
            }}
          />
        </Field>
      )}
      {schedule.kind === "weekly" && (
        <>
          <div className="flex flex-col gap-1">
            <span className="font-medium">Days</span>
            <div className="flex gap-1">
              {WEEKDAYS.map(({ day, short }) => {
                const on = schedule.days.includes(day);
                return (
                  <button
                    key={day}
                    type="button"
                    aria-pressed={on}
                    className={`workflow-day ${on ? "workflow-day-on" : ""}`}
                    onClick={() => {
                      const days: Weekday[] = on
                        ? schedule.days.filter((d) => d !== day)
                        : [...schedule.days, day];
                      onChange({ ...schedule, days }, timeZone);
                    }}
                  >
                    {short}
                  </button>
                );
              })}
            </div>
          </div>
          <Field label="Time">
            <TextInput
              label="Time"
              type="time"
              fill
              value={schedule.time}
              onChange={(time) => {
                onChange({ ...schedule, time }, timeZone);
              }}
            />
          </Field>
        </>
      )}
      {schedule.kind === "once" && (
        <>
          <Field label="Date">
            <TextInput
              label="Date"
              type="date"
              fill
              value={schedule.date}
              onChange={(date) => {
                onChange({ ...schedule, date }, timeZone);
              }}
            />
          </Field>
          <Field label="Time">
            <TextInput
              label="Time"
              type="time"
              fill
              value={schedule.time}
              onChange={(time) => {
                onChange({ ...schedule, time }, timeZone);
              }}
            />
          </Field>
        </>
      )}
      <Field label="Time zone">
        <TextInput
          label="Time zone"
          list={zoneListId}
          fill
          mono
          value={timeZone}
          onChange={(zone) => {
            onChange(schedule, zone);
          }}
        />
        <datalist id={zoneListId}>
          {zones.map((zone) => (
            <option key={zone} value={zone} />
          ))}
        </datalist>
      </Field>
    </>
  );
}

function WaitFields({
  until,
  triggers,
  onChange,
}: {
  until: WaitUntil;
  triggers: TriggerSummary[];
  onChange: (until: WaitUntil) => void;
}) {
  return (
    <>
      <Field label="Wait for">
        <Select
          label="Wait for"
          fill
          value={until.kind}
          options={[
            { value: "duration", label: "An amount of time" },
            { value: "pr_condition", label: "A pull request condition" },
            { value: "webhook", label: "A webhook trigger" },
          ]}
          onChange={(kind) => {
            switch (kind) {
              case "duration":
                onChange({ kind, minutes: 30 });
                break;
              case "pr_condition":
                onChange({ kind, rule: "pr_changes_requested" });
                break;
              case "webhook":
                onChange({ kind, triggerId: null });
                break;
              default:
                break;
            }
          }}
        />
      </Field>
      {until.kind === "duration" && (
        <Field label="Minutes">
          <TextInput
            label="Minutes"
            type="number"
            min={1}
            fill
            value={String(until.minutes)}
            onChange={(text) => {
              const minutes = Number.parseInt(text, 10);
              if (Number.isFinite(minutes)) onChange({ kind: "duration", minutes });
            }}
          />
        </Field>
      )}
      {until.kind === "pr_condition" && (
        <Field label="Condition" help="Checked against the run's stream and its pull request.">
          <Select
            label="Condition"
            fill
            value={until.rule}
            options={PR_RULES}
            onChange={(rule) => {
              if (isRuleId(rule)) onChange({ kind: "pr_condition", rule });
            }}
          />
        </Field>
      )}
      {until.kind === "webhook" && (
        <Field label="Trigger">
          <Select
            label="Webhook trigger"
            fill
            value={until.triggerId ?? ""}
            options={[
              { value: "", label: "Choose a trigger" },
              ...triggers.map((summary) => ({
                value: summary.trigger.id,
                label: summary.trigger.definition.name,
              })),
            ]}
            onChange={(triggerId) => {
              onChange({ kind: "webhook", triggerId: triggerId === "" ? null : triggerId });
            }}
          />
        </Field>
      )}
    </>
  );
}

function ConditionFields({
  condition,
  variables,
  onChange,
  onRemove,
}: {
  condition: BranchCondition;
  variables: string[];
  onChange: (condition: BranchCondition) => void;
  onRemove: () => void;
}) {
  const needsValue = condition.operator !== "is_set" && condition.operator !== "is_not_set";
  return (
    <div className="workflow-condition">
      <div className="flex items-center justify-between gap-2">
        <TextInput
          label="Path label"
          size="large"
          fill
          value={condition.label}
          onChange={(label) => {
            onChange({ ...condition, label });
          }}
        />
        <Button variant="ghost" size="large" onClick={onRemove} title="Remove condition">
          ×
        </Button>
      </div>
      <div className="flex gap-2">
        {variables.length > 0 ? (
          <Select
            size="large"
            label="Variable"
            fill
            value={condition.variable}
            options={[
              { value: "", label: "Variable" },
              ...variables.map((variable) => ({ value: variable, label: variable })),
            ]}
            onChange={(variable) => {
              onChange({ ...condition, variable });
            }}
          />
        ) : (
          <TextInput
            label="Variable"
            mono
            fill
            placeholder="variable"
            value={condition.variable}
            onChange={(variable) => {
              onChange({ ...condition, variable });
            }}
          />
        )}
        <Select
          size="large"
          label="Operator"
          value={condition.operator}
          options={Object.entries(OPERATOR_LABEL).map(([value, label]) => ({ value, label }))}
          onChange={(operator) => {
            if (isOperator(operator)) onChange({ ...condition, operator });
          }}
        />
      </div>
      {needsValue && (
        <TextInput
          label="Value"
          mono
          fill
          placeholder="value"
          value={condition.value}
          onChange={(value) => {
            onChange({ ...condition, value });
          }}
        />
      )}
    </div>
  );
}
