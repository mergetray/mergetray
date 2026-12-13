import { useState } from "react";

import { apiErrorOf } from "../../api";
import { useDispatch } from "../../api/queries";
import type { SharedNode } from "../../bindings/SharedNode";
import type { SharedNodeSettings } from "../../bindings/SharedNodeSettings";
import type { SharedNodeView } from "../../bindings/SharedNodeView";
import type { Workflow } from "../../bindings/Workflow";
import { nodeUse, SETTING_LABEL } from "../../lib/workflow/shared";
import { Button } from "../Button";
import { Disclosure } from "../Disclosure";
import { ErrorNotice } from "../ErrorNotice";
import { ExecutionPolicyPicker } from "../ExecutionPolicyPicker";
import { Field } from "../Field";
import { Modal } from "../Modal";
import { StreamSection } from "../StreamSection";
import { TextInput } from "../TextInput";
import { AgentFields, InstructionsField, PurposeField } from "./AgentFields";

const NEW: SharedNodeSettings = {
  name: "",
  purpose: null,
  provider: null,
  model: null,
  effort: null,
  instructions: "",
  prompt: null,
  taskDefinitionId: null,
  executionPolicy: { kind: "ordinary" },
  resultSchema: null,
  outputs: [],
};

/** A shared node's own settings. Saving changes it everywhere it's used. */
export function SharedNodeDialog({
  view,
  onClose,
  onSaved,
}: {
  /** `null` for a new node. */
  view: SharedNodeView | null;
  onClose: () => void;
  onSaved?: (node: SharedNode, updatedWorkflows: readonly Workflow[]) => void;
}) {
  const dispatch = useDispatch();
  const [settings, setSettings] = useState(view?.node.settings ?? NEW);
  const usedBy = view?.usedBy ?? [];
  const change = (part: Partial<SharedNodeSettings>) => {
    setSettings({ ...settings, ...part });
  };
  const ready =
    settings.name.trim() !== "" &&
    (settings.instructions.trim() !== "" || settings.taskDefinitionId !== null);
  return (
    <Modal
      open
      title={view === null ? "New node" : view.node.settings.name}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            size="large"
            disabled={!ready || dispatch.isPending}
            loading={dispatch.isPending}
            onClick={() => {
              dispatch.mutate(
                {
                  type: "save_shared_node",
                  nodeId: view?.node.id ?? null,
                  expectedRevision: view?.node.revision ?? null,
                  settings,
                },
                {
                  onSuccess: (outcome) => {
                    if (outcome.type === "shared_node_saved")
                      onSaved?.(outcome.node, outcome.updatedWorkflows);
                    onClose();
                  },
                },
              );
            }}
          >
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        <Field label="Name" required>
          <TextInput
            label="Name"
            value={settings.name}
            onChange={(name) => {
              change({ name });
            }}
            fill
          />
        </Field>
        <PurposeField
          value={settings.purpose}
          onChange={(purpose) => {
            change({ purpose });
          }}
        />
        <AgentFields
          value={{
            provider: settings.provider,
            model: settings.model,
            effort: settings.effort,
            approvalLevel: settings.approvalLevel,
          }}
          personStarted={false}
          showApproval={settings.executionPolicy.kind === "ordinary"}
          onChange={(choice) => {
            const next: SharedNodeSettings = {
              ...settings,
              provider: choice.provider,
              model: choice.model,
              effort: choice.effort,
            };
            if (choice.approvalLevel === undefined) delete next.approvalLevel;
            else next.approvalLevel = choice.approvalLevel;
            setSettings(next);
          }}
        />
        {settings.taskDefinitionId === null && (
          <InstructionsField
            value={settings.instructions}
            onChange={(instructions) => {
              change({ instructions });
            }}
          />
        )}
        {settings.prompt !== null && settings.prompt.parameters.length > 0 && (
          <Field label="Variables it needs">
            <div className="flex flex-wrap gap-1">
              {settings.prompt.parameters.map((name) => (
                <code key={name} className="workflow-variable">{`{{${name}}}`}</code>
              ))}
            </div>
          </Field>
        )}
        <Disclosure title="Advanced">
          <ExecutionPolicyPicker
            value={settings.executionPolicy}
            onChange={(executionPolicy) => {
              const next: SharedNodeSettings = { ...settings, executionPolicy };
              if (executionPolicy.kind === "observation") delete next.approvalLevel;
              setSettings(next);
            }}
          />
        </Disclosure>
        {view !== null && (
          <StreamSection title={nodeUse(usedBy).used}>
            <ul className="node-uses">
              {usedBy.map((use, index) => (
                <li key={index}>
                  <span>{use.workflowName}</span>
                  <span className="detail-empty">
                    {use.state !== "enabled" && use.state}
                    {use.overrides.length > 0 &&
                      ` ${use.overrides.map((setting) => SETTING_LABEL[setting]).join(", ")} overridden`}
                  </span>
                </li>
              ))}
            </ul>
          </StreamSection>
        )}
      </div>
    </Modal>
  );
}
