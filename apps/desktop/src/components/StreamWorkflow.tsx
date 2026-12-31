import { isValidElement, useState, type ComponentProps, type ReactNode } from "react";

import { apiErrorOf, backend } from "../api";
import { useStreamWorkflowRuns } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { CallToAction } from "../bindings/CallToAction";
import type { RuleId } from "../bindings/RuleId";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { WorkflowSessionActivity } from "../bindings/WorkflowSessionActivity";
import type { StreamWorkflowStage } from "../bindings/StreamWorkflowStage";
import type { ReadinessCategory } from "../bindings/ReadinessCategory";
import type { StreamWorkflowTemplate } from "../bindings/StreamWorkflowTemplate";
import type { WorkflowRun } from "../bindings/WorkflowRun";
import { eventLabel } from "../lib/activity";
import { relativeTime } from "../lib/format";
import { canChooseWorkflow } from "../lib/workflowChoice";
import { AttachedWorkflow, AttachedWorkflowPanel, type MergeStep } from "./AttachedWorkflow";
import { Button } from "./Button";
import { CheckoutPullRequest, uncheckedPullRequest } from "./CheckoutPullRequest";
import { ErrorNotice } from "./ErrorNotice";
import { ArrowLeftIcon, ClockIcon, PersonIcon, RobotIcon } from "./Icons";
import { NextMove } from "./NextMove";
import { Notice } from "./Notice";
import { RadioGroup } from "./RadioGroup";
import { RoutineWorkflow, shouldShowRoutineWorkflow } from "./RoutineWorkflow";
import { StreamSection } from "./StreamSection";

import { StreamWorkflowDock } from "./workflow/StreamWorkflowDock";
import {
  StageActors,
  StreamWorkflowGraph,
  STAGE_LABEL,
  WORKFLOW_TITLE,
  fallbackStage,
  stageDetail,
  stageLabel,
  type StageId,
} from "./workflow/StreamWorkflowGraph";

const ACTIVITY = new Set([
  "environment_pulled",
  "stream_workflow_changed",
  "environment_created",
  "pull_request_attached",
  "pull_request_changed",
  "code_review_changed",
  "agent_review_posted",
  "session_turn_finished",
  "workflow_run_changed",
]);

const SESSION_ACTIVITY: Record<WorkflowSessionActivity, string> = {
  planning: "The latest session turn appears to be planning.",
  implementing: "The latest session turn appears to be implementing or validating changes.",
  build_complete: "The latest session suggests these changes are ready for review.",
  review_requested: "The latest session turn asks to hand off the change for review.",
  informal_review: "The latest session turn appears to be an informal review.",
  revising_pull_request: "The latest session turn appears to be revising this pull request.",
};

const LOCAL_RULES = new Set<RuleId>([
  "worktree_broken",
  "local_comments_open",
  "local_review_available",
  "local_re_review_available",
  "pr_ready_to_create",
  "local_ready_to_commit",
  "local_ready_to_merge",
]);

// A pending item may offer an action already present in Next Up. Use the
// operation, so different labels for the same action still yield one button.
function actionKey(action: CallToAction) {
  if (action.kind !== "run_action") return JSON.stringify(action);
  if (action.action.type === "merge_pull_request") return action.action.type;
  return JSON.stringify(action.action);
}

