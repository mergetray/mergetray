import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useState } from "react";

import { backend } from "../api";
import type { Action } from "../bindings/Action";
import type { AttachedWorkflowView } from "../bindings/AttachedWorkflowView";
import type { NodeBody } from "../bindings/NodeBody";
import type { ReadinessCategory } from "../bindings/ReadinessCategory";
import type { SessionId } from "../bindings/SessionId";
import type { StreamId } from "../bindings/StreamId";
import type { StreamRun } from "../bindings/StreamRun";
import type { StreamStepStatus } from "../bindings/StreamStepStatus";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import type { WorkflowChoice } from "../bindings/WorkflowChoice";
import { stateActionLabel } from "../lib/workflow/stateActions";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { CautionButton } from "./CautionButton";
import { ArrowLeftIcon, ChevronIcon, PersonIcon, RobotIcon } from "./Icons";
import { MergeButton, type MergeAction } from "./MergeButton";
import { RadioGroup } from "./RadioGroup";
import { StreamSection } from "./StreamSection";
import { AttachedWorkflowGraph } from "./workflow/AttachedWorkflowGraph";
import { StreamWorkflowDock } from "./workflow/StreamWorkflowDock";

const STEP_STATUS: Record<StreamStepStatus, string> = {
  running: "Running",
  succeeded: "Done",
  failed: "Failed",
  interrupted: "Stopped",
  skipped: "Skipped",
};

const YOUR_TURN = {
  open_pull_request: "Open the pull request when you’re ready.",
  respond_to_pull_request:
    "Choose an available action below, or use the PR menu when you’re ready to merge.",
  update_pull_request: "Commit and push these changes to the pull request.",
};

const BUSY_REASON = "Wait for the current work to finish.";

export interface MergeStep {
  action: MergeAction;
  primary: boolean;
  unavailable: string | null;
  caution: string | null;
  mergeQueue?: boolean;
}

interface PanelProps {
  streamId: string;
  view: AttachedWorkflowView;
  /** Why Build it can't start yet, from readiness. */
  buildUnavailable: string | null;
  /** An agent session or workflow run is already active in this stream. */
  busy?: boolean;
  /** The active session is waiting for approval or input. */
  needsInput?: boolean;
  /** The stream's merge action from readiness, when its pull request can be merged. */
  merge?: MergeStep | null;
  /** Whether a merge action is currently in flight. */
  merging?: boolean;
  /** Demote solid primary CTAs when the stream header already owns the primary action. */
  demotePrimary?: boolean;
  /** Error from the optional workflow turn classifier, if its last run failed. */
  sessionActivityError?: string | null;
  pending: boolean;
  onAction: (action: Action) => void;
  onCreatePullRequest: () => void;
  onUpdatePullRequest: () => void;
  onCommit: () => void;
  /** Commits everything, then merges into this main branch. */
  onCommitAndMerge: (into: string) => void;
  onOpenSession: (id: SessionId) => void;
  /** Opens another stream, such as the delivery an Issue is building in. */
  onOpenStream: (id: StreamId) => void;
}

function isActive(run: StreamRun): boolean {
  return run.state !== "finished" && run.state !== "replaced";
}

function cursorOf(run: StreamRun): string | null {
  return run.cursor ?? null;
}

function nodeOf(run: StreamRun) {
  const cursor = cursorOf(run);
  return cursor === null ? undefined : run.definition.nodes.find((node) => node.id === cursor);
}

function bodyOf(run: StreamRun): NodeBody | undefined {
  return nodeOf(run)?.body;
}

function isManualBuild(run: StreamRun): boolean {
  const cursor = cursorOf(run);
  if (cursor === null) return false;
  const place = run.definition.attached?.nodes[cursor];
  const last = run.steps.at(-1);
  return (
    run.state === "needs_you" &&
    run.detail === null &&
    place?.stage === "build" &&
    run.definition.edges.some((edge) => edge.from === cursor && edge.port === "next") &&
    last?.nodeId === cursor &&
    last.visit === run.visit &&
    last.status === "succeeded" &&
    last.sessionId !== null
  );
}

