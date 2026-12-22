import { useAttachedWorkflows, useStreamDeviceContext } from "../api/queries";
import type { AttachedWorkflowSummary } from "../bindings/AttachedWorkflowSummary";
import type { ReadinessCategory } from "../bindings/ReadinessCategory";
import type { SessionId } from "../bindings/SessionId";
import type { WorkflowHandoff } from "../bindings/WorkflowHandoff";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowRun } from "../bindings/WorkflowRun";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { RobotIcon } from "./Icons";
import { StreamSection } from "./StreamSection";
import { AttachedWorkflowGraph } from "./workflow/AttachedWorkflowGraph";
import { StreamWorkflowDock } from "./workflow/StreamWorkflowDock";
import { RUN_STATUS } from "./workflow/WorkflowRuns";

const STATUS: Record<WorkflowRun["status"], ReadinessCategory> = {
  queued: "working",
  preparing: "working",
  running: "working",
  waiting: "waiting",
  review: "needs_you",
  attention: "needs_you",
  failed: "needs_you",
  interrupted: "needs_you",
  succeeded: "done",
  cancelled: "done",
  skipped: "done",
};

const ACTIVE = new Set<WorkflowRun["status"]>([
  "queued",
  "preparing",
  "running",
  "waiting",
  "review",
]);

export function shouldShowRoutineWorkflow(run: WorkflowRun): boolean {
  return (
    ACTIVE.has(run.status) ||
    run.definition.nodes.some(
      ({ id, body }) => id === run.cursor && body.kind === "end" && body.handoff != null,
    )
  );
}

/** Where the routine's end steps hand the stream, in words. */
function handoffText(
  handoff: WorkflowHandoff,
  workflows: AttachedWorkflowSummary[],
  defaultWorkflow: WorkflowId,
): string {
  const id = handoff.kind === "workflow" ? handoff.workflowId : defaultWorkflow;
  const workflow = workflows.find((item) => item.definition.id === id);
  if (handoff.kind === "repository_default")
    return workflow === undefined
      ? "the repository’s default workflow"
      : `${workflow.definition.name}, the repository’s default`;
  const name = workflow?.definition.name ?? "a stream workflow";
  const nodeId = handoff.nodeId ?? null;
  if (nodeId === null) return name;
  const step = workflow?.handoffSteps.find((item) => item.id === nodeId)?.label;
  return step === undefined ? name : `${name} at ${step}`;
}

/**
 * A stream a routine started, before it hands off to a stream workflow: the
 * routine's own steps and where it is.
 */
export function RoutineWorkflow({
  run,
  defaultWorkflow,
  activeSession,
  onOpenSession,
}: {
  run: WorkflowRun;
  /** What a hand-off to the repository default gets. */
  defaultWorkflow: WorkflowId;
  activeSession: SessionId | null;
  onOpenSession: (id: SessionId) => void;
}) {
  const deviceId = useStreamDeviceContext();
  const workflows = useAttachedWorkflows(deviceId);
  const active = ACTIVE.has(run.status);
  const now = active
    ? run.definition.nodes.find((node) => node.id === run.cursor)?.label
    : undefined;
  const handoffs = [
    ...new Set(
      run.definition.nodes.flatMap((node) =>
        node.body.kind === "end" && node.body.handoff != null
          ? [handoffText(node.body.handoff, workflows.data ?? [], defaultWorkflow)]
          : [],
      ),
    ),
  ];
  const status = RUN_STATUS[run.status];
  return (
    <StreamWorkflowDock
      status={STATUS[run.status]}
      title={`Routine · ${run.definition.name}`}
      canvas={
        <AttachedWorkflowGraph
          key={run.id}
          definition={run.definition}
          current={active ? run.cursor : null}
          selected={null}
          onSelect={() => undefined}
        />
      }
      details={
        <StreamSection>
          <header className="stream-workflow-stage">
            <div className="stream-workflow-title">
              <h2 className="stream-workflow-heading">{now ?? run.definition.name}</h2>
              <Badge tone={status.tone}>{status.label}</Badge>
            </div>
          </header>
          {run.detail !== null && <p>{run.detail}</p>}
          {active && handoffs.length > 0 && (
            <p className="detail-empty">Then hands off to {handoffs.join(" or ")}.</p>
          )}
          {activeSession !== null && (
            <Button
              variant="link"
              iconLeft={<RobotIcon />}
              onClick={() => {
                onOpenSession(activeSession);
              }}
            >
              Open session
            </Button>
          )}
        </StreamSection>
      }
    />
  );
}
