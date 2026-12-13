import type { useDispatch } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { canChooseWorkflow, workflowItems, workflowLabel } from "../lib/workflowChoice";
import { Menu } from "./Menu";

/** The stream's workflow, beside its title. */
export function WorkflowPicker({
  detail,
  dispatch,
}: {
  detail: StreamDetail;
  dispatch: ReturnType<typeof useDispatch>;
}) {
  const { stream } = detail.summary;
  const shown = canChooseWorkflow({
    repositoryId: stream.repositoryId,
    origin: stream.origin,
    template: detail.streamWorkflow.suggestedTemplate,
    pullState: detail.pullRequest?.snapshot.state ?? null,
    hasRun: detail.attachedWorkflow.run !== null,
  });
  if (!shown) return null;
  return (
    <div className="stream-workflow-picker">
      <Menu
        disabled={dispatch.isPending}
        title="Change workflow"
        label={workflowLabel(detail.attachedWorkflow.run)}
        items={workflowItems(detail.attachedWorkflow).map(({ workflowId, ...item }) => ({
          ...item,
          onSelect: () => {
            dispatch.mutate({ type: "attach_workflow", streamId: stream.id, workflowId });
          },
        }))}
      />
    </div>
  );
}
