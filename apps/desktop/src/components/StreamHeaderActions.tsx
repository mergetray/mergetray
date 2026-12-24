import { useLayoutEffect, useRef, useState } from "react";

import { backend } from "../api";
import { useMergeMethods } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { Readiness } from "../bindings/Readiness";
import type { ReadinessCategory } from "../bindings/ReadinessCategory";
import type { ReadinessCounts } from "../bindings/ReadinessCounts";
import type { SessionId } from "../bindings/SessionId";
import type { StreamId } from "../bindings/StreamId";
import type { StreamPlace } from "../bindings/StreamPlace";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import { mergeButtonState } from "../lib/mergeButton";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import type { BadgeTone } from "./Badge";
import { Button } from "./Button";
import { LinkIcon, PersonIcon, RobotIcon } from "./Icons";
import { Menu, type MenuEntry } from "./Menu";
import { MergeButton, MergeCautionModal, type MergeAction } from "./MergeButton";
import { AGENT_OPERATIONS } from "./NextMove";
import { OpenOnGitHub } from "./OpenOnGitHub";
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
  /** Shows where the next step is done, when no button can do it. */
  onOpenPlace: (place: StreamPlace) => void;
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

/** An agent takes it, rather than you. */
function isAgentAction(item: StreamWorkflowAction): boolean {
  if (item.provider !== null || item.source.kind === "state_action") return true;
  if (item.source.kind !== "next_step" || item.action.kind !== "run_action") return false;
  const operation = item.action.action.type;
  return operation === "continue_stream_run" || AGENT_OPERATIONS.has(operation);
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
 * The stream's own open pull request when Merge isn't the next step. It goes
 * under More, so the header has one obvious next action: enabled when GitHub
 * could merge it (or merge it once checks pass), otherwise disabled with why.
 */
function findOtherMerge(
  readiness: Readiness,
  actions: readonly StreamWorkflowAction[],
): { action: MergeAction; unavailable: string | null; caution: string | null } | null {
  const hasInterrupt = actions.some((item) => item.source.kind === "interrupt");
  if (hasInterrupt || readiness.fromStream !== null) return null;
  for (const step of readiness.actions) {
    if (step.action.kind === "run_action" && step.action.action.type === "merge_pull_request") {
      return {
        action: step.action.action,
        unavailable: step.unavailable,
        caution: step.caution,
      };
    }
  }
  return null;
}

/** How many workflow actions show inline: none beside a leading Merge, else two. */
function inlineActionLimit(readiness: Readiness, actions: readonly StreamWorkflowAction[]): number {
  return findPrimaryMerge(readiness, actions) === null ? 2 : 0;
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
  if (primaryMerge !== null) return true;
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
 * then one obvious next action: Merge when it's time to merge, otherwise the
 * top active actions from `detail.attachedWorkflow.actions` (the primary one
 * first). Everything else, including Merge when another step comes first,
 * is in the More menu.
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
  onOpenPlace,
}: StreamHeaderActionsProps) {
  const [reviewing, setReviewing] = useState<number | null>(null);
  const [confirmingMerge, setConfirmingMerge] = useState(false);
  const containerRef = useRef<HTMLDivElement>(null);
  const badgeRef = useRef<HTMLSpanElement>(null);
  const [hideDetail, setHideDetail] = useState(false);
  // Kept while the detail is hidden, so hiding it doesn't make room to show it.
  const linkWidth = useRef(0);

  const extra = [
    counts.needsYou > 0 && `${counts.needsYou} inside need${counts.needsYou === 1 ? "s" : ""} you`,
    counts.working > 0 && `${counts.working} working`,
    counts.waiting > 0 && `${counts.waiting} waiting`,
  ].filter((part): part is string => typeof part === "string");

  const target = readiness.target;
  const about = readiness.fromStream;

  const working = readiness.category === "working";
  const shimmer = working ? " next-move-shimmer" : "";
  // A planned stream reads "Continue planning or [Build it]": the label leads
  // into its build button. The sidebar keeps the full next action.
  const planningChoice =
    readiness.rule === "planning" &&
    readiness.nextAction.startsWith("Continue planning or ") &&
    actions.some((action) => !isAmbientHeaderAction(action));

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
      case "open_place":
        onOpenPlace(cta.place);
        return;
      case "open_workflow_run":
      case "start_session":
        onGo(readiness);
        return;
    }
  };

  const primaryMerge = findPrimaryMerge(readiness, actions);
  const otherMerge = primaryMerge === null ? findOtherMerge(readiness, actions) : null;
  const mergeMethods = useMergeMethods(streamId, otherMerge !== null);
  // Labeled and held like the Merge button: it waits for checks where
  // GitHub can't merge when ready.
  const otherMergeState =
    otherMerge === null
      ? null
      : mergeButtonState(
          otherMerge.action.whenReady,
          mergeMethods.data,
          readiness.target.kind === "pull_request" && readiness.target.mergeQueueEnabled,
        );
  const otherMergeUnavailable =
    otherMerge?.unavailable ?? (otherMergeState?.waiting === true ? otherMergeState.hint : null);
  const prominent = actions.filter((item) => !isAmbientHeaderAction(item));
  const ambient = actions.filter(isAmbientHeaderAction);
  const inlineLimit = inlineActionLimit(readiness, actions);
  const inline = prominent.slice(0, inlineLimit);
  const overflow = [...prominent.slice(inlineLimit), ...ambient];
  // The caution dialog belongs to this Merge. If a refresh drops it, its
  // caution, or makes it unavailable while the dialog is open, close the
  // dialog for good, so it can't confirm a merge the menu shows as disabled
  // or reopen by itself when a caution comes back later.
  if (confirmingMerge && (otherMerge?.caution == null || otherMergeUnavailable !== null)) {
    setConfirmingMerge(false);
  }
  const mergeAnyway = (action: MergeAction) => {
    if (otherMerge?.caution == null) dispatch.mutate(action);
    else setConfirmingMerge(true);
  };
  const overflowItems: MenuEntry[] = [
    ...overflow.map((item) => {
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
    }),
    ...(otherMerge === null || otherMergeState === null
      ? []
      : [
          {
            label: otherMergeState.label,
            ...(otherMergeUnavailable === null ? {} : { description: otherMergeUnavailable }),
            disabled: otherMergeUnavailable !== null,
            onSelect: () => {
              mergeAnyway(otherMerge.action);
            },
          },
        ]),
  ];
  // Not beside a button that already opens it.
  const github =
    target.kind === "pull_request" &&
    !inline.some((item) => item.action.kind === "open_pull_request")
      ? target
      : null;

  const hasLink = github !== null;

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
      const link = el.querySelector(".next-move-link");
      if (link instanceof HTMLElement) linkWidth.current = link.offsetWidth + gap;
      const linkRoom = hasLink ? linkWidth.current : 0;
      setHideDetail(availableForDetail < MIN_DETAIL_PX + linkRoom);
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
    otherMerge,
    hasLink,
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
            <span className="next-move-label" title={readiness.nextAction}>
              <span className={`next-move-text${shimmer}`}>
                {planningChoice ? "Continue planning or" : readiness.nextAction}
              </span>
            </span>
            {github !== null && <OpenOnGitHub number={github.number} url={github.url} />}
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

      {inline.map((item) => {
        const title = actionTitle(item);
        const icon = isAgentAction(item) ? <RobotIcon /> : <PersonIcon />;
        const external =
          item.action.kind === "open_pull_request" || item.action.kind === "open_issue_comment";
        const solid =
          item.primary &&
          primaryMerge === null &&
          !isDemotedVisibleSessionAction(item, visibleSessionId);
        return (
          <Button
            key={item.id}
            variant={solid ? "solid" : "outline"}
            size="standard"
            disabled={dispatch.isPending || item.unavailable !== null}
            loading={isActionLoading(item, dispatch)}
            iconLeft={icon}
            iconRight={external ? <LinkIcon /> : undefined}
            {...(title === undefined ? {} : { title })}
            onClick={() => {
              runAction(item);
            }}
          >
            {item.label}
          </Button>
        );
      })}

      {overflowItems.length > 0 && (
        <Menu
          label={`More (+${String(overflowItems.length)})`}
          size="standard"
          variant="outline"
          disabled={dispatch.isPending}
          items={overflowItems}
        />
      )}

      {confirmingMerge && otherMerge?.caution != null && (
        <MergeCautionModal
          caution={otherMerge.caution}
          onCancel={() => {
            setConfirmingMerge(false);
          }}
          onMerge={() => {
            // The current action, not one captured when the dialog opened:
            // `whenReady` may have changed since.
            dispatch.mutate({ ...otherMerge.action, leaveLocalWork: true });
            setConfirmingMerge(false);
          }}
          onUpdatePullRequest={() => {
            setConfirmingMerge(false);
            onUpdatePullRequest();
          }}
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
