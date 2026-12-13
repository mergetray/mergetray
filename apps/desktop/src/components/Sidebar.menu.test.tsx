// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { actionFeedback } from "../api/actionFeedback";
import { mockBackend } from "../api/mock";
import type { StreamSummary } from "../bindings/StreamSummary";
import { Sidebar } from "./Sidebar";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});
afterEach(() => {
  for (const entry of actionFeedback.snapshot()) actionFeedback.dismiss(entry.id);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function flush() {
  for (let i = 0; i < 4; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
}

function makeStream(template: StreamSummary, id: string, title: string): StreamSummary {
  return {
    ...template,
    effectiveAttention: "active",
    stream: { ...template.stream, id, title, parentId: null, attention: "active" },
    status: {
      ...template.status,
      snooze: { ...template.status.snooze, effective: null },
      lifecycle: { ...template.status.lifecycle, state: "open" },
    },
  };
}

async function mountSidebar(streams: StreamSummary[]) {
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
          grouping="repository"
          attentionGroups={[]}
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

function rowOf(host: HTMLElement, id: string): HTMLElement {
  const row = host.querySelector(`[data-stream-id="${id}"]`);
  if (!(row instanceof HTMLElement)) throw new Error(`Expected a row for ${id}`);
  return row;
}

function labelOf(host: HTMLElement, id: string, title: string): HTMLElement {
  const label = [...rowOf(host, id).querySelectorAll("button")].find((b) =>
    b.textContent.includes(title),
  );
  if (!(label instanceof HTMLElement)) throw new Error(`Expected a label for ${id}`);
  return label;
}

function moreOf(host: HTMLElement, id: string): HTMLElement {
  const more = rowOf(host, id).querySelector('button[aria-label="More"]');
  if (!(more instanceof HTMLElement)) throw new Error(`Expected a More button for ${id}`);
  return more;
}

/** A real click: mousedown, then click. */
function press(element: HTMLElement) {
  act(() => {
    element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  });
  act(() => {
    element.click();
  });
}

function menuItems(): string[] {
  return [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].map((item) =>
    item.textContent.trim(),
  );
}

async function streamsAB() {
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a preview stream");
  return [
    makeStream(sample, "a", "Stream A"),
    makeStream(sample, "b", "Stream B"),
    makeStream(sample, "c", "Stream C"),
  ];
}

it("opens the same menu from a row's More button as from Control-click", async () => {
  const { host, cleanup } = await mountSidebar(await streamsAB());
  try {
    act(() => {
      labelOf(host, "a", "Stream A").dispatchEvent(
        new MouseEvent("contextmenu", { bubbles: true, cancelable: true }),
      );
    });
    const fromContextMenu = menuItems();
    expect(fromContextMenu.length).toBeGreaterThan(0);
    act(() => {
      document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    });
    expect(document.querySelector('[role="menu"]')).toBeNull();

    press(moreOf(host, "a"));
    expect(moreOf(host, "a").getAttribute("aria-expanded")).toBe("true");
    expect(menuItems()).toEqual(fromContextMenu);
  } finally {
    cleanup();
  }
});

it("acts on every picked stream when More is clicked on a picked row", async () => {
  const streams = await streamsAB();
  const [first] = streams;
  if (!first) throw new Error("Expected streams");
  const dispatch = vi
    .spyOn(backend, "dispatch")
    .mockResolvedValue({ type: "attention_set", stream: first.stream });
  const { host, cleanup } = await mountSidebar(streams);
  try {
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
    expect(menuItems()).toContain("Archive 2 streams");

    const snooze = [...document.querySelectorAll('[role="menuitem"]')].find(
      (item) => item.textContent.trim() === "Until new activity",
    );
    if (!(snooze instanceof HTMLElement)) throw new Error("Expected a snooze choice");
    act(() => {
      snooze.click();
    });
    await flush();

    const snoozed = dispatch.mock.calls.map(([action]) => action);
    expect(snoozed.map((action) => ("streamId" in action ? action.streamId : null))).toEqual([
      "a",
      "b",
    ]);
    for (const action of snoozed) {
      expect(action).toMatchObject({ type: "set_attention", change: { state: "snoozed" } });
    }
  } finally {
    cleanup();
  }
});

it("picks only its own row when More is clicked on a row that isn't picked", async () => {
  const { host, cleanup } = await mountSidebar(await streamsAB());
  try {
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

    press(moreOf(host, "c"));
    expect(rowOf(host, "c").getAttribute("aria-selected")).toBe("true");
    expect(rowOf(host, "a").getAttribute("aria-selected")).toBe("false");
    expect(rowOf(host, "b").getAttribute("aria-selected")).toBe("false");
    expect(menuItems()).toContain("Make a sub-stream of…");
  } finally {
    cleanup();
  }
});

it("closes its menu when More is clicked again", async () => {
  const { host, cleanup } = await mountSidebar(await streamsAB());
  try {
    press(moreOf(host, "a"));
    expect(document.querySelector('[role="menu"]')).not.toBeNull();

    press(moreOf(host, "a"));
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(moreOf(host, "a").getAttribute("aria-expanded")).toBe("false");
  } finally {
    cleanup();
  }
});
