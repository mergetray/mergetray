import { apiErrorOf } from "../../api";
import { useDispatch } from "../../api/queries";
import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";
import { startsItself } from "../../lib/workflow/placement";
import { stateActionLabel } from "../../lib/workflow/stateActions";
import { Button } from "../Button";
import { Disclosure } from "../Disclosure";
import { ErrorNotice } from "../ErrorNotice";
import { Modal } from "../Modal";

/** What will happen on its own, before a person lets streams use this version. */
export function TurnOnDialog({
  definition,
  revision,
  onClose,
}: {
  definition: WorkflowDefinition;
  revision: number;
  onClose: () => void;
}) {
  const dispatch = useDispatch();
  const automaticNodes = definition.nodes
    .filter(
      (node) =>
        (node.body.kind === "agent_task" || node.body.kind === "direct_action") &&
        startsItself(definition, node.id),
    )
    .map((node) => ({
      id: node.id,
      title: node.label,
      instructions: node.body.kind === "agent_task" ? node.body.instructions : node.label,
    }));
  const automaticStateActions = (definition.attached?.stateActions ?? [])
    .filter((rule) => rule.automatic)
    .map((rule) => ({
      id: `state:${rule.id}`,
      title: `${rule.node.label} (when ${stateActionLabel(rule.state)})`,
      instructions:
        rule.node.body.kind === "agent_task" ? rule.node.body.instructions : rule.node.label,
    }));
  const automatic = [...automaticNodes, ...automaticStateActions];
  return (
    <Modal
      open
      title={`Turn on ${definition.name}`}
      onClose={onClose}
      footer={
        <>
          <Button variant="outline" size="large" onClick={onClose}>
            Cancel
          </Button>
          <Button
            variant="solid"
            size="large"
            disabled={dispatch.isPending}
            loading={dispatch.isPending}
            onClick={() => {
              dispatch.mutate(
                { type: "approve_workflow", workflowId: definition.id, revision },
                { onSuccess: onClose },
              );
            }}
          >
            Turn on
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        <p>Streams can use this version. Ones already using an older version keep it.</p>
        <h3 className="font-semibold">
          {automatic.length === 0 ? "Nothing runs automatically." : "These run automatically:"}
        </h3>
        {automatic.map((entry) => (
          <Disclosure key={entry.id} title={entry.title}>
            <pre className="node-instructions">{entry.instructions}</pre>
          </Disclosure>
        ))}
      </div>
    </Modal>
  );
}
