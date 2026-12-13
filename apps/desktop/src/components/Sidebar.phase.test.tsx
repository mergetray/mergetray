// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { AlphaFeature } from "../bindings/AlphaFeature";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { buildAttentionGroups } from "../lib/tree";
import { stream } from "../lib/streamFixture.test-support";
import { SettingsView } from "./SettingsView";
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
  await setAlpha([]);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 200) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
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
  await settle();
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

function stageLabels(host: HTMLElement): string[] {
  return [...host.querySelectorAll("section.sidebar-stage")].map(
    (section) => section.getAttribute("aria-label") ?? "",
  );
}

function streamIdsIn(root: ParentNode): string[] {
  return [...root.querySelectorAll("[data-stream-id]")].map(
    (item) => item.getAttribute("data-stream-id") ?? "",
  );
}

it("keeps sidebar streams unsplit by default in both Attention and Repository groupings", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const delivery = stream("delivery-stream", { repository: repoId, planning: false });
  delivery.status.group = "needs_you";
  delivery.lastActivityAt = 100;

  const planning = stream("planning-stream", { repository: repoId, planning: true });
  planning.status.group = "needs_you";
  planning.lastActivityAt = 200;

  const snoozed = stream("snoozed-stream", { repository: repoId, planning: false });
  snoozed.status.inInbox = false;
  snoozed.status.snooze.effective = {
    source: { id: "snoozed-stream", title: "snoozed-stream" },
    scope: "stream",
    snoozedAt: 50,
    wake: { kind: "time", at: 500 },
  };

  let reportedOrder: StreamId[] = [];
  const attention = await mountSidebar({
    streams: [delivery, planning, snoozed],
    grouping: "attention",
    onOrder: (order) => {
      reportedOrder = order;
    },
  });
  try {
    expect(stageLabels(attention.host)).toEqual([]);
    // Both planning and delivery streams appear together in Needs you; Snoozed starts collapsed.
    expect(streamIdsIn(attention.host)).toEqual(["delivery-stream", "planning-stream"]);
    expect(reportedOrder).toEqual(["delivery-stream", "planning-stream"]);

    const snoozedToggle = [...attention.host.querySelectorAll("button.stream-group-toggle")].find(
      (button) => button.textContent.includes("Snoozed"),
    );
    if (!(snoozedToggle instanceof HTMLButtonElement))
      throw new Error("Expected Snoozed group toggle");
    expect(snoozedToggle.getAttribute("aria-expanded")).toBe("false");
    act(() => {
      snoozedToggle.click();
    });
    await settle();
    expect(streamIdsIn(attention.host)).toEqual([
      "delivery-stream",
      "planning-stream",
      "snoozed-stream",
    ]);
  } finally {
    attention.cleanup();
  }

  // In Repository grouping, a delivery child stays nested under its planning parent.
  const parent = stream("planning-parent", { repository: repoId, planning: true });
  const child = stream("delivery-child", {
    repository: repoId,
    parent: "planning-parent",
    planning: false,
  });
  const repo = await mountSidebar({
    streams: [parent, child],
    grouping: "repository",
  });
  try {
    expect(stageLabels(repo.host)).toEqual([]);
    const parentItem = repo.host.querySelector('[data-stream-id="planning-parent"]');
    expect(parentItem?.querySelector('[data-stream-id="delivery-child"]')).not.toBeNull();
  } finally {
    repo.cleanup();
  }
});

it("splits sidebar streams into Planning and Delivery sections when the alpha setting is on", async () => {
  await setAlpha(["split_attention_by_phase"]);
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const delivery = stream("delivery-stream", { repository: repoId, planning: false });
  delivery.status.group = "needs_you";
  delivery.lastActivityAt = 100;

  const planning = stream("planning-stream", { repository: repoId, planning: true });
  planning.status.group = "needs_you";
  planning.lastActivityAt = 200;

  let reportedOrder: StreamId[] = [];
  const attention = await mountSidebar({
    streams: [delivery, planning],
    grouping: "attention",
    onOrder: (order) => {
      reportedOrder = order;
    },
  });
  try {
    expect(stageLabels(attention.host)).toEqual(["Planning", "Delivery"]);
    const planningSection = attention.host.querySelector('section[aria-label="Planning"]');
    const deliverySection = attention.host.querySelector('section[aria-label="Delivery"]');
    expect(planningSection ? streamIdsIn(planningSection) : []).toEqual(["planning-stream"]);
    expect(deliverySection ? streamIdsIn(deliverySection) : []).toEqual(["delivery-stream"]);
    expect(reportedOrder).toEqual(["planning-stream", "delivery-stream"]);
  } finally {
    attention.cleanup();
  }

  const parent = stream("planning-parent", { repository: repoId, planning: true });
  const child = stream("delivery-child", {
    repository: repoId,
    parent: "planning-parent",
    planning: false,
  });
  const repo = await mountSidebar({
    streams: [parent, child],
    grouping: "repository",
  });
  try {
    expect(stageLabels(repo.host)).toEqual(["Planning", "Delivery"]);
    const planningSection = repo.host.querySelector('section[aria-label="Planning"]');
    const deliverySection = repo.host.querySelector('section[aria-label="Delivery"]');
    expect(planningSection ? streamIdsIn(planningSection) : []).toEqual(["planning-parent"]);
    expect(deliverySection ? streamIdsIn(deliverySection) : []).toEqual(["delivery-child"]);
  } finally {
    repo.cleanup();
  }
});

it("toggles Split attention by phase in Settings without dropping other alpha features", async () => {
  await setAlpha(["expand_build_preview"]);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <SettingsView
          tab="general"
          onTab={() => undefined}
          onSelectStream={() => undefined}
          onRegisterRepository={() => undefined}
        />
      </QueryClientProvider>,
    );
  });
  await settle();
  try {
    const toggle = [...host.querySelectorAll('button[role="switch"]')].find((button) => {
      const labelledBy = button.getAttribute("aria-labelledby");
      return (
        labelledBy !== null &&
        document.getElementById(labelledBy)?.textContent.includes("Split attention by phase") ===
          true
      );
    });
    if (!(toggle instanceof HTMLButtonElement))
      throw new Error("Expected Split attention by phase switch");
    expect(toggle.getAttribute("aria-checked")).toBe("false");

    act(() => {
      toggle.click();
    });
    await settle(350);
    expect((await mockBackend.settings()).alphaFeatures).toEqual([
      "expand_build_preview",
      "split_attention_by_phase",
    ]);

    act(() => {
      toggle.click();
    });
    await settle(350);
    expect((await mockBackend.settings()).alphaFeatures).toEqual(["expand_build_preview"]);
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});
