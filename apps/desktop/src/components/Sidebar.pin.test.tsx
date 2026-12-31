// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { actionFeedback } from "../api/actionFeedback";
import { mockBackend } from "../api/mock";
import type { AlphaFeature } from "../bindings/AlphaFeature";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { buildAttentionGroups } from "../lib/tree";
import { stream } from "../lib/streamFixture.test-support";
import { Sidebar, type Grouping } from "./Sidebar";

async function setAlpha(features: AlphaFeature[]) {
  const settings = await mockBackend.settings();
  await mockBackend.dispatch({
    type: "set_settings",
    settings: { ...settings, alphaFeatures: features },
  });
}

beforeEach(async () => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await setAlpha([]);
});

afterEach(async () => {
  for (const entry of actionFeedback.snapshot()) actionFeedback.dismiss(entry.id);
  await setAlpha([]);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function flush(ms = 40) {
  for (let i = 0; i < 4; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, ms));
    });
  }
}

async function mountSidebar({
  streams,
  grouping,
  onOrder = () => undefined,
}: {
  streams: StreamSummary[];
  grouping: Grouping;
  onOrder?: (order: StreamId[]) => void;
}) {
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
          onOrder={onOrder}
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

function rowOf(host: HTMLElement, id: string): HTMLElement {
  const row = host.querySelector(`[data-stream-id="${id}"]`);
  if (!(row instanceof HTMLElement)) throw new Error(`Expected row for ${id}`);
  return row;
}

function labelOf(host: HTMLElement, id: string, title: string): HTMLElement {
  const label = [...rowOf(host, id).querySelectorAll("button")].find((b) =>
    b.textContent.includes(title),
  );
  if (!(label instanceof HTMLElement)) throw new Error(`Expected label for ${id}`);
  return label;
}

function moreOf(host: HTMLElement, id: string): HTMLElement {
  const more = rowOf(host, id).querySelector('button[aria-label="More"]');
  if (!(more instanceof HTMLElement)) throw new Error(`Expected More button for ${id}`);
  return more;
}

function press(element: HTMLElement) {
  act(() => {
    element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  });
  act(() => {
    element.click();
  });
}

function menuItem(text: string): HTMLElement {
  const found = [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].find(
    (item) => item.textContent.trim() === text,
  );
  if (!(found instanceof HTMLElement)) throw new Error(`Expected menu item "${text}"`);
  return found;
}

function streamIdsIn(root: ParentNode): string[] {
  return [...root.querySelectorAll("[data-stream-id]")].map(
    (item) => item.getAttribute("data-stream-id") ?? "",
  );
}

function groupHeaders(host: HTMLElement): [string, string][] {
  return [...host.querySelectorAll("section.stream-group")].map((section) => {
    const label = section.querySelector(".stream-group-toggle .truncate")?.textContent.trim() ?? "";
    const count = section.querySelector(".stream-group-header > span")?.textContent.trim() ?? "";
    return [label, count];
  });
}

it("pins and unpins a stream from the sidebar stream menu, including multi-select", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const a = stream("a", { repository: repoId });
  a.stream.title = "Stream A";
  const b = stream("b", { repository: repoId, pinnedAt: 100 });
  b.stream.title = "Stream B";
  const c = stream("c", { repository: repoId, pinnedAt: 200 });
  c.stream.title = "Stream C";

  const dispatch = vi
    .spyOn(backend, "dispatch")
    .mockResolvedValue({ type: "stream_pinned_set", stream: a.stream });

  const { host, cleanup } = await mountSidebar({
    streams: [a, b, c],
    grouping: "repository",
  });
  try {
    // Single unpinned stream -> Pin
    press(moreOf(host, "a"));
    act(() => {
      menuItem("Pin").click();
    });
    await flush(10);
    expect(dispatch).toHaveBeenCalledWith({
      type: "set_stream_pinned",
      streamId: "a",
      pinned: true,
    });

    // Single pinned stream -> Unpin
    dispatch.mockClear();
    press(moreOf(host, "b"));
    act(() => {
      menuItem("Unpin").click();
    });
    await flush(10);
    expect(dispatch).toHaveBeenCalledWith({
      type: "set_stream_pinned",
      streamId: "b",
      pinned: false,
    });

    // Multi-select mix (unpinned + pinned) -> pins the unpinned one
    dispatch.mockClear();
    for (const [id, title] of [
      ["a", "Stream A"],
      ["b", "Stream B"],
    ] as const) {
      act(() => {
        labelOf(host, id, title).dispatchEvent(
          new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true }),
        );
      });
    }
    press(moreOf(host, "b"));
    act(() => {
      menuItem("Pin 2 streams").click();
    });
    await flush(10);
    expect(dispatch.mock.calls.map(([action]) => action)).toEqual([
      { type: "set_stream_pinned", streamId: "a", pinned: true },
    ]);

    // Multi-select all pinned -> Unpin 2 streams
    dispatch.mockClear();
    // Clear selection first by clicking without meta, then multi-select b and c.
    act(() => {
      labelOf(host, "b", "Stream B").dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true }),
      );
    });
    act(() => {
      labelOf(host, "b", "Stream B").dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true }),
      );
    });
    act(() => {
      labelOf(host, "c", "Stream C").dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true, metaKey: true }),
      );
    });
    press(moreOf(host, "c"));
    act(() => {
      menuItem("Unpin 2 streams").click();
    });
    await flush(10);
    expect(dispatch.mock.calls.map(([action]) => action)).toEqual([
      { type: "set_stream_pinned", streamId: "b", pinned: false },
      { type: "set_stream_pinned", streamId: "c", pinned: false },
    ]);
  } finally {
    cleanup();
  }
});

