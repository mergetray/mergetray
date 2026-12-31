import { describe, expect, it } from "vitest";

import type { Action } from "../bindings/Action";
import type { PullRequestSnapshot } from "../bindings/PullRequestSnapshot";
import type { Readiness } from "../bindings/Readiness";
import { mergeButtonState, pullRequestMergeAction } from "./mergeButton";

function makeSnapshot(overrides: Partial<PullRequestSnapshot> = {}): PullRequestSnapshot {
  return {
    number: 42,
    title: "Add bottom merge actions",
    body: "",
    url: "https://github.com/acme/widgets/pull/42",
    state: "open",
    isDraft: false,
    headBranch: "feat/merge-box",
    headSha: "abc1234",
    baseBranch: "main",
    author: "harvey",
    viewerIsAuthor: true,
    viewerMentioned: false,
    reviewRequestedFromViewer: false,
    viewerReview: null,
    viewerReviewedCommit: null,
    reviewDecision: "approved",
    approvedBy: ["alice"],
    commentedBy: [],
    changesRequestedOn: [],
    changesRequestedAt: [],
    changesRequestedBy: [],
    reviewRequestedFrom: [],
    reviewRequestedFromBots: [],
    botReviewers: [],
    unresolvedThreads: 0,
    reviewThreads: [],
    checks: { state: "passing", passed: 3, failed: 0, pending: 0, failing: [], runs: [] },
    mergeable: "mergeable",
    mergeState: "clean",
    autoMerge: false,
    inMergeQueue: false,
    mergeQueueEnabled: false,
    additions: 10,
    deletions: 2,
    changedFiles: 1,
    files: [],
    filteredAdditions: null,
    filteredDeletions: null,
    updatedAt: "2026-01-01T00:00:00Z",
    mergedAt: null,
    closedAt: null,
    timeline: [],
    deployments: [],
    avatars: {},
    ...overrides,
  };
}

function makeReadiness(overrides: Partial<Readiness> = {}): Readiness {
  return {
    category: "needs_you",
    rule: "pr_ready_to_merge",
    nextAction: "#42 · approved, checks passing",
    target: {
      kind: "pull_request",
      number: 42,
      url: "https://github.com/acme/widgets/pull/42",
      canMerge: true,
      mergeQueueEnabled: false,
    },
    fromStream: null,
    explanation: { facts: [], candidates: [], rollup: [] },
    actions: [],
    ...overrides,
  };
}

const mergeOp = (whenReady = false): Extract<Action, { type: "merge_pull_request" }> => ({
  type: "merge_pull_request",
  streamId: "stream-1",
  method: null,
  leaveLocalWork: false,
  whenReady,
});

describe("mergeButtonState", () => {
  it("labels preferred method and lists other allowed methods", () => {
    const state = mergeButtonState(false, {
      allowed: ["merge", "squash", "rebase"],
      preferred: "squash",
      autoMerge: true,
    });
    expect(state.waiting).toBe(false);
    expect(state.label).toBe("Squash and merge");
    expect(state.others).toEqual([
      { method: "merge", label: "Merge" },
      { method: "rebase", label: "Rebase and merge" },
    ]);
  });

  it("uses Merge when ready without other methods when merge queue is enabled", () => {
    const state = mergeButtonState(
      false,
      { allowed: ["merge", "squash"], preferred: "squash", autoMerge: true },
      true,
    );
    expect(state.label).toBe("Merge when ready");
    expect(state.others).toEqual([]);
  });
});

