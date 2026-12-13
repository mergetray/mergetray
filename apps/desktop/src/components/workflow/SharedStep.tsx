import { useState } from "react";

import { apiErrorOf } from "../../api";
import { useSharedNodes } from "../../api/queries";
import type { SharedNode } from "../../bindings/SharedNode";
import type { Workflow } from "../../bindings/Workflow";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import type { WorkflowNode } from "../../bindings/WorkflowNode";
import { updateNode } from "../../lib/workflow/model";
import {
  chooseAgent,
  copyForWorkflow,
  fillSharedDefinition,
  resetOverride,
  sharedCount,
} from "../../lib/workflow/shared";
import { Button } from "../Button";
import { ErrorNotice } from "../ErrorNotice";
import { Eyebrow } from "../Eyebrow";
import { Field } from "../Field";
import { Spinner } from "../Spinner";
import { AgentFields } from "./AgentFields";
import { SharedNodeDialog } from "./SharedNodeDialog";

/**
 * A linked step's shared settings. Its agent, model and effort can be
 * overridden here. Anything else is edited on the node, or in a copy.
 */
export function SharedStep({
  node,
  personStarted,
  definition,
  onChange,
  onSharedNodeSaved,
}: {
  node: WorkflowNode;
  personStarted: boolean;
  definition: WorkflowDefinition;
  onChange: (definition: WorkflowDefinition) => void;
  onSharedNodeSaved?: (node: SharedNode, updatedWorkflows: readonly Workflow[]) => void;
}) {
  const query = useSharedNodes();
  const [editing, setEditing] = useState(false);
  if (query.error) return <ErrorNotice error={apiErrorOf(query.error)} />;
  if (query.data === undefined) return <Spinner label="Loading node" />;
  const view = query.data.find((entry) => entry.node.id === node.shared?.nodeId);
  const replace = (change: (current: WorkflowNode) => WorkflowNode) => {
    onChange(updateNode(definition, node.id, change));
  };
  const copy = (
    <Button
      variant="outline"
      size="compact"
      onClick={() => {
        replace(copyForWorkflow);
      }}
    >
      Make a workflow-only copy
    </Button>
  );
  const { body } = node;
  if (body.kind !== "agent_task") return null;
  if (view === undefined)
    return (
      <>
        <p className="detail-empty">This step’s shared node no longer exists.</p>
        {copy}
      </>
    );
  return (
    <>
      <Eyebrow>{sharedCount(view.usedBy)}</Eyebrow>
      <p className="font-medium">{view.node.settings.name}</p>
      <AgentFields
        value={{
          provider: body.provider ?? null,
          model: body.model,
          effort: body.effort,
          approvalLevel: body.approvalLevel,
        }}
        personStarted={personStarted}
        showApproval={body.executionPolicy.kind === "ordinary"}
        overrides={node.shared?.overrides ?? []}
        onChange={(choice, changed) => {
          replace((current) => chooseAgent(current, choice, changed));
        }}
        onReset={(setting) => {
          replace((current) => resetOverride(current, setting, view.node));
        }}
      />
      {body.taskDefinitionId === null && (
        <Field label="Instructions">
          <pre className="node-instructions">{body.instructions}</pre>
        </Field>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          variant="outline"
          size="compact"
          onClick={() => {
            setEditing(true);
          }}
        >
          Edit shared node
        </Button>
        {copy}
      </div>
      {editing && (
        <SharedNodeDialog
          view={view}
          onClose={() => {
            setEditing(false);
          }}
          onSaved={(saved, updatedWorkflows) => {
            if (onSharedNodeSaved) {
              onSharedNodeSaved(saved, updatedWorkflows);
            } else {
              // Every step here that uses it, so this draft can still be saved.
              onChange(fillSharedDefinition(definition, saved));
            }
          }}
        />
      )}
    </>
  );
}
