import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import type { WorkflowStage } from "../../bindings/WorkflowStage";
import { rememberedAgent } from "../../lib/agentPreference";
import { outputPorts, setNodeStage } from "../../lib/workflow/model";
import {
  loopLimit,
  placeOf,
  setLoopLimit,
  setPlace,
  WORKFLOW_STAGE_LABELS,
} from "../../lib/workflow/placement";
import { Checkbox } from "../Checkbox";
import { Eyebrow } from "../Eyebrow";
import { Field } from "../Field";
import { Select } from "../Select";
import { TextInput } from "../TextInput";

function isStage(value: string): value is WorkflowStage {
  return Object.keys(WORKFLOW_STAGE_LABELS).includes(value);
}

function positive(value: string): number | null {
  const number = Number(value);
  return Number.isInteger(number) && number > 0 ? number : null;
}

interface Props {
  definition: WorkflowDefinition;
  onChange: (definition: WorkflowDefinition) => void;
}

/** Where a step sits in an attached workflow, and who starts it. */
export function PlaceFields({ node, definition, onChange }: Props & { node: WorkflowNode }) {
  const place = placeOf(definition, node.id);
  // Planning is always first, and always waits.
  if (place === null || node.body.kind === "planning") return null;
  const change = (next: Partial<typeof place>) => {
    onChange(setPlace(definition, node.id, next));
  };
  const agent = node.body.kind === "agent_task";
  // A step without its own agent uses the default agent.
  const antigravity =
    node.body.kind === "agent_task" && (node.body.provider ?? rememberedAgent()) === "antigravity";
  return (
    <>
      <Field label="Stage">
        <Select
          label="Stage"
          fill
          value={place.stage}
          options={Object.entries(WORKFLOW_STAGE_LABELS)
            .filter(([value]) => value !== "planning" && value !== "review")
            .map(([value, label]) => ({ value, label }))}
          onChange={(stage) => {
            if (isStage(stage)) onChange(setNodeStage(definition, node.id, stage));
          }}
        />
      </Field>
      <Checkbox
        label="Starts this stage"
        description="A stream that reaches this stage continues here."
        checked={place.startsStage}
        onChange={(startsStage) => {
          change({ startsStage });
        }}
      />
      {(agent || node.body.kind === "direct_action") && (
        <Field
          label="When it runs"
          {...(agent && place.automatic
            ? {
                help: antigravity
                  ? "Antigravity runs in Auto mode and needs Trust repository. MergeTray can’t limit its commands to the worktree."
                  : "Runs on its own in the worktree and declines prompts for more access. MergeTray tools are limited to reviews and context.",
              }
            : {})}
        >
          <Select
            label="When it runs"
            fill
            value={place.automatic ? "automatic" : "click"}
            options={[
              { value: "click", label: agent ? "Agent on click" : "When you start it" },
              { value: "automatic", label: "Automatically" },
            ]}
            onChange={(value) => {
              change({ automatic: value === "automatic" });
            }}
          />
        </Field>
      )}
      {agent && place.automatic && (
        <Field label="Time limit in minutes" help="It stops and asks you. Blank is 120.">
          <TextInput
            label="Time limit in minutes"
            type="number"
            min={1}
            step={1}
            value={place.timeLimitMinutes?.toString() ?? ""}
            onChange={(value) => {
              const timeLimitMinutes = positive(value);
              if (value === "" || timeLimitMinutes !== null) change({ timeLimitMinutes });
            }}
            fill
          />
        </Field>
      )}
    </>
  );
}

/** A connection's limit, if it loops back. Limits belong to a check's connections. */
export function EdgeFields({ edgeId, definition, onChange }: Props & { edgeId: string }) {
  const edge = definition.edges.find((candidate) => candidate.id === edgeId);
  const from = definition.nodes.find((node) => node.id === edge?.from);
  const to = definition.nodes.find((node) => node.id === edge?.to);
  if (edge === undefined || from === undefined || to === undefined) return null;
  const limit = loopLimit(definition, edgeId);
  const port = outputPorts(from.body).find((candidate) => candidate.id === edge.port);
  return (
    <div className="workflow-inspector">
      <Eyebrow>Connection</Eyebrow>
      <p className="font-medium">{port?.label ?? edge.port}</p>
      <p className="detail-empty">
        {from.label} → {to.label}
      </p>
      {from.body.kind === "check" && (
        <>
          <Checkbox
            label="Limit how often this repeats"
            description="Every automatic loop needs a limit."
            checked={limit !== null}
            onChange={(checked) => {
              onChange(
                setLoopLimit(
                  definition,
                  edgeId,
                  checked ? { maxRounds: 3, stopWithoutProgress: true } : null,
                ),
              );
            }}
          />
          {limit !== null && (
            <>
              <Field label="Rounds">
                <TextInput
                  label="Rounds"
                  type="number"
                  min={1}
                  step={1}
                  value={limit.maxRounds.toString()}
                  onChange={(value) => {
                    const maxRounds = positive(value);
                    if (maxRounds !== null)
                      onChange(setLoopLimit(definition, edgeId, { ...limit, maxRounds }));
                  }}
                  fill
                />
              </Field>
              <Checkbox
                label="Stop when there’s no progress"
                description="When a round fixes nothing, or a fixed finding comes back."
                checked={limit.stopWithoutProgress}
                onChange={(stopWithoutProgress) => {
                  onChange(setLoopLimit(definition, edgeId, { ...limit, stopWithoutProgress }));
                }}
              />
              <Field
                label="When it stops"
                help="It always asks you about a blocking finding an agent won’t fix."
              >
                <Select
                  label="When it stops"
                  fill
                  value={limit.onStop ?? ""}
                  options={[
                    { value: "", label: "Ask me" },
                    ...definition.nodes
                      .filter(
                        (node) =>
                          node.id !== edge.from &&
                          node.id !== edge.to &&
                          node.body.kind !== "planning",
                      )
                      .map((node) => ({ value: node.id, label: `Go to ${node.label}` })),
                  ]}
                  onChange={(value) => {
                    onChange(
                      setLoopLimit(definition, edgeId, {
                        ...limit,
                        onStop: value === "" ? null : value,
                      }),
                    );
                  }}
                />
              </Field>
            </>
          )}
        </>
      )}
    </div>
  );
}