function stopsOf(choice: WorkflowChoice): string {
  return (
    choice.unavailable ??
    (choice.stops.length > 0 ? `Stops for you: ${choice.stops.join(", ")}` : "State actions only")
  );
}

function stepLabel(run: StreamRun, nodeId: string): string {
  const flowNode = run.definition.nodes.find((node) => node.id === nodeId);
  if (flowNode !== undefined) return flowNode.label;
  const rule = run.definition.attached?.stateActions.find((candidate) => candidate.id === nodeId);
  if (rule !== undefined) return rule.node.label;
  return nodeId;
}

/** Each workflow, with where it stops, before one is chosen. */
function ChooseWorkflow({ streamId, view, pending, demotePrimary = false, onAction }: PanelProps) {
  const current = view.run !== null && isActive(view.run) ? view.run.workflowId : null;
  const choices = view.choices.filter((choice) => choice.workflowId !== current);
  const [picked, setPicked] = useState<string | null>(null);
  const usable = choices.filter((choice) => choice.unavailable === null);
  const chosen =
    usable.find((choice) => choice.workflowId === picked) ??
    usable.find((choice) => choice.workflowId === view.defaultWorkflow) ??
    usable[0];
  return (
    <form
      className="stream-workflow-form"
      onSubmit={(event) => {
        event.preventDefault();
        if (chosen === undefined || pending) return;
        onAction({ type: "attach_workflow", streamId, workflowId: chosen.workflowId });
      }}
    >
      {choices.length > 1 ? (
        <RadioGroup
          label="Workflow"
          className="flex-col"
          value={chosen?.workflowId ?? ""}
          onChange={setPicked}
          options={choices.map((choice) => ({
            value: choice.workflowId,
            label: choice.name,
            description: stopsOf(choice),
            disabled: choice.unavailable !== null,
          }))}
        />
      ) : (
        choices.map((choice) => (
          <div key={choice.workflowId} className="attached-workflow-choice">
            <strong>{choice.name}</strong>
            <span className="detail-empty">{stopsOf(choice)}</span>
          </div>
        ))
      )}
      <Button
        type="submit"
        variant={
          !demotePrimary && (view.run === null || view.run.state === "replaced")
            ? "solid"
            : "outline"
        }
        disabled={chosen === undefined || pending}
      >
        {chosen === undefined ? "No workflow to use" : `Use ${chosen.name}`}
      </Button>
    </form>
  );
}

const robot = <RobotIcon />;
const person = <PersonIcon />;

/** The header's fallback for a step this workflow has no action for isn't the
 *  workflow's own, so it stays in the header. */
function workflowActions(view: AttachedWorkflowView): StreamWorkflowAction[] {
  return view.actions.filter((item) => item.source.kind !== "next_step");
}

/**
 * Full ordered list of active workflow actions — the exact same source of truth
 * as the stream header, without the 2-button cap.
 */
