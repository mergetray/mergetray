import type { Action } from "../bindings/Action";
import type { MergeMethod } from "../bindings/MergeMethod";
import type { MergeMethods } from "../bindings/MergeMethods";
import type { PullRequestSnapshot } from "../bindings/PullRequestSnapshot";
import type { Readiness } from "../bindings/Readiness";
import type { StreamId } from "../bindings/StreamId";

type MergeAction = Extract<Action, { type: "merge_pull_request" }>;

const LABEL: Record<MergeMethod, string> = {
  merge: "Merge",
  squash: "Squash and merge",
  rebase: "Rebase and merge",
};

interface MergeButtonState {
  /** Checks are running and the repository has no auto-merge: Merge waits. */
  waiting: boolean;
  label: string;
  /** Why it looks this way, when that isn't plain. */
  hint: string | null;
  /** The other allowed methods, for the menu beside it. */
  others: { method: MergeMethod; label: string }[];
}

/**
 * How Merge shows. While checks run (`whenReady`) it's Merge when ready,
 * unless GitHub says the repository has no auto-merge; then it waits for them,
 * as Merge did before. Until GitHub answers, or if it can't, it stays usable so
 * merging reports what's wrong.
 */
export function mergeButtonState(
  whenReady: boolean,
  methods: MergeMethods | undefined,
  mergeQueue = false,
): MergeButtonState {
  // Until GitHub answers, the core picks the method.
  const preferred = methods?.preferred ?? null;
  const waiting = whenReady && methods?.autoMerge === false;
  const ready = whenReady && !waiting;
  if (mergeQueue) {
    return {
      waiting,
      label: "Merge when ready",
      hint: ready
        ? "Adds to GitHub's merge queue once checks pass"
        : waiting
          ? "Checks are running"
          : "Adds to GitHub's merge queue",
      others: [],
    };
  }
  // Every label names its method, so the button and menu never match.
  const name = (method: MergeMethod) => (ready ? `${LABEL[method]} when ready` : LABEL[method]);
  return {
    waiting,
    label: name(preferred ?? "merge"),
    hint: ready ? "Merges on GitHub once checks pass" : waiting ? "Checks are running" : null,
    others: (methods?.allowed ?? [])
      .filter((method) => method !== preferred)
      .map((method) => ({ method, label: name(method) })),
  };
}

export type PullRequestMergeAction =
  | { kind: "ready_for_review"; primary: boolean }
  | {
      kind: "merge";
      action: MergeAction;
      primary: boolean;
      mergeQueue: boolean;
      unavailable: string | null;
      caution: string | null;
    };

function fallbackMergeBlocker(pr: PullRequestSnapshot): string {
  if (pr.mergeable === "conflicting") return "It has merge conflicts";
  if (pr.checks.state === "pending") return "Checks are running";
  if (pr.checks.state === "failing") return "Checks are failing";
  if (pr.reviewDecision === "changes_requested") return "Changes were requested";
  if (pr.reviewDecision === "review_required") return "It needs an approving review";
  if (
    pr.mergeState === "blocked" &&
    pr.mergeable === "mergeable" &&
    pr.checks.state === "none" &&
    pr.unresolvedThreads === 0
  ) {
    return "Checks haven't run yet";
  }
  return "GitHub can't merge it yet";
}

/**
 * The merge action shown at the bottom of the pull request page. Prefers the
 * core's readiness merge step when present, and falls back to the PR snapshot
 * when another readiness rule preempts the pull request.
 */
export function pullRequestMergeAction({
  streamId,
  pr,
  readiness,
  ahead,
  uncommittedFiles,
}: {
  streamId: StreamId;
  pr: PullRequestSnapshot;
  readiness: Readiness;
  ahead: boolean;
  uncommittedFiles: number;
}): PullRequestMergeAction | null {
  if (pr.state !== "open" || !pr.viewerIsAuthor) return null;
  if (pr.isDraft) {
    return {
      kind: "ready_for_review",
      primary: readiness.fromStream === null && readiness.rule === "pr_draft",
    };
  }
  if (pr.inMergeQueue || pr.autoMerge) return null;

  if (readiness.fromStream === null) {
    for (const step of readiness.actions) {
      if (step.action.kind === "run_action" && step.action.action.type === "merge_pull_request") {
        return {
          kind: "merge",
          action: step.action.action,
          primary: step.primary,
          mergeQueue: pr.mergeQueueEnabled,
          unavailable: step.unavailable,
          caution: step.caution,
        };
      }
    }
  }

  const hasLocalWork = ahead || uncommittedFiles > 0;
  const whenReady =
    !hasLocalWork &&
    pr.headSha !== "" &&
    pr.mergeable !== "conflicting" &&
    pr.checks.state === "pending";
  const canMergeNow =
    pr.headSha !== "" &&
    pr.mergeable === "mergeable" &&
    pr.reviewDecision !== "review_required" &&
    pr.reviewDecision !== "changes_requested" &&
    (pr.checks.state === "passing" || pr.checks.state === "none") &&
    ["clean", "has_hooks", "unstable"].includes(pr.mergeState);
  const unavailable = hasLocalWork
    ? "Push your changes first"
    : whenReady || canMergeNow
      ? null
      : fallbackMergeBlocker(pr);

  return {
    kind: "merge",
    action: {
      type: "merge_pull_request",
      streamId,
      method: null,
      leaveLocalWork: false,
      whenReady,
    },
    primary: false,
    mergeQueue: pr.mergeQueueEnabled,
    unavailable,
    caution: null,
  };
}
