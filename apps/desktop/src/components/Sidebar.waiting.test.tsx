// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { WaitingOn } from "../bindings/WaitingOn";
import { buildAttentionGroups } from "../lib/tree";
import { stream } from "../lib/streamFixture.test-support";
import { Sidebar } from "./Sidebar";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 200) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

async function mountSidebar(streams: StreamSummary[], onOrder: (order: StreamId[]) => void) {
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
          grouping="attention"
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
  return host;
}

function waiting(id: string, on: WaitingOn | null, lastActivityAt: number): StreamSummary {
  const summary = stream(id);
  summary.status.group = "waiting";
  summary.status.waitingOn = on;
  summary.lastActivityAt = lastActivityAt;
  return summary;
}

/** The Waiting group's sub-folder headings, as "label count". */
function folders(host: HTMLElement): string[] {
  return [...host.querySelectorAll(".stream-subgroup-header")].map((header) =>
    [...header.children].map((part) => part.textContent.trim()).join(" "),
  );
}

it("splits the sidebar's Waiting group into collapsible folders, hiding empty ones", async () => {
  const needsYou = stream("needs-you");
  needsYou.status.group = "needs_you";
  const streams = [
    needsYou,
    waiting("checks-old", "checks", 100),
    waiting("built", "sub_streams", 300),
    waiting("review", "review", 50),
    waiting("checks-new", "checks", 200),
    waiting("unknown", null, 10),
  ];
  let order: StreamId[] = [];
  const host = await mountSidebar(streams, (next) => {
    order = next;
  });

  expect(folders(host)).toEqual([
    "Waiting for review 1",
    "CI running 2",
    "Being built 1",
    "Other 1",
  ]);
  // Rows run folder by folder, newest first within each, as they're drawn.
  expect(order).toEqual(["needs-you", "review", "checks-new", "checks-old", "built", "unknown"]);

  const toggle = [
    ...host.querySelectorAll<HTMLButtonElement>(".stream-subgroup-header button"),
  ].find((button) => button.textContent.includes("CI running"));
  if (!toggle) throw new Error("Expected a CI running folder");
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  act(() => {
    toggle.click();
  });
  await settle(0);
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(host.querySelector('[data-stream-id="checks-new"]')).toBeNull();
  expect(order).toEqual(["needs-you", "review", "built", "unknown"]);
  // The folder keeps its count while collapsed.
  expect(folders(host)).toContain("CI running 2");
});
