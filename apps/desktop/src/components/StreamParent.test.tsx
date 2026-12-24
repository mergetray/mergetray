// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import { StreamParent } from "./StreamParent";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});
afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function createStream(title: string, parentId: StreamId | null): Promise<StreamDetail> {
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title,
    intent: "",
    repositoryId: null,
    parentId,
    source: null,
    localCheckout: false,
    kind: "delivery",
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  return mockBackend.streamDetail(created.stream.id);
}

async function show(detail: StreamDetail) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const client = new QueryClient();
  const onSelectStream = vi.fn<(id: StreamId) => void>();
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamParent detail={detail} onSelectStream={onSelectStream} />
      </QueryClientProvider>,
    );
    await Promise.resolve();
  });
  return {
    onSelectStream,
    button: (name: string) =>
      [...host.querySelectorAll("button")].find((button) => button.textContent === name),
    menuButton: (title: string) =>
      host.querySelector(`button[aria-haspopup="menu"][title="${title}"]`),
    close: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
    },
  };
}

const menuItems = () =>
  [...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent);

it("opens the parent from its title, and changes it from the pencil", async () => {
  const parent = await createStream("The parent", null);
  const child = await createStream("The child", parent.summary.stream.id);
  const view = await show(child);
  try {
    act(() => {
      view.button("The parent")?.click();
    });
    expect(view.onSelectStream).toHaveBeenCalledExactlyOnceWith(parent.summary.stream.id);
    expect(menuItems()).toEqual([]);

    await act(async () => {
      view.button("Change parent")?.click();
      await Promise.resolve();
    });
    expect(menuItems()).toContain("Move to the top level");
    expect(menuItems()).not.toContain("Open The parent");
    expect(view.onSelectStream).toHaveBeenCalledTimes(1);
  } finally {
    view.close();
  }
});

it("offers only the menu when there is no parent", async () => {
  const view = await show(await createStream("On its own", null));
  try {
    expect(view.button("Change parent")).toBeUndefined();
    expect(view.menuButton("Make this a sub-stream")?.textContent).toBe("None");
  } finally {
    view.close();
  }
});