function UnifiedStepActions(props: PanelProps & { run: StreamRun }) {
  const { run, view, pending, onAction } = props;
  const stepBusy = run.state === "needs_you" && (props.busy ?? false);
  const body = bodyOf(run);

  const execute = (item: StreamWorkflowAction) => {
    const cta = item.action;
    switch (cta.kind) {
      case "run_action":
        onAction(cta.action);
        return;
      case "prepare_pull_request":
        props.onCreatePullRequest();
        return;
      case "update_pull_request":
        props.onUpdatePullRequest();
        return;
      case "open_session":
        props.onOpenSession(cta.sessionId);
        return;
      case "open_stream":
        props.onOpenStream(cta.streamId);
        return;
      case "open_pull_request":
      case "open_issue_comment":
        void backend.openUrl(cta.url);
        return;
      case "commit":
        props.onCommit();
        return;
      case "commit_and_merge":
        props.onCommitAndMerge(cta.into);
        return;
      case "request_review":
      case "open_place":
      case "open_workflow_run":
      case "start_session":
        return;
    }
  };

  const actions = workflowActions(view);
  const flowActions = actions.filter((item) => item.source.kind !== "state_action");
  const stateActions = actions.filter((item) => item.source.kind === "state_action");

  const renderButton = (item: StreamWorkflowAction) => {
    const reason = item.unavailable ?? (stepBusy ? BUSY_REASON : null);
    const isAgent = item.provider !== null || item.source.kind === "state_action";
    const title =
      reason ??
      (item.provider !== null ? `Run with ${SESSION_PROVIDERS[item.provider].name}` : undefined);
    return (
      <CautionButton
        key={item.id}
        caution={item.caution}
        variant={item.primary && !(props.demotePrimary ?? false) ? "solid" : "outline"}
        iconLeft={isAgent ? robot : person}
        disabled={pending || reason !== null}
        {...(title === undefined ? {} : { title })}
        onClick={() => {
          execute(item);
        }}
      >
        {item.label}
      </CautionButton>
    );
  };

  const mergeUnavailable = props.merge?.unavailable ?? (stepBusy ? BUSY_REASON : null);
  const mergeButton =
    body?.kind === "your_turn" && body.task === "respond_to_pull_request" && props.merge != null ? (
      <MergeButton
        key="merge"
        action={props.merge.action}
        primary={props.merge.primary && !(props.demotePrimary ?? false)}
        mergeQueue={props.merge.mergeQueue ?? false}
        disabled={pending || mergeUnavailable !== null}
        {...(mergeUnavailable === null ? {} : { title: mergeUnavailable })}
        loading={props.merging ?? false}
        caution={props.merge.caution}
        onUpdatePullRequest={props.onUpdatePullRequest}
        onMerge={onAction}
      />
    ) : null;

  if (flowActions.length === 0 && stateActions.length === 0 && mergeButton === null) {
    return null;
  }

  return (
    <div className="stream-workflow-actions">
      {(flowActions.length > 0 || mergeButton !== null) && (
        <div className="stream-workflow-controls">
          {mergeButton}
          {flowActions.map(renderButton)}
        </div>
      )}
      {stateActions.length > 0 && (
        <ul className="stream-workflow-active-actions">
          {stateActions.map((item) => (
            <li key={item.id} className="stream-workflow-active-action">
              {renderButton(item)}
              {item.source.kind === "state_action" && (
                <Badge tone="muted">{item.source.stateLabel}</Badge>
              )}
              {item.unavailable !== null && (
                <span className="detail-empty text-xs">{item.unavailable}</span>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** What the workflow is doing, or why it's waiting. */
function Status({
  run,
  busy,
  hasActions,
  canBuild,
}: {
  run: StreamRun;
  busy: boolean;
  hasActions: boolean;
  /** False for an Issue, which plans and never builds. */
  canBuild: boolean;
}) {
  const body = bodyOf(run);
  const text =
    run.state === "finished"
      ? (run.detail ?? "This workflow is complete.")
      : run.state === "needs_you" && busy
        ? BUSY_REASON
        : (run.detail ??
          (run.state === "ready"
            ? "Starting…"
            : run.state === "running"
              ? "Working"
              : body?.kind === "planning"
                ? canBuild
                  ? "Keep planning in a session, or build it."
                  : "Keep planning in a session, or build it in a Delivery sub-stream."
                : isManualBuild(run)
                  ? "Building in your session. Choose Ready for review when you’re ready to move on."
                  : body?.kind === "your_turn"
                    ? YOUR_TURN[body.task]
                    : cursorOf(run) === null
                      ? hasActions
                        ? "Choose an available action below."
                        : "Watching this stream for matching states."
                      : "Waiting for you to start it."));
  return (
    <p className="stream-workflow-mover">
      {(run.state === "needs_you" && !busy) || run.state === "finished" ? person : robot}
      <span>{text}</span>
    </p>
  );
}

function ConfiguredStateActions({ run, view }: { run: StreamRun; view: AttachedWorkflowView }) {
  const rules = run.definition.attached?.stateActions ?? [];
  if (rules.length === 0) return null;
  const activeIds = new Set(
    view.actions.flatMap((item) =>
      item.source.kind === "state_action" ? [item.source.ruleId] : [],
    ),
  );
  return (
    <StreamSection title="State actions" count={rules.length}>
      <ul className="stream-workflow-rules">
        {rules.map((rule) => {
          const running = run.activeStateAction === rule.id && run.state === "running";
          const active = activeIds.has(rule.id);
          return (
            <li
              key={rule.id}
              className="stream-workflow-rule"
              data-active={active || running ? "true" : undefined}
            >
              <span className="stream-workflow-rule-name">{rule.node.label}</span>
              <span className="stream-workflow-rule-badges">
                <Badge tone={running ? "accent" : active ? "warning" : "muted"}>
                  {running ? "Running" : stateActionLabel(rule.state)}
                </Badge>
                {rule.automatic && <Badge tone="muted">Auto</Badge>}
              </span>
            </li>
          );
        })}
      </ul>
    </StreamSection>
  );
}

export function AttachedWorkflowPanel(props: PanelProps) {
  const { view, pending, onAction } = props;
  const { run, reviewSuggestion } = view;
  if (run === null || run.state === "replaced") {
    return (
      <>
        <StreamSection title="Choose a workflow">
          <ChooseWorkflow {...props} />
        </StreamSection>
        {run !== null && <History {...props} run={run} />}
      </>
    );
  }
  const finished = run.state === "finished";
  const busy = !finished && (props.busy ?? false);
  const suggestionBusy = run.state === "needs_you" && busy;
  const hasFlow = run.definition.nodes.length > 0;
  const heading = hasFlow
    ? (view.now ?? nodeOf(run)?.label ?? (finished ? "Finished" : run.definition.name))
    : run.definition.name;
  const stateOnlyBadge = !hasFlow
    ? finished
      ? { tone: "success" as const, label: "Finished" }
      : view.now !== null
        ? { tone: "accent" as const, label: view.now }
        : null
    : null;
  return (
    <>
      <StreamSection>
        <header className="stream-workflow-stage">
          <div className="stream-workflow-title">
            <h2 className="stream-workflow-heading">{heading}</h2>
            {stateOnlyBadge !== null && (
              <Badge tone={stateOnlyBadge.tone}>{stateOnlyBadge.label}</Badge>
            )}
          </div>
        </header>
        <Status
          run={run}
          busy={busy}
          hasActions={workflowActions(view).length > 0}
          canBuild={view.buildAction !== null}
        />
        {!finished && hasFlow && view.stopsNext.length > 0 && (
          <p className="stream-workflow-detail">Your next stop is {view.stopsNext.join(" or ")}.</p>
        )}
        {!finished && run.switchTo !== null && (
          <p className="detail-empty">
            Switches to {run.switchTo.definition.name} after this step.
          </p>
        )}
        {!finished && <UnifiedStepActions {...props} run={run} />}
      </StreamSection>
      {!finished && reviewSuggestion !== null && (
        <StreamSection title="Session suggestion">
          <p>The latest session suggests these changes are ready for review.</p>
          <div className="stream-workflow-controls">
            <Button
              disabled={pending || suggestionBusy}
              {...(suggestionBusy ? { title: BUSY_REASON } : {})}
              onClick={() => {
                onAction(reviewSuggestion);
              }}
            >
              Move to Agent Review
            </Button>
          </div>
        </StreamSection>
      )}
      {!finished &&
        props.sessionActivityError !== undefined &&
        props.sessionActivityError !== null && (
          <StreamSection title="Workflow suggestions">
            <p>Could not classify the latest turn. {props.sessionActivityError}</p>
          </StreamSection>
        )}
      {!finished && <ConfiguredStateActions run={run} view={view} />}
      <History {...props} run={run} />
      <StreamSection>
        <details className="detail-disclosure">
          <summary>
            <ChevronIcon className="detail-chevron" />
            Change workflow
          </summary>
          <ChooseWorkflow {...props} />
        </details>
      </StreamSection>
    </>
  );
}

function History({ run, onOpenSession }: PanelProps & { run: StreamRun }) {
  const steps = run.steps
    .filter((step) => {
      const body = run.definition.nodes.find((node) => node.id === step.nodeId)?.body;
      return body?.kind !== "check" || step.detail !== null;
    })
    .slice(-8)
    .reverse();
  if (steps.length === 0) return null;
  return (
    <StreamSection>
      <details className="detail-disclosure">
        <summary>
          <ChevronIcon className="detail-chevron" />
          Steps so far
          <span className="detail-disclosure-count">{steps.length}</span>
        </summary>
        <table className="stream-workflow-steps">
          <tbody>
            {steps.map((step) => {
              const { sessionId } = step;
              return (
                <tr key={`${String(step.visit)}:${String(step.startedAt)}`}>
                  <td className="stream-workflow-step-name">{stepLabel(run, step.nodeId)}</td>
                  <td className="detail-empty stream-workflow-step-status">
                    {STEP_STATUS[step.status]}
                  </td>
                  <td className="stream-workflow-step-action">
                    {sessionId !== null && (
                      <Button
                        variant="link"
                        onClick={() => {
                          onOpenSession(sessionId);
                        }}
                      >
                        Open session
                      </Button>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </details>
    </StreamSection>
  );
}

function statusOf(run: StreamRun, busy: boolean, needsInput: boolean): ReadinessCategory {
  switch (run.state) {
    case "ready":
      return run.detail === null ? "working" : "waiting";
    case "running":
      return "working";
    case "needs_you":
      return busy && !needsInput ? "working" : "needs_you";
    case "finished":
    case "replaced":
      return "done";
  }
}

/** The stream's attached workflow: its steps, state actions, and what to do now. */
export function AttachedWorkflow(props: PanelProps & { run: StreamRun }) {
  const { run, onAction, pending } = props;
  const busy = props.busy ?? false;
  const needsInput = props.needsInput ?? false;
  const [selection, setSelection] = useState<{ id: string; visit: number } | null>(null);
  const [expandRequest, setExpandRequest] = useState(0);

  if (run.definition.nodes.length === 0) {
    return (
      <div className="stream-workflow-details overflow-y-auto p-5">
        <AttachedWorkflowPanel {...props} />
      </div>
    );
  }

  const cursor = cursorOf(run);
  const preview =
    selection?.visit === run.visit
      ? run.definition.nodes.find((node) => node.id === selection.id && node.id !== cursor)
      : undefined;
  const select = (id: string | null) => {
    setSelection(id === null ? null : { id, visit: run.visit });
    if (id !== null) setExpandRequest((count) => count + 1);
  };
  const move = (start: boolean) => {
    if (preview === undefined) return;
    onAction({
      type: "continue_stream_run",
      runId: run.id,
      visit: run.visit,
      choice: { kind: "move", nodeId: preview.id, agent: null, start },
    });
  };
  return (
    <StreamWorkflowDock
      status={statusOf(run, busy, needsInput)}
      title={run.definition.name}
      expandRequest={expandRequest}
      canvas={
        <AttachedWorkflowGraph
          key={props.run.id}
          definition={props.run.definition}
          current={isActive(run) || run.state === "finished" ? cursor : null}
          selected={preview?.id ?? null}
          onSelect={select}
        />
      }
      details={
        preview === undefined ? (
          <AttachedWorkflowPanel {...props} />
        ) : (
          <StreamSection>
            <div className="stream-workflow-back">
              <Button
                variant="link"
                iconLeft={<ArrowLeftIcon />}
                onClick={() => {
                  select(null);
                }}
              >
                Back to current step
              </Button>
            </div>
            <header className="stream-workflow-stage">
              <h2 className="stream-workflow-heading">{preview.label}</h2>
            </header>
            {run.state === "needs_you" && (
              <div className="stream-workflow-actions">
                <div className="stream-workflow-controls">
                  {preview.body.kind === "agent_task" && (
                    <Button
                      variant={props.demotePrimary ? "outline" : "solid"}
                      iconLeft={robot}
                      disabled={pending || busy}
                      {...(busy ? { title: BUSY_REASON } : {})}
                      onClick={() => {
                        move(true);
                      }}
                    >
                      Start
                    </Button>
                  )}
                  <Button
                    disabled={pending || busy}
                    {...(busy ? { title: BUSY_REASON } : {})}
                    onClick={() => {
                      move(false);
                    }}
                  >
                    Move here
                  </Button>
                </div>
              </div>
            )}
          </StreamSection>
        )
      }
    />
  );
}
