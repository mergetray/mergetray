import { TextInput } from "../TextInput";
import { useEffect, useMemo, useState, type ReactNode, type RefObject } from "react";

import { useQueryClient } from "@tanstack/react-query";
import { apiErrorOf } from "../../api";
import {
  queryKeys,
  useRepositories,
  useTriggers,
  useLocalStreams,
  useWorkflows,
  useAttachedWorkflows,
  useSharedNodes,
  useWorkflow,
  useWorkflowValidation,
  useDispatch,
} from "../../api/queries";
import type { SharedNode } from "../../bindings/SharedNode";
import type { WorkflowView } from "../../bindings/WorkflowView";
import { WorkflowHealth } from "./WorkflowHealth";
import type { Workflow } from "../../bindings/Workflow";
import type { WorkflowRunId } from "../../bindings/WorkflowRunId";
import type { StreamId } from "../../bindings/StreamId";
import { WorkflowRuns } from "./WorkflowRuns";
import type { WorkflowId } from "../../bindings/WorkflowId";
import { ErrorNotice } from "../ErrorNotice";
import { Spinner } from "../Spinner";
import { automateTab } from "../../lib/workflow/automate";
import {
  addableKinds,
  removeNode,
  type NodeId,
  type WorkflowDefinition,
} from "../../lib/workflow/model";
import { Badge, type BadgeTone } from "../Badge";
import { Button } from "../Button";
import { ChevronIcon, CloseIcon, MoreIcon } from "../Icons";
import { IconButton } from "../IconButton";
import { Menu, type MenuEntry } from "../Menu";
import { Modal } from "../Modal";
import { SegmentedControl } from "../SegmentedControl";
import { reviewCountLabel } from "../../lib/format";
import { archiveBlocker } from "../../lib/workflow/status";
import { toggleFlowCanvas } from "../../lib/workflow/stateActions";
import { applySharedNodeSave, fillSharedDefinition } from "../../lib/workflow/shared";
import { AttachedSettings } from "./AttachedSettings";
import { Inspector } from "./Inspector";
import { Palette } from "./Palette";
import { EdgeFields } from "./PlaceFields";
import { StateActionsEditor } from "./StateActionsEditor";
import { TurnOnDialog } from "./TurnOnDialog";
import { WorkflowCanvas } from "./WorkflowCanvas";
import { ExportWorkflowDialog } from "./WorkflowExchangeDialogs";

type SidePane = "workflow" | "nodes";

type WorkflowLeaveGuard = RefObject<((go: () => void) => void) | null>;

export function WorkflowSheet({
  workflowId,
  ...props
}: {
  workflowId: WorkflowId;
  selectedRunId?: WorkflowRunId | undefined;
  onSelectStream: (id: StreamId) => void;
  chrome: ReactNode;
  leaveGuardRef: WorkflowLeaveGuard;
  onClose: (tab: ReturnType<typeof automateTab>) => void;
  onSwitch: (id: WorkflowId) => void;
}) {
  const query = useWorkflow(workflowId);
  if (query.error && !query.data)
    return (
      <div className="main-content">
        <ErrorNotice error={apiErrorOf(query.error)} />
        <Button
          onClick={() => {
            props.onClose("workflows");
          }}
        >
          Back to Workflows
        </Button>
      </div>
    );
  if (!query.data) return <Spinner label="Loading workflow" />;
  return (
    <WorkflowEditor
      {...props}
      initial={query.data.workflow}
      view={query.data}
      loadError={query.error}
    />
  );
}

/**
 * One workflow on its canvas, as a sheet like a stream's: a header with its
 * name and actions, and the canvas under it, with the palette floating at its
 * left and the settings at its right. Picking a step shows that step's settings.
 */
