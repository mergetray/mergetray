import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { useVisiblePullRequestUpdates } from "../lib/useVisiblePullRequestUpdates";
import { SectionAction, StreamSection } from "./StreamSection";
import type { CallToAction } from "../bindings/CallToAction";
import { useState, type ReactNode } from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useSessionDetail, useStreamCode } from "../api/queries";
import { turnActivity } from "../lib/transcript";
import { useLiveTranscript } from "./SessionView";
import type { AgentTask } from "../bindings/AgentTask";
import type { SessionSummary } from "../bindings/SessionSummary";
import { draftPullRequest } from "../lib/pullRequestDraft";
import { pullRequestMergeAction } from "../lib/mergeButton";
import { sourceFacts } from "../lib/sources";
import { StatusSpinner } from "./StatusDot";
import type { PullRequest } from "../bindings/PullRequest";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowRunId } from "../bindings/WorkflowRunId";
import type { StreamDetail } from "../bindings/StreamDetail";
import { absoluteDate, relativeTime } from "../lib/format";
import { ErrorNotice } from "./ErrorNotice";
import { CheckIcon, ChevronIcon, LinkIcon, RefreshIcon } from "./Icons";
import { CheckoutPullRequest, uncheckedPullRequest } from "./CheckoutPullRequest";
import {
  PullRequestFooter,
  PullRequestPush,
  PullRequestDocument,
  usePullRequestAhead,
} from "./PullRequestPage";
import {
  DeploymentsBox,
  MergeBox,
  PullRequestCommentBox,
  PullRequestTimeline,
  AddressKeptThreads,
  ThreadChoicesProvider,
  useThreadChoices,
} from "./PullRequestTimeline";
import { Button } from "./Button";
import { MergeButton } from "./MergeButton";
import { DetailCardActions, DetailCardBody } from "./DetailCard";
import { TextInput } from "./TextInput";
import { ExplodedModule } from "./ExplodedModule";

interface WorkflowNavigation {
  onOpenWorkflow: (id: WorkflowId) => void;
  onOpenWorkflowRun: (id: WorkflowId, runId: WorkflowRunId) => void;
}
interface PullRequestsSectionProps extends WorkflowNavigation {
  detail: StreamDetail;
  demotePrimary?: boolean;
  onCreatePullRequest: () => void;
  onUpdatePullRequest?: () => void;
  onShowComment?: (id: string) => void;
}