function AttachWorkflow({
  detail,
  dispatch,
  template,
  onTemplate,
  demotePrimary = false,
}: {
  detail: StreamDetail;
  dispatch: ComponentProps<typeof NextMove>["dispatch"];
  template: StreamWorkflowTemplate;
  onTemplate: (template: StreamWorkflowTemplate) => void;
  demotePrimary?: boolean;
}) {
  const workflow = detail.streamWorkflow;
  const [selected, setSelected] = useState<StreamWorkflowStage | null>(null);
  const starts = template === "deliver" ? workflow.deliverStarts : workflow.reviewStarts;
  const suggested = starts[0];
  const stage = selected !== null && starts.includes(selected) ? selected : suggested;

  return (
    <>
      <h2 className="stream-workflow-heading">Choose a workflow</h2>
      <form
        className="stream-workflow-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (stage === undefined || dispatch.isPending) return;
          dispatch.mutate({
            type: "set_stream_workflow",
            streamId: detail.summary.stream.id,
            template,
            stage,
            expectedStage: null,
            expectedHead: stage === "share" ? (detail.pullRequest?.snapshot.headSha ?? null) : null,
          });
        }}
      >
        <fieldset>
          <legend>Template</legend>
          <RadioGroup
            label="Template"
            className="flex-col"
            value={template}
            onChange={(value) => {
              onTemplate(value);
              setSelected(null);
            }}
            options={(["deliver", "review"] as const).map((value) => ({
              value,
              label: WORKFLOW_TITLE[value],
            }))}
          />
        </fieldset>
        <fieldset>
          <legend>Start at</legend>
          {stage !== undefined && (
            <RadioGroup
              label="Start at"
              className="flex-col"
              value={stage}
              onChange={setSelected}
              options={starts.map((value) => ({
                value,
                label: STAGE_LABEL[value],
                ...(value === suggested && { description: "Suggested" }),
              }))}
            />
          )}
          {starts.length === 0 && (
            <p className="detail-empty">
              {template === "review"
                ? "This workflow needs an open teammate PR."
                : "This workflow is for a change you’re delivering."}
            </p>
          )}
        </fieldset>
        <Button
          type="submit"
          variant={demotePrimary ? "outline" : "solid"}
          disabled={stage === undefined || dispatch.isPending}
        >
          Attach workflow
        </Button>
      </form>
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </>
  );
}

/** The selected stage: what it is and who acts. */
function StageSummary({
  stage,
  label,
  badge,
}: {
  stage: StageId;
  label: string;
  badge?: ReactNode;
}) {
  return (
    <header className="stream-workflow-stage">
      <div className="stream-workflow-title">
        <h2 className="stream-workflow-heading">{label}</h2>
        {badge}
      </div>
      <p className="stream-workflow-detail">{stageDetail(stage)}</p>
      <StageActors stage={stage} />
    </header>
  );
}

/** Who moves next, in one line. */
function Mover({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <p className="stream-workflow-mover">
      {icon}
      <span>{children}</span>
    </p>
  );
}

const CATEGORY_ICON: Record<ReadinessCategory, ReactNode> = {
  needs_you: <PersonIcon />,
  working: <RobotIcon />,
  waiting: <ClockIcon />,
  quiet: <PersonIcon />,
  done: <PersonIcon />,
};

const DECISION_LABEL: Partial<Record<StreamWorkflowStage, string>> = {
  share: "Done testing locally",
  finished: "Finish review",
  implement: "Build it yourself",
};

type Navigation = Omit<
  ComponentProps<typeof NextMove>,
  "readiness" | "counts" | "showStatus" | "showActors"
>;

interface StreamWorkflowProps {
  detail: StreamDetail;
  navigation: Navigation;
  demotePrimary?: boolean;
  onShowCode: () => void;
  onNewSession: () => void;
  onRunChecks: () => void;
}

/**
 * The stream's attached workflow. Without one, and for someone else's pull
 * request, the stream's tracked stage instead.
 */
