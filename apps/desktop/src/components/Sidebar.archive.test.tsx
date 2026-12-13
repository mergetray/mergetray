// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { actionFeedback } from "../api/actionFeedback";
import { mockBackend } from "../api/mock";
import type { StreamSummary } from "../bindings/StreamSummary";
import { openDialog } from "../lib/keyboardTargets";
import { ActionFeedback } from "./ActionFeedback";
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

function makeStream(
  template: StreamSummary,
  id: string,
  title: string,
  parentId: string | null,
  attention: "active" | "done" = "active",
): StreamSummary {
  return {
    ...template,
    effectiveAttention: attention,
    stream: {
      ...template.stream,
      id,
      title,
      parentId,
      attention,
    },
    status: {
      ...template.status,
      lifecycle: {
        ...template.status.lifecycle,
        state: attention === "done" ? "done" : "open",
      },
    },
  };
}

function buttonByText(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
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
        <ActionFeedback streams={streams} />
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

function openArchiveFromContextMenu(host: HTMLElement, streamId: string, title: string) {
  const row = host.querySelector(`[data-stream-id="${streamId}"]`);
  const trigger = [...(row?.querySelectorAll("button") ?? [])].find((b) =>
    b.textContent.includes(title),
  );
  if (!(trigger instanceof HTMLElement))
    throw new Error(`Expected sidebar row button for ${streamId}`);
  act(() => {
    trigger.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  });
  const archiveItem = buttonByText("Archive");
  if (!archiveItem) throw new Error("Expected Archive item in stream context menu");
  act(() => {
    archiveItem.click();
  });
}

it("warns before archiving a stream with open sub-streams and archives deepest-first on confirm", async () => {
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a preview stream");

  const parent = makeStream(sample, "parent", "Parent stream", null);
  const child = makeStream(sample, "child", "Open child", "parent");
  const grandchild = makeStream(sample, "grandchild", "Open grandchild", "child");
  const doneChild = makeStream(sample, "done-child", "Already archived child", "parent", "done");

  const dispatch = vi
    .spyOn(backend, "dispatch")
    .mockResolvedValue({ type: "attention_set", stream: parent.stream });

  const { host, cleanup } = await mountSidebar([parent, child, grandchild, doneChild]);
  try {
    openArchiveFromContextMenu(host, "parent", "Parent stream");
    await flush();

    // Must warn and NOT dispatch yet.
    const dialog = openDialog();
    expect(dialog).not.toBeNull();
    expect(dialog?.textContent).toContain("Open child");
    expect(dialog?.textContent).toContain("Open grandchild");
    expect(dialog?.textContent).not.toContain("Already archived child");
    expect(dispatch).not.toHaveBeenCalled();

    // Canceling closes the dialog without archiving.
    const cancel = buttonByText("Cancel");
    if (!cancel) throw new Error("Expected Cancel button");
    act(() => {
      cancel.click();
    });
    await flush();
    expect(openDialog()).toBeNull();
    expect(dispatch).not.toHaveBeenCalled();

    // Confirming archives deepest-first, then the parent.
    openArchiveFromContextMenu(host, "parent", "Parent stream");
    await flush();
    const confirm = buttonByText("Archive all");
    if (!confirm) throw new Error("Expected Archive all button");
    act(() => {
      confirm.click();
    });
    await flush();

    expect(openDialog()).toBeNull();
    expect(dispatch.mock.calls.map(([action]) => action)).toEqual([
      { type: "set_attention", streamId: "grandchild", change: { state: "done" } },
      { type: "set_attention", streamId: "child", change: { state: "done" } },
      { type: "set_attention", streamId: "parent", change: { state: "done" } },
    ]);

    // Shows one consolidated archive toast with Undo, and Undo restores parent-first.
    const statusToasts = host.querySelectorAll('[role="status"]');
    expect(statusToasts).toHaveLength(1);
    expect(statusToasts[0]?.textContent).toContain("Archived 3 streams");
    const undo = buttonByText("Undo");
    if (!undo) throw new Error("Expected Undo button on archive toast");

    dispatch.mockClear();
    act(() => {
      undo.click();
    });
    await flush();

    expect(dispatch.mock.calls.map(([action]) => action)).toEqual([
      { type: "set_attention", streamId: "parent", change: { state: "active" } },
      { type: "set_attention", streamId: "child", change: { state: "active" } },
      { type: "set_attention", streamId: "grandchild", change: { state: "active" } },
    ]);
  } finally {
    cleanup();
  }
});
