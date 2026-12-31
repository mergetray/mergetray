// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import { rememberTab } from "../lib/streamTabs";
import { closePanelWindows } from "./StreamToolDock";
import { StreamView } from "./StreamView";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("CSS", { ...globalThis.CSS, highlights: new Map() });
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});

afterEach(() => {
  closePanelWindows();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 100) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

async function eventually<T>(find: () => T | null, what: string, ms = 5000): Promise<T> {
  for (let waited = 0; waited < ms; waited += 50) {
    const found = find();
    if (found) return found;
    await settle(50);
  }
  return find() ?? Promise.reject(new Error(`Expected ${what}`));
}

it("toggles pin state from the stream header utility bar", async () => {
  const [widgets] = await mockBackend.listRepositories();
  if (!widgets) throw new Error("Expected a preview repository");
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title: "Long-running orchestrator",
    intent: "Coordinate things",
    repositoryId: widgets.repository.id,
    parentId: null,
    source: null,
    localCheckout: false,
    kind: "issue",
  });
  if (created.type !== "stream_created") throw new Error("Expected a created stream");
  const streamId = created.stream.id;

  rememberTab(streamId, "context");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamView
          chrome={null}
          streamId={streamId}
          onOpenWorkflow={() => undefined}
          onOpenWorkflowRun={() => undefined}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onMaximizePreview={() => undefined}
          onDismiss={() => undefined}
        />
      </QueryClientProvider>,
    );
  });

  try {
    const pinButton = await eventually(
      () => host.querySelector<HTMLButtonElement>('button[aria-label="Pin stream"]'),
      "Pin stream button",
    );
    expect(pinButton.getAttribute("aria-pressed")).toBe("false");

    act(() => {
      pinButton.click();
    });

    const unpinButton = await eventually(
      () =>
        host.querySelector<HTMLButtonElement>('button[aria-label="Unpin stream"]:not(:disabled)'),
      "enabled Unpin stream button",
    );
    expect(unpinButton.getAttribute("aria-pressed")).toBe("true");
    const pinnedDetail = await mockBackend.streamDetail(streamId);
    expect(pinnedDetail.summary.stream.pinnedAt).not.toBeNull();

    act(() => {
      unpinButton.click();
    });

    const repinButton = await eventually(
      () => host.querySelector<HTMLButtonElement>('button[aria-label="Pin stream"]:not(:disabled)'),
      "enabled Pin stream button after unpinning",
    );
    expect(repinButton.getAttribute("aria-pressed")).toBe("false");
    const unpinnedDetail = await mockBackend.streamDetail(streamId);
    expect(unpinnedDetail.summary.stream.pinnedAt).toBeNull();
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});

it("closes the stream from the header without changing it", async () => {
  const [widgets] = await mockBackend.listRepositories();
  if (!widgets) throw new Error("Expected a preview repository");
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title: "Stream to close",
    intent: "Look at it, then close it",
    repositoryId: widgets.repository.id,
    parentId: null,
    source: null,
    localCheckout: false,
    kind: "issue",
  });
  if (created.type !== "stream_created") throw new Error("Expected a created stream");
  const streamId = created.stream.id;
  const attentionBefore = created.stream.attention;

  rememberTab(streamId, "context");
  const onDismiss = vi.fn();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamView
          chrome={null}
          streamId={streamId}
          onOpenWorkflow={() => undefined}
          onOpenWorkflowRun={() => undefined}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onMaximizePreview={() => undefined}
          onDismiss={onDismiss}
        />
      </QueryClientProvider>,
    );
  });

  try {
    const closeButton = await eventually(
      () => host.querySelector<HTMLButtonElement>('button[aria-label="Close stream"]'),
      "Close stream button",
    );
    await settle();
    const dispatch = vi.spyOn(mockBackend, "dispatch");

    act(() => {
      closeButton.click();
    });
    await settle();

    expect(onDismiss).toHaveBeenCalledTimes(1);
    expect(dispatch).not.toHaveBeenCalled();
    const detail = await mockBackend.streamDetail(streamId);
    expect(detail.summary.stream.attention).toBe(attentionBefore);
  } finally {
    act(() => {
      root.unmount();
    });
    host.remove();
  }
});