export function StreamWorkflow(props: StreamWorkflowProps) {
  const { detail, navigation } = props;
  const { dispatch } = navigation;
  const { run } = detail.attachedWorkflow;
  const reviewing = detail.streamWorkflow.suggestedTemplate === "review";
  const runs = useStreamWorkflowRuns(detail.summary.stream.id);
  const active = detail.summary.status.execution.find((item) =>
    ["starting", "working", "waiting_for_approval", "waiting_for_input"].includes(item.state),
  );
  const activeRun = runs.data?.find(
    (item) => item.status === "queued" || item.status === "preparing" || item.status === "running",
  );
  const busy = active !== undefined || activeRun !== undefined;
  const needsInput =
    active?.state === "waiting_for_approval" || active?.state === "waiting_for_input";
  const { readiness } = detail.summary;
  const build =
    readiness.fromStream === null
      ? readiness.actions.find(
          ({ action }) =>
            action.kind === "run_action" && action.action.type === "start_stream_work",
        )
      : undefined;
  let merge: MergeStep | null = null;
  if (readiness.fromStream === null) {
    for (const step of readiness.actions) {
      if (step.action.kind === "run_action" && step.action.action.type === "merge_pull_request") {
        merge = {
          action: step.action.action,
          primary: step.primary,
          unavailable: step.unavailable,
          caution: step.caution,
          mergeQueue:
            readiness.target.kind === "pull_request" && readiness.target.mergeQueueEnabled,
        };
        break;
      }
    }
  }
  const attached = {
    buildUnavailable: build?.unavailable ?? null,
    busy,
    needsInput,
    merge,
    merging: dispatch.isPending && dispatch.variables.type === "merge_pull_request",
    demotePrimary: props.demotePrimary ?? false,
    sessionActivityError: detail.streamWorkflow.sessionActivityError,
    streamId: detail.summary.stream.id,
    view: detail.attachedWorkflow,
    pending: dispatch.isPending,
    onAction: (action: Action) => {
      dispatch.mutate(action, {
        onSuccess: (outcome) => {
          // Build in an Issue starts in a new delivery stream: open it.
          if (action.type === "start_delivery" && outcome.type === "session_started") {
            navigation.onSelectStream(outcome.stream.id);
            return;
          }
          if (outcome.type === "session_started") navigation.onSessionStarted(outcome.session.id);
          // New delivery stream: open it.
          if (outcome.type === "stream_created") navigation.onSelectStream(outcome.stream.id);
        },
      });
    },
    onCreatePullRequest: navigation.onCreatePullRequest,
    onUpdatePullRequest: navigation.onUpdatePullRequest,
    onCommit: navigation.onCommit,
    onCommitAndMerge: navigation.onCommitAndMerge,
    onOpenSession: navigation.onSessionStarted,
    onOpenStream: navigation.onSelectStream,
  };
  if (run !== null) return <AttachedWorkflow key={run.id} {...attached} run={run} />;
  // Runs are newest first. Keep a routine visible while it runs or if it
  // reached a handoff that hasn't attached a stream workflow yet.
  if (detail.summary.stream.origin === "automation") {
    if (runs.isPending) return null;
    const routine = runs.data?.[0];
    if (routine !== undefined && shouldShowRoutineWorkflow(routine))
      return (
        <RoutineWorkflow
          run={routine}
          defaultWorkflow={detail.attachedWorkflow.defaultWorkflow}
          activeSession={active?.sessionId ?? null}
          onOpenSession={navigation.onSessionStarted}
        />
      );
  }
  const choosable = canChooseWorkflow({
    repositoryId: detail.summary.stream.repositoryId,
    origin: detail.summary.stream.origin,
    pullState: detail.pullRequest?.snapshot.state ?? null,
  });
  let fallbackNotice: { message: string; errorMessage?: string; detail?: string } | null = null;
  if (!reviewing) {
    if (detail.summary.stream.origin === "automation") {
      if (runs.isError) {
        const error = apiErrorOf(runs.error);
        fallbackNotice = {
          message: "Could not load this routine’s workflow. Showing the fallback workflow instead.",
          ...(error.message ? { errorMessage: error.message } : {}),
          ...(error.detail ? { detail: error.detail } : {}),
        };
      } else if (runs.data?.[0] !== undefined) {
        fallbackNotice = {
          message:
            "This routine ended without handing off to a stream workflow. Showing the fallback workflow instead.",
        };
      } else {
        fallbackNotice = {
          message:
            "Could not load a workflow for this routine stream. Showing the fallback workflow instead.",
        };
      }
    } else if (detail.summary.stream.repositoryId === null) {
      fallbackNotice = {
        message:
          "Streams without a repository don’t have a stream workflow. Showing the fallback workflow instead.",
      };
    } else if (choosable) {
      fallbackNotice = {
        message:
          "No workflow is loaded for this stream. Showing the fallback workflow instead — choose one below to switch.",
      };
    } else {
      fallbackNotice = {
        message: "No workflow was loaded for this stream. Showing the fallback workflow instead.",
      };
    }
  }
  return (
    <TrackedWorkflow
      {...props}
      activeRun={activeRun}
      choose={choosable ? <AttachedWorkflowPanel {...attached} /> : null}
      fallbackNotice={fallbackNotice}
    />
  );
}

