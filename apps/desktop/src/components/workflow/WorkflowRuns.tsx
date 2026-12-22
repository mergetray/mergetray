import type { WorkflowId } from "../../bindings/WorkflowId";
import type { WorkflowMemory } from "../../bindings/WorkflowMemory";
import type { WorkflowRun } from "../../bindings/WorkflowRun";
import type { WorkflowRunId } from "../../bindings/WorkflowRunId";
import type { WorkflowState } from "../../bindings/WorkflowState";
import type { StreamId } from "../../bindings/StreamId";
import {
  useDispatch,
  useRepositories,
  useStreamDeviceContext,
  useStreams,
} from "../../api/queries";
import { apiErrorOf } from "../../api";
import { repositoryLabel } from "../../lib/repository";
import { absoluteDate } from "../../lib/format";
import { Badge, type BadgeTone } from "../Badge";
import { Button } from "../Button";
import { Disclosure } from "../Disclosure";
import { ErrorNotice } from "../ErrorNotice";
import { RunPresentation } from "../RunPresentation";
import { RunResult } from "../RunResult";

export const RUN_STATUS: Record<WorkflowRun["status"], { label: string; tone: BadgeTone }> = {
  queued: { label: "Queued", tone: "neutral" },
  preparing: { label: "Preparing", tone: "accent" },
  running: { label: "Running", tone: "accent" },
  waiting: { label: "Waiting", tone: "neutral" },
  review: { label: "Needs an answer", tone: "warning" },
  succeeded: { label: "Succeeded", tone: "success" },
  attention: { label: "Needs attention", tone: "warning" },
  failed: { label: "Failed", tone: "danger" },
  interrupted: { label: "Interrupted", tone: "warning" },
  cancelled: { label: "Cancelled", tone: "muted" },
  skipped: { label: "Skipped", tone: "muted" },
};