function WorkflowEditor({
  initial,
  view,
  selectedRunId,
  loadError,
  chrome = null,
  leaveGuardRef,
  onClose,
  onSwitch,
  onSelectStream,
}: {
  initial: Workflow;
  view: WorkflowView;
  selectedRunId?: WorkflowRunId | undefined;
  loadError: Error | null;
  /** The window's navigation controls, when the sidebar is hidden. */
  chrome?: ReactNode;
  leaveGuardRef: WorkflowLeaveGuard;
  onClose: (tab: ReturnType<typeof automateTab>) => void;
  /** Opens another workflow in this sheet. */
  onSwitch: (id: WorkflowId) => void;
  onSelectStream: (id: StreamId) => void;
}) {
  const [showing, setShowing] = useState<"graph" | "state_actions" | "runs">(
    selectedRunId !== undefined
      ? "runs"
      : initial.definition.attached != null && initial.definition.nodes.length === 0
        ? "state_actions"
        : "graph",
  );
  const [draft, setDraft] = useState<{ base: Workflow; definition: WorkflowDefinition } | null>(
    null,
  );
  const saved = draft?.base ?? initial;
  const definition = draft?.definition ?? initial.definition;
  const tab = automateTab(initial.definition);
  const routine = tab === "routines";
  const close = () => {
    onClose(tab);
  };
  const dispatch = useDispatch();
  const client = useQueryClient();
  const editable = initial.state !== "archived" && !dispatch.isPending;
  const setDefinition = (next: WorkflowDefinition) => {
    if (editable) setDraft({ base: saved, definition: next });
  };
  const onSharedNodeSaved = (node: SharedNode, updatedWorkflows: readonly Workflow[]) => {
    const updated = updatedWorkflows.find((workflow) => workflow.definition.id === definition.id);
    client.setQueryData<WorkflowView>(queryKeys.workflow(definition.id), (current) => {
      if (!current) return current;
      const workflow = updated ?? {
        ...current.workflow,
        definition: fillSharedDefinition(current.workflow.definition, node),
      };
      return { ...current, workflow };
    });
    setDraft((current) => applySharedNodeSave(current, node, updated));
  };
  const [selectedId, setSelectedId] = useState<NodeId | null>(
    routine && initial.state === "draft"
      ? (initial.definition.nodes.find(({ body }) => body.kind === "trigger")?.id ?? null)
      : null,
  );
  const [pane, setPane] = useState<SidePane>(selectedId === null ? "workflow" : "nodes");
  const [tidyVersion, setTidyVersion] = useState(0);
  const [showingDefinition, setShowingDefinition] = useState(false);
  const [exporting, setExporting] = useState(false);
  // Where the person was going when they had unsaved changes: asked about first.
  const [leaving, setLeaving] = useState<{ go: () => void } | null>(null);

  const workflows = useWorkflows();
  const summaries = useAttachedWorkflows();
  const others = (workflows.data ?? [])
    .map((view) => view.workflow.definition)
    .concat((summaries.data ?? []).map((entry) => entry.definition))
    .filter(
      (workflow) =>
        workflow.id !== definition.id &&
        (workflow.attached != null) === (definition.attached != null),
    );
  const repositories = useRepositories();
  const triggers = useTriggers();
  const streams = useLocalStreams();

  const validation = useWorkflowValidation(definition);
  const problems = validation.data ?? [];
  const dirty = JSON.stringify(definition) !== JSON.stringify(saved.definition);
  const save = (after?: () => void) => {
    dispatch.mutate(
      { type: "edit_workflow", definition, expectedRevision: saved.revision },
      {
        onSuccess: (outcome) => {
          if (outcome.type !== "workflow_saved") return;
          client.setQueryData<WorkflowView>(queryKeys.workflow(definition.id), (current) =>
            current ? { ...current, workflow: outcome.workflow } : current,
          );
          setDraft(null);
          after?.();
        },
      },
    );
  };
  useEffect(() => {
    leaveGuardRef.current = (go) => {
      if (dispatch.isPending) return;
      if (dirty) setLeaving({ go });
      else go();
    };
    return () => {
      leaveGuardRef.current = null;
    };
  }, [dirty, dispatch.isPending, leaveGuardRef]);
  useEffect(() => {
    if (!dirty) return;
    const beforeUnload = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener("beforeunload", beforeUnload);
    return () => {
      window.removeEventListener("beforeunload", beforeUnload);
    };
  }, [dirty]);
  const lifecycle = (type: "enable_workflow" | "pause_workflow" | "archive_workflow") => {
    dispatch.mutate(
      { type, workflowId: definition.id },
      {
        onSuccess: (outcome) => {
          if (outcome.type === "workflow_saved")
            client.setQueryData<WorkflowView>(queryKeys.workflow(definition.id), (current) =>
              current ? { ...current, workflow: outcome.workflow } : current,
            );
        },
      },
    );
  };
  const names = useMemo(
    () => ({
      triggerNames: Object.fromEntries(
        (triggers.data ?? []).map((summary) => [
          summary.trigger.id,
          summary.trigger.definition.name,
        ]),
      ),
      taskNames: {},
      workflowNames: Object.fromEntries(
        (summaries.data ?? []).map((entry) => [entry.definition.id, entry.definition.name]),
      ),
      workflowStepNames: Object.fromEntries(
        (summaries.data ?? []).map((entry) => [
          entry.definition.id,
          Object.fromEntries(entry.handoffSteps.map((step) => [step.id, step.label])),
        ]),
      ),
    }),
    [triggers.data, summaries.data],
  );

  // A workflow attached to streams runs in them, so it has no runs of its own.
  const attached = definition.attached != null;
  const summary = summaries.data?.find((entry) => entry.definition.id === definition.id);
  const sharedNodes = useSharedNodes();
  const [selectedEdge, setSelectedEdge] = useState<string | null>(null);
  const [turningOn, setTurningOn] = useState(false);
  const isOn = summary?.approvedRevision === saved.revision;
  const archiveBlocked = attached && summary !== undefined ? archiveBlocker(summary) : undefined;
  // One clear lifecycle status badge instead of stacking "enabled" + "Ready" + "On".
  const statusBadge: { label: string; tone: BadgeTone } = attached
    ? initial.state === "archived"
      ? { label: "Archived", tone: "muted" }
      : isOn
        ? { label: "On", tone: "success" }
        : summary?.approvedRevision != null
          ? { label: "Unpublished changes", tone: "warning" }
          : { label: "Draft", tone: "muted" }
    : initial.state === "enabled"
      ? { label: "Enabled", tone: "success" }
      : initial.state === "paused"
        ? { label: "Paused", tone: "warning" }
        : initial.state === "archived"
          ? { label: "Archived", tone: "muted" }
          : { label: "Draft", tone: "muted" };
  const overflowItems: MenuEntry[] = [
    {
      label: "View definition",
      onSelect: () => {
        setShowingDefinition(true);
      },
    },
    {
      label: "Export YAML",
      ...(dirty ? { description: "Save changes first." } : {}),
      disabled: dirty,
      onSelect: () => {
        setExporting(true);
      },
    },
    ...(initial.state !== "archived" && !(attached && summary?.shipped !== false)
      ? [
          { type: "separator" as const },
          ...(attached
            ? []
            : initial.state === "enabled"
              ? [
                  {
                    label: "Pause",
                    onSelect: () => {
                      lifecycle("pause_workflow");
                    },
                  },
                ]
              : [
                  {
                    label: "Enable",
                    disabled:
                      dirty ||
                      validation.isFetching ||
                      validation.isError ||
                      !validation.data ||
                      problems.length > 0,
                    onSelect: () => {
                      lifecycle("enable_workflow");
                    },
                  },
                ]),
          {
            label: "Archive",
            ...(archiveBlocked === undefined ? {} : { description: archiveBlocked }),
            disabled: dirty || archiveBlocked !== undefined,
            onSelect: () => {
              lifecycle("archive_workflow");
            },
          },
        ]
      : []),
  ];
  // Picking a step shows its settings; clicking the canvas's background shows the workflow's.
  const select = (id: NodeId | null) => {
    setSelectedId(id);
    if (id !== null) setSelectedEdge(null);
    setPane(id === null ? "workflow" : "nodes");
  };

  return (
    <form
      className="workflow-sheet"
      onSubmit={(event) => {
        event.preventDefault();
        if (dirty && editable) save();
      }}
    >
      {/* "deep", like the stream's header: anywhere that isn't a control drags and zooms the window. */}
      <header
        className="main-toolbar stream-toolbar workflow-toolbar"
        data-tauri-drag-region="deep"
      >
        {chrome}
        <div className="stream-heading-row">
          <h1 className="stream-title" title={definition.name}>
            {/* Back to the list, as the trail reads. */}
            <button type="button" className="workflow-crumb" onClick={close}>
              {tab === "routines" ? "Routines" : "Workflows"}
            </button>
            <span className="workflow-crumb-sep" aria-hidden>
              /
            </span>
            <span className="workflow-name-size" data-name={definition.name}>
              <TextInput
                className="workflow-name"
                size="standard"
                variant="ghost"
                htmlSize={1}
                fill={false}
                label={routine ? "Routine name" : "Workflow name"}
                value={definition.name}
                readOnly={!editable}
                onChange={(value) => {
                  setDefinition({ ...definition, name: value });
                }}
              />
            </span>
          </h1>
          {others.length > 0 && (
            <Menu
              label="Switch workflow"
              title="Switch workflow"
              icon={<ChevronIcon className="rotate-90" />}
              variant="ghost"
              size="standard"
              items={others.map((workflow) => ({
                label: workflow.name,
                onSelect: () => {
                  onSwitch(workflow.id);
                },
              }))}
            />
          )}
          <Badge tone={statusBadge.tone}>{statusBadge.label}</Badge>
          {validation.isFetching && !validation.data ? (
            <Badge>Checking…</Badge>
          ) : validation.error ? (
            <Badge tone="warning">Validation unavailable</Badge>
          ) : problems.length > 0 ? (
            <Button
              size="standard"
              variant="ghost"
              onClick={() => {
                setShowing("graph");
                setPane("workflow");
              }}
            >
              <Badge tone="warning">{problems.length} to fix</Badge>
            </Button>
          ) : null}
        </div>
        <div className="workflow-toolbar-actions">
          {attached ? (
            <SegmentedControl
              label="Workflow section"
              size="standard"
              value={showing === "state_actions" ? "state_actions" : "graph"}
              onChange={(next) => {
                setShowing(next);
              }}
              options={[
                { value: "graph", label: "Flow" },
                {
                  value: "state_actions",
                  label: `State actions (${String(definition.attached?.stateActions.length ?? 0)})`,
                },
              ]}
            />
          ) : (
            <SegmentedControl
              label="Workflow view"
              size="standard"
              value={showing === "runs" ? "runs" : "graph"}
              onChange={(next) => {
                setShowing(next);
              }}
              options={[
                { value: "graph", label: "Graph" },
                {
                  value: "runs",
                  label: `Runs (${view.runs.length})${view.attentionCount > 0 ? ` · ${reviewCountLabel(view.attentionCount)}` : ""}`,
                },
              ]}
            />
          )}
          {!attached &&
            (initial.state === "enabled" || initial.state === "draft") &&
            definition.target.kind !== "trigger_stream" &&
            !definition.nodes.some(
              (node) => node.body.kind === "trigger" && node.body.source.kind === "webhook",
            ) && (
              <Button
                loading={dispatch.isPending && dispatch.variables.type === "run_workflow_now"}
                disabled={
                  dirty ||
                  dispatch.isPending ||
                  validation.isFetching ||
                  !validation.data ||
                  problems.length > 0
                }
                onClick={() => {
                  dispatch.mutate(
                    {
                      type: "run_workflow_now",
                      workflowId: definition.id,
                      requestId: crypto.randomUUID(),
                    },
                    {
                      onSuccess: () => {
                        setShowing("runs");
                      },
                    },
                  );
                }}
              >
                {definition.repositoryIds.length > 1
                  ? `Run in ${String(definition.repositoryIds.length)} repositories`
                  : "Run now"}
              </Button>
            )}
          {attached && !isOn && initial.state !== "archived" && (
            <Button
              variant="outline"
              disabled={
                dirty ||
                !editable ||
                summary === undefined ||
                validation.isFetching ||
                !validation.data ||
                problems.length > 0
              }
              title={dirty ? "Save your changes first" : "Let streams use this version"}
              onClick={() => {
                setTurningOn(true);
              }}
            >
              Turn on
            </Button>
          )}
          {showing === "graph" && definition.nodes.length > 0 && (
            <Button
              size="standard"
              onClick={() => {
                setTidyVersion((version) => version + 1);
              }}
            >
              Tidy up
            </Button>
          )}
          <Menu
            label={routine ? "Routine actions" : "Workflow actions"}
            title={routine ? "Routine actions" : "Workflow actions"}
            icon={<MoreIcon />}
            variant="ghost"
            align="end"
            items={overflowItems}
            disabled={dispatch.isPending}
          />
          <Button
            variant="solid"
            size="standard"
            className="button-primary"
            type="submit"
            disabled={!dirty || !editable}
            loading={dispatch.isPending && dispatch.variables.type === "edit_workflow"}
          >
            Save
          </Button>
          <IconButton label="Close" size="standard" className="workflow-close" onClick={close}>
            <CloseIcon />
          </IconButton>
        </div>
      </header>
      {loadError && <ErrorNotice error={apiErrorOf(loadError)} />}
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {validation.error && <ErrorNotice error={apiErrorOf(validation.error)} />}
      {repositories.error && <ErrorNotice error={apiErrorOf(repositories.error)} />}
      {triggers.error && <ErrorNotice error={apiErrorOf(triggers.error)} />}
      {streams.error && <ErrorNotice error={apiErrorOf(streams.error)} />}
      {!attached && (
        <WorkflowHealth
          health={view.health}
          nextDueAt={view.nextDueAt}
          reason={initial.stateReason}
        />
      )}
      {showing === "runs" ? (
        <div className="workflow-run-history">
          <WorkflowRuns
            runs={view.runs}
            state={initial.state}
            memory={view.memory}
            selectedRunId={selectedRunId}
            onSelectStream={onSelectStream}
          />
        </div>
      ) : attached && showing === "state_actions" ? (
        <div className="workflow-canvas grid min-h-0 flex-1 grid-cols-1 lg:grid-cols-[minmax(0,1fr)_320px]">
          <StateActionsEditor
            definition={definition}
            problems={problems}
            editable={editable}
            onChange={setDefinition}
            onSharedNodeSaved={onSharedNodeSaved}
          />
          <div className="workflow-side border-l border-[var(--border)] p-4">
            <AttachedSettings
              definition={definition}
              summary={summary}
              problems={problems}
              repositories={repositories.data ?? []}
              editable={editable}
              onChange={setDefinition}
            />
          </div>
        </div>
      ) : attached && definition.nodes.length === 0 ? (
        <div className="workflow-canvas grid min-h-0 flex-1 grid-cols-1 lg:grid-cols-[minmax(0,1fr)_320px]">
          <div className="flex flex-col items-center justify-center gap-3 p-8 text-center">
            <h2 className="text-base font-semibold">No flow steps</h2>
            <p className="max-w-md text-sm text-[var(--text-muted)]">
              This workflow runs from its State actions list. Add flow steps if you also want a
              staged graph for streams from planning to pull request.
            </p>
            {editable && (
              <Button
                variant="solid"
                size="standard"
                onClick={() => {
                  setDefinition(toggleFlowCanvas(definition, true));
                }}
              >
                Add flow steps
              </Button>
            )}
          </div>
          <div className="workflow-side border-l border-[var(--border)] p-4">
            <AttachedSettings
              definition={definition}
              summary={summary}
              problems={problems}
              repositories={repositories.data ?? []}
              editable={editable}
              onChange={setDefinition}
            />
          </div>
        </div>
      ) : (
        <div className="workflow-editor-split">
          <div className="workflow-canvas">
            <WorkflowCanvas
              definition={definition}
              problems={problems}
              selectedId={selectedId}
              names={names}
              tidyVersion={tidyVersion}
              onSelect={select}
              onSelectEdge={(id) => {
                // Only a check's connections have settings. Anywhere else that isn't
                // a node shows the workflow's.
                const from = definition.edges.find((edge) => edge.id === id)?.from;
                const check =
                  attached &&
                  definition.nodes.some((node) => node.id === from && node.body.kind === "check");
                setSelectedEdge(check ? id : null);
                setPane(check ? "nodes" : "workflow");
              }}
              onChange={setDefinition}
              toolbox={(onAdd) => (
                <fieldset disabled={!editable} className="contents">
                  <Palette
                    kinds={addableKinds(definition)}
                    shared={(sharedNodes.data ?? []).map((entry) => entry.node)}
                    onAdd={onAdd}
                  />
                </fieldset>
              )}
            />
          </div>
          <aside className="workflow-side workflow-side-docked" aria-label="Workflow inspector">
            {routine && (
              <p className="text-[var(--text-muted)]">Creates a new stream for each run.</p>
            )}
            <SegmentedControl
              label="Settings for"
              size="standard"
              fill
              value={pane}
              options={[
                { value: "workflow", label: routine ? "Routine" : "Workflow" },
                { value: "nodes", label: "Nodes" },
              ]}
              onChange={setPane}
            />
            {pane === "nodes" && attached && selectedEdge !== null ? (
              <fieldset disabled={!editable} className="contents">
                <EdgeFields
                  edgeId={selectedEdge}
                  definition={definition}
                  onChange={setDefinition}
                />
              </fieldset>
            ) : pane === "workflow" && attached ? (
              <AttachedSettings
                definition={definition}
                summary={summary}
                problems={problems}
                repositories={repositories.data ?? []}
                editable={editable}
                onChange={setDefinition}
              />
            ) : pane === "nodes" && selectedId === null ? (
              <p className="workflow-side-empty">Select a node to edit its properties.</p>
            ) : (
              <fieldset disabled={!editable} className="contents">
                <Inspector
                  definition={definition}
                  selectedId={pane === "workflow" ? null : selectedId}
                  problems={problems}
                  streams={streams.data ?? []}
                  repositories={repositories.data ?? []}
                  triggers={triggers.data ?? []}
                  attachedWorkflows={summaries.data ?? []}
                  onChange={setDefinition}
                  onSharedNodeSaved={onSharedNodeSaved}
                  onDelete={(id) => {
                    setDefinition(removeNode(definition, id));
                    select(null);
                  }}
                />
              </fieldset>
            )}
          </aside>
        </div>
      )}
      {turningOn && (
        <TurnOnDialog
          definition={saved.definition}
          revision={saved.revision}
          onClose={() => {
            setTurningOn(false);
          }}
        />
      )}
      <Modal
        open={leaving !== null}
        onClose={() => {
          setLeaving(null);
        }}
        busy={dispatch.isPending}
        title="Unsaved changes"
        footer={
          <>
            <Button
              disabled={dispatch.isPending}
              onClick={() => {
                setLeaving(null);
              }}
            >
              Cancel
            </Button>
            <Button
              variant="ghost"
              className="text-[var(--danger)]"
              disabled={dispatch.isPending}
              onClick={() => {
                leaving?.go();
                setLeaving(null);
              }}
            >
              Discard changes
            </Button>
            <Button
              loading={dispatch.isPending && dispatch.variables.type === "edit_workflow"}
              variant="solid"
              className="button-primary"
              disabled={!editable}
              onClick={() => {
                save(() => {
                  const go = leaving?.go;
                  setLeaving(null);
                  go?.();
                });
              }}
            >
              Save
            </Button>
          </>
        }
      >
        {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
        <p>“{definition.name}” has changes you haven’t saved. Save them before leaving?</p>
      </Modal>
      <Modal
        open={showingDefinition}
        onClose={() => {
          setShowingDefinition(false);
        }}
        title="Definition"
        description="The workflow definition saved by the canvas."
        footer={
          <Button
            variant="solid"
            className="button-primary"
            onClick={() => {
              setShowingDefinition(false);
            }}
          >
            Close
          </Button>
        }
        size="wide"
      >
        <pre className="workflow-definition mono">{JSON.stringify(definition, null, 2)}</pre>
      </Modal>
      <ExportWorkflowDialog
        workflowId={exporting ? saved.definition.id : null}
        workflowName={saved.definition.name}
        onClose={() => {
          setExporting(false);
        }}
      />
    </form>
  );
}
