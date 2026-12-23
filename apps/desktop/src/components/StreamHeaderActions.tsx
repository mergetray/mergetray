import { useLayoutEffect, useRef, useState, type ReactNode } from "react";

import { backend } from "../api";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { Readiness } from "../bindings/Readiness";
import type { ReadinessCategory } from "../bindings/ReadinessCategory";
import type { ReadinessCounts } from "../bindings/ReadinessCounts";
import type { SessionId } from "../bindings/SessionId";
import type { StreamId } from "../bindings/StreamId";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import type { BadgeTone } from "./Badge";
import { Button } from "./Button";
import { LinkIcon, PersonIcon, RobotIcon } from "./Icons";
import { Menu } from "./Menu";
import { MergeButton, type MergeAction } from "./MergeButton";
import { RequestReviewDialog } from "./RequestReviewDialog";
import { StatusDot, StatusSpinner } from "./StatusDot";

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

export interface StreamActionDispatch {
  isPending: boolean;
  variables: Action | undefined;
  mutate: (
    action: Action,
    options?: {
      onSuccess?: (outcome: ActionOutcome) => void;
    },
  ) => void;
}

interface StreamHeaderActionsProps {
  streamId: StreamId;
  readiness: Readiness;
  counts?: ReadinessCounts;
  actions: readonly StreamWorkflowAction[];
  /** Session whose approval/question card is already visible in the workspace. */
  visibleSessionId?: SessionId | null;
  dispatch: StreamActionDispatch;
  onSelectStream: (id: StreamId) => void;
  onSessionStarted: (id: SessionId) => void;
  onWorkflowStarted: (workflowId: string, runId: string) => void;
  onCommit: () => void;
  onCreatePullRequest: () => void;
  onUpdatePullRequest: () => void;
  onMarkDone: (action: Extract<Action, { type: "set_attention" }>) => void;
  onGo: (readiness: Readiness) => void;
}

function actionTitle(item: StreamWorkflowAction): string | undefined {
  if (item.unavailable !== null) return item.unavailable;
  const parts: string[] = [];
  if (item.source.kind === "state_action") {
    parts.push(`When: ${item.source.stateLabel}`);
  }
  if (item.provider !== null) {
    parts.push(`Runs with ${SESSION_PROVIDERS[item.provider].name}`);
  }
  return parts.length > 0 ? parts.join(" · ") : undefined;
}

function isActionLoading(item: StreamWorkflowAction, dispatch: StreamActionDispatch): boolean {
  if (!dispatch.isPending || dispatch.variables === undefined || item.action.kind !== "run_action")
    return false;
  const op = item.action.action;
  if (dispatch.variables.type !== op.type) return false;
  if (op.type === "continue_stream_run" && dispatch.variables.type === "continue_stream_run") {
    return JSON.stringify(op.choice) === JSON.stringify(dispatch.variables.choice);
  }
  if (
    op.type === "start_workflow_in_stream" &&
    dispatch.variables.type === "start_workflow_in_stream"
  ) {
    return op.workflowId === dispatch.variables.workflowId;
  }
  return true;
}

function isAmbientHeaderAction(item: StreamWorkflowAction): boolean {
  return item.source.kind === "state_action" && item.source.state === "pr_branch_update_available";
}

function findPrimaryMerge(
  readiness: Readiness,
  actions: readonly StreamWorkflowAction[],
): {
  action: MergeAction;
  unavailable: string | null;
  caution: string | null;
  mergeQueue: boolean;
} | null {
  const hasInterrupt = actions.some((item) => item.source.kind === "interrupt");
  if (hasInterrupt || readiness.fromStream !== null) return null;
  for (const step of readiness.actions) {
    if (
      step.primary &&
      step.action.kind === "run_action" &&
      step.action.action.type === "merge_pull_request"
    ) {
      return {
        action: step.action.action,
        unavailable: step.unavailable,
        caution: step.caution,
        mergeQueue: readiness.target.kind === "pull_request" && readiness.target.mergeQueueEnabled,
      };
    }
  }
  return null;
}

/**
 * The stream's own open pull request when Merge isn't the primary step. If
 * GitHub could merge it now (no blocker, not waiting on checks), Merge is an
 * enabled outline button beside the recommended step. Otherwise it shows
 * disabled until it can merge, and spins only while something is in progress
 * (checks running, or an agent or workflow working), not while it waits on
 * you or a reviewer.
 */
