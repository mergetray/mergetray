import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useState, type ReactNode } from "react";

import { backend } from "../api";
import type { useDispatch } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { CallToAction } from "../bindings/CallToAction";
import type { NextStep } from "../bindings/NextStep";
import type { Readiness } from "../bindings/Readiness";
import type { ReadinessCategory } from "../bindings/ReadinessCategory";
import type { ReadinessCounts } from "../bindings/ReadinessCounts";
import type { SessionId } from "../bindings/SessionId";
import type { StreamId } from "../bindings/StreamId";
import type { BadgeTone } from "./Badge";
import { Button } from "./Button";
import { CautionButton } from "./CautionButton";
import { CheckIcon, LinkIcon, PersonIcon, RobotIcon } from "./Icons";
import { MergeButton } from "./MergeButton";
import { OpenOnGitHub } from "./OpenOnGitHub";
import { RequestReviewDialog } from "./RequestReviewDialog";
import { StatusDot } from "./StatusDot";

const CATEGORY_LABEL: Record<ReadinessCategory, string> = {
  needs_you: "Needs you",
  working: "Working",
  waiting: "Waiting",
  quiet: "Idle",
  done: "Archived",
};

const CATEGORY_TONE: Record<ReadinessCategory, BadgeTone> = {
  needs_you: "warning",
  working: "accent",
  waiting: "muted",
  quiet: "muted",
  done: "success",
};

interface NextMoveProps {
  readiness: Readiness;
  counts?: ReadinessCounts;
  showStatus?: boolean;
  showActors?: boolean;
  demotePrimary?: boolean;
  /** A step started a workflow run. Keep the person where they are: the run's
   *  session shows up with the stream's sessions, not on the workflow's page. */
  onWorkflowStarted: (workflowId: string, runId: string) => void;
  /** The stream view's dispatch, so a failed step shows with the view's other errors. */
  dispatch: ReturnType<typeof useDispatch>;
  onGo: (readiness: Readiness) => void;
  /** Starts the step's session, when the stream can start one with context. */
  onStart: (readiness: Readiness) => void;
  onSelectStream: (id: StreamId) => void;
  onSessionStarted: (id: SessionId) => void;
  /** Opens the commit dialog for the stream's uncommitted files. */
  onCommit: () => void;
  /** Commits everything, then merges into this main branch. */
  onCommitAndMerge: (into: string) => void;
  /** Opens the dialog that creates the stream's pull request. */
  onCreatePullRequest: () => void;
  /** Opens the dialog that commits what's here and pushes it to the pull request. */
  onUpdatePullRequest: () => void;
  /** Marks a stream done (this one, or the descendant a next action is about). */
  onMarkDone: (action: Extract<Action, { type: "set_attention" }>) => void;
  /** The stream shown, for buttons that act on it without carrying its id. */
  streamId: StreamId;
}

/** One way to take the next step: a label, and what pressing it does. */
interface Step {
  key: string;
  label: string;
  title?: string;
  external: boolean;
  run: () => void;
  loading?: boolean;
  /** Who takes the step: an agent, a person, or a check that it's ready. */
  icon?: ReactNode;
  /** A merge, shown with the repository's merge methods. */
  merge?: Extract<Action, { type: "merge_pull_request" }>;
}

/** Operations an agent carries out, marked with the robot. */
export const AGENT_OPERATIONS = new Set<Action["type"]>([
  "start_workflow_in_stream",
  "start_planning",
  "start_stream_work",
  "start_delivery",
  "start_issue_work",
  "respond_to_issue_comment",
  "start_agent_task",
  "start_local_review",
]);

