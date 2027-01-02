// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Action } from "../bindings/Action";
import type { MergeMethods } from "../bindings/MergeMethods";
import type { PullRequest } from "../bindings/PullRequest";
import type { PullRequestSnapshot } from "../bindings/PullRequestSnapshot";
import type { Readiness } from "../bindings/Readiness";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import { stream } from "../lib/streamFixture.test-support";
import { PullRequestsSection } from "./PullRequestsSection";

const dispatchMutate = vi.fn<(action: Action) => void>();
let currentMethods: MergeMethods | undefined;
let currentCode: StreamCode;

vi.mock("../api", () => ({
  apiErrorOf: (error: unknown) => ({
    kind: "invalid",
    message: error instanceof Error ? error.message : String(error),
    detail: null,
  }),
  backend: { openUrl: vi.fn(() => Promise.resolve()) },
}));

vi.mock("../api/queries", () => ({
  useDispatch: () => ({
    mutate: dispatchMutate,
    reset: vi.fn(),
    isPending: false,
    isError: false,
    error: null,
    variables: undefined,
  }),
  useLoadCommentImage: () => () => Promise.resolve(null),
  useMergeMethods: () => ({ data: currentMethods }),
  usePullRequestAvatar: () => ({ data: null }),
  useSessionDetail: () => ({ data: undefined }),
  useStreamCode: () => ({ data: currentCode, isPending: false, isError: false }),
  useStreamDeviceContext: () => undefined,
}));

vi.mock("../lib/blockEditor", () => ({
  createBlockEditor: () => ({
    load: () => undefined,
    markdown: () => "",
    flush: () => undefined,
    hasFocus: () => false,
    destroy: () => undefined,
  }),
}));

function makeSnapshot(overrides: Partial<PullRequestSnapshot> = {}): PullRequestSnapshot {
  return {
    number: 42,
    title: "Add merge actions to PR panel",
    body: "Body text",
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
    additions: 12,
    deletions: 3,
    changedFiles: 2,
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

function makeDetail(
  snapshotOverrides: Partial<PullRequestSnapshot> = {},
  readinessOverrides: Partial<Readiness> = {},
): StreamDetail {
  const snapshot = makeSnapshot(snapshotOverrides);
  const pr: PullRequest = {
    id: "pr-42",
    streamId: "stream-1",
    repo: { owner: "acme", name: "widgets" },
    snapshot,
    fetchedAt: 1_700_000_000_000,
    createdAt: 1_700_000_000_000,
  };
  const summary = stream("stream-1", { repository: "repo-1", category: "needs_you" });
  summary.readiness = {
    category: "needs_you",
    rule: "pr_ready_to_merge",
    nextAction: "#42 · approved, checks passing",
    target: {
      kind: "pull_request",
      number: 42,
      url: snapshot.url,
      canMerge: true,
      mergeQueueEnabled: snapshot.mergeQueueEnabled,
    },
    fromStream: null,
    explanation: { facts: [], candidates: [], rollup: [] },
    actions: [
      {
        action: {
          kind: "run_action",
          name: snapshot.mergeQueueEnabled ? "Merge when ready" : "Merge",
          action: {
            type: "merge_pull_request",
            streamId: "stream-1",
            method: null,
            leaveLocalWork: false,
            whenReady: false,
          },
        },
        primary: true,
        unavailable: null,
        caution: null,
      },
    ],
    ...readinessOverrides,
  };
  return {
    attachedWorkflow: {
      run: null,
      now: null,
      stopsNext: [],
      choices: [],
      newerVersion: false,
      defaultWorkflow: "manual",
      defaultReviewWorkflow: "teammate-pr",
      manualWorkflow: "manual",
      buildAction: null,
      reviewSuggestion: null,
      actions: [],
    },
    streamWorkflow: {
      instance: null,
      current: null,
      suggestedTemplate: "deliver",
      deliverStarts: ["planning", "implement"],
      reviewStarts: ["checkout"],
      decisions: [],
      sessionActivity: null,
      sessionActivityError: null,
    },
    summary,
    repository: {
      repository: {
        id: "repo-1",
        repo: { owner: "acme", name: "widgets" },
        clonePath: "/tmp/widgets",
        defaultBranch: "main",
        createdAt: 0,
        launchCommand: "",
        checksCommand: "",
        excludedFiles: [],
        mergeMethod: "squash",
        previewUnavailable: "",
        agentConfigTrusted: null,
        postAgentReviewsToGithub: false,
      },
      health: "ok",
      codexConfigTrusted: false,
      servers: [],
    },
    ancestors: [],
    descendants: [],
    links: [],
    commentStates: [],
    actions: [],
    events: [],
    environment: {
      environment: {
        id: "env-1",
        streamId: "stream-1",
        repositoryId: "repo-1",
        kind: "worktree",
        path: "/tmp/widgets-wt",
        branch: "feat/merge-box",
        baseRef: "origin/main",
        baseCommit: "0000000",
        state: "active",
        createdAt: 0,
        retiredAt: null,
      },
      health: { state: "ready" },
    },
    terminals: [],
    sessions: [],
    pullRequest: pr,
    pullRequestPreparation: null,
    pullRequestNeedsYou: false,
    fixedReviewThreads: 0,
    reviewActions: [],
    localCommentActions: [],
    localReviewActions: [],
    branchUpdateActions: [],
    readSources: [],
    context: { revision: 0, proposals: [] },
    contextThreads: [],
    hasStoredFiles: false,
  };
}

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dispatchMutate.mockClear();
  currentMethods = {
    allowed: ["merge", "squash", "rebase"],
    preferred: "squash",
    autoMerge: true,
  };
  currentCode = {
    branch: "feat/merge-box",
    baseBranch: "origin/main",
    baseCommit: "0000000",
    commits: [
      {
        sha: "abc1234",
        title: "Add merge actions",
        body: "",
        author: "harvey",
        committedAt: 1_700_000_000_000,
        files: 2,
        additions: 12,
        deletions: 3,
      },
    ],
    uncommittedFiles: 0,
    stagedFiles: 0,
    unstagedFiles: 0,
    untrackedFiles: 0,
    files: [],
    excludedPaths: [],
    lastTurn: null,
    reviews: [],
    openComments: 0,
    unlistedComments: [],
    operationInProgress: false,
    merged: null,
  };
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  queryClient.clear();
  host.remove();
  vi.restoreAllMocks();
});