function findSecondaryMerge(
  readiness: Readiness,
  actions: readonly StreamWorkflowAction[],
):
  | { kind: "available"; action: MergeAction; caution: string | null; mergeQueue: boolean }
  | { kind: "pending"; action: MergeAction; reason: string; working: boolean }
  | null {
  const hasInterrupt = actions.some((item) => item.source.kind === "interrupt");
  if (hasInterrupt || readiness.fromStream !== null) return null;
  for (const step of readiness.actions) {
    if (step.action.kind === "run_action" && step.action.action.type === "merge_pull_request") {
      if (step.unavailable === null && !step.action.action.whenReady) {
        return {
          kind: "available",
          action: step.action.action,
          caution: step.caution,
          mergeQueue:
            readiness.target.kind === "pull_request" && readiness.target.mergeQueueEnabled,
        };
      }
      const menu =
        readiness.target.kind === "pull_request"
          ? `the PR #${String(readiness.target.number)} menu`
          : "the PR menu";
      const reason = step.unavailable ?? `${readiness.nextAction}. Merge when ready is in ${menu}.`;
      return {
        kind: "pending",
        // It's disabled, so it reads Merge, not Merge when ready.
        action: { ...step.action.action, whenReady: false },
        reason,
        working: readiness.rule === "pr_checks_pending" || readiness.category === "working",
      };
    }
  }
  return null;
}

/** Posting review replies, when that's the stream's next step. */
function findPostReplies(readiness: Readiness, actions: readonly StreamWorkflowAction[]) {
  const hasInterrupt = actions.some((item) => item.source.kind === "interrupt");
  if (hasInterrupt || readiness.fromStream !== null) return null;
  for (const { action } of readiness.actions) {
    if (action.kind === "run_action" && action.action.type === "sync_review_comments_to_github") {
      return { label: action.name, action: action.action };
    }
  }
  return null;
}

/** How many workflow actions show inline: one beside a Merge button, else two. */
function inlineActionLimit(readiness: Readiness, actions: readonly StreamWorkflowAction[]): number {
  const merge =
    findPrimaryMerge(readiness, actions) !== null ||
    findSecondaryMerge(readiness, actions) !== null;
  return merge ? 1 : 2;
}

function isDemotedVisibleSessionAction(
  item: StreamWorkflowAction,
  visibleSessionId: SessionId | null | undefined,
): boolean {
  return (
    visibleSessionId != null &&
    item.source.kind === "interrupt" &&
    item.action.kind === "open_session" &&
    item.action.sessionId === visibleSessionId
  );
}

/** Whether the stream header currently displays a solid primary CTA. */
export function headerHasPrimaryAction(
  readiness: Readiness,
  actions: readonly StreamWorkflowAction[],
  visibleSessionId?: SessionId | null,
): boolean {
  const primaryMerge = findPrimaryMerge(readiness, actions);
  if (primaryMerge !== null || findPostReplies(readiness, actions) !== null) return true;
  const prominent = actions.filter((item) => !isAmbientHeaderAction(item));
  const inline = prominent.slice(0, inlineActionLimit(readiness, actions));
  return inline.some(
    (item) => item.primary && !isDemotedVisibleSessionAction(item, visibleSessionId),
  );
}

/** Minimum width for the next-move label before hiding the detail cleanly. */
const MIN_DETAIL_PX = 56;

/**
 * Single unified stream header action strip: status dot + compact summary,
 * followed by Merge (solid when the PR is ready to merge, outline when GitHub
 * could merge but another step comes first, disabled until then), the top
 * active actions from `detail.attachedWorkflow.actions`, and an overflow menu
 * for any additional or ambient choices.
 */