export function WorkflowRuns({
  runs,
  state,
  memory = [],
  showHeading = true,
  showWorkflowName = false,
  selectedRunId,
  currentStreamId = null,
  onSelectStream,
}: {
  runs: WorkflowRun[];
  state: WorkflowState | ReadonlyMap<WorkflowId, WorkflowState>;
  memory?: WorkflowMemory[];
  showHeading?: boolean;
  showWorkflowName?: boolean;
  selectedRunId?: WorkflowRunId | undefined;
  /** The stream this history is shown in. Its own runs need no link back to it. */
  currentStreamId?: StreamId | null;
  onSelectStream: (id: StreamId) => void;
}) {
  const deviceId = useStreamDeviceContext();
  const dispatch = useDispatch();
  const streams = useStreams();
  const repositories = useRepositories(deviceId);
  const repositoryNames = new Map(
    repositories.data?.map(({ repository }) => [repository.id, repositoryLabel(repository)]),
  );
  return (
    <div className="workflow-runs">
      {showHeading && <h3>Runs</h3>}
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
      {memory.length > 0 && (
        <Disclosure title="Memory">
          {memory.map((note) => (
            <div key={note.runId}>
              <p>
                {note.repositoryId !== null &&
                  `${repositoryNames.get(note.repositoryId) ?? "Repository unavailable"} · `}
                {absoluteDate(note.recordedAt)}
              </p>
              <Button
                loading={
                  dispatch.isPending &&
                  dispatch.variables.type === "delete_workflow_memory" &&
                  dispatch.variables.runId === note.runId
                }
                disabled={dispatch.isPending}
                onClick={() => {
                  dispatch.mutate({ type: "delete_workflow_memory", runId: note.runId });
                }}
              >
                Delete memory
              </Button>
              <p>Did: {note.did}</p>
              <p>Takeaway: {note.takeaway}</p>
              <p>Learned: {note.learned}</p>
              {note.nextStep !== null && <p>Next step: {note.nextStep}</p>}
            </div>
          ))}
        </Disclosure>
      )}
      {runs.length === 0 ? (
        <p className="text-[var(--text-muted)]">No runs yet.</p>
      ) : (
        <ul className="automation-runs">
          {runs.map((run) => {
            const active = ["queued", "preparing", "running", "waiting", "review"].includes(
              run.status,
            );
            const current = run.definition.nodes.find((node) => node.id === run.cursor);
            const review =
              run.status === "review" && current?.body.kind === "human_review"
                ? current.body
                : null;
            const retryable = ["failed", "interrupted", "cancelled"].includes(run.status);
            const status = RUN_STATUS[run.status];
            const trigger =
              run.trigger === "manual"
                ? "Run now"
                : run.trigger === "retry"
                  ? "Retry"
                  : run.trigger === "scheduled"
                    ? "Scheduled"
                    : run.triggeringEvent?.payload.type === "external_event_received"
                      ? "Webhook"
                      : "PR merged";
            const stream = streams.data?.find((view) => view.stream.id === run.streamId);
            const repository =
              run.repositoryId === null ? undefined : repositoryNames.get(run.repositoryId);
            return (
              <RunPresentation
                key={run.id}
                status={
                  <>
                    {showWorkflowName && <strong>{run.definition.name}</strong>}
                    {run.definition.repositoryIds.length > 1 && repository && (
                      <span>{repository}</span>
                    )}
                    <Badge tone={status.tone}>{status.label}</Badge>
                    {run.needsAttention && <Badge tone="warning">Needs review</Badge>}
                  </>
                }
                when={`${trigger}${run.scheduledFor === null ? "" : ` · ${absoluteDate(run.scheduledFor)}`}`}
                revision={run.revision}
                streamId={run.streamId === currentStreamId ? null : run.streamId}
                streamTitle={stream?.stream.title ?? null}
                onSelectStream={onSelectStream}
                attention={["failed", "interrupted", "attention"].includes(run.status)}
                queuedAt={run.queuedAt}
                startedAt={run.steps[0]?.startedAt ?? null}
                finishedAt={run.finishedAt}
                actions={
                  <>
                    {review?.choices.map((choice) => (
                      <Button
                        loading={
                          dispatch.isPending &&
                          dispatch.variables.type === "answer_workflow_review" &&
                          dispatch.variables.runId === run.id &&
                          dispatch.variables.choiceId === choice.id
                        }
                        key={choice.id}
                        size="compact"
                        disabled={dispatch.isPending}
                        onClick={() => {
                          dispatch.mutate({
                            type: "answer_workflow_review",
                            runId: run.id,
                            stepIndex: run.steps.length - 1,
                            choiceId: choice.id,
                          });
                        }}
                      >
                        {choice.label}
                      </Button>
                    ))}
                    {active && run.stopRequested === null && (
                      <Button
                        loading={
                          dispatch.isPending &&
                          dispatch.variables.type === "cancel_workflow_run" &&
                          dispatch.variables.runId === run.id
                        }
                        size="compact"
                        disabled={dispatch.isPending}
                        onClick={() => {
                          dispatch.mutate({ type: "cancel_workflow_run", runId: run.id });
                        }}
                      >
                        Cancel run
                      </Button>
                    )}
                    {retryable &&
                      (typeof state === "string" ? state : state.get(run.workflowId)) !==
                        "archived" && (
                        <Button
                          loading={
                            dispatch.isPending &&
                            dispatch.variables.type === "retry_workflow_run" &&
                            dispatch.variables.runId === run.id
                          }
                          size="compact"
                          disabled={dispatch.isPending}
                          title="Run the same graph again in this stream. Earlier effects stay done."
                          onClick={() => {
                            dispatch.mutate({
                              type: "retry_workflow_run",
                              runId: run.id,
                              requestId: crypto.randomUUID(),
                            });
                          }}
                        >
                          Retry
                        </Button>
                      )}
                    {(run.finishedAt !== null || review !== null) && run.needsAttention && (
                      <Button
                        loading={
                          dispatch.isPending &&
                          dispatch.variables.type === "review_workflow_run" &&
                          dispatch.variables.runId === run.id
                        }
                        size="compact"
                        disabled={dispatch.isPending}
                        onClick={() => {
                          dispatch.mutate({ type: "review_workflow_run", runId: run.id });
                        }}
                      >
                        {review === null ? "Dismiss result" : "Dismiss review"}
                      </Button>
                    )}
                  </>
                }
              >
                {run.stopRequested !== null && active && <p>Stopping…</p>}
                {run.detail !== null && <p className="automation-run-detail">{run.detail}</p>}
                {run.reviewedAt !== null && <p>Reviewed {absoluteDate(run.reviewedAt)}</p>}
                {run.result !== null && (
                  <RunResult
                    key={`${run.id}:${String(run.needsAttention)}`}
                    text={run.result}
                    needsAttention={run.needsAttention || run.id === selectedRunId}
                  />
                )}
                <Disclosure
                  title={`Steps · ${run.steps.length}`}
                  defaultOpen={run.id === selectedRunId}
                >
                  <ol>
                    {run.steps.map((step, index) => (
                      <li key={`${step.nodeId}:${index}`}>
                        {run.definition.nodes.find((node) => node.id === step.nodeId)?.label ??
                          step.nodeId}{" "}
                        · {step.status} · {absoluteDate(step.startedAt)}
                        {step.finishedAt !== null && ` · Finished ${absoluteDate(step.finishedAt)}`}
                        {step.detail !== null && <p>{step.detail}</p>}
                      </li>
                    ))}
                  </ol>
                </Disclosure>
              </RunPresentation>
            );
          })}
        </ul>
      )}
    </div>
  );
}
