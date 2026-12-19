import { useState } from "react";
import { apiErrorOf } from "../../api";
import { useAttachedWorkflows, useDispatch, useRepositories } from "../../api/queries";
import type { ActionOutcome } from "../../bindings/ActionOutcome";
import type { WorkflowId } from "../../bindings/WorkflowId";
import { defaultRepositories } from "../../lib/repository";
import { archiveBlocker, streamCount, workflowStatus } from "../../lib/workflow/status";
import { Badge } from "../Badge";
import { Button } from "../Button";
import { ErrorNotice } from "../ErrorNotice";
import { PlusIcon } from "../Icons";
import { Spinner } from "../Spinner";
import { ExportWorkflowDialog, ImportWorkflowDialog } from "./WorkflowExchangeDialogs";

/** Automate → Workflows: each workflow a stream can use. One opens to edit it. */
export function AttachedWorkflows({
  description,
  onOpen,
}: {
  description: string;
  onOpen: (id: WorkflowId) => void;
}) {
  const dispatch = useDispatch();
  const query = useAttachedWorkflows();
  const repositories = useRepositories();
  const [importing, setImporting] = useState(false);
  const [exporting, setExporting] = useState<{ id: WorkflowId; name: string } | null>(null);
  if (query.error) return <ErrorNotice error={apiErrorOf(query.error)} />;
  if (query.data === undefined) return <Spinner label="Loading workflows" />;
  const onSuccess = (outcome: ActionOutcome) => {
    if (outcome.type === "workflow_saved") onOpen(outcome.workflow.definition.id);
  };
  return (
    <div className="settings-panel">
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      <header className="automate-panel-head">
        <p className="m-0 text-[var(--text-muted)]">{description}</p>
        <div className="flex shrink-0 flex-wrap items-center gap-2">
          <Button
            size="standard"
            disabled={dispatch.isPending}
            onClick={() => {
              setImporting(true);
            }}
          >
            Import
          </Button>
          <Button
            variant="solid"
            size="standard"
            iconLeft={<PlusIcon />}
            disabled={dispatch.isPending}
            loading={dispatch.isPending && dispatch.variables.type === "create_attached_workflow"}
            onClick={() => {
              dispatch.mutate({ type: "create_attached_workflow" }, { onSuccess });
            }}
          >
            New workflow
          </Button>
        </div>
      </header>
      <div className="overflow-x-auto">
        <table className="workflow-table attached-workflows">
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Status</th>
              <th scope="col">Used by</th>
              <th scope="col">Default for</th>
              <th scope="col" className="text-right">
                Actions
              </th>
            </tr>
          </thead>
          <tbody>
            {query.data.map((summary) => {
              const { definition, activeStreams, defaultFor, reviewDefaultFor } = summary;
              const status = workflowStatus(summary);
              const blocked = archiveBlocker(summary);
              const ownDefaults = defaultRepositories(repositories.data, defaultFor);
              const reviewDefaults = defaultRepositories(repositories.data, reviewDefaultFor).map(
                (label) => `${label} (teammate PRs)`,
              );
              const defaultsText = [...ownDefaults, ...reviewDefaults].join(", ") || "—";
              return (
                <tr
                  key={definition.id}
                  onClick={() => {
                    onOpen(definition.id);
                  }}
                >
                  <td>
                    {/* Opens it by keyboard too. Its click is the row's. */}
                    <button type="button" className="attached-workflows-name">
                      {definition.name}
                    </button>
                  </td>
                  <td>
                    <Badge tone={status.on ? "success" : "muted"}>{status.label}</Badge>
                  </td>
                  <td>{streamCount(activeStreams)}</td>
                  <td>{defaultsText}</td>
                  {/* Only the buttons act here, so just missing them opens nothing. */}
                  <td
                    onClick={(event) => {
                      event.stopPropagation();
                    }}
                  >
                    <div className="flex shrink-0 flex-nowrap items-center justify-end gap-1.5">
                      <Button
                        size="compact"
                        disabled={dispatch.isPending}
                        onClick={() => {
                          setExporting({ id: definition.id, name: definition.name });
                        }}
                      >
                        Export
                      </Button>
                      <Button
                        size="compact"
                        disabled={dispatch.isPending}
                        onClick={() => {
                          dispatch.mutate(
                            { type: "copy_workflow", workflowId: definition.id },
                            { onSuccess },
                          );
                        }}
                      >
                        Make a copy
                      </Button>
                      {!summary.shipped && (
                        <Button
                          size="compact"
                          loading={
                            dispatch.isPending &&
                            dispatch.variables.type === "archive_workflow" &&
                            dispatch.variables.workflowId === definition.id
                          }
                          disabled={dispatch.isPending || blocked !== undefined}
                          {...(blocked === undefined ? {} : { title: blocked })}
                          onClick={() => {
                            dispatch.mutate({
                              type: "archive_workflow",
                              workflowId: definition.id,
                            });
                          }}
                        >
                          Archive
                        </Button>
                      )}
                    </div>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <ImportWorkflowDialog
        open={importing}
        onClose={() => {
          setImporting(false);
        }}
        onImported={onOpen}
      />
      <ExportWorkflowDialog
        workflowId={exporting?.id ?? null}
        workflowName={exporting?.name ?? ""}
        onClose={() => {
          setExporting(null);
        }}
      />
    </div>
  );
}
