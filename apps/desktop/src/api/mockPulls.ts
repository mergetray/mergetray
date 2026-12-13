import type { PullRequestSnapshot } from "../bindings/PullRequestSnapshot";

type ReviewRequestFacts = Pick<
  PullRequestSnapshot,
  | "state"
  | "isDraft"
  | "inMergeQueue"
  | "viewerIsAuthor"
  | "headSha"
  | "mergeable"
  | "mergeState"
  | "reviewDecision"
  | "checks"
  | "reviewRequestedFrom"
  | "reviewRequestedFromBots"
  | "approvedBy"
  | "botReviewers"
  | "changesRequestedBy"
>;

export function canMerge(snapshot: ReviewRequestFacts): boolean {
  return (
    snapshot.state === "open" &&
    !snapshot.isDraft &&
    !snapshot.inMergeQueue &&
    snapshot.headSha.length > 0 &&
    snapshot.mergeable === "mergeable" &&
    snapshot.reviewDecision !== "review_required" &&
    snapshot.reviewDecision !== "changes_requested" &&
    (snapshot.checks.state === "passing" || snapshot.checks.state === "none") &&
    ["clean", "has_hooks", "unstable"].includes(snapshot.mergeState)
  );
}

/** Preview counterpart of `PullRequestSnapshot::review_requested_from_a_person`. */
export function awaitingAPerson(
  snapshot: Pick<ReviewRequestFacts, "reviewRequestedFrom" | "reviewRequestedFromBots">,
): boolean {
  return snapshot.reviewRequestedFrom.some(
    (login) =>
      !snapshot.reviewRequestedFromBots.some((bot) => bot.toLowerCase() === login.toLowerCase()),
  );
}

/** Preview counterpart of `readiness::can_merge_when_ready`. */
export function canMergeWhenReady(snapshot: ReviewRequestFacts): boolean {
  return (
    snapshot.state === "open" &&
    !snapshot.isDraft &&
    !snapshot.inMergeQueue &&
    snapshot.headSha.length > 0 &&
    snapshot.mergeable !== "conflicting" &&
    snapshot.checks.state === "pending"
  );
}

/** Why GitHub won't merge it yet, as `readiness::merge_blocker` says. */
export function mergeBlocker(snapshot: ReviewRequestFacts): string | null {
  if (canMerge(snapshot)) return null;
  if (snapshot.isDraft) return "It's a draft";
  if (snapshot.mergeable === "conflicting") return "It has merge conflicts";
  if (snapshot.checks.state === "pending") return "Checks are running";
  if (snapshot.checks.state === "failing") return "Checks are failing";
  if (snapshot.reviewDecision === "changes_requested") return "Changes were requested";
  if (snapshot.reviewDecision === "review_required") return "It needs an approving review";
  return "GitHub can't merge it yet";
}

/** Preview counterpart of core status::pr_candidates. */
export function needsReviewRequest(pr: ReviewRequestFacts): boolean {
  return (
    pr.state === "open" &&
    pr.viewerIsAuthor &&
    !pr.isDraft &&
    !pr.inMergeQueue &&
    pr.checks.state !== "pending" &&
    pr.reviewRequestedFrom.length === 0 &&
    !pr.approvedBy.some(
      (login) => !pr.botReviewers.some((bot) => bot.toLowerCase() === login.toLowerCase()),
    ) &&
    pr.reviewDecision !== "approved" &&
    pr.changesRequestedBy.length === 0 &&
    pr.reviewDecision !== "changes_requested" &&
    !canMerge(pr)
  );
}