function renderSection(
  detail: StreamDetail,
  options: { demotePrimary?: boolean; onUpdatePullRequest?: () => void } = {},
) {
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <PullRequestsSection
          detail={detail}
          demotePrimary={options.demotePrimary ?? false}
          onCreatePullRequest={vi.fn()}
          {...(options.onUpdatePullRequest === undefined
            ? {}
            : { onUpdatePullRequest: options.onUpdatePullRequest })}
          onOpenWorkflow={vi.fn()}
          onOpenWorkflowRun={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });
}

function mergeBox(): HTMLElement {
  const box = host.querySelector<HTMLElement>('section[aria-label="Merge status"]');
  if (box === null) throw new Error("Expected MergeBox section");
  return box;
}

function boxButtons(): HTMLButtonElement[] {
  return [...mergeBox().querySelectorAll("button")];
}

it("shows Squash and merge with its method menu in the merge box and dispatches merge", () => {
  renderSection(makeDetail());

  const squashButton = boxButtons().find(
    (button) => button.textContent.trim() === "Squash and merge",
  );
  expect(squashButton).toBeDefined();
  expect(squashButton?.disabled).toBe(false);
  expect(squashButton?.getAttribute("data-variant")).toBe("solid");
  expect(boxButtons().some((button) => button.title === "Merge another way")).toBe(true);

  act(() => {
    squashButton?.click();
  });
  expect(dispatchMutate).toHaveBeenCalledExactlyOnceWith({
    type: "merge_pull_request",
    streamId: "stream-1",
    method: null,
    leaveLocalWork: false,
    whenReady: false,
  });
});

it("demotes the merge button to outline when the header already shows a primary CTA", () => {
  renderSection(makeDetail(), { demotePrimary: true });

  const squashButton = boxButtons().find(
    (button) => button.textContent.trim() === "Squash and merge",
  );
  expect(squashButton?.getAttribute("data-variant")).toBe("outline");
});

it("shows Merge when ready in the merge box while checks are running with auto-merge", () => {
  const detail = makeDetail(
    {
      checks: { state: "pending", passed: 1, failed: 0, pending: 1, failing: [], runs: [] },
      mergeState: "blocked",
    },
    {
      category: "waiting",
      rule: "pr_checks_pending",
      actions: [
        {
          action: {
            kind: "run_action",
            name: "Merge when ready",
            action: {
              type: "merge_pull_request",
              streamId: "stream-1",
              method: null,
              leaveLocalWork: false,
              whenReady: true,
            },
          },
          primary: false,
          unavailable: null,
          caution: null,
        },
      ],
    },
  );
  renderSection(detail);

  const whenReadyButton = boxButtons().find(
    (button) => button.textContent.trim() === "Squash and merge when ready",
  );
  expect(whenReadyButton).toBeDefined();
  expect(whenReadyButton?.disabled).toBe(false);

  act(() => {
    whenReadyButton?.click();
  });
  expect(dispatchMutate).toHaveBeenCalledExactlyOnceWith({
    type: "merge_pull_request",
    streamId: "stream-1",
    method: null,
    leaveLocalWork: false,
    whenReady: true,
  });
});

