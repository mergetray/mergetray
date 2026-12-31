// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { queryKeys } from "../api/queries";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { stream } from "../lib/streamFixture.test-support";
import { OpenEntity } from "./EntityCard";
import { Prose } from "./Prose";

const ID = "01a2c9cc-3961-73b4-b3fe-6a18d0e57608";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

function payments(): StreamSummary {
  const summary = stream(ID, { category: "needs_you" });
  summary.stream.title = "Payments";
  summary.readiness.nextAction = "Review the pull request";
  return summary;
}

function mount(text: string, streams: StreamSummary[] | null, onOpen = vi.fn()) {
  const client = new QueryClient({
    defaultOptions: { queries: { staleTime: Infinity, retry: false } },
  });
  if (streams !== null) client.setQueryData(queryKeys.streams, streams);
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const render = (body: string) => {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <OpenEntity value={{ stream: onOpen }}>
            <Prose text={body} />
          </OpenEntity>
        </QueryClientProvider>,
      );
    });
  };
  render(text);
  return { host, client, onOpen, render };
}

it("shows a linked stream as a card with its live title and next step, and opens it", () => {
  const view = mount(`Check [the payments one](mergetray://stream/${ID}) next.`, [payments()]);
  const card = view.host.querySelector<HTMLButtonElement>("button.entity-card");
  expect(card?.textContent).toContain("Payments");
  expect(card?.textContent).toContain("Review the pull request");
  expect(card?.textContent).not.toContain("the payments one");
  // It stays inline in the sentence.
  expect(card?.closest("p")?.textContent).toMatch(/^Check .*Payments.* next\.$/);
  act(() => {
    card?.click();
  });
  expect(view.onOpen).toHaveBeenCalledWith(ID);
});

it("follows the stream when its title or status changes", async () => {
  const view = mount(`[Payments](mergetray://stream/${ID})`, [payments()]);
  const renamed = payments();
  renamed.stream.title = "Refunds";
  renamed.readiness.nextAction = "Merge it";
  renamed.status.pullRequest = {
    repo: { owner: "acme", name: "widgets" },
    number: 42,
    url: "https://github.com/acme/widgets/pull/42",
    author: null,
    viewerIsAuthor: true,
    state: "open",
    headBranch: "refunds",
    baseBranch: "main",
    checks: { state: "passing", passed: 1, failed: 0, pending: 0, failing: [], runs: [] },
    reviewDecision: null,
    approvedBy: [],
    changesRequestedBy: [],
    reviewRequestedFrom: [],
    unresolvedThreads: 0,
    fixedThreads: 0,
    mergeable: "mergeable",
    mergeState: "CLEAN",
    canMerge: true,
    autoMerge: false,
    additions: 1,
    deletions: 0,
    fetchedAt: 0,
    basePullRequest: null,
    basePullRequestState: null,
  };
  await act(async () => {
    view.client.setQueryData(queryKeys.streams, [renamed]);
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  const card = view.host.querySelector(".entity-card");
  expect(card?.textContent).toContain("Refunds");
  expect(card?.textContent).toContain("Merge it");
  expect(card?.textContent).toContain("#42");

  // A next step that names the pull request already says its number.
  renamed.readiness.nextAction = "Update #42 with your changes";
  await act(async () => {
    view.client.setQueryData(queryKeys.streams, [{ ...renamed }]);
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  expect(view.host.querySelector(".entity-card")?.textContent).toBe(
    "RefundsUpdate #42 with your changes",
  );

  // A longer number that starts with the same digits isn't this pull request.
  renamed.readiness.nextAction = "Rebase on #420";
  await act(async () => {
    view.client.setQueryData(queryKeys.streams, [{ ...renamed }]);
    await new Promise((resolve) => setTimeout(resolve, 10));
  });
  expect(view.host.querySelector(".entity-card")?.textContent).toBe("RefundsRebase on #420#42");
});

it("marks an archived stream and still opens it", () => {
  const archived = payments();
  archived.status.lifecycle = {
    state: "done",
    reason: "resolved",
    changedAt: 1,
    closedBy: "human",
  };
  const view = mount(`[Payments](mergetray://stream/${ID})`, [archived]);
  const card = view.host.querySelector<HTMLButtonElement>("button.entity-card");
  expect(card?.textContent).toContain("Archived");
  expect(card?.textContent).not.toContain("Review the pull request");
  act(() => {
    card?.click();
  });
  expect(view.onOpen).toHaveBeenCalledWith(ID);
});

it("keeps the link's words for a deleted stream, without a way to open it", () => {
  const view = mount(`[Old payments](mergetray://stream/${ID})`, []);
  expect(view.host.querySelector("button")).toBeNull();
  const card = view.host.querySelector(".entity-card");
  expect(card?.textContent).toContain("Old payments");
  expect(card?.textContent).toContain("Deleted");
});

it("shows the link's words while the list loads, and opens by id", () => {
  const view = mount(`[Payments](mergetray://stream/${ID})`, null);
  const card = view.host.querySelector<HTMLButtonElement>("button.entity-card");
  expect(card?.textContent).toContain("Payments");
  act(() => {
    card?.click();
  });
  expect(view.onOpen).toHaveBeenCalledWith(ID satisfies StreamId);
});

it("lays out a card per list item", () => {
  const view = mount(
    `- [Payments](mergetray://stream/${ID}): waiting on you\n- [Payments](mergetray://stream/${ID})`,
    [payments()],
  );
  expect(view.host.querySelectorAll("li .entity-card")).toHaveLength(2);
});