export function StreamHeaderActions({
  streamId,
  readiness,
  counts = { needsYou: 0, working: 0, waiting: 0 },
  actions,
  visibleSessionId = null,
  dispatch,
  onSelectStream,
  onSessionStarted,
  onWorkflowStarted,
  onCommit,
  onCreatePullRequest,
  onUpdatePullRequest,
  onMarkDone,
  onGo,
}: StreamHeaderActionsProps) {
  const [reviewing, setReviewing] = useState<number | null>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const badgeRef = useRef<HTMLSpanElement>(null);
  const [hideDetail, setHideDetail] = useState(false);

  const extra = [
    counts.needsYou > 0 && `${counts.needsYou} inside need${counts.needsYou === 1 ? "s" : ""} you`,
    counts.working > 0 && `${counts.working} working`,
    counts.waiting > 0 && `${counts.waiting} waiting`,
  ].filter((part): part is string => typeof part === "string");

  const target = readiness.target;
  const about = readiness.fromStream;

  const working = readiness.category === "working";
  const shimmer = working ? " next-move-shimmer" : "";
  const isLink = target.kind === "pull_request";
  // A planned stream reads "Continue planning or [Build it]": the label leads
  // into its build button. The sidebar keeps the full next action.
  const planningChoice =
    readiness.rule === "planning" &&
    readiness.nextAction.startsWith("Continue planning or ") &&
    actions.some((action) => !isAmbientHeaderAction(action));

  let label: ReactNode = readiness.nextAction;
  if (target.kind === "pull_request") {
    // The shimmer clips its gradient to text, so it goes on the span that holds the text,
    // not on a wrapper around the button.
    label = (
      <button
        type="button"
        className="next-move-link"
        title="Open on GitHub"
        onClick={() => void backend.openUrl(target.url)}
      >
        <span className={`next-move-link-text${shimmer}`}>{readiness.nextAction}</span>
        <LinkIcon />
      </button>
    );
  }

  const runAction = (item: StreamWorkflowAction) => {
    const cta = item.action;
    switch (cta.kind) {
      case "run_action": {
        const operation = cta.action;
        if (operation.type === "set_attention" && operation.change.state === "done") {
          onMarkDone(operation);
          return;
        }
        dispatch.mutate(operation, {
          onSuccess: (outcome) => {
            if (outcome.type === "workflow_run_updated") {
              onWorkflowStarted(outcome.run.workflowId, outcome.run.id);
              return;
            }
            // New delivery stream: open it. Build in an Issue opens the
            // delivery stream it started, where the build runs.
            if (outcome.type === "stream_created") {
              onSelectStream(outcome.stream.id);
              return;
            }
            if (operation.type === "start_delivery" && outcome.type === "session_started") {
              onSelectStream(outcome.stream.id);
              return;
            }
            if (outcome.type === "session_started" || outcome.type === "session_updated") {
              onSessionStarted(outcome.session.id);
            }
          },
        });
        return;
      }
      case "prepare_pull_request":
        onCreatePullRequest();
        return;
      case "update_pull_request":
        onUpdatePullRequest();
        return;
      case "commit":
        onCommit();
        return;
      case "open_pull_request":
        void backend.openUrl(cta.url);
        return;
      case "request_review":
        setReviewing(cta.number);
        return;
      case "open_issue_comment":
        void backend.openUrl(cta.url);
        return;
      case "open_session":
        onSessionStarted(cta.sessionId);
        return;
      case "open_stream":
        onSelectStream(cta.streamId);
        return;
      case "open_workflow_run":
      case "start_session":
        onGo(readiness);
        return;
    }
  };

  const primaryMerge = findPrimaryMerge(readiness, actions);
  const secondaryMerge = primaryMerge === null ? findSecondaryMerge(readiness, actions) : null;
  const secondaryMergeKind = secondaryMerge?.kind ?? null;
  const postReplies = findPostReplies(readiness, actions);
  const prominent = actions.filter((item) => !isAmbientHeaderAction(item));
  const ambient = actions.filter(isAmbientHeaderAction);
  const inlineLimit =
    primaryMerge === null && secondaryMerge === null && postReplies === null ? 2 : 1;
  const inline = prominent.slice(0, inlineLimit);
  const overflow = [...prominent.slice(inlineLimit), ...ambient];

  // Hide the separator + detail label cleanly when remaining space is too tight for readable text,
  // so the Needs you badge never clips and no orphan middot appears.
  useLayoutEffect(() => {
    const el = containerRef.current;
    const badge = badgeRef.current;
    if (el === null || badge === null) return;
    const measure = () => {
      if (el.clientWidth === 0) return;
      const style = getComputedStyle(el);
      const padding = parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
      const gap = parseFloat(style.columnGap || style.gap) || 10;
      const fixedChildren = [...el.children].filter(
        (child): child is HTMLElement =>
          child instanceof HTMLElement && !child.classList.contains("next-move-status"),
      );
      const fixedWidth = fixedChildren.reduce((sum, child) => sum + child.offsetWidth, 0);
      const totalGaps = gap * fixedChildren.length;
      const availableForDetail =
        el.clientWidth - padding - badge.offsetWidth - fixedWidth - totalGaps;
      setHideDetail(availableForDetail < MIN_DETAIL_PX);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => {
      observer.disconnect();
    };
  }, [
    readiness.category,
    readiness.nextAction,
    inline.length,
    overflow.length,
    primaryMerge,
    secondaryMergeKind,
    postReplies?.label,
  ]);

  return (
    <div
      ref={containerRef}
      className={`next-move next-${readiness.category} rule-${readiness.rule}`}
      data-hide-detail={hideDetail ? "true" : undefined}
      role="group"
      aria-label="Stream actions"
    >
      <span className="next-move-status">
        <span
          ref={badgeRef}
          className="next-move-badge"
          title={hideDetail ? readiness.nextAction : undefined}
        >
          {working ? <StatusSpinner /> : <StatusDot tone={CATEGORY_TONE[readiness.category]} />}
          <span className={`next-move-state${shimmer}`}>{CATEGORY_LABEL[readiness.category]}</span>
        </span>
        {!hideDetail && (
          <span className="next-move-detail">
            <span className="next-move-sep" aria-hidden>
              ·
            </span>
            <span
              className={`next-move-label${isLink ? "" : shimmer}`}
              title={readiness.nextAction}
            >
              {planningChoice ? "Continue planning or" : label}
            </span>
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
      </span>

      {primaryMerge !== null && (
        <MergeButton
          action={primaryMerge.action}
          primary
          mergeQueue={primaryMerge.mergeQueue}
          disabled={dispatch.isPending || primaryMerge.unavailable !== null}
          {...(primaryMerge.unavailable === null ? {} : { title: primaryMerge.unavailable })}
          loading={dispatch.isPending && dispatch.variables?.type === "merge_pull_request"}
          caution={primaryMerge.caution}
          onUpdatePullRequest={onUpdatePullRequest}
          onMerge={(action) => {
            dispatch.mutate(action);
          }}
        />
      )}

      {secondaryMerge?.kind === "available" && (
        <MergeButton
          action={secondaryMerge.action}
          mergeQueue={secondaryMerge.mergeQueue}
          disabled={dispatch.isPending}
          loading={dispatch.isPending && dispatch.variables?.type === "merge_pull_request"}
          caution={secondaryMerge.caution}
          onUpdatePullRequest={onUpdatePullRequest}
          onMerge={(action) => {
            dispatch.mutate(action);
          }}
        />
      )}

      {secondaryMerge?.kind === "pending" && (
        <MergeButton
          action={secondaryMerge.action}
          disabled
          title={secondaryMerge.reason}
          loading={secondaryMerge.working}
          onMerge={() => undefined}
        />
      )}

      {postReplies !== null && (
        <Button
          variant="solid"
          size="standard"
          disabled={dispatch.isPending}
          loading={
            dispatch.isPending && dispatch.variables?.type === "sync_review_comments_to_github"
          }
          iconLeft={<PersonIcon />}
          onClick={() => {
            dispatch.mutate(postReplies.action);
          }}
        >
          {postReplies.label}
        </Button>
      )}

      {inline.map((item) => {
        const title = actionTitle(item);
        const icon =
          item.provider !== null || item.source.kind === "state_action" ? (
            <RobotIcon />
          ) : (
            <PersonIcon />
          );
        const solid =
          item.primary &&
          primaryMerge === null &&
          postReplies === null &&
          !isDemotedVisibleSessionAction(item, visibleSessionId);
        return (
          <Button
            key={item.id}
            variant={solid ? "solid" : "outline"}
            size="standard"
            disabled={dispatch.isPending || item.unavailable !== null}
            loading={isActionLoading(item, dispatch)}
            iconLeft={icon}
            {...(title === undefined ? {} : { title })}
            onClick={() => {
              runAction(item);
            }}
          >
            {item.label}
          </Button>
        );
      })}

      {overflow.length > 0 && (
        <Menu
          label={`More (+${String(overflow.length)})`}
          size="standard"
          variant="outline"
          disabled={dispatch.isPending}
          items={overflow.map((item) => {
            const description =
              item.unavailable ??
              (item.source.kind === "state_action" ? item.source.stateLabel : undefined);
            return {
              label: item.label,
              ...(description === undefined ? {} : { description }),
              disabled: item.unavailable !== null,
              onSelect: () => {
                runAction(item);
              },
            };
          })}
        />
      )}

      {reviewing !== null && (
        <RequestReviewDialog
          streamId={streamId}
          number={reviewing}
          onClose={() => {
            setReviewing(null);
          }}
        />
      )}
    </div>
  );
}