it("shows Merge when ready without a method menu when a merge queue is enabled", () => {
  renderSection(makeDetail({ mergeQueueEnabled: true }));

  const queueButton = boxButtons().find(
    (button) => button.textContent.trim() === "Merge when ready",
  );
  expect(queueButton).toBeDefined();
  expect(queueButton?.disabled).toBe(false);
  expect(boxButtons().some((button) => button.title === "Merge another way")).toBe(false);
});

it("shows a disabled merge button with the blocker reason when merging is blocked", () => {
  const detail = makeDetail(
    { mergeable: "conflicting", mergeState: "dirty" },
    {
      rule: "pr_conflicts",
      actions: [
        {
          action: {
            kind: "run_action",
            name: "Merge",
            action: {
              type: "merge_pull_request",
              streamId: "stream-1",
              method: null,
              leaveLocalWork: false,
              whenReady: false,
            },
          },
          primary: false,
          unavailable: "It has merge conflicts",
          caution: null,
        },
      ],
    },
  );
  renderSection(detail);

  const button = boxButtons().find((item) => item.textContent.trim() === "Squash and merge");
  expect(button?.disabled).toBe(true);
  expect(button?.title).toBe("It has merge conflicts");
});

it("shows Ready for review in the merge box for draft PRs and dispatches mark_pull_request_ready", () => {
  const detail = makeDetail(
    { isDraft: true },
    {
      rule: "pr_draft",
      actions: [
        {
          action: {
            kind: "run_action",
            name: "Ready for review",
            action: { type: "mark_pull_request_ready", streamId: "stream-1" },
          },
          primary: true,
          unavailable: null,
          caution: null,
        },
      ],
    },
  );
  renderSection(detail);

  const readyButton = boxButtons().find((item) => item.textContent.trim() === "Ready for review");
  expect(readyButton).toBeDefined();
  expect(readyButton?.disabled).toBe(false);
  act(() => {
    readyButton?.click();
  });
  expect(dispatchMutate).toHaveBeenCalledExactlyOnceWith({
    type: "mark_pull_request_ready",
    streamId: "stream-1",
  });
});

it("shows Auto-merge is on without a merge button when auto-merge is already enabled", () => {
  renderSection(
    makeDetail(
      {
        autoMerge: true,
        checks: { state: "pending", passed: 0, failed: 0, pending: 2, failing: [], runs: [] },
        mergeState: "blocked",
      },
      { category: "waiting", rule: "pr_auto_merge", actions: [] },
    ),
  );

  expect(mergeBox().textContent).toContain("Auto-merge is on");
  expect(boxButtons()).toHaveLength(0);
});

it("omits merge actions for merged, closed, merge-queued, and teammate PRs", () => {
  for (const overrides of [
    { state: "merged" as const },
    { state: "closed" as const },
    { inMergeQueue: true },
    { viewerIsAuthor: false },
  ]) {
    renderSection(makeDetail(overrides));
    expect(
      boxButtons().some(
        (button) =>
          button.textContent.includes("Merge") ||
          button.textContent.includes("Squash") ||
          button.textContent.includes("Ready for review"),
      ),
    ).toBe(false);
  }
});

it("prompts before merging when local work would be left behind and wires Update PR", async () => {
  const onUpdatePullRequest = vi.fn();
  const detail = makeDetail(
    {},
    {
      actions: [
        {
          action: {
            kind: "run_action",
            name: "Merge",
            action: {
              type: "merge_pull_request",
              streamId: "stream-1",
              method: null,
              leaveLocalWork: false,
              whenReady: false,
            },
          },
          primary: true,
          unavailable: null,
          caution: "#42 doesn't have your uncommitted changes.",
        },
      ],
    },
  );
  renderSection(detail, { onUpdatePullRequest });

  const squashButton = boxButtons().find(
    (button) => button.textContent.trim() === "Squash and merge",
  );
  await act(async () => {
    squashButton?.click();
    await Promise.resolve();
  });
  expect(dispatchMutate).not.toHaveBeenCalled();

  const updateButton = [...document.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Update PR",
  );
  expect(updateButton).toBeDefined();
  await act(async () => {
    updateButton?.click();
    await Promise.resolve();
  });
  expect(onUpdatePullRequest).toHaveBeenCalledTimes(1);
});
