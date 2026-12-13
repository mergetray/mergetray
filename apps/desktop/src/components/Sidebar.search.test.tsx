// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { openDialog } from "../lib/keyboardTargets";
import { handleSubmitShortcut } from "../lib/submitShortcut";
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

async function settle(ms = 120) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

async function mountSidebarForSearch(
  streams: StreamSummary[],
  onSelectStream: (id: StreamId) => void,
) {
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
          onOrder={() => undefined}
          onGrouping={() => undefined}
          selectedStreamId={null}
          homeSelected={false}
          metricsSelected={false}
          automationsSelected={false}
          onAutomations={() => undefined}
          automationAttention={0}
          onSelectStream={onSelectStream}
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

function setInputValue(input: HTMLInputElement, value: string) {
  const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  descriptor?.set?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

it("uses non-solid Close, highlights the active result for Return/Arrow keys, and shows meaningful stream status", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const first = stream("checkout-needs", { repository: repoId });
  first.stream.title = "Checkout wording";
  first.status.group = "needs_you";
  first.lastActivityAt = 300;

  const second = stream("checkout-working", { repository: repoId });
  second.stream.title = "Checkout retries";
  second.status.group = "working";
  second.lastActivityAt = 200;

  const third = stream("checkout-snoozed", { repository: repoId, attention: "snoozed" });
  third.stream.title = "Checkout archive";
  third.status.snooze.effective = {
    source: { id: "checkout-snoozed", title: "Checkout archive" },
    scope: "stream",
    snoozedAt: 100,
    wake: { kind: "activity", fallbackAt: 500 },
  };
  third.lastActivityAt = 100;

  const selected: StreamId[] = [];
  const view = await mountSidebarForSearch([first, second, third], (id) => {
    selected.push(id);
  });
  try {
    // Open the Search streams modal.
    const searchTrigger = [...view.host.querySelectorAll("button.nav-item")].find((button) =>
      button.textContent.includes("Search"),
    );
    if (!(searchTrigger instanceof HTMLButtonElement)) throw new Error("Expected Search button");
    act(() => {
      searchTrigger.click();
    });
    await settle();

    // Close button must NOT be styled as solid (and must not be triggered by Cmd+Enter).
    const dialog = openDialog();
    if (!dialog) throw new Error("Expected Search streams dialog");
    const closeButton = [...dialog.querySelectorAll("[data-modal-footer] button")].find(
      (button) => button.textContent.trim() === "Close",
    );
    if (!(closeButton instanceof HTMLButtonElement))
      throw new Error("Expected footer Close button");
    expect(closeButton.dataset["variant"]).not.toBe("solid");
    expect(dialog.querySelector("[data-modal-footer] [data-variant='solid']")).toBeNull();

    // Cmd+Enter with an empty query must not click Close and dismiss the dialog.
    act(() => {
      handleSubmitShortcut(new KeyboardEvent("keydown", { key: "Enter", metaKey: true }));
    });
    await settle();
    expect(openDialog()).not.toBeNull();

    // Type a query and inspect results.
    const input = dialog.querySelector("input");
    if (!(input instanceof HTMLInputElement)) throw new Error("Expected search input");
    act(() => {
      setInputValue(input, "checkout");
    });
    await settle();

    const options = [...dialog.querySelectorAll("[role='option']")];
    expect(options).toHaveLength(3);

    // Meaningful status labels (never generic "Active").
    expect(options[0]?.textContent).toContain("Needs you");
    expect(options[0]?.textContent).not.toContain("Active");
    expect(options[1]?.textContent).toContain("Working");
    expect(options[1]?.textContent).not.toContain("Active");
    expect(options[2]?.textContent).toContain("Snoozed");

    // First result is highlighted by default as the Return target.
    expect(options[0]?.getAttribute("aria-selected")).toBe("true");
    expect(options[1]?.getAttribute("aria-selected")).toBe("false");

    // ArrowDown moves selection to the second result, and Enter opens it.
    act(() => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowDown", bubbles: true }));
    });
    await settle();
    expect(options[0]?.getAttribute("aria-selected")).toBe("false");
    expect(options[1]?.getAttribute("aria-selected")).toBe("true");

    act(() => {
      input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    await settle();
    expect(selected).toEqual(["checkout-working"]);
  } finally {
    view.cleanup();
  }
});