function TrackedWorkflow({
  detail,
  navigation,
  demotePrimary = false,
  onShowCode,
  onNewSession,
  onRunChecks,
  activeRun,
  choose,
  fallbackNotice,
}: StreamWorkflowProps & {
  activeRun: WorkflowRun | undefined;
  /** Lets a stream from before workflows could be attached choose one. */
  choose: ReactNode;
  /** Shown when no attached workflow or routine loaded and the minimal fallback is used. */
  fallbackNotice: { message: string; errorMessage?: string; detail?: string } | null;
}) {
  const [expandRequest, setExpandRequest] = useState(0);
  const workflow = detail.streamWorkflow;
  const { instance, current } = workflow;
  const suggestsImplement =
    workflow.sessionActivity === "implementing" && workflow.decisions.includes("implement");
  const { dispatch } = navigation;
  const [choice, setChoice] = useState<StreamWorkflowTemplate | null>(null);
  const [preview, setPreview] = useState<StageId | null>(null);
  const template = instance?.template ?? choice ?? workflow.suggestedTemplate;
  const isFallback = fallbackNotice !== null && template === "deliver";
  const displayStage = isFallback ? (fallbackStage(current) ?? "implement") : current;
  const pr = detail.pullRequest?.snapshot;
  const reviewer = template === "review";
  const checkedOut = detail.environment?.health.state === "ready";
  const active = detail.summary.status.execution.find((item) =>
    ["starting", "working", "waiting_for_approval", "waiting_for_input"].includes(item.state),
  );
  const busy = active !== undefined || activeRun !== undefined;
  const automatic = activeRun?.trigger === "scheduled" || activeRun?.trigger === "event";
  const planning = !isFallback && current === "planning";
  const base = detail.summary.readiness;
  const ownSteps = base.fromStream === null ? base.actions : [];
  const relevant = detail.summary.status.pendingActions.filter((item) =>
    pr === undefined
      ? !planning && !reviewer && LOCAL_RULES.has(item.rule) && current !== "findings"
      : item.target.kind === "pull_request" &&
        (reviewer
          ? current === "review" &&
            (item.rule === "pr_review_requested_from_you" ||
              item.rule === "pr_changed_since_your_review")
          : pr.viewerIsAuthor),
  );
  const rereview = relevant.some((item) => item.rule === "pr_changed_since_your_review");
  // The item Now already acts on isn't listed again under Open items.
  const pending = relevant.filter(
    (item) =>
      !(
        ownSteps.length > 0 &&
        item.rule === base.rule &&
        JSON.stringify(item.target) === JSON.stringify(base.target)
      ),
  );
  const merged = pr?.state === "merged";
  const latest = detail.events.filter((event) => ACTIVITY.has(event.payload.type)).slice(0, 5);
  const terminal = current === "findings" || current === "finished" || merged;
  const local =
    (isFallback && displayStage === "implement") ||
    current === "implement" ||
    current === "local_review" ||
    current === "revise" ||
    current === "edit_branch";
  const needsInput =
    active?.state === "waiting_for_approval" || active?.state === "waiting_for_input";
  const status = terminal
    ? "done"
    : needsInput
      ? "needs_you"
      : busy
        ? "working"
        : current === "waiting_for_author"
          ? "waiting"
          : planning || (!isFallback && workflow.decisions.length > 0)
            ? "needs_you"
            : base.fromStream === null
              ? base.category
              : "quiet";
  // Open the pull request: Create PR is the stage's own next step, whether or
  // not readiness still suggests a local review first.
  // Without a GitHub remote there's no pull request to create.
  const createNow =
    current === "create_pull_request" &&
    pr === undefined &&
    detail.repository?.repository.repo !== null;
  const nowSteps = createNow
    ? [
        {
          action: { kind: "prepare_pull_request" } satisfies CallToAction,
          primary: true,
          caution: null,
          unavailable: busy ? "Wait for the current work to finish." : null,
        },
        ...ownSteps
          .filter(({ action }) => action.kind !== "prepare_pull_request")
          .map((step) => ({ ...step, primary: false })),
      ]
    : ownSteps;
  const nowReadiness = createNow ? { ...base, fromStream: null, actions: nowSteps } : base;
  const shown = new Set(nowSteps.map(({ action }) => actionKey(action)));
  const additional = (actions: CallToAction[]) =>
    actions.flatMap((action) => {
      const key = actionKey(action);
      if (action.kind === "open_pull_request" || shown.has(key)) return [];
      shown.add(key);
      return [
        {
          action,
          primary: false,
          caution: null,
          unavailable: busy ? "Wait for the current work to finish." : null,
        },
      ];
    });
  const obligations = pending.map((item) => ({
    ...item,
    steps: item.handledBy === null ? additional(item.actions) : [],
  }));
  const reviewSteps = checkedOut && current === "review" ? additional(detail.reviewActions) : [];
  const labelOf = (stage: StageId) => stageLabel(stage, rereview, merged);
  // A stage's own work, offered from its summary even when the Workflow is
  // elsewhere. Starting it moves the Workflow there: stages follow the facts
  // the work creates.
  const stageActions = (stage: StageId): CallToAction[] => {
    switch (stage) {
      case "implement":
        return [{ kind: "start_session" }];
      case "local_review":
        return detail.localReviewActions;
      case "create_pull_request":
        return pr === undefined ? [{ kind: "prepare_pull_request" }] : [];
      case "review":
        return checkedOut ? detail.reviewActions : [];
      case "planning":
      case "pull_request":
      case "revise":
      case "merge":
      case "findings":
      case "checkout":
      case "share":
      case "edit_branch":
      case "waiting_for_author":
      case "finished":
        return [];
    }
  };
  const stageSteps = (stage: StageId) =>
    stageActions(stage).map((action) => ({
      action,
      primary: false,
      caution: null,
      unavailable: busy ? "Wait for the current work to finish." : null,
    }));
  // Planning ends with a decision, and finished work has nothing to start.
  const startable = !terminal && current !== "planning";
  const selectStage = (stage: StageId | null) => {
    setPreview(stage === current ? null : stage);
    if (stage !== null) setExpandRequest((count) => count + 1);
  };

  // Who moves next. An agent at work comes first: it links to its session.
  const mover =
    active !== undefined ? (
      <Button
        variant="link"
        iconLeft={automatic ? <ClockIcon /> : <RobotIcon />}
        onClick={() => {
          navigation.onSessionStarted(active.sessionId);
        }}
      >
        {needsInput ? "Agent needs your input" : automatic ? "Automation running" : "Agent working"}
      </Button>
    ) : activeRun !== undefined ? (
      <Mover icon={automatic ? <ClockIcon /> : <RobotIcon />}>
        {automatic ? "Automation in progress" : "Workflow you started is in progress"}
      </Mover>
    ) : terminal ? (
      <Mover icon={<PersonIcon />}>This workflow is complete.</Mover>
    ) : pr?.state === "closed" ? (
      <Mover icon={<PersonIcon />}>The pull request was closed.</Mover>
    ) : current === "waiting_for_author" ? (
      <Mover icon={<ClockIcon />}>Author’s turn. Re-review when they push a new revision.</Mover>
    ) : planning && workflow.decisions.length > 0 ? (
      <Mover icon={<PersonIcon />}>Review the findings, then decide.</Mover>
    ) : planning && ownSteps.length === 0 ? (
      <Mover icon={<PersonIcon />}>Continue in Sessions, or save findings in a stream note.</Mover>
    ) : reviewer && pr === undefined ? (
      <Mover icon={<PersonIcon />}>Link a teammate’s PR in the Pull Request tab.</Mover>
    ) : reviewer && current === "share" ? (
      <Mover icon={<PersonIcon />}>
        Choose what to share on GitHub, then comment, approve, or request changes.
      </Mover>
    ) : createNow ? (
      <Mover icon={<PersonIcon />}>Create a pull request when the change is ready.</Mover>
    ) : ownSteps.length > 0 ? (
      <Mover icon={CATEGORY_ICON[base.category]}>{base.nextAction}</Mover>
    ) : null;

  // The stage's own tools, after its next steps.
  const tools = terminal
    ? []
    : [
        local && !busy && ownSteps.length === 0 && (
          <Button key="session" iconLeft={<PersonIcon />} onClick={onNewSession}>
            Start a session
          </Button>
        ),
        uncheckedPullRequest(detail) !== null &&
          ((!reviewer && pr?.viewerIsAuthor === true) ||
            (reviewer && current !== "waiting_for_author")) && (
            <CheckoutPullRequest key="checkout" detail={detail} />
          ),
        checkedOut &&
          (local || (reviewer && current === "review")) &&
          detail.repository?.repository.checksCommand && (
            <Button key="checks" onClick={onRunChecks} disabled={dispatch.isPending}>
              Run checks
            </Button>
          ),
        reviewer && checkedOut && rereview && (
          <Button
            key="pull"
            disabled={dispatch.isPending || busy}
            onClick={() => {
              dispatch.mutate({ type: "pull_latest", streamId: detail.summary.stream.id });
            }}
          >
            Pull latest revision
          </Button>
        ),
        reviewer && checkedOut && (current === "review" || current === "share") && (
          <Button key="inspect" onClick={onShowCode}>
            Inspect local findings
          </Button>
        ),
        reviewer && pr?.state === "open" && (
          <Button key="github" onClick={() => void backend.openUrl(pr.url + "/files")}>
            Review on GitHub
          </Button>
        ),
      ].filter((tool) => isValidElement(tool));
  const editBranch =
    reviewer && checkedOut && pr?.state === "open" && !terminal && current !== "edit_branch";

  return (
    <StreamWorkflowDock
      status={status}
      title={isFallback ? "Fallback workflow" : WORKFLOW_TITLE[template]}
      expandRequest={expandRequest}
      canvas={
        <StreamWorkflowGraph
          template={template}
          current={displayStage}
          status={status}
          selected={isFallback ? null : preview}
          {...(isFallback ? {} : { onSelect: selectStage })}
          reviewAgain={rereview}
          merged={merged}
        />
      }
      details={
        <>
          {isFallback && (
            <StreamSection>
              <Notice tone="warning" detail={fallbackNotice.detail}>
                <span>{fallbackNotice.message}</span>
                {fallbackNotice.errorMessage && <p>{fallbackNotice.errorMessage}</p>}
              </Notice>
            </StreamSection>
          )}
          {choose}
          {isFallback ? (
            <>
              <StreamSection>
                <StageSummary
                  stage={displayStage ?? "implement"}
                  label={labelOf(displayStage ?? "implement")}
                  badge={<span className="stream-workflow-badge">Current</span>}
                />
              </StreamSection>
              {(mover !== null || nowSteps.length > 0 || tools.length > 0) && (
                <StreamSection title="Now">
                  {mover}
                  {nowSteps.length > 0 && (
                    <NextMove
                      {...navigation}
                      showStatus={false}
                      showActors
                      demotePrimary={demotePrimary}
                      readiness={nowReadiness}
                    />
                  )}
                  {tools.length > 0 && <div className="stream-workflow-controls">{tools}</div>}
                </StreamSection>
              )}
              {!terminal && obligations.length > 0 && (
                <StreamSection title="Open items" count={obligations.length}>
                  <ul className="stream-workflow-pending">
                    {obligations.map((item) => (
                      <li key={item.stableKey}>
                        <span className="stream-workflow-item">{item.label}</span>
                        <span className="stream-workflow-item-who">
                          {item.handledBy !== null
                            ? "Agent handling this"
                            : item.responsible.kind === "reviewers"
                              ? item.responsible.logins.join(", ") || "Reviewers"
                              : item.responsible.kind === "you"
                                ? "Your turn"
                                : "Waiting"}
                        </span>
                        {item.handledBy !== null ? (
                          <Button
                            variant="link"
                            onClick={() => {
                              if (item.handledBy !== null)
                                navigation.onSessionStarted(item.handledBy);
                            }}
                          >
                            Open session
                          </Button>
                        ) : (
                          item.steps.length > 0 && (
                            <NextMove
                              {...navigation}
                              showStatus={false}
                              showActors
                              readiness={{
                                ...base,
                                nextAction: item.label,
                                category: item.category,
                                target: item.target,
                                rule: item.rule,
                                fromStream: null,
                                actions: item.steps,
                              }}
                            />
                          )
                        )}
                      </li>
                    ))}
                  </ul>
                </StreamSection>
              )}
              {latest.length > 0 && (
                <StreamSection title="Recent activity">
                  <ul className="stream-workflow-activity">
                    {latest.map((event) => (
                      <li key={event.id}>
                        <span>{eventLabel(event.payload)}</span>
                        <span className="detail-empty">{relativeTime(event.occurredAt)}</span>
                      </li>
                    ))}
                  </ul>
                </StreamSection>
              )}
            </>
          ) : instance === null || current === null ? (
            <>
              <AttachWorkflow
                key={detail.summary.stream.id}
                detail={detail}
                dispatch={dispatch}
                template={template}
                demotePrimary={demotePrimary}
                onTemplate={(value) => {
                  setChoice(value);
                  setPreview(null);
                }}
              />
              {preview !== null && (
                <StreamSection>
                  <StageSummary stage={preview} label={labelOf(preview)} />
                </StreamSection>
              )}
            </>
          ) : preview !== null && preview !== current ? (
            <>
              <StreamSection>
                <div className="stream-workflow-back">
                  <Button
                    variant="link"
                    iconLeft={<ArrowLeftIcon />}
                    onClick={() => {
                      setPreview(null);
                    }}
                  >
                    Current stage: {labelOf(current)}
                  </Button>
                </div>
                <StageSummary stage={preview} label={labelOf(preview)} />
              </StreamSection>
              {current === "planning" ? (
                <StreamSection title="Start this stage">
                  <Mover icon={<PersonIcon />}>Decide on the plan first.</Mover>
                </StreamSection>
              ) : (
                startable &&
                (stageSteps(preview).length > 0 ||
                  (preview === "planning" &&
                    template === "deliver" &&
                    current === "implement" &&
                    pr === undefined) ||
                  (preview === "checkout" && uncheckedPullRequest(detail) !== null)) && (
                  <StreamSection title="Start this stage">
                    {busy && (
                      <Mover icon={<ClockIcon />}>Wait for the current work to finish.</Mover>
                    )}
                    {preview === "checkout" ? (
                      <CheckoutPullRequest detail={detail} />
                    ) : preview === "planning" ? (
                      <Button
                        iconLeft={<PersonIcon />}
                        disabled={dispatch.isPending || busy}
                        onClick={() => {
                          setPreview(null);
                          dispatch.mutate({
                            type: "set_stream_workflow",
                            streamId: detail.summary.stream.id,
                            template: instance.template,
                            expectedStage: instance.stage,
                            stage: "planning",
                            expectedHead: null,
                          });
                        }}
                      >
                        Start planning
                      </Button>
                    ) : preview === "implement" ? (
                      <Button iconLeft={<PersonIcon />} onClick={onNewSession} disabled={busy}>
                        Start a session
                      </Button>
                    ) : (
                      <NextMove
                        {...navigation}
                        showStatus={false}
                        showActors
                        readiness={{ ...base, fromStream: null, actions: stageSteps(preview) }}
                      />
                    )}
                  </StreamSection>
                )
              )}
            </>
          ) : (
            <>
              <StreamSection>
                <StageSummary
                  stage={current}
                  label={labelOf(current)}
                  badge={<span className="stream-workflow-badge">Current</span>}
                />
              </StreamSection>
              {(mover !== null ||
                nowSteps.length > 0 ||
                reviewSteps.length > 0 ||
                tools.length > 0 ||
                editBranch) && (
                <StreamSection title="Now">
                  {mover}
                  {nowSteps.length > 0 && (
                    <NextMove
                      {...navigation}
                      showStatus={false}
                      showActors
                      demotePrimary={demotePrimary}
                      readiness={nowReadiness}
                    />
                  )}
                  {reviewSteps.length > 0 && (
                    <NextMove
                      {...navigation}
                      showStatus={false}
                      showActors
                      readiness={{ ...base, fromStream: null, actions: reviewSteps }}
                    />
                  )}
                  {tools.length > 0 && <div className="stream-workflow-controls">{tools}</div>}
                  {editBranch && (
                    <details className="detail-disclosure">
                      <summary>Edit the author’s branch</summary>
                      <Button onClick={onNewSession} disabled={busy}>
                        Open an editing session
                      </Button>
                    </details>
                  )}
                </StreamSection>
              )}
              {!terminal &&
                (workflow.sessionActivity !== null || workflow.sessionActivityError !== null) && (
                  <StreamSection title="Session activity">
                    {workflow.sessionActivity !== null && (
                      <p>
                        {suggestsImplement
                          ? "The latest session turn suggests moving to Implement."
                          : SESSION_ACTIVITY[workflow.sessionActivity]}
                      </p>
                    )}
                    {workflow.sessionActivityError !== null && (
                      <p>Could not classify the latest turn. {workflow.sessionActivityError}</p>
                    )}
                  </StreamSection>
                )}
              {!terminal && workflow.decisions.length > 0 && (
                <StreamSection title="Decide">
                  <div className="stream-workflow-controls">
                    {workflow.decisions.map((stage) => (
                      <Button
                        key={stage}
                        iconLeft={<PersonIcon />}
                        disabled={dispatch.isPending || busy}
                        onClick={() => {
                          setPreview(null);
                          dispatch.mutate({
                            type: "set_stream_workflow",
                            streamId: detail.summary.stream.id,
                            template: instance.template,
                            expectedStage: instance.stage,
                            stage,
                            expectedHead: stage === "share" ? (pr?.headSha ?? null) : null,
                          });
                        }}
                      >
                        {DECISION_LABEL[stage] ?? STAGE_LABEL[stage]}
                      </Button>
                    ))}
                  </div>
                </StreamSection>
              )}
              {!terminal && obligations.length > 0 && (
                <StreamSection title="Open items" count={obligations.length}>
                  <ul className="stream-workflow-pending">
                    {obligations.map((item) => (
                      <li key={item.stableKey}>
                        <span className="stream-workflow-item">{item.label}</span>
                        <span className="stream-workflow-item-who">
                          {item.handledBy !== null
                            ? "Agent handling this"
                            : item.responsible.kind === "reviewers"
                              ? item.responsible.logins.join(", ") || "Reviewers"
                              : item.responsible.kind === "you"
                                ? "Your turn"
                                : "Waiting"}
                        </span>
                        {item.handledBy !== null ? (
                          <Button
                            variant="link"
                            onClick={() => {
                              if (item.handledBy !== null)
                                navigation.onSessionStarted(item.handledBy);
                            }}
                          >
                            Open session
                          </Button>
                        ) : (
                          item.steps.length > 0 && (
                            <NextMove
                              {...navigation}
                              showStatus={false}
                              showActors
                              readiness={{
                                ...base,
                                nextAction: item.label,
                                category: item.category,
                                target: item.target,
                                rule: item.rule,
                                fromStream: null,
                                actions: item.steps,
                              }}
                            />
                          )
                        )}
                      </li>
                    ))}
                  </ul>
                </StreamSection>
              )}
              {latest.length > 0 && (
                <StreamSection title="Recent activity">
                  <ul className="stream-workflow-activity">
                    {latest.map((event) => (
                      <li key={event.id}>
                        <span>{eventLabel(event.payload)}</span>
                        <span className="detail-empty">{relativeTime(event.occurredAt)}</span>
                      </li>
                    ))}
                  </ul>
                </StreamSection>
              )}
            </>
          )}
        </>
      }
    />
  );
}