describe("pullRequestMergeAction", () => {
  it("returns the readiness merge step when present", () => {
    const action = mergeOp(false);
    const result = pullRequestMergeAction({
      streamId: "stream-1",
      pr: makeSnapshot(),
      readiness: makeReadiness({
        actions: [
          {
            action: { kind: "run_action", name: "Merge", action },
            primary: true,
            unavailable: null,
            caution: "#42 doesn't have your uncommitted changes.",
          },
        ],
      }),
      ahead: false,
      uncommittedFiles: 0,
    });
    expect(result).toEqual({
      kind: "merge",
      action,
      primary: true,
      mergeQueue: false,
      unavailable: null,
      caution: "#42 doesn't have your uncommitted changes.",
    });
  });

  it("keeps whenReady and unavailable from readiness when checks are running or blocked", () => {
    const action = mergeOp(true);
    const pending = pullRequestMergeAction({
      streamId: "stream-1",
      pr: makeSnapshot({
        checks: { state: "pending", passed: 1, failed: 0, pending: 2, failing: [], runs: [] },
        mergeState: "blocked",
      }),
      readiness: makeReadiness({
        category: "waiting",
        rule: "pr_checks_pending",
        actions: [
          {
            action: { kind: "run_action", name: "Merge when ready", action },
            primary: false,
            unavailable: null,
            caution: null,
          },
        ],
      }),
      ahead: false,
      uncommittedFiles: 0,
    });
    expect(pending).toEqual({
      kind: "merge",
      action,
      primary: false,
      mergeQueue: false,
      unavailable: null,
      caution: null,
    });

    const blocked = pullRequestMergeAction({
      streamId: "stream-1",
      pr: makeSnapshot({ mergeable: "conflicting", mergeState: "dirty" }),
      readiness: makeReadiness({
        rule: "pr_conflicts",
        actions: [
          {
            action: { kind: "run_action", name: "Merge", action: mergeOp(false) },
            primary: false,
            unavailable: "It has merge conflicts",
            caution: null,
          },
        ],
      }),
      ahead: false,
      uncommittedFiles: 0,
    });
    expect(blocked).toMatchObject({
      kind: "merge",
      unavailable: "It has merge conflicts",
    });
  });

  it("returns ready_for_review for your own open draft PR", () => {
    const result = pullRequestMergeAction({
      streamId: "stream-1",
      pr: makeSnapshot({ isDraft: true }),
      readiness: makeReadiness({ rule: "pr_draft" }),
      ahead: false,
      uncommittedFiles: 0,
    });
    expect(result).toEqual({ kind: "ready_for_review", primary: true });
  });

  it("returns null for merged, closed, teammate, merge-queued, or auto-merge PRs", () => {
    const readiness = makeReadiness({
      actions: [
        {
          action: { kind: "run_action", name: "Merge", action: mergeOp(false) },
          primary: true,
          unavailable: null,
          caution: null,
        },
      ],
    });
    for (const overrides of [
      { state: "merged" as const },
      { state: "closed" as const },
      { viewerIsAuthor: false },
      { inMergeQueue: true },
      { autoMerge: true },
    ]) {
      expect(
        pullRequestMergeAction({
          streamId: "stream-1",
          pr: makeSnapshot(overrides),
          readiness,
          ahead: false,
          uncommittedFiles: 0,
        }),
      ).toBeNull();
    }
  });

  it("falls back from snapshot when another readiness rule preempts the PR target", () => {
    const preempted = makeReadiness({
      rule: "session_working",
      fromStream: { id: "child-1", title: "Child" },
      actions: [],
    });

    expect(
      pullRequestMergeAction({
        streamId: "stream-1",
        pr: makeSnapshot(),
        readiness: preempted,
        ahead: false,
        uncommittedFiles: 0,
      }),
    ).toEqual({
      kind: "merge",
      action: mergeOp(false),
      primary: false,
      mergeQueue: false,
      unavailable: null,
      caution: null,
    });

    expect(
      pullRequestMergeAction({
        streamId: "stream-1",
        pr: makeSnapshot({
          checks: { state: "pending", passed: 0, failed: 0, pending: 1, failing: [], runs: [] },
          mergeState: "blocked",
        }),
        readiness: preempted,
        ahead: false,
        uncommittedFiles: 0,
      }),
    ).toEqual({
      kind: "merge",
      action: mergeOp(true),
      primary: false,
      mergeQueue: false,
      unavailable: null,
      caution: null,
    });

    expect(
      pullRequestMergeAction({
        streamId: "stream-1",
        pr: makeSnapshot(),
        readiness: preempted,
        ahead: true,
        uncommittedFiles: 0,
      }),
    ).toMatchObject({
      kind: "merge",
      unavailable: "Push your changes first",
    });

    expect(
      pullRequestMergeAction({
        streamId: "stream-1",
        pr: makeSnapshot({
          checks: { state: "failing", passed: 0, failed: 1, pending: 0, failing: ["ci"], runs: [] },
          mergeState: "blocked",
        }),
        readiness: preempted,
        ahead: false,
        uncommittedFiles: 0,
      }),
    ).toMatchObject({
      kind: "merge",
      unavailable: "Checks are failing",
    });
  });
});