/** The stream's status and available next steps beside its title. */
export function NextMove({
  readiness,
  counts = { needsYou: 0, working: 0, waiting: 0 },
  showStatus = true,
  showActors = false,
  demotePrimary = false,
  dispatch,
  onGo,
  onStart,
  onSelectStream,
  onSessionStarted,
  onWorkflowStarted,
  onMarkDone,
  onCommit,
  onCommitAndMerge,
  onCreatePullRequest,
  onUpdatePullRequest,
  streamId,
}: NextMoveProps) {
  const [reviewing, setReviewing] = useState<number | null>(null);
  const extra = [
    counts.needsYou > 0 && `${counts.needsYou} inside need${counts.needsYou === 1 ? "s" : ""} you`,
    counts.working > 0 && `${counts.working} working`,
    counts.waiting > 0 && `${counts.waiting} waiting`,
  ].filter((part): part is string => typeof part === "string");
  const target = readiness.target;
  // Actions apply to the stream the next action is about.
  const about = readiness.fromStream;

  const step = (action: CallToAction): Step => {
    switch (action.kind) {
      case "run_action": {
        const operation = action.action;
        const launching =
          operation.type === "start_agent_task" ||
          operation.type === "start_planning" ||
          operation.type === "start_stream_work" ||
          operation.type === "start_delivery" ||
          operation.type === "respond_to_issue_comment";
        const launchProvider =
          operation.type === "start_agent_task" ||
          operation.type === "start_planning" ||
          operation.type === "start_stream_work" ||
          operation.type === "start_delivery"
            ? operation.provider
            : operation.type === "respond_to_issue_comment"
              ? (operation.provider ?? null)
              : null;
        return {
          key:
            operation.type === "start_workflow_in_stream"
              ? operation.workflowId
              : operation.type === "answer_workflow_review"
                ? `${operation.type}:${operation.runId}:${String(operation.stepIndex)}:${operation.choiceId}`
                : operation.type,
          loading:
            dispatch.isPending &&
            dispatch.variables.type === operation.type &&
            (operation.type === "start_workflow_in_stream"
              ? dispatch.variables.type === "start_workflow_in_stream" &&
                dispatch.variables.workflowId === operation.workflowId
              : operation.type === "answer_workflow_review"
                ? dispatch.variables.type === "answer_workflow_review" &&
                  dispatch.variables.choiceId === operation.choiceId
                : true),
          ...(operation.type === "merge_pull_request" ? { merge: operation } : {}),
          ...(AGENT_OPERATIONS.has(operation.type)
            ? { icon: <RobotIcon /> }
            : operation.type === "mark_pull_request_ready"
              ? { icon: <CheckIcon /> }
              : {}),
          label: launching && dispatch.isPending ? "Starting…" : action.name,
          title:
            launchProvider !== null
              ? `Run with ${SESSION_PROVIDERS[launchProvider].name} using “${action.name}”`
              : showActors && AGENT_OPERATIONS.has(operation.type)
                ? "An agent runs this when you start it"
                : action.name,
          external: false,
          run: () => {
            if (operation.type === "set_attention" && operation.change.state === "done") {
              onMarkDone(operation);
              return;
            }
            dispatch.mutate(operation, {
              onSuccess: (outcome) => {
                if (outcome.type === "workflow_run_updated") {
                  // A run in a sub-stream shows with that stream's sessions.
                  if (about === null) onWorkflowStarted(outcome.run.workflowId, outcome.run.id);
                  else onGo({ ...readiness, target: { kind: "sessions" } });
                  return;
                }
                // New delivery stream: open it. Build in an Issue opens the
                // delivery stream it started, where the build runs.
                if (operation.type === "start_delivery" && outcome.type === "session_started") {
                  onSelectStream(outcome.stream.id);
                  return;
                }
                if (outcome.type === "stream_created") {
                  onSelectStream(outcome.stream.id);
                  return;
                }
                if (outcome.type !== "session_started" && outcome.type !== "session_updated")
                  return;
                if (about === null) {
                  onSessionStarted(outcome.session.id);
                  return;
                }
                onGo({
                  ...readiness,
                  target: {
                    kind: "session",
                    sessionId: outcome.session.id,
                    reviewOf: null,
                    reviewUrl: null,
                  },
                });
              },
            });
          },
        };
      }
      case "prepare_pull_request":
        return {
          key: action.kind,
          label: "Create PR",
          external: false,
          run:
            about === null
              ? onCreatePullRequest
              : () => {
                  onGo(readiness);
                },
        };
      case "update_pull_request":
        return {
          key: action.kind,
          label: "Update PR",
          external: false,
          run:
            about === null
              ? onUpdatePullRequest
              : () => {
                  onGo(readiness);
                },
        };
      case "commit":
        return {
          key: action.kind,
          label: "Commit",
          external: false,
          run:
            about === null
              ? onCommit
              : () => {
                  onGo(readiness);
                },
        };
      case "commit_and_merge":
        return {
          key: action.kind,
          label: `Commit and merge into ${action.into}`,
          external: false,
          run:
            about === null
              ? () => {
                  onCommitAndMerge(action.into);
                }
              : () => {
                  onGo(readiness);
                },
        };
      case "open_pull_request":
        return {
          key: action.kind,
          label: `Open #${String(action.number)}`,
          external: true,
          run: () => void backend.openUrl(action.url),
        };
      case "request_review":
        return {
          key: action.kind,
          label: "Request review",
          icon: <PersonIcon />,
          external: false,
          run: () => {
            setReviewing(action.number);
          },
        };
      case "open_issue_comment":
        return {
          key: action.kind,
          label: "Reply",
          title: `Answer on GitHub, on #${String(action.number)}`,
          external: true,
          run: () => void backend.openUrl(action.url),
        };
      case "open_stream":
        return {
          key: action.kind,
          label: action.name,
          external: false,
          run: () => {
            onSelectStream(action.streamId);
          },
        };
      case "open_place":
        return {
          key: action.kind,
          label: action.name,
          external: false,
          run: () => {
            onGo(readiness);
          },
        };
      case "open_workflow_run":
      case "open_session":
      case "start_session":
        return {
          key: action.kind,
          label:
            action.kind === "open_workflow_run"
              ? "Review result"
              : action.kind === "open_session"
                ? "Open session"
                : "Start a session",
          external: false,
          run: () => {
            if (action.kind === "start_session" && about === null) onStart(readiness);
            else onGo(readiness);
          },
        };
    }
  };
  const steps = readiness.actions.map(({ action, primary, unavailable, caution }: NextStep) => ({
    ...step(action),
    primary,
    unavailable,
    caution,
  }));

  return (
    <div
      className={`next-move next-${readiness.category} rule-${readiness.rule}`}
      role="group"
      aria-label={showStatus ? "Next move" : "Actions"}
    >
      {showStatus && (
        <span className="next-move-status">
          <StatusDot tone={CATEGORY_TONE[readiness.category]} />
          <span className="next-move-state">{CATEGORY_LABEL[readiness.category]}</span>
          <span className="next-move-sep" aria-hidden>
            ·
          </span>
          <span className="next-move-label" title={readiness.nextAction}>
            <span className="next-move-text">{readiness.nextAction}</span>
          </span>
          {target.kind === "pull_request" && (
            <OpenOnGitHub number={target.number} url={target.url} />
          )}
          {about !== null && (
            <span className="next-move-about">
              in{" "}
              <Button
                variant="link"
                onClick={() => {
                  onSelectStream(about.id);
                }}
              >
                {about.title}
              </Button>
            </span>
          )}
          {extra.length > 0 && <span className="next-move-extra">{extra.join(" · ")}</span>}
        </span>
      )}
      {steps.map((item) =>
        item.merge !== undefined ? (
          <MergeButton
            key={item.key}
            action={item.merge}
            primary={item.primary && !demotePrimary}
            mergeQueue={target.kind === "pull_request" && target.mergeQueueEnabled}
            disabled={dispatch.isPending || item.unavailable !== null}
            {...(item.unavailable === null ? {} : { title: item.unavailable })}
            loading={item.loading ?? false}
            caution={item.caution}
            onUpdatePullRequest={onUpdatePullRequest}
            onMerge={(action) => {
              dispatch.mutate(action);
            }}
          />
        ) : (
          <CautionButton
            key={item.key}
            caution={item.caution}
            variant={item.primary && !demotePrimary ? "solid" : "outline"}
            size="standard"
            disabled={dispatch.isPending || item.unavailable !== null}
            loading={item.loading ?? false}
            iconLeft={item.icon ?? (showActors ? <PersonIcon /> : undefined)}
            iconRight={item.external ? <LinkIcon /> : undefined}
            onClick={item.run}
            {...((item.unavailable ?? item.title) === undefined
              ? {}
              : { title: item.unavailable ?? item.title })}
          >
            {item.label}
          </CautionButton>
        ),
      )}
      {reviewing !== null && (
        <RequestReviewDialog
          streamId={about?.id ?? streamId}
          number={reviewing}
          onClose={() => {
            setReviewing(null);
          }}
        />
      )}
    </div>
  );
}