function WorkflowButtons({
  actions,
  onOpenWorkflowRun,
  primary = false,
  label,
}: WorkflowNavigation & {
  actions: CallToAction[];
  /** Draws the buttons as the main action. */
  primary?: boolean;
  /** Names the buttons for where they are, instead of the workflow's name. */
  label?: (name: string) => string;
}) {
  const dispatch = useDispatch();
  return (
    <>
      <DetailCardActions>
        {actions.map((button, index) => {
          if (
            button.kind !== "run_action" ||
            (button.action.type !== "start_workflow_in_stream" &&
              button.action.type !== "continue_stream_run")
          )
            return null;
          const action = button.action;
          const key =
            action.type === "start_workflow_in_stream"
              ? action.workflowId
              : `${action.runId}:${JSON.stringify(action.choice)}:${String(index)}`;
          const isLoading =
            dispatch.isPending &&
            ((action.type === "start_workflow_in_stream" &&
              dispatch.variables.type === "start_workflow_in_stream" &&
              dispatch.variables.workflowId === action.workflowId) ||
              (action.type === "continue_stream_run" &&
                dispatch.variables.type === "continue_stream_run" &&
                JSON.stringify(dispatch.variables.choice) === JSON.stringify(action.choice)));
          return (
            <span key={key} className="flex items-center gap-1">
              <Button
                {...(primary ? { variant: "solid" as const } : {})}
                loading={isLoading}
                disabled={dispatch.isPending}
                onClick={() => {
                  dispatch.mutate(action, {
                    onSuccess: (outcome) => {
                      if (outcome.type === "workflow_run_updated")
                        onOpenWorkflowRun(outcome.run.workflowId, outcome.run.id);
                    },
                  });
                }}
              >
                {label ? label(button.name) : button.name}
              </Button>
            </span>
          );
        })}
      </DetailCardActions>
      {dispatch.error && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </>
  );
}

/** The stream's pull request, or ways to open or find one. A stream has one;
 *  more work goes in sub-streams. */
export function PullRequestsSection({
  detail,
  demotePrimary = false,
  onCreatePullRequest,
  onUpdatePullRequest,
  onShowComment,
  ...navigation
}: PullRequestsSectionProps) {
  const { card, read } = useVisiblePullRequestUpdates<HTMLDivElement>(detail);
  const refresh = useDispatch();
  const link = useDispatch();
  const [linking, setLinking] = useState(false);
  const [number, setNumber] = useState("");
  // Nowhere to open one: the module, and why.
  if (!detail.repository?.repository.repo)
    return (
      <div className="stream-tab-fill">
        <strong className="sr-only">No pull request yet</strong>
        <ExplodedModule variant="pullRequest" label="No pull request yet" fill>
          <p>
            {detail.repository
              ? "This repository has no GitHub remote."
              : "This stream has no repository."}
          </p>
        </ExplodedModule>
      </div>
    );
  const environment = detail.environment?.environment;
  const pr = detail.pullRequest;
  const checking = refresh.isPending;
  // A pull request number: a whole number GitHub could have given it.
  const parsed = Number(number);
  const linkable = Number.isSafeInteger(parsed) && parsed >= 1 && parsed <= 4294967295;
  const broken = detail.summary.status.pendingActions
    .filter((item) => item.rule === "worktree_broken")
    .map((item) => (
      <p key={item.stableKey} className="detail-empty">
        {item.label}
      </p>
    ));
  const linkControl = linking ? (
    <form
      className="pr-link-form"
      onSubmit={(event) => {
        event.preventDefault();
        if (!linkable) return;
        link.mutate(
          { type: "link_pull_request", streamId: detail.summary.stream.id, number: parsed },
          {
            onSuccess: () => {
              setLinking(false);
              setNumber("");
            },
          },
        );
      }}
    >
      <div className="pr-link-row">
        <TextInput
          type="number"
          size="large"
          label="Pull request number"
          placeholder="Pull request #"
          min={1}
          autoFocus
          value={number}
          onChange={setNumber}
          onEscape={() => {
            setLinking(false);
          }}
        />
        <Button
          variant="solid"
          size="large"
          type="submit"
          loading={link.isPending}
          disabled={link.isPending || !linkable}
        >
          Link
        </Button>
        <Button
          variant="ghost"
          size="large"
          type="button"
          onClick={() => {
            setLinking(false);
          }}
        >
          Cancel
        </Button>
      </div>
      <p className="detail-empty">If linked to another stream, this moves it here.</p>
      {link.isError && <ErrorNotice error={apiErrorOf(link.error)} />}
    </form>
  ) : (
    <Button
      variant="outline"
      size="large"
      iconLeft={<LinkIcon />}
      loading={link.isPending}
      onClick={() => {
        setLinking(true);
      }}
    >
      Link pull request
    </Button>
  );
  // No pull request and nothing to open one from: the tab is the module, with linking one under it.
  if (pr === null && !environment)
    return (
      <div className="stream-tab-fill">
        <strong className="sr-only">No pull request yet</strong>
        <ExplodedModule variant="pullRequest" label="No pull request yet" fill>
          {broken}
          {linkControl}
        </ExplodedModule>
      </div>
    );
  // Work to open one from: the module, then the draft and what's left before opening it.
  if (pr === null)
    return (
      <StreamSection id="section-pull-requests">
        <strong className="sr-only">No pull request yet</strong>
        <ExplodedModule variant="pullRequest" label="No pull request yet" />
        <PullRequestChecklist
          detail={detail}
          demotePrimary={demotePrimary}
          onCreatePullRequest={onCreatePullRequest}
          {...navigation}
        />
        {broken}
        <div className="pr-empty-link">{linkControl}</div>
        {read.isError && <ErrorNotice error={apiErrorOf(read.error)} />}
      </StreamSection>
    );
  return (
    <StreamSection
      // The pull request page has its own header, like GitHub's.
      id="section-pull-requests"
    >
      <div ref={card}>
        <PullRequestPageBody
          key={pr.id}
          detail={detail}
          pr={pr}
          demotePrimary={demotePrimary}
          {...(onUpdatePullRequest !== undefined ? { onUpdatePullRequest } : {})}
          {...(onShowComment !== undefined ? { onShowComment } : {})}
          refresh={
            <span className="prp-checked">
              <span title={absoluteDate(pr.fetchedAt)}>Checked {relativeTime(pr.fetchedAt)}</span>
              <SectionAction
                icon={<RefreshIcon className={checking ? "detail-spin" : undefined} />}
                title="Fetch this pull request again"
                disabled={checking}
                onClick={() => {
                  refresh.mutate({ type: "refresh_pull_request", pullRequestId: pr.id });
                }}
              >
                {checking ? "Checking…" : "Refresh"}
              </SectionAction>
            </span>
          }
          {...navigation}
        />
      </div>
      {pr.snapshot.state === "closed" && (
        <>
          {environment ? (
            <PullRequestChecklist
              detail={detail}
              demotePrimary={demotePrimary}
              onCreatePullRequest={onCreatePullRequest}
              {...navigation}
            />
          ) : (
            <>
              <p className="detail-empty">None yet.</p>
              <Button disabled onClick={onCreatePullRequest}>
                Create PR
              </Button>
            </>
          )}
          {broken}
          {linkControl}
        </>
      )}
      {read.isError && <ErrorNotice error={apiErrorOf(read.error)} />}
      {refresh.isError && <ErrorNotice error={apiErrorOf(refresh.error)} />}
    </StreamSection>
  );
}

/** Merge or mark ready, shown inside the merge row at the bottom of the PR page. */
function PullRequestMergeActions({
  detail,
  pr,
  ahead,
  uncommittedFiles,
  demotePrimary,
  onUpdatePullRequest,
}: {
  detail: StreamDetail;
  pr: PullRequest;
  ahead: boolean;
  uncommittedFiles: number;
  demotePrimary: boolean;
  onUpdatePullRequest?: () => void;
}) {
  const dispatch = useDispatch();
  const streamId = detail.summary.stream.id;
  const action = pullRequestMergeAction({
    streamId,
    pr: pr.snapshot,
    readiness: detail.summary.readiness,
    ahead,
    uncommittedFiles,
  });
  if (action === null) return null;
  return (
    <>
      <div className="prp-actions">
        {action.kind === "ready_for_review" ? (
          <Button
            variant={action.primary && !demotePrimary ? "solid" : "outline"}
            loading={dispatch.isPending}
            disabled={dispatch.isPending}
            onClick={() => {
              dispatch.mutate({ type: "mark_pull_request_ready", streamId });
            }}
          >
            Ready for review
          </Button>
        ) : (
          <MergeButton
            action={action.action}
            primary={action.primary && !demotePrimary}
            mergeQueue={action.mergeQueue}
            disabled={dispatch.isPending || action.unavailable !== null}
            {...(action.unavailable === null ? {} : { title: action.unavailable })}
            loading={dispatch.isPending}
            caution={action.caution}
            {...(onUpdatePullRequest === undefined ? {} : { onUpdatePullRequest })}
            onMerge={(chosen) => {
              dispatch.mutate(chosen);
            }}
          />
        )}
      </div>
      {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
    </>
  );
}

/** The pull request, shaped like GitHub's page: header, timeline, boxes, comment, footer. */
function PullRequestPageBody({
  detail,
  pr,
  demotePrimary = false,
  onUpdatePullRequest,
  onShowComment,
  refresh,
  ...navigation
}: {
  detail: StreamDetail;
  pr: PullRequest;
  demotePrimary?: boolean;
  onUpdatePullRequest?: () => void;
  onShowComment?: (id: string) => void;
  refresh: ReactNode;
} & WorkflowNavigation) {
  const ahead = usePullRequestAhead(detail, pr);
  const code = useStreamCode(detail.summary.stream.id, { type: "branch" });
  const threads = useThreadChoices(detail, pr);
  const s = pr.snapshot;
  // Comments fixed here stay open on GitHub until synced or re-reviewed.
  const fixed = Math.min(detail.fixedReviewThreads, s.unresolvedThreads);
  const threadComments = new Map(
    [
      ...(code.data?.files.flatMap((file) => file.comments) ?? []),
      ...(code.data?.unlistedComments ?? []),
    ].flatMap((comment) =>
      comment.github === null ? [] : [[comment.github.threadId, comment] as const],
    ),
  );
  return (
    <ThreadChoicesProvider choices={threads}>
      <div className="prp" id={`pr-${String(s.number)}`}>
        <PullRequestDocument
          detail={detail}
          pr={pr}
          notices={
            <>
              <PullRequestPush
                detail={detail}
                pr={pr}
                ahead={ahead}
                demotePrimary={demotePrimary}
              />
              {uncheckedPullRequest(detail) !== null && (
                <div className="pr-checkout">
                  <span>Check out its branch to see the code and work on it.</span>
                  <CheckoutPullRequest detail={detail} />
                </div>
              )}
            </>
          }
        >
          <PullRequestTimeline
            pr={pr}
            localComments={threadComments}
            {...(onShowComment !== undefined ? { onShowComment } : {})}
          />
        </PullRequestDocument>
        <DeploymentsBox pr={pr} />
        <MergeBox
          pr={pr}
          ahead={ahead}
          fixed={fixed}
          mergeActions={
            <PullRequestMergeActions
              detail={detail}
              pr={pr}
              ahead={ahead}
              uncommittedFiles={code.data?.uncommittedFiles ?? 0}
              demotePrimary={demotePrimary}
              {...(onUpdatePullRequest === undefined ? {} : { onUpdatePullRequest })}
            />
          }
        >
          {(detail.reviewActions.length > 0 ||
            threads.kept.size > 0 ||
            (s.state === "open" && detail.localReviewActions.length > 0)) && (
            <div className="prp-actions">
              <AddressKeptThreads choices={threads} demotePrimary={demotePrimary} />
              {s.state === "open" && s.unresolvedThreads === fixed && (
                // Its result is posted to the pull request as a review, which
                // resolves the threads of comments fixed here.
                <WorkflowButtons
                  actions={detail.localReviewActions}
                  {...(fixed > 0 ? { label: () => "Re-review with agent" } : {})}
                  {...navigation}
                />
              )}
              <WorkflowButtons actions={detail.reviewActions} {...navigation} />
            </div>
          )}
        </MergeBox>
        {detail.branchUpdateActions.length > 0 && (
          <details className="detail-disclosure">
            <summary>
              <ChevronIcon className="detail-chevron" />
              Update branch
            </summary>
            <DetailCardBody>
              <p className="detail-empty">
                Start an agent to update from {s.baseBranch}. Rebase rewrites branch history.
              </p>
              <WorkflowButtons actions={detail.branchUpdateActions} {...navigation} />
            </DetailCardBody>
          </details>
        )}
        <PullRequestCommentBox detail={detail} pr={pr} />
        <PullRequestFooter detail={detail} pr={pr} status={refresh} />
      </div>
    </ThreadChoicesProvider>
  );
}

type RowState = "ok" | "todo" | "warn" | "live";

function ChecklistRow({
  state,
  name,
  value,
  sub,
}: {
  state: RowState;
  name: string;
  value: ReactNode;
  sub?: string;
}) {
  return (
    <li className="pr-row">
      <span className="pr-st" data-state={state}>
        {state === "ok" ? (
          <CheckIcon />
        ) : state === "live" ? (
          <StatusSpinner label="In progress" />
        ) : (
          <i />
        )}
      </span>
      <span className="pr-k">{name}</span>
      <span className="pr-v">
        <span>{value}</span>
        {sub !== undefined && <span className="pr-sub">{sub}</span>}
      </span>
    </li>
  );
}

function reviewing(task: AgentTask | null): boolean {
  if (task === null) return false;
  const kind = task.kind === "definition" ? task.purpose : task.kind;
  return kind === "local_review" || kind === "review_pull_request";
}

/**
 * The Changes row while an agent works: what its current turn has actually
 * done, from the steps it has finished and the ones still running.
 */
function AgentChangesRow({ summary }: { summary: SessionSummary }) {
  const { session } = summary;
  const detail = useSessionDetail(session.id);
  const live = useLiveTranscript(session.id);
  const turnId = session.currentTurnId;
  const items = [
    ...(detail.data?.items ?? [])
      .filter((record) => turnId !== null && record.turnId === turnId)
      .map((record) => record.item),
    ...live.running.values(),
  ];
  const agent = SESSION_PROVIDERS[session.provider].name;
  const activity = turnActivity(items);
  switch (activity.kind) {
    case "editing":
      return (
        <ChecklistRow
          state="live"
          name="Changes"
          value={`${agent} is editing code`}
          sub={`${String(activity.files)} ${activity.files === 1 ? "file" : "files"} changed this turn`}
        />
      );
    case "updating_context":
      return (
        <ChecklistRow state="live" name="Changes" value={`${agent} is updating the context`} />
      );
    case "planning":
      return <ChecklistRow state="live" name="Changes" value={`${agent} is planning`} />;
    case "investigating":
      return (
        <ChecklistRow
          state="live"
          name="Changes"
          value={`${agent} is investigating`}
          sub={activity.summary}
        />
      );
    case "thinking":
      return (
        <ChecklistRow
          state="live"
          name="Changes"
          value={session.state === "starting" ? `Starting ${agent}…` : `${agent} is thinking`}
        />
      );
  }
}

/**
 * Before a pull request exists: what it will be, what's left first, and one
 * next step. Commits never block; Create PR commits what's left.
 */
function PullRequestChecklist({
  detail,
  demotePrimary = false,
  onCreatePullRequest,
  ...navigation
}: WorkflowNavigation & {
  detail: StreamDetail;
  demotePrimary?: boolean;
  onCreatePullRequest: () => void;
}) {
  const { stream } = detail.summary;
  const code = useStreamCode(stream.id, { type: "branch" });
  const data = code.data;
  const commits = data?.commits ?? [];
  const files = data?.files ?? [];
  const uncommitted = data?.uncommittedFiles ?? 0;
  const issue = detail.links[0] ? sourceFacts(detail.links[0].source).reference : null;
  const draft = draftPullRequest({
    streamTitle: stream.title,
    intent: stream.intent,
    commits,
    files,
    issue,
  });
  const working = detail.sessions.find((summary) =>
    ["starting", "working"].includes(summary.session.state),
  );
  // A working review has its own row; Changes still shows what's there.
  const changing = working && !reviewing(working.session.task) ? working : undefined;
  const comments = [
    ...files.flatMap((file) => file.comments),
    ...(data?.unlistedComments ?? []),
  ].filter((comment) => comment.status === "open");
  const blocking = comments.filter((comment) => comment.severity === "blocking").length;
  const review = [...(data?.reviews ?? [])].reverse().find((entry) => entry.kind === "review");
  const reviewNext = detail.summary.status.pendingActions.some(
    (item) => item.rule === "local_review_available" || item.rule === "local_re_review_available",
  );
  const additions = files.reduce((sum, file) => sum + file.additions, 0);
  const deletions = files.reduce((sum, file) => sum + file.deletions, 0);
  const plural = (count: number, word: string) =>
    `${String(count)} ${word}${count === 1 ? "" : "s"}`;
  const base = (data?.baseBranch ?? "").replace(/^origin\//, "");
  const createDisabled = detail.environment?.health.state !== "ready";
  const anyway = (
    <Button disabled={createDisabled} onClick={onCreatePullRequest}>
      Create PR anyway
    </Button>
  );
  return (
    <div className="pr-empty">
      <section className="pr-card" aria-label="Pull request draft">
        <div className="pr-draft">
          <span className="pr-lbl">Draft</span>
          <span className="pr-title">{draft.title}</span>
          <span className="pr-meta">
            <span className="font-mono">{data?.branch ?? ""}</span> →{" "}
            <span className="font-mono">{base}</span>
            {issue !== null && ` · Closes ${issue}`}
          </span>
        </div>
        <ol className="pr-checks" aria-label="Before you open it">
          {changing ? (
            <AgentChangesRow summary={changing} />
          ) : (
            <ChecklistRow
              state={files.length > 0 ? "ok" : "todo"}
              name="Changes"
              value={
                <>
                  {plural(files.length, "file")} ·{" "}
                  {(additions > 0 || deletions === 0) && <span className="pr-a">+{additions}</span>}
                  {additions > 0 && deletions > 0 && " "}
                  {deletions > 0 && <span className="pr-d">−{deletions}</span>}
                </>
              }
            />
          )}
          {review?.status === "running" ? (
            <ChecklistRow state="live" name="Agent review" value="Reviewing the changes…" />
          ) : comments.length > 0 ? (
            <ChecklistRow
              state="warn"
              name="Agent review"
              value={plural(comments.length, "open comment")}
              {...(blocking > 0 ? { sub: `${String(blocking)} blocking` } : {})}
            />
          ) : review === undefined ? (
            <ChecklistRow state="todo" name="Agent review" value="Not reviewed yet" />
          ) : reviewNext ? (
            <ChecklistRow
              state="todo"
              name="Agent review"
              value="Changed since the last review"
              sub="Re-review to confirm the fixes"
            />
          ) : (
            <ChecklistRow state="ok" name="Agent review" value="No open comments" />
          )}
          <ChecklistRow
            state={uncommitted > 0 || commits.length === 0 ? "todo" : "ok"}
            name="Commits"
            value={
              commits.length === 0
                ? "Nothing committed yet"
                : `${plural(commits.length, "commit")} · ${
                    uncommitted > 0 ? `${plural(uncommitted, "file")} uncommitted` : "clean"
                  }`
            }
            {...(uncommitted > 0 || commits.length === 0
              ? { sub: "Committed for you when you open the pull request" }
              : {})}
          />
        </ol>
      </section>
      <div className="pr-cta">
        {working ? (
          <p className="pr-wait">
            Available when {SESSION_PROVIDERS[working.session.provider].name} finishes its turn
          </p>
        ) : comments.length > 0 && detail.localCommentActions.length > 0 ? (
          <>
            <WorkflowButtons
              actions={detail.localCommentActions}
              primary={!demotePrimary}
              label={() => `Address comments (${String(comments.length)})`}
              {...navigation}
            />
            {anyway}
          </>
        ) : (review === undefined || reviewNext) && detail.localReviewActions.length > 0 ? (
          <>
            <WorkflowButtons
              actions={detail.localReviewActions}
              primary={!demotePrimary}
              label={() => (review === undefined ? "Run agent review" : "Re-review with agent")}
              {...navigation}
            />
            {anyway}
          </>
        ) : (
          <Button
            variant={demotePrimary ? "outline" : "solid"}
            disabled={createDisabled}
            onClick={onCreatePullRequest}
          >
            Create PR
          </Button>
        )}
      </div>
    </div>
  );
}
