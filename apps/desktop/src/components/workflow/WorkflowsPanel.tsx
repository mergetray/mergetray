import { TextInput } from "../TextInput";
import { Select } from "../Select";
import { useState } from "react";
import { absoluteDate, reviewCountLabel } from "../../lib/format";
import {
  useWorkflow,
  useWorkflows,
  useDispatch,
  useRepositories,
  useTriggers,
} from "../../api/queries";
import { localTimeZone } from "../../lib/schedule";
import { repositoryLabel } from "../../lib/repository";
import type { WorkflowId } from "../../bindings/WorkflowId";
import type { WorkflowState } from "../../bindings/WorkflowState";
import { apiErrorOf } from "../../api";
import { ErrorNotice } from "../ErrorNotice";
import { Menu, type MenuEntry } from "../Menu";
import { Modal } from "../Modal";
import { SegmentedControl } from "../SegmentedControl";
import { Spinner } from "../Spinner";
import { Badge } from "../Badge";
import { Button } from "../Button";
import { EmptyState } from "../EmptyState";
import { MoreIcon, PlusIcon } from "../Icons";
import { WorkflowRuns } from "./WorkflowRuns";
import { ExportWorkflowDialog, ImportWorkflowDialog } from "./WorkflowExchangeDialogs";
import { Notice } from "../Notice";
import type { StreamId } from "../../bindings/StreamId";
import { automateTab, type AutomateTab } from "../../lib/workflow/automate";
import { describeSource } from "./nodes";

const STATE_LABEL: Record<WorkflowState, string> = {
  draft: "Draft",
  enabled: "Enabled",
  paused: "Paused",
  archived: "Archived",
};

