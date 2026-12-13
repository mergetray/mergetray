import { AGENT_OPTIONS } from "../../lib/sessionProviders";
import type { AgentTaskKind } from "../../bindings/AgentTaskKind";
import type { ApprovalLevel } from "../../bindings/ApprovalLevel";
import type { NodeSetting } from "../../bindings/NodeSetting";
import type { SessionProvider } from "../../bindings/SessionProvider";
import { TASK_PURPOSES } from "../../lib/workflow/purposes";
import { SETTING_LABEL } from "../../lib/workflow/shared";
import { ApprovalPicker } from "../ApprovalPicker";
import { Button } from "../Button";
import { Field } from "../Field";
import { ModelPicker } from "../ModelPicker";
import { Select } from "../Select";
import { TextArea } from "../TextArea";

interface AgentChoice {
  provider: SessionProvider | null;
  model: string | null;
  effort: string | null;
  approvalLevel?: ApprovalLevel | undefined;
}

export function PurposeField({
  value,
  onChange,
}: {
  value: AgentTaskKind | null;
  onChange: (purpose: AgentTaskKind | null) => void;
}) {
  return (
    <Field
      label="Task purpose"
      help="Links the session to a stream action, such as reviewing a pull request. Choose Custom task for other work."
    >
      <Select
        size="large"
        label="Task purpose"
        value={value ?? ""}
        options={[
          { value: "", label: "Custom task" },
          ...Object.entries(TASK_PURPOSES).map(([kind, label]) => ({ value: kind, label })),
        ]}
        onChange={(chosen) => {
          const purpose = Object.keys(TASK_PURPOSES).find(
            (kind): kind is AgentTaskKind => kind === chosen,
          );
          onChange(purpose ?? null);
        }}
      />
    </Field>
  );
}

/**
 * Agent, model and effort. `overrides` marks the ones that don't follow a
 * shared node, each with a way back to it.
 */
export function AgentFields({
  value,
  personStarted,
  showApproval = true,
  overrides = [],
  onChange,
  onReset,
}: {
  value: AgentChoice;
  personStarted: boolean;
  showApproval?: boolean;
  overrides?: readonly NodeSetting[];
  onChange: (value: AgentChoice, changed: NodeSetting[]) => void;
  onReset?: (setting: NodeSetting) => void;
}) {
  return (
    <>
      <Field label="Agent" help="New sessions use this agent; a continuation keeps its agent.">
        <Select
          size="large"
          label="Agent"
          value={value.provider ?? ""}
          options={[
            { value: "", label: personStarted ? "Person's chosen agent" : "Default agent" },
            ...AGENT_OPTIONS,
          ]}
          onChange={(chosen) => {
            const provider = AGENT_OPTIONS.find((agent) => agent.value === chosen)?.value ?? null;
            // Another agent has its own models and approval levels.
            onChange({ provider, model: null, effort: null, approvalLevel: undefined }, ["agent"]);
          }}
        />
      </Field>
      {value.provider !== null && (
        <ModelPicker
          size="large"
          provider={value.provider}
          value={{ model: value.model, effort: value.effort }}
          allowDefault
          onChange={(choice) => {
            const changed: NodeSetting[] = [];
            if (choice.model !== value.model) changed.push("model");
            if (choice.effort !== value.effort) changed.push("effort");
            onChange({ ...value, ...choice }, changed);
          }}
        />
      )}
      {value.provider !== null && showApproval && (
        <Field label="Approval">
          <ApprovalPicker
            size="large"
            provider={value.provider}
            value={value.approvalLevel}
            allowDefault
            fill
            selectionPrefix=""
            onChange={(approvalLevel) => {
              onChange({ ...value, approvalLevel }, ["approval"]);
            }}
          />
        </Field>
      )}
      {overrides.length > 0 && onReset && (
        <ul className="node-overrides">
          {overrides.map((setting) => (
            <li key={setting}>
              <span>{SETTING_LABEL[setting]} · overridden</span>
              <Button
                variant="link"
                size="compact"
                title={`Use the shared ${SETTING_LABEL[setting].toLowerCase()}`}
                onClick={() => {
                  onReset(setting);
                }}
              >
                Reset
              </Button>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

export function InstructionsField({
  value,
  onChange,
}: {
  value: string;
  onChange: (instructions: string) => void;
}) {
  return (
    <Field label="Instructions" help="Reference variables as {{name}}.">
      <TextArea label="Instructions" value={value} rows={8} onChange={onChange} />
    </Field>
  );
}
