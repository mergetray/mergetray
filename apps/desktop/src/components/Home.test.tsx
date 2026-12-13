// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamSummary } from "../bindings/StreamSummary";
import { buildAttentionGroups } from "../lib/tree";
import { stream } from "../lib/streamFixture.test-support";
import { DEFAULT_OVERVIEW, Home, type Mode, type OverviewState } from "./Home";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 80) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function mountHome(
  streams: StreamSummary[],
  repositories: RepositoryView[],
  initialMode: Mode = "inbox",
  initialState: OverviewState = DEFAULT_OVERVIEW,
) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  function Harness() {
    const [mode, setMode] = useState<Mode>(initialMode);
    const [state, setState] = useState<OverviewState>(initialState);
    return (
      <QueryClientProvider client={client}>
        <Home
          attentionGroups={buildAttentionGroups(streams)}
          mode={mode}
          onModeChange={setMode}
          state={state}
          onStateChange={setState}
          repositories={repositories}
          streams={streams}
          onSelectStream={() => undefined}
          onOpenSource={() => undefined}
          onNewStream={() => undefined}
          sidebarOpen
          onRegisterRepository={() => undefined}
        />
      </QueryClientProvider>
    );
  }

  act(() => {
    root.render(<Harness />);
  });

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

function makePullSummary(
  id: string,
  repositoryId: string,
  options: {
    title: string;
    nextAction: string;
    author: string;
    unread?: boolean;
    checksState?: "passing" | "failing" | "pending" | "none";
  },
): StreamSummary {
  const summary = stream(id, { repository: repositoryId, category: "needs_you" });
  summary.stream.title = options.title;
  summary.status.group = "needs_you";
  summary.status.delivery = "in_review";
  summary.readiness.nextAction = options.nextAction;
  summary.status.pendingActions = [
    {
      stableKey: `re-review:${id}`,
      rule: "pr_awaiting_re_review",
      priority: 1,
      category: "needs_you",
      label: options.nextAction,
      responsible: { kind: "you" },
      handledBy: null,
      target: {
        kind: "pull_request",
        number: 97,
        url: "https://github.com/acme/widgets/pull/97",
        canMerge: false,
        mergeQueueEnabled: false,
      },
      actions: [],
    },
  ];
  if (options.unread) {
    summary.status.unreadSources = [{ type: "session_output", sessionId: "s-1", turnId: "t-1" }];
  }
  summary.status.pullRequest = {
    number: 97,
    url: "https://github.com/acme/widgets/pull/97",
    repo: { owner: "acme", name: "widgets" },
    state: "open",
    author: options.author,
    viewerIsAuthor: options.author === "you",
    mergeable: "mergeable",
    mergeState: "clean",
    canMerge: false,
    reviewDecision: "review_required",
    reviewRequestedFrom: [],
    approvedBy: [],
    changesRequestedBy: [],
    unresolvedThreads: 0,
    fixedThreads: 0,
    additions: 120,
    deletions: 18,
    checks: {
      state: options.checksState ?? "passing",
      passed: 1,
      failed: options.checksState === "failing" ? 1 : 0,
      pending: 0,
      failing: options.checksState === "failing" ? ["Lint"] : [],
      runs: [],
    },
    autoMerge: false,
    basePullRequest: null,
    basePullRequestState: null,
    fetchedAt: Date.now(),
  };
  return summary;
}

it("wraps long Next move links, separates Delivery metadata, and keeps spaces around the unread dot", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const summary = makePullSummary("polish", repoId, {
    title: "Polish checkout wording",
    nextAction: "Re-review #97 to resolve 2 fixed comments on GitHub",
    author: "alexandra-very-long-handle",
    unread: true,
  });

  const view = mountHome([summary], repositories);
  await settle();
  try {
    const row = view.host.querySelector(".overview-table tbody tr");
    if (!row) throw new Error("Expected an Overview table row");

    // 1. Space before the middle dot in "widgets · Read output", with the dot outside the link button.
    const context = row.querySelector("td:first-child .overview-context");
    const readButton = context?.querySelector("button");
    expect(context?.textContent).toBe("widgets · Read output");
    expect(readButton?.textContent).toBe("Read output");

    // 2. Long Next move link must allow wrapping (never carry whitespace-nowrap).
    const nextMoveButton = row.querySelector("td:nth-child(2) button");
    expect(nextMoveButton?.textContent).toBe("Re-review #97 to resolve 2 fixed comments on GitHub");
    expect(nextMoveButton?.className).not.toContain("whitespace-nowrap");
    expect(nextMoveButton?.className).toContain("whitespace-normal");

    // 3. Delivery separates PR link + badge from the metadata row containing author + diff counts.
    const deliveryMeta = row.querySelector("td:nth-child(3) .overview-delivery-meta");
    expect(deliveryMeta?.textContent).toContain("by alexandra-very-long-handle");
    expect(deliveryMeta?.querySelector(".diff-stat")?.textContent).toContain("+120");
    expect(row.querySelector("td:nth-child(3) .overview-delivery .diff-stat")).toBeNull();
  } finally {
    view.cleanup();
  }
});

it("simplifies Overview filters into primary controls plus a Filters popover with removable chips", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const passing = makePullSummary("passing", repoId, {
    title: "Passing stream",
    nextAction: "Review #1",
    author: "ana",
    checksState: "passing",
  });
  const failing = makePullSummary("failing", repoId, {
    title: "Failing stream",
    nextAction: "Fix checks",
    author: "bo",
    checksState: "failing",
  });

  const view = mountHome([passing, failing], repositories, "inbox", {
    ...DEFAULT_OVERVIEW,
    checks: "failing",
  });
  await settle();
  try {
    // Primary toolbar has concise primary selects + Filters popover trigger + Sort (not the 8-select wall).
    const toolbar = view.host.querySelector(".overview-toolbar");
    if (!toolbar) throw new Error("Expected simplified .overview-toolbar");
    const directSelectButtons = toolbar.querySelectorAll(
      ":scope > .overview-toolbar-filters > button[aria-haspopup='listbox']",
    );
    expect(directSelectButtons.length).toBeLessThanOrEqual(2);

    // Filters trigger reports the active secondary filter count.
    const filtersButton = [...toolbar.querySelectorAll("button")].find((button) =>
      button.textContent.includes("Filters"),
    );
    if (!(filtersButton instanceof HTMLButtonElement)) throw new Error("Expected Filters button");
    expect(filtersButton.textContent).toContain("1");

    // Only the failing stream is shown while checks=failing is active.
    const titles = [...view.host.querySelectorAll(".overview-table tbody .row-title")].map(
      (el) => el.textContent,
    );
    expect(titles).toEqual(["Failing stream"]);

    // Active secondary filter appears as a removable chip; removing it restores both rows.
    const removeChecks = view.host.querySelector(
      "button[aria-label='Remove Checks: Failing filter']",
    );
    if (!(removeChecks instanceof HTMLButtonElement))
      throw new Error("Expected removable Checks filter chip");
    act(() => {
      removeChecks.click();
    });
    await settle();

    const restoredTitles = [...view.host.querySelectorAll(".overview-table tbody .row-title")].map(
      (el) => el.textContent,
    );
    expect(restoredTitles).toContain("Passing stream");
    expect(restoredTitles).toContain("Failing stream");
  } finally {
    view.cleanup();
  }
});