/** One of the Automate page's tabs. Each saved workflow opens in its own sheet. */
export function WorkflowsPanel({
  area,
  description,
  onOpen,
  onSelectStream,
}: {
  area: Exclude<AutomateTab, "nodes">;
  description: string;
  onOpen: (id: WorkflowId) => void;
  onSelectStream: (id: StreamId) => void;
}) {
  const [tab, setTab] = useState<"enabled" | "inactive" | "archived">("enabled");
  const [runsId, setRunsId] = useState<WorkflowId | null>(null);
  const [importing, setImporting] = useState(false);
  const [exporting, setExporting] = useState<{ id: WorkflowId; name: string } | null>(null);
  const [search, setSearch] = useState("");
  const [repository, setRepository] = useState("");
  const [descending, setDescending] = useState(false);
  const repositories = useRepositories();
  const triggers = useTriggers();
  const triggerNames = Object.fromEntries(
    (triggers.data ?? []).map(({ trigger }) => [trigger.id, trigger.definition.name]),
  );
  const query = useWorkflows();
  const dispatch = useDispatch();
  const workflows = (query.data ?? []).filter(
    ({ workflow }) => automateTab(workflow.definition) === area,
  );

  const groups = {
    enabled: workflows.filter(({ workflow }) => workflow.state === "enabled"),
    inactive: workflows.filter(
      ({ workflow }) => workflow.state === "draft" || workflow.state === "paused",
    ),
    archived: workflows.filter(({ workflow }) => workflow.state === "archived"),
  };

  const selectedRuns = workflows.find(({ workflow }) => workflow.definition.id === runsId);

  const firstRepository = repositories.data?.[0]?.repository.id ?? null;
  const repositoryNames = new Map(
    (repositories.data ?? []).map((view) => [view.repository.id, repositoryLabel(view.repository)]),
  );

  const visibleWorkflows = groups[tab]
    .map((view) => ({
      ...view,
      displayName: view.workflow.definition.name,
    }))
    .filter(
      ({ workflow: { definition }, displayName }) =>
        displayName.toLocaleLowerCase().includes(search.trim().toLocaleLowerCase()) &&
        (repository === "" ||
          definition.repositoryIds.includes(repository) ||
          (repository === "any" && definition.repositoryIds.length === 0)),
    )
    .sort((a, b) => a.displayName.localeCompare(b.displayName) * (descending ? -1 : 1));

  const hasFilter = search.trim() !== "" || repository !== "";
  const emptyTitle =
    workflows.length === 0
      ? `No ${area} yet`
      : hasFilter
        ? `No matching ${area}`
        : tab === "enabled"
          ? `No enabled ${area}`
          : tab === "inactive"
            ? `No drafts or paused ${area}`
            : `No archived ${area}`;

  return (
    <div className="settings-panel">
      {query.data?.[0]?.health.lastError && (
        <Notice tone="danger">{query.data[0].health.lastError}</Notice>
      )}
      {triggers.error && <ErrorNotice error={apiErrorOf(triggers.error)} />}
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      <header className="automate-panel-head">
        <p className="m-0 text-[var(--text-muted)]">{description}</p>
        {area === "routines" && (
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
              loading={dispatch.isPending && dispatch.variables.type === "create_workflow"}
              variant="solid"
              size="standard"
              iconLeft={<PlusIcon />}
              disabled={dispatch.isPending}
              onClick={() => {
                dispatch.mutate(
                  {
                    type: "create_workflow",
                    repositoryId: firstRepository,
                    timeZone: localTimeZone(),
                  },
                  {
                    onSuccess: (outcome) => {
                      if (outcome.type === "workflow_saved") onOpen(outcome.workflow.definition.id);
                    },
                  },
                );
              }}
            >
              New routine
            </Button>
          </div>
        )}
      </header>
      <div className="automate-filter-bar">
        <SegmentedControl
          value={tab}
          onChange={setTab}
          label="Status"
          options={(
            [
              ["enabled", "Enabled"],
              ["inactive", "Drafts and paused"],
              ["archived", "Archived"],
            ] as const
          ).map(([value, label]) => ({ value, label: `${label} (${groups[value].length})` }))}
        />
        <TextInput
          type="search"
          size="standard"
          fill={false}
          label={`Search ${area}`}
          placeholder={`Search ${area}`}
          value={search}
          onChange={setSearch}
        />
        <Select
          label="Filter by repository"
          value={repository}
          onChange={setRepository}
          options={[
            { value: "", label: "All repositories" },
            { value: "any", label: "Any repository" },
            ...[...repositoryNames].map(([value, label]) => ({ value, label })),
          ]}
        />
      </div>
      {query.error ? (
        <ErrorNotice error={apiErrorOf(query.error)} />
      ) : query.isPending ? (
        <Spinner label="Loading workflows" />
      ) : visibleWorkflows.length === 0 ? (
        <EmptyState size="panel" title={emptyTitle} />
      ) : (
        <div className="overflow-x-auto">
          <table className="workflow-table">
            <thead>
              <tr>
                {["Name", "Status", "Trigger", "Repositories", "Model", "Steps", "Actions"].map(
                  (label) => (
                    <th
                      key={label}
                      scope="col"
                      className={label === "Actions" ? "text-right" : undefined}
                      aria-sort={
                        label === "Name" ? (descending ? "descending" : "ascending") : undefined
                      }
                    >
                      {label === "Name" ? (
                        <button
                          type="button"
                          onClick={() => {
                            setDescending(!descending);
                          }}
                        >
                          Name {descending ? "↓" : "↑"}
                        </button>
                      ) : (
                        label
                      )}
                    </th>
                  ),
                )}
              </tr>
            </thead>
            <tbody>
              {visibleWorkflows.map(
                ({
                  workflow: record,
                  displayName,
                  problems: issues,
                  runs,
                  nextDueAt,
                  attentionCount,
                }) => {
                  const workflow = record.definition;
                  const trigger = workflow.nodes.find((node) => node.body.kind === "trigger");
                  const problems = issues.length;
                  const canRunNow =
                    (record.state === "enabled" || record.state === "draft") &&
                    workflow.target.kind !== "trigger_stream" &&
                    !(trigger?.body.kind === "trigger" && trigger.body.source.kind === "webhook");
                  const runNowLabel =
                    workflow.repositoryIds.length > 1
                      ? `Run in ${String(workflow.repositoryIds.length)} repositories`
                      : "Run now";
                  const triggerTitle =
                    trigger?.body.kind === "trigger" && trigger.body.source.kind === "schedule"
                      ? trigger.body.source.timeZone
                      : undefined;
                  const overflowItems: MenuEntry[] = [
                    {
                      label: "Export YAML",
                      onSelect: () => {
                        setExporting({ id: workflow.id, name: displayName });
                      },
                    },
                  ];
                  if (record.state === "draft" && canRunNow) {
                    overflowItems.push({
                      label: runNowLabel,
                      disabled: dispatch.isPending || problems > 0,
                      onSelect: () => {
                        dispatch.mutate({
                          type: "run_workflow_now",
                          workflowId: workflow.id,
                          requestId: crypto.randomUUID(),
                        });
                      },
                    });
                  }
                  if (record.state === "enabled") {
                    overflowItems.push({
                      label: "Pause",
                      disabled: dispatch.isPending,
                      onSelect: () => {
                        dispatch.mutate({ type: "pause_workflow", workflowId: workflow.id });
                      },
                    });
                  }
                  if (record.state !== "archived") {
                    overflowItems.push({
                      label: "Archive",
                      disabled: dispatch.isPending,
                      onSelect: () => {
                        dispatch.mutate({ type: "archive_workflow", workflowId: workflow.id });
                      },
                    });
                  }
                  return (
                    <tr key={workflow.id}>
                      <td>
                        <button
                          type="button"
                          className="workflow-list-main"
                          onClick={() => {
                            onOpen(workflow.id);
                          }}
                        >
                          <span className="flex flex-wrap items-center gap-2">
                            <span className="font-medium">{displayName}</span>
                          </span>
                        </button>
                        {record.stateReason !== null && <p>{record.stateReason}</p>}
                        {nextDueAt !== null && <p>Next run {absoluteDate(nextDueAt)}</p>}
                      </td>
                      <td>
                        <div className="flex flex-wrap items-center gap-1.5">
                          <Badge
                            tone={
                              record.state === "enabled"
                                ? "success"
                                : record.state === "paused"
                                  ? "warning"
                                  : "muted"
                            }
                          >
                            {STATE_LABEL[record.state]}
                          </Badge>
                          {attentionCount > 0 && (
                            <Badge tone="warning">{reviewCountLabel(attentionCount)}</Badge>
                          )}
                          {problems === 0 ? (
                            <Badge tone="success">Ready</Badge>
                          ) : (
                            <Badge tone="warning">{problems} to fix</Badge>
                          )}
                        </div>
                      </td>
                      <td title={triggerTitle}>
                        {trigger?.body.kind === "trigger"
                          ? describeSource(trigger.body.source, triggerNames)
                          : "No trigger"}
                      </td>
                      <td>
                        {workflow.repositoryIds
                          .map((id) => repositoryNames.get(id) ?? "Repository unavailable")
                          .join(", ") ||
                          (trigger?.body.kind === "trigger" &&
                          trigger.body.source.kind === "person_started"
                            ? "Any repository"
                            : "—")}
                      </td>
                      <td>
                        {[
                          ...new Set(
                            workflow.nodes.flatMap(({ body }) =>
                              body.kind === "agent_task" ? [body.model ?? "Default"] : [],
                            ),
                          ),
                        ].join(", ") || "—"}
                      </td>
                      <td>{workflow.nodes.length}</td>
                      <td>
                        <div className="flex shrink-0 flex-nowrap items-center justify-end gap-1.5">
                          <Button
                            size="compact"
                            onClick={() => {
                              setRunsId(workflow.id);
                            }}
                          >
                            Runs ({runs.length})
                          </Button>
                          {record.state === "enabled" && canRunNow && (
                            <Button
                              loading={
                                dispatch.isPending &&
                                dispatch.variables.type === "run_workflow_now" &&
                                dispatch.variables.workflowId === workflow.id
                              }
                              size="compact"
                              disabled={dispatch.isPending || problems > 0}
                              onClick={() => {
                                dispatch.mutate({
                                  type: "run_workflow_now",
                                  workflowId: workflow.id,
                                  requestId: crypto.randomUUID(),
                                });
                              }}
                            >
                              {runNowLabel}
                            </Button>
                          )}
                          {(record.state === "draft" || record.state === "paused") && (
                            <Button
                              loading={
                                dispatch.isPending &&
                                dispatch.variables.type === "enable_workflow" &&
                                dispatch.variables.workflowId === workflow.id
                              }
                              size="compact"
                              disabled={dispatch.isPending || problems > 0}
                              onClick={() => {
                                dispatch.mutate({
                                  type: "enable_workflow",
                                  workflowId: workflow.id,
                                });
                              }}
                            >
                              Enable
                            </Button>
                          )}
                          {overflowItems.length > 0 && (
                            <Menu
                              label={`More actions for ${displayName}`}
                              title="More actions"
                              icon={<MoreIcon />}
                              variant="ghost"
                              size="compact"
                              align="end"
                              disabled={dispatch.isPending}
                              items={overflowItems}
                            />
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                },
              )}
            </tbody>
          </table>
        </div>
      )}
      <Modal
        open={selectedRuns !== undefined}
        onClose={() => {
          setRunsId(null);
        }}
        title={selectedRuns ? `Runs · ${selectedRuns.workflow.definition.name}` : "Runs"}
        size="wide"
        footer={
          <Button
            variant="solid"
            onClick={() => {
              setRunsId(null);
            }}
          >
            Done
          </Button>
        }
      >
        {selectedRuns && (
          <WorkflowRunHistory
            workflowId={selectedRuns.workflow.definition.id}
            onSelectStream={onSelectStream}
          />
        )}
      </Modal>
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

function WorkflowRunHistory({
  workflowId,
  onSelectStream,
}: {
  workflowId: WorkflowId;
  onSelectStream: (id: StreamId) => void;
}) {
  const { data, error } = useWorkflow(workflowId);
  if (error) return <ErrorNotice error={apiErrorOf(error)} />;
  if (!data) return <Spinner label="Loading runs" />;
  return (
    <WorkflowRuns
      runs={data.runs}
      state={data.workflow.state}
      memory={data.memory}
      onSelectStream={onSelectStream}
      showHeading={false}
    />
  );
}