it("anchors pinned streams in a Pinned group at the top of Attention while keeping Overview counts", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const pinnedNeedsYou = stream("pinned-needs", { repository: repoId, pinnedAt: 200 });
  pinnedNeedsYou.status.group = "needs_you";
  const pinnedIdle = stream("pinned-idle", { repository: repoId, pinnedAt: 100 });
  pinnedIdle.status.group = "idle";
  const regularNeedsYou = stream("regular-needs", { repository: repoId });
  regularNeedsYou.status.group = "needs_you";

  let reportedOrder: StreamId[] = [];
  const { host, cleanup } = await mountSidebar({
    streams: [regularNeedsYou, pinnedIdle, pinnedNeedsYou],
    grouping: "attention",
    onOrder: (order) => {
      reportedOrder = order;
    },
  });
  try {
    expect(groupHeaders(host)).toEqual([
      ["Pinned", "2"],
      ["Needs you", "1"],
    ]);
    expect(streamIdsIn(host)).toEqual(["pinned-needs", "pinned-idle", "regular-needs"]);
    expect(reportedOrder).toEqual(["pinned-needs", "pinned-idle", "regular-needs"]);
    // Overview badge still counts both Needs you streams (pinned + regular).
    const overviewBadge = host.querySelector('[title="Streams that need you"]');
    expect(overviewBadge?.textContent.trim()).toBe("2");
    // Inside the Pinned group, rows omit redundant pin icons.
    expect(rowOf(host, "pinned-needs").querySelector(".tree-pin")).toBeNull();
  } finally {
    cleanup();
  }
});

it("pins streams to the top of their repository group with a pin icon", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const recent = stream("recent", { repository: repoId });
  recent.lastActivityAt = 999;
  const pinned = stream("pinned", { repository: repoId, pinnedAt: 50 });
  pinned.lastActivityAt = 10;

  const { host, cleanup } = await mountSidebar({
    streams: [recent, pinned],
    grouping: "repository",
  });
  try {
    expect(streamIdsIn(host)).toEqual(["pinned", "recent"]);
    expect(rowOf(host, "pinned").querySelector(".tree-pin")).not.toBeNull();
    expect(rowOf(host, "recent").querySelector(".tree-pin")).toBeNull();
  } finally {
    cleanup();
  }
});

it("shows a Pinned group per phase when Split attention by phase is on", async () => {
  await setAlpha(["split_attention_by_phase"]);
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const pinnedPlan = stream("pinned-plan", { repository: repoId, planning: true, pinnedAt: 100 });
  pinnedPlan.status.group = "idle";
  const otherPlan = stream("other-plan", { repository: repoId, planning: true });
  otherPlan.status.group = "needs_you";
  const pinnedDelivery = stream("pinned-delivery", {
    repository: repoId,
    planning: false,
    pinnedAt: 200,
  });
  pinnedDelivery.status.group = "idle";

  const { host, cleanup } = await mountSidebar({
    streams: [otherPlan, pinnedPlan, pinnedDelivery],
    grouping: "attention",
  });
  try {
    const planningSection = host.querySelector('section[aria-label="Planning"]');
    const deliverySection = host.querySelector('section[aria-label="Delivery"]');
    expect(planningSection ? streamIdsIn(planningSection) : []).toEqual([
      "pinned-plan",
      "other-plan",
    ]);
    expect(deliverySection ? streamIdsIn(deliverySection) : []).toEqual(["pinned-delivery"]);
  } finally {
    cleanup();
  }
});
