// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { PullRequestPreparation } from "../bindings/PullRequestPreparation";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import { stream } from "../lib/streamFixture.test-support";
import { CreatePullRequestDialog } from "./CreatePullRequestDialog";

const refetchCode = vi.fn(() => Promise.resolve());
const dispatchMutate = vi.fn();
let currentCode: StreamCode;

vi.mock("../api", () => ({
  apiErrorOf: (error: unknown) => ({
    kind: "invalid",
    message: error instanceof Error ? error.message : String(error),
    detail: null,
  }),
  backend: {},
}));

vi.mock("../api/queries", () => ({
  useStreamCode: () => ({
    data: currentCode,
    isPending: false,
    isError: false,
    isPlaceholderData: false,
    refetch: refetchCode,
  }),
  useDispatch: () => ({
    mutate: dispatchMutate,
    isPending: false,
    isError: false,
    error: null,
  }),
}));

function makeDetail(pullRequestPreparation: PullRequestPreparation | null): StreamDetail {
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
    summary: stream("stream-pr"),
    repository: null,
    ancestors: [],
    descendants: [],
    links: [],
    commentStates: [],
    actions: [],
    events: [],
    environment: null,
    terminals: [],
    sessions: [],
    pullRequest: null,
    pullRequestPreparation,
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

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("matchMedia", () => ({
    matches: true,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  }));
  refetchCode.mockClear();
  dispatchMutate.mockClear();
  currentCode = {
    branch: "feat/pr",
    baseBranch: "origin/main",
    baseCommit: "abc123",
    commits: [
      {
        sha: "111",
        title: "Initial commit",
        body: "",
        author: "Dev",
        committedAt: 1,
        files: 1,
        additions: 1,
        deletions: 0,
      },
    ],
    uncommittedFiles: 0,
    untrackedFiles: 0,
    stagedFiles: 0,
    unstagedFiles: 0,
    files: [],
    excludedPaths: [],
    lastTurn: null,
    reviews: [],
    openComments: 0,
    unlistedComments: [],
    operationInProgress: false,
    merged: null,
  };
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

it("refetches branch code when pull request preparation finishes", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  const running: PullRequestPreparation = {
    sessionId: "session-prep",
    provider: "codex",
    status: "running",
    draft: null,
    error: null,
  };
  const ready: PullRequestPreparation = {
    sessionId: "session-prep",
    provider: "codex",
    status: "ready",
    draft: { title: "Prepared PR", body: "## Summary\nUpdated bindings." },
    error: null,
  };

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <CreatePullRequestDialog
            detail={makeDetail(running)}
            onClose={() => undefined}
            onCreated={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    expect(refetchCode).not.toHaveBeenCalled();

    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <CreatePullRequestDialog
            detail={makeDetail(ready)}
            onClose={() => undefined}
            onCreated={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    expect(refetchCode).toHaveBeenCalledTimes(1);

    // Re-rendering while still ready does not repeatedly refetch.
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <CreatePullRequestDialog
            detail={makeDetail(ready)}
            onClose={() => undefined}
            onCreated={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    expect(refetchCode).toHaveBeenCalledTimes(1);
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});

it("refetches branch code on mount when preparation is already ready", () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  const ready: PullRequestPreparation = {
    sessionId: "session-prep",
    provider: "codex",
    status: "ready",
    draft: { title: "Prepared PR", body: "## Summary\nUpdated bindings." },
    error: null,
  };

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <CreatePullRequestDialog
            detail={makeDetail(ready)}
            onClose={() => undefined}
            onCreated={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    expect(refetchCode).toHaveBeenCalledTimes(1);
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
