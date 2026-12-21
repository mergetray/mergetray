// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { PullRequestState } from "../bindings/PullRequestState";
import type { PullRequestStatus } from "../bindings/PullRequestStatus";
import type { StreamSummary } from "../bindings/StreamSummary";
import { stream } from "../lib/streamFixture.test-support";
import { buildAttentionGroups } from "../lib/tree";
import { Sidebar, type Grouping } from "./Sidebar";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function flush() {
  for (let i = 0; i < 4; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
}

function withPullRequest(
  summary: StreamSummary,
  {
    number,
    headBranch,
    baseBranch,
    state = "open",
  }: {
    number: number;
    headBranch: string;
    baseBranch: string;
    state?: PullRequestState;
  },
): StreamSummary {
  const pullRequest: PullRequestStatus = {
    repo: { owner: "acme", name: "widgets" },
    number,
    url: `https://github.com/acme/widgets/pull/${String(number)}`,
    author: "alice",
    viewerIsAuthor: true,
    state,
    headBranch,
    baseBranch,
    checks: { state: "passing", passed: 1, failed: 0, pending: 0, failing: [], runs: [] },
    reviewDecision: null,
    approvedBy: [],
    changesRequestedBy: [],
    reviewRequestedFrom: [],
    unresolvedThreads: 0,
    fixedThreads: 0,
    mergeable: "mergeable",
    mergeState: "CLEAN",
    canMerge: false,
    autoMerge: false,
    additions: 10,
    deletions: 2,
    fetchedAt: 100,
    basePullRequest: null,
    basePullRequestState: null,
  };
  return {
    ...summary,
    status: {
      ...summary.status,
      pullRequest,
    },
  };
}

async function mountSidebar(streams: StreamSummary[], grouping: Grouping) {
  const repositories = await mockBackend.listRepositories();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Sidebar
          repositories={repositories}
          streams={streams}
          grouping={grouping}
          attentionGroups={buildAttentionGroups(streams)}
          onOrder={() => undefined}
          onGrouping={() => undefined}
          selectedStreamId={null}
          homeSelected={false}
          metricsSelected={false}
          automationsSelected={false}
          onAutomations={() => undefined}
          automationAttention={0}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onHome={() => undefined}
          settingsSelected={false}
          onSettings={() => undefined}
          onMetrics={() => undefined}
          creatingStream={false}
          onNewStream={() => undefined}
          status={null}
          resizer={null}
        />
      </QueryClientProvider>,
    );
  });
  await flush();
  return {
    host,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

it("lays out stacked PR trains from stream summaries without fetching listPullRequests", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const listPullRequests = vi.spyOn(backend, "listPullRequests");

  // Give top a newer timestamp than base so newest-first order puts top before base,
  // proving train ordering reorders base ahead of top.
  const closed = withPullRequest(stream("pr-closed", { repository: repoId }), {
    number: 3,
    headBranch: "feature/closed",
    baseBranch: "feature/top",
    state: "closed",
  });
  const base = withPullRequest(stream("pr-base", { repository: repoId }), {
    number: 1,
    headBranch: "feature/base",
    baseBranch: "main",
  });
  const top = withPullRequest(stream("pr-top", { repository: repoId }), {
    number: 2,
    headBranch: "feature/top",
    baseBranch: "feature/base",
  });
  const streams = [top, base, closed];

  const repoView = await mountSidebar(streams, "repository");
  try {
    const ids = [...repoView.host.querySelectorAll("li[data-stream-id]")].map((row) =>
      row.getAttribute("data-stream-id"),
    );
    expect(ids).toEqual(["pr-base", "pr-top", "pr-closed"]);

    const baseDot = repoView.host.querySelector('[data-stream-id="pr-base"] .tree-dot');
    const topDot = repoView.host.querySelector('[data-stream-id="pr-top"] .tree-dot');
    const closedDot = repoView.host.querySelector('[data-stream-id="pr-closed"] .tree-dot');
    expect(baseDot?.classList.contains("tree-dot-train-down")).toBe(true);
    expect(baseDot?.classList.contains("tree-dot-train-up")).toBe(false);
    expect(topDot?.classList.contains("tree-dot-train-up")).toBe(true);
    expect(topDot?.classList.contains("tree-dot-train-down")).toBe(false);
    expect(closedDot?.classList.contains("tree-dot-train-up")).toBe(false);
    expect(listPullRequests).not.toHaveBeenCalled();
  } finally {
    repoView.cleanup();
  }

  const attentionView = await mountSidebar(streams, "attention");
  try {
    expect(listPullRequests).not.toHaveBeenCalled();
  } finally {
    attentionView.cleanup();
  }
});
