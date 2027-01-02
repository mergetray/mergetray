// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { act, Fragment, StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Window } from "happy-dom";
import { Orientation, type DockviewApi } from "dockview-react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { currentToolsMenu, mockBackend, selectToolMenuItem } from "../api/mock";
import type { AlphaFeature } from "../bindings/AlphaFeature";
import type { ReadSource } from "../bindings/ReadSource";
import { requestCodeFile, takeCodeFile } from "../lib/codeFocus";
import { isNode } from "../lib/realms";
import { rememberTab } from "../lib/streamTabs";
import {
  defaultToolLayout,
  rememberDefaultToolLayout,
  rememberToolLayout,
  rememberedToolLayout,
  TOOL_LAYOUT_KEY,
} from "../lib/toolLayouts";
import {
  applyBuiltInToolLayout,
  closePanelWindows,
  ignoreDragRegions,
  watchDockTabOverflow,
} from "./StreamToolDock";
import { StreamView } from "./StreamView";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("CSS", { ...globalThis.CSS, highlights: new Map() });
  // happy-dom has no top layer for the Tools menu.
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});
afterEach(() => {
  // Undocked windows outlive a stream, so close any a test left open.
  closePanelWindows();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

const settle = async (ms = 300) => {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
};

/** Waits for what `find` looks for, since slow machines render later. */
async function eventually<T>(find: () => T | null, what: string, ms = 5000): Promise<T> {
  for (let waited = 0; waited < ms; waited += 50) {
    const found = find();
    if (found) return found;
    await settle(50);
  }
  return find() ?? Promise.reject(new Error(`Expected ${what}`));
}

async function streamIds() {
  const [first, second] = await mockBackend.listStreams();
  if (!first || !second) throw new Error("Expected two preview streams");
  return [first.stream.id, second.stream.id] as const;
}

async function threeStreams() {
  const [first, second, third] = await mockBackend.listStreams();
  if (!first || !second || !third) throw new Error("Expected three preview streams");
  return [first.stream.id, second.stream.id, third.stream.id] as const;
}

async function setAlpha(features: AlphaFeature[]) {
  const settings = await mockBackend.settings();
  await mockBackend.dispatch({
    type: "set_settings",
    settings: { ...settings, alphaFeatures: features },
  });
}

/** Opens a stream, left on Context unless its layout says otherwise. */
async function open(
  streamId: string,
  {
    destination,
    onMaximizePreview = () => undefined,
    strict = false,
  }: {
    destination?: ReadSource;
    onMaximizePreview?: (maximized: boolean) => void;
    /** Renders as the app does, mounting effects twice. */
    strict?: boolean;
  } = {},
) {
  rememberTab(streamId, "context");
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const Mode = strict ? StrictMode : Fragment;
  act(() => {
    root.render(
      <Mode>
        <QueryClientProvider client={client}>
          <StreamView
            chrome={null}
            streamId={streamId}
            onSelectStream={() => undefined}
            onLeaving={() => () => undefined}
            onOpenWorkflow={() => undefined}
            onOpenWorkflowRun={() => undefined}
            onMaximizePreview={onMaximizePreview}
            onDismiss={() => undefined}
            {...(destination === undefined ? {} : { destination })}
          />
        </QueryClientProvider>
      </Mode>,
    );
  });
  await settle();
  return {
    host,
    close: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
      host.remove();
    },
  };
}

/** A tab's tool name, without its count or badge. */
const label = (tab: Element) =>
  tab.querySelector(".dv-default-tab-content")?.firstChild?.textContent?.trim() ?? "";

/** Each dock group's tools, the selected one marked with a star. */
function groups(host: HTMLElement) {
  return [...host.querySelectorAll("[aria-label='Stream'] .dv-groupview")].map((group) =>
    [...group.querySelectorAll(".dv-tab[role='tab']")].map((tab) =>
      tab.getAttribute("aria-selected") === "true" ? `*${label(tab)}` : label(tab),
    ),
  );
}

function pressTab(host: HTMLElement, name: string) {
  const tab = [...host.querySelectorAll("[aria-label='Stream'] .dv-tab[role='tab']")].find(
    (item) => label(item) === name,
  );
  if (!tab) throw new Error(`No ${name} tab`);
  act(() => {
    tab.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
  });
}

function tabNamed(host: HTMLElement, name: string) {
  const tab = [...host.querySelectorAll("[aria-label='Stream'] .dv-tab[role='tab']")].find(
    (item) => label(item) === name,
  );
  if (!tab) throw new Error(`No ${name} tab`);
  return tab;
}

/** Opens a tab's menu from its three-dot button and returns the menu's items. */
function tabMenu(host: HTMLElement, name: string) {
  const button = tabNamed(host, name).querySelector<HTMLButtonElement>(".dock-tab-more");
  if (!button) throw new Error(`No menu button on the ${name} tab`);
  act(() => {
    button.click();
  });
  return [...document.querySelectorAll<HTMLButtonElement>(".dock-tab-menu [role='menuitem']")];
}

/** Chooses an entry from the app's View menu. */
async function chooseTool(_host: HTMLElement, entry: string) {
  const item = currentToolsMenu().find(
    (candidate) => candidate.type === "item" && candidate.label === entry,
  );
  if (item?.type !== "item") throw new Error(`No ${entry} in the View menu`);
  act(() => {
    selectToolMenuItem(item.id);
  });
  await settle(50);
}

it("moves Tools out of the stream header and into the app View menu", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  expect(currentToolsMenu()).toEqual([]);

  const stream = await open(id);
  try {
    const toolsButton = [
      ...stream.host.querySelectorAll<HTMLButtonElement>(".stream-toolbar button"),
    ].find((item) => item.textContent.trim() === "Tools");
    expect(toolsButton).toBeUndefined();

    const labels = currentToolsMenu()
      .filter((entry) => entry.type !== "separator")
      .map((entry) => entry.label);
    expect(labels).toContain("Open panels");
    expect(labels).toContain("Sessions");
    expect(labels).toContain("Context");
    expect(labels).toContain("Layout");
    expect(labels).toContain("Save layout as default");
    expect(labels).toContain("Reset layout");
  } finally {
    stream.close();
  }

  expect(currentToolsMenu()).toEqual([]);
});

const DEFAULT = [
  ["*Sessions"],
  ["*Context", "Design", "Code", "Pull Request", "Workflow", "Activity"],
];

it("closes Sessions, remembers it, and reopens it for a session link", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const session = (await mockBackend.streamDetail(id)).sessions[0]?.session;
  if (!session) throw new Error("Expected a preview session");

  const stream = await open(id);
  try {
    expect(groups(stream.host).flat()).toContain("*Sessions");
    expect(stream.host.querySelector(".session-picker")).not.toBeNull();
    await chooseTool(stream.host, "Sessions");
    await chooseTool(stream.host, "Hide Sessions");
    expect(groups(stream.host).flat().join()).not.toContain("Sessions");
  } finally {
    stream.close();
  }

  const restored = await open(id);
  try {
    expect(groups(restored.host).flat().join()).not.toContain("Sessions");
  } finally {
    restored.close();
  }

  const linked = await open(id, {
    destination: { type: "session_output", sessionId: session.id, turnId: "linked-turn" },
  });
  try {
    expect(groups(linked.host).flat()).toContain("*Sessions");
    expect(linked.host.querySelector(".session-picker-title")?.textContent).toContain(
      session.title,
    );
  } finally {
    linked.close();
  }
});

it("drops a file it asked Code to show when the stream closes", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const stream = await open(id);
  // A file that never loads, so Code keeps waiting for it.
  requestCodeFile(id, "not/in/this/branch.ts");
  stream.close();
  expect(takeCodeFile(id, () => true)).toBeNull();
});

it("preserves an unsent answer when switching between Sessions and Code", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const outcome = await mockBackend.dispatch({
    type: "start_session",
    streamId: id,
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    prompt: "ask",
    files: [],
    model: null,
    effort: null,
  });
  if (outcome.type !== "session_started") throw new Error("Expected a question session");
  await settle(550);
  const stream = await open(id, {
    destination: {
      type: "session_output",
      sessionId: outcome.session.id,
      turnId: outcome.session.currentTurnId ?? "",
    },
  });
  try {
    await chooseTool(stream.host, "Move to group with Context");
    const receipt = () =>
      stream.host.querySelector<HTMLElement>('form[aria-label="Codex question"] [role="checkbox"]');
    const option = await eventually(receipt, "the answer choices");
    act(() => {
      option.click();
    });
    expect(receipt()?.getAttribute("aria-checked")).toBe("true");
    pressTab(stream.host, "Code");
    await settle();
    pressTab(stream.host, "Sessions");
    await settle();
    expect(receipt()?.getAttribute("aria-checked")).toBe("true");
  } finally {
    stream.close();
  }
});

it("arranges tools from the Tools menu", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const stream = await open(id);
  try {
    expect(groups(stream.host)).toEqual(DEFAULT);
    await chooseTool(stream.host, "Move tab right");
    expect(groups(stream.host)[1]?.slice(0, 2)).toEqual(["Design", "*Context"]);
    await chooseTool(stream.host, "Move tab left");
    expect(groups(stream.host)).toEqual(DEFAULT);

    await chooseTool(stream.host, "Pull Request");
    await chooseTool(stream.host, "Split right");
    expect(groups(stream.host)).toEqual([
      ["*Sessions"],
      ["Context", "Design", "Code", "Workflow", "*Activity"],
      ["*Pull Request"],
    ]);
    await chooseTool(stream.host, "Move to group with Activity");
    expect(groups(stream.host)).toEqual([
      ["*Sessions"],
      ["Context", "Design", "Code", "Workflow", "Activity", "*Pull Request"],
    ]);
    await chooseTool(stream.host, "Split below");
    expect(groups(stream.host)).toHaveLength(3);

    await chooseTool(stream.host, "Hide Pull Request");
    expect(groups(stream.host).flat().join()).not.toContain("Pull Request");
    await chooseTool(stream.host, "Pull Request");
    expect(groups(stream.host).flat()).toContain("*Pull Request");
  } finally {
    stream.close();
  }
});

it("restores a split layout with the selected tool in each group", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const first = await open(id);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  pressTab(first.host, "Design");
  await settle();
  const arranged = groups(first.host);
  expect(arranged).toEqual([
    ["*Sessions"],
    ["Context", "*Design", "Code", "Workflow", "Activity"],
    ["*Pull Request"],
  ]);
  first.close();

  const again = await open(id);
  try {
    expect(groups(again.host)).toEqual(arranged);
  } finally {
    again.close();
  }
});

it("uses the same layout for every stream", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = await open(one);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  const split = groups(first.host);
  first.close();

  const other = await open(two);
  expect(groups(other.host)).toEqual(split);
  // Rearranging any stream changes it for all of them.
  await chooseTool(other.host, "Move to group with Activity");
  const moved = groups(other.host);
  expect(moved).toHaveLength(2);
  other.close();

  const back = await open(one);
  try {
    expect(groups(back.host)).toEqual(moved);
  } finally {
    back.close();
  }
});

it("resets the layout for every stream", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = await open(one);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  first.close();

  const other = await open(two);
  await chooseTool(other.host, "Reset layout");
  expect(groups(other.host)).toEqual(DEFAULT);
  other.close();

  const back = await open(one);
  try {
    expect(groups(back.host)).toEqual(DEFAULT);
  } finally {
    back.close();
  }
});

it("opens at its destination over a restored layout", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const first = await open(id);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  first.close();

  const update = await open(id, { destination: { type: "pull_request_update", eventId: "e" } });
  try {
    const restored = groups(update.host);
    expect(restored).toHaveLength(3);
    expect(restored.flat()).toContain("*Activity");
    expect(restored.flat()).toContain("*Pull Request");
  } finally {
    update.close();
  }
});

/** Adds a retired tool to a saved layout: in a group of its own, and beside every tool. */
function withRetiredTool(layout: unknown) {
  if (
    typeof layout !== "object" ||
    layout === null ||
    !("panels" in layout) ||
    typeof layout.panels !== "object" ||
    !("grid" in layout) ||
    typeof layout.grid !== "object" ||
    layout.grid === null ||
    !("root" in layout.grid)
  )
    throw new Error("Expected a saved layout");
  const retire = (node: unknown): unknown => {
    if (typeof node !== "object" || node === null || !("data" in node)) return node;
    if (Array.isArray(node.data)) {
      const children: unknown[] = node.data.map(retire);
      return {
        ...node,
        data: [
          ...children,
          { type: "leaf", size: 100, data: { id: "retired-group", views: ["retired"] } },
        ],
      };
    }
    const data: unknown = node.data;
    if (typeof data === "object" && data !== null && "views" in data && Array.isArray(data.views)) {
      const views: unknown[] = data.views;
      return { ...node, data: { ...data, views: ["retired", ...views], activeView: "retired" } };
    }
    return node;
  };
  return {
    ...layout,
    grid: { ...layout.grid, root: retire(layout.grid.root) },
    panels: {
      ...layout.panels,
      retired: { id: "retired", contentComponent: "tool", title: "Old" },
    },
    activeGroup: "retired-group",
  };
}

it("leaves out tools it doesn't know and keeps the rest of a layout", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const first = await open(id);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  const arranged = groups(first.host);
  first.close();

  rememberToolLayout("workflow", withRetiredTool(rememberedToolLayout("workflow")));
  const fromUnknown = await open(id);
  try {
    expect(
      groups(fromUnknown.host).map((group) => group.map((tool) => tool.replace("*", ""))),
    ).toEqual(arranged.map((group) => group.map((tool) => tool.replace("*", ""))));
    expect(
      groups(fromUnknown.host).every((group) => group.some((tool) => tool.startsWith("*"))),
    ).toBe(true);
  } finally {
    fromUnknown.close();
  }
});

/** A stream in a repository with no GitHub remote. */
async function localStream() {
  const registered = await mockBackend.dispatch({
    type: "register_repository",
    path: `/tmp/local-only-${crypto.randomUUID()}`,
  });
  if (registered.type !== "repository_registered") throw new Error("Expected a repository");
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title: "Local work",
    intent: "",
    repositoryId: registered.repository.id,
    parentId: null,
    source: null,
    localCheckout: false,
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  return created;
}

/** Gives the saved group holding `tool` the id `id`. */
function withGroupId(layout: unknown, tool: string, id: string): unknown {
  const rename = (node: unknown): unknown => {
    if (typeof node !== "object" || node === null || !("data" in node)) return node;
    const data: unknown = node.data;
    if (Array.isArray(data)) {
      const children: unknown[] = data;
      return { ...node, data: children.map(rename) };
    }
    if (typeof data === "object" && data !== null && "views" in data && Array.isArray(data.views)) {
      const views: unknown[] = data.views;
      if (views.includes(tool)) return { ...node, data: { ...data, id } };
    }
    return node;
  };
  if (typeof layout !== "object" || layout === null || !("grid" in layout))
    throw new Error("Expected a saved layout");
  const grid: unknown = layout.grid;
  if (typeof grid !== "object" || grid === null || !("root" in grid))
    throw new Error("Expected a saved layout");
  return { ...layout, grid: { ...grid, root: rename(grid.root) }, activeGroup: id };
}

const unstarred = (arrangement: string[][]) =>
  arrangement.map((group) => group.map((tool) => tool.replace("*", "")));

it("hides Pull Request without a GitHub remote and keeps it for GitHub streams", async () => {
  await setAlpha([]);
  const [github] = await streamIds();
  const created = await localStream();

  const first = await open(github);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  const arranged = groups(first.host).map((group) => group.map((tool) => tool.replace("*", "")));
  expect(arranged.flat()).toContain("Pull Request");
  first.close();

  const local = await open(created.stream.id);
  try {
    expect(groups(local.host).flat().join()).not.toContain("Pull Request");
    expect(
      currentToolsMenu()
        .filter((entry) => entry.type !== "separator")
        .map((entry) => entry.label),
    ).not.toContain("Pull Request");
    // Arranging tools here saves the shared layout.
    pressTab(local.host, "Code");
    await chooseTool(local.host, "Split right");
    await settle(50);
  } finally {
    local.close();
  }

  const reopened = await open(github);
  try {
    expect(
      groups(reopened.host)
        .flat()
        .map((tool) => tool.replace("*", "")),
    ).toContain("Pull Request");
  } finally {
    reopened.close();
  }
});

it("keeps Pull Request in a group of its own when a stream without a GitHub remote saves", async () => {
  await setAlpha([]);
  const [github] = await streamIds();
  const created = await localStream();

  const first = await open(github);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  const arranged = groups(first.host);
  expect(arranged).toContainEqual(["*Pull Request"]);
  first.close();
  // Not an id the local stream's dock could give a group of its own.
  rememberToolLayout(
    "workflow",
    withGroupId(rememberedToolLayout("workflow"), "pull-request", "pull-request-alone"),
  );

  const local = await open(created.stream.id);
  try {
    expect(groups(local.host)).not.toContainEqual(["*Pull Request"]);
    // Choosing a tab saves the shared layout, without the Pull Request group.
    pressTab(local.host, "Code");
    await settle(50);
  } finally {
    local.close();
  }

  const reopened = await open(github);
  try {
    expect(groups(reopened.host)).toContainEqual(["*Pull Request"]);
    expect(unstarred(groups(reopened.host))).toEqual(unstarred(arranged));
  } finally {
    reopened.close();
  }
});

it("names restored tools as they're called now, not as a saved layout had them", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  const first = await open(id);
  await chooseTool(first.host, "Design");
  first.close();

  // A layout saved when Design was called Build & Preview.
  const saved = rememberedToolLayout("workflow");
  if (typeof saved !== "object" || saved === null || !("panels" in saved))
    throw new Error("Expected a saved layout");
  const panels = saved.panels;
  if (typeof panels !== "object" || panels === null || !("design" in panels))
    throw new Error("Expected Design in the saved layout");
  const design = panels.design;
  if (typeof design !== "object" || design === null)
    throw new Error("Expected Design in the saved layout");
  rememberToolLayout("workflow", {
    ...saved,
    panels: { ...panels, design: { ...design, title: "Build & Preview" } },
  });
  const reopened = await open(id);
  try {
    await chooseTool(reopened.host, "Design");
    const labels = currentToolsMenu()
      .filter((entry) => entry.type !== "separator")
      .map((entry) => entry.label);
    expect(labels).toContain("Hide Design");
    expect(labels).not.toContain("Hide Build & Preview");
  } finally {
    reopened.close();
  }
});

it("falls back to the built-in tools from a damaged layout", async () => {
  await setAlpha([]);
  const [id] = await streamIds();
  rememberToolLayout("workflow", { grid: {}, panels: { retired: {} } });
  const fromRetired = await open(id);
  expect(groups(fromRetired.host)).toEqual(DEFAULT);
  fromRetired.close();

  localStorage.setItem(TOOL_LAYOUT_KEY, "{damaged");
  const fromDamaged = await open(id);
  try {
    expect(groups(fromDamaged.host)).toEqual(DEFAULT);
  } finally {
    fromDamaged.close();
  }
});

const SPLIT = [
  ["*Sessions"],
  ["Context", "Design", "Code", "Workflow", "*Activity"],
  ["*Pull Request"],
];

it("opens in the saved default until you arrange the tools", async () => {
  await setAlpha([]);
  const [one, two, three] = await threeStreams();
  const first = await open(one);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  await chooseTool(first.host, "Save layout as default");
  first.close();
  // Arranging before saving the default was itself remembered; drop it.
  localStorage.removeItem(TOOL_LAYOUT_KEY);

  const second = await open(two);
  expect(groups(second.host)).toEqual(SPLIT);
  second.close();
  // Showing the default saves nothing.
  expect(rememberedToolLayout("workflow")).toBeNull();

  // Rearranging changes every stream, and leaves the default alone.
  const third = await open(three);
  await chooseTool(third.host, "Move to group with Activity");
  const moved = groups(third.host);
  expect(moved).toHaveLength(2);
  third.close();
  const secondAgain = await open(two);
  expect(groups(secondAgain.host)).toEqual(moved);
  secondAgain.close();

  const reset = await open(one);
  try {
    await chooseTool(reset.host, "Reset layout");
    expect(groups(reset.host)).toEqual(SPLIT);
  } finally {
    reset.close();
  }
});

it("opens a terminal without saving an override of the default layout", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = await open(one);
  await chooseTool(first.host, "Sessions");
  await chooseTool(first.host, "Hide Sessions");
  await chooseTool(first.host, "Save layout as default");

  const second = await open(two);
  try {
    expect(groups(second.host)).toEqual(DEFAULT.slice(1));
    const terminal = second.host.querySelector<HTMLButtonElement>(".stream-footer-terminal");
    if (!terminal) throw new Error("Expected the Terminal button");
    act(() => {
      terminal.click();
    });
    await settle();
    expect(groups(second.host).flat()).toContain("*Sessions");
    expect(second.host.querySelector('[aria-label="Terminal"]:not([hidden])')).not.toBeNull();
  } finally {
    second.close();
  }

  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Hide Pull Request");
  const replacement = groups(first.host);
  await chooseTool(first.host, "Save layout as default");
  first.close();

  const reopened = await open(two);
  try {
    expect(groups(reopened.host)).toEqual(replacement);
    await chooseTool(reopened.host, "Sessions");
    expect(rememberedToolLayout("workflow")).not.toBeNull();
  } finally {
    reopened.close();
  }
});

it("resets a stream to the default, or to the built-in tools without one", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const first = await open(one);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  pressTab(first.host, "Context");
  await settle();
  const comment = () =>
    first.host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Comment"]');
  const typeComment = () => {
    act(() => {
      const field = comment();
      if (!field) throw new Error("Expected the Context comment composer");
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
        field,
        "An unsent comment",
      );
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
  };
  typeComment();
  await chooseTool(first.host, "Reset layout");
  expect(groups(first.host)).toEqual(DEFAULT);
  // What the reset shows is every stream's layout.
  expect(rememberedToolLayout("workflow")).not.toBeNull();
  expect(comment()?.value).toBe("An unsent comment");

  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Hide Pull Request");
  pressTab(first.host, "Context");
  await settle();
  const closed = groups(first.host);
  await chooseTool(first.host, "Save layout as default");
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  pressTab(first.host, "Context");
  await settle();
  typeComment();
  await chooseTool(first.host, "Reset layout");
  expect(groups(first.host)).toEqual(closed);
  expect(comment()?.value).toBe("An unsent comment");
  first.close();

  const again = await open(one);
  try {
    expect(groups(again.host)).toEqual(closed);
    expect(rememberedToolLayout("workflow")).not.toBeNull();
  } finally {
    again.close();
  }
});

it("restores an intentionally empty layout and falls back if every tool is retired", async () => {
  await setAlpha([]);
  const [one, two, three] = await threeStreams();
  const first = await open(one);
  for (const name of groups(first.host).flat()) {
    const hide = tabMenu(first.host, name.replace("*", "")).find(
      (item) => item.textContent === "Hide panel",
    );
    act(() => {
      hide?.click();
    });
    await settle(50);
  }
  expect(groups(first.host)).toEqual([]);
  first.close();

  const reopened = await open(one);
  expect(groups(reopened.host)).toEqual([]);
  await chooseTool(reopened.host, "Save layout as default");
  reopened.close();

  const second = await open(two);
  try {
    expect(groups(second.host)).toEqual([]);
    await chooseTool(second.host, "Context");
    await chooseTool(second.host, "Reset layout");
    expect(groups(second.host)).toEqual([]);
  } finally {
    second.close();
  }

  // The reset saved its empty layout for every stream; drop it to open the default.
  localStorage.removeItem(TOOL_LAYOUT_KEY);
  rememberDefaultToolLayout("workflow", withRetiredTool(defaultToolLayout("workflow")));
  const third = await open(three);
  try {
    expect(groups(third.host)).toEqual(DEFAULT);
  } finally {
    third.close();
  }
});

it("opens with the rest of a default that names a tool it doesn't know", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = await open(one);
  await chooseTool(first.host, "Pull Request");
  await chooseTool(first.host, "Split right");
  await chooseTool(first.host, "Save layout as default");
  first.close();
  rememberDefaultToolLayout("workflow", withRetiredTool(defaultToolLayout("workflow")));

  const second = await open(two);
  try {
    expect(groups(second.host).map((group) => group.map((tool) => tool.replace("*", "")))).toEqual(
      SPLIT.map((group) => group.map((tool) => tool.replace("*", ""))),
    );
    await chooseTool(second.host, "Hide Sessions");
    expect(groups(second.host).flat()).not.toContain("*Sessions");
  } finally {
    second.close();
  }
});

it.each([false, true])(
  "expands Sessions after closing a pruned split (nested split: %s)",
  async (nested) => {
    await setAlpha([]);
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(1000);
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
    const [id] = await streamIds();
    const leaf = (id: string, size: number) => ({
      type: "leaf",
      size,
      data: { id, views: [id], activeView: id },
    });
    const panels = Object.fromEntries(
      ["Sessions", "Context", "Retired", ...(nested ? ["Code"] : [])].map((title) => {
        const id = title.toLowerCase();
        return [id, { id, title, contentComponent: "tool", tabComponent: "tool" }];
      }),
    );
    rememberDefaultToolLayout("workflow", {
      sessionsDocked: true,
      panels,
      activeGroup: "context",
      grid: {
        width: 1000,
        height: 600,
        orientation: Orientation.HORIZONTAL,
        root: {
          type: "branch",
          data: [
            leaf("sessions", 500),
            {
              type: "branch",
              size: 500,
              data: [
                nested
                  ? { type: "branch", size: 300, data: [leaf("context", 200), leaf("code", 300)] }
                  : leaf("context", 300),
                leaf("retired", 300),
              ],
            },
          ],
        },
      },
    });

    const stream = await open(id);
    try {
      expect(groups(stream.host)).toEqual([
        ["*Sessions"],
        ["*Context"],
        ...(nested ? [["*Code"]] : []),
      ]);
      const width = (name: string) =>
        stream.host
          .querySelector(`[aria-label="${name}"][role="tab"]`)
          ?.closest<HTMLElement>(".dv-view")?.style.width;
      expect(width("Sessions")).toBe("500px");
      if (nested) {
        expect(width("Context")).toBe("200px");
        expect(width("Code")).toBe("300px");
        pressTab(stream.host, "Code");
        await settle();
        await chooseTool(stream.host, "Hide Code");
        pressTab(stream.host, "Context");
        await settle();
      }
      await chooseTool(stream.host, "Hide Context");
      expect(width("Sessions")).toBe("1000px");
    } finally {
      stream.close();
    }
  },
);

it("keeps Design expanded while another group has focus", async () => {
  await setAlpha(["expand_build_preview"]);
  const [id] = await streamIds();
  const maximized: boolean[] = [];
  const stream = await open(id, {
    onMaximizePreview: (value) => {
      maximized.push(value);
    },
  });
  try {
    await chooseTool(stream.host, "Design");
    expect(maximized.at(-1)).toBe(true);
    await chooseTool(stream.host, "Split right");
    pressTab(stream.host, "Code");
    await settle();
    expect(groups(stream.host)).toEqual([
      ["*Sessions"],
      ["Context", "*Code", "Pull Request", "Workflow", "Activity"],
      ["*Design"],
    ]);
    expect(maximized.at(-1)).toBe(true);

    pressTab(stream.host, "Context");
    await settle();
    expect(maximized.at(-1)).toBe(true);
  } finally {
    stream.close();
    await setAlpha([]);
  }
});

it("stacks the panel separator below modals and above sticky pane headers", async () => {
  const styles = document.createElement("style");
  styles.textContent = readFileSync("src/styles.css", "utf8");
  const dockview = document.createElement("style");
  dockview.textContent = readFileSync(
    "node_modules/dockview-react/dist/styles/dockview.css",
    "utf8",
  );
  // Append dockview.css after styles.css to ensure selector specificity wins regardless of bundle order.
  document.head.append(styles, dockview);
  const [id] = await streamIds();
  const stream = await open(id);
  try {
    const sash = stream.host.querySelector<HTMLElement>(".stream-tool-dock .dv-sash");
    if (!sash) throw new Error("Expected a dock sash");
    const zIndex = Number(getComputedStyle(sash).zIndex);
    expect(zIndex).toBeGreaterThan(5);
    expect(zIndex).toBeLessThan(50);
  } finally {
    stream.close();
    styles.remove();
    dockview.remove();
  }
});

it("gives the leftmost tab in a group the same leading spacing as the gap to its right", async () => {
  const styles = document.createElement("style");
  styles.textContent = readFileSync("src/styles.css", "utf8");
  const dockview = document.createElement("style");
  dockview.textContent = readFileSync(
    "node_modules/dockview-react/dist/styles/dockview.css",
    "utf8",
  );
  // Append dockview.css after styles.css to ensure selector specificity wins regardless of bundle order.
  document.head.append(styles, dockview);
  const [id] = await streamIds();
  const stream = await open(id);
  try {
    const header = [
      ...stream.host.querySelectorAll<HTMLElement>(
        ".stream-tool-dock .dv-tabs-and-actions-container",
      ),
    ].find((el) => el.querySelectorAll(".dv-tab").length >= 2);
    if (!header) throw new Error("Expected a dock tab group with at least two tabs");
    const [firstTab, secondTab] = header.querySelectorAll<HTMLElement>(".dv-tab");
    if (!firstTab || !secondTab) throw new Error("Expected two tabs");

    const toPx = (value: string): number => {
      if (value.endsWith("rem")) return Number.parseFloat(value) * 16;
      if (value.endsWith("px")) return Number.parseFloat(value);
      return Number.parseFloat(value) || 0;
    };

    const headerStyle = getComputedStyle(header);
    const tabsContainer = header.querySelector<HTMLElement>(".dv-tabs-container");
    const containerStyle = tabsContainer ? getComputedStyle(tabsContainer) : null;
    const firstStyle = getComputedStyle(firstTab);
    const secondStyle = getComputedStyle(secondTab);

    const leftOfFirst =
      toPx(headerStyle.paddingLeft) +
      (containerStyle ? toPx(containerStyle.paddingLeft) : 0) +
      toPx(firstStyle.paddingLeft);
    const rightOfFirst = toPx(firstStyle.paddingRight) + toPx(secondStyle.paddingLeft);

    expect(rightOfFirst).toBeGreaterThan(0);
    expect(leftOfFirst).toBe(rightOfFirst);
  } finally {
    stream.close();
    styles.remove();
    dockview.remove();
  }
});

it("ends every tab with a menu button, and has no close button", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one);
  try {
    const tabs = [...stream.host.querySelectorAll("[aria-label='Stream'] .dv-tab[role='tab']")];
    expect(tabs.length).toBeGreaterThan(1);
    for (const tab of tabs) {
      const last = tab.querySelector(".dv-default-tab")?.lastElementChild;
      expect(last?.classList).toContain("dock-tab-more");
      expect(last?.getAttribute("aria-label")).toBe(`${label(tab)} options`);
    }
    expect(stream.host.querySelector(".dv-default-tab-action")).toBeNull();
  } finally {
    stream.close();
  }
});

it("hides a panel from its tab's menu", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one);
  try {
    const items = tabMenu(stream.host, "Code");
    expect(items.map((item) => item.textContent)).toEqual(["Hide panel", "Undock"]);
    act(() => {
      items[0]?.click();
    });
    await settle(50);
    expect(groups(stream.host).flat()).not.toContain("Code");
    expect(document.querySelector(".dock-tab-menu")).toBeNull();
  } finally {
    stream.close();
  }
});

it("undocks a panel into a window of its own", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one);
  const opened = vi.spyOn(window, "open").mockReturnValue(null);
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    await settle(50);
    expect(opened).toHaveBeenCalledOnce();
    expect(String(opened.mock.calls[0]?.[0])).toMatch(
      /\/popout\.html\?window=[\w-]+&from=main&units=page&left=-?\d+&top=-?\d+$/,
    );
    // A window that doesn't open leaves the panel where it was.
    expect(
      groups(stream.host)
        .flat()
        .map((name) => name.replace("*", "")),
    ).toContain("Code");
  } finally {
    stream.close();
  }
});

it("draws the main window's title bar across an undocked window in the app, and opens it over the panel", async () => {
  const kind = backend.kind;
  Object.defineProperty(backend, "kind", { value: "tauri", configurable: true });
  document.documentElement.style.setProperty("--titlebar-height", "46px");
  await setAlpha([]);
  const [one] = await streamIds();
  const { panelWindow, opened } = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    // The bar goes above the panel, so the window opens that much higher.
    const url = new URL(String(opened.mock.calls[0]?.[0]), "http://localhost");
    const box = stream.host.getBoundingClientRect();
    expect(Number(url.searchParams.get("top"))).toBe(Math.round(box.top - 46));
    const bar = panelWindow.document.body.querySelector(":scope > .window-titlebar");
    expect(bar).not.toBeNull();
    expect(tabsIn(panelWindow.document)).toEqual(["Code"]);
  } finally {
    stream.close();
    Object.defineProperty(backend, "kind", { value: kind, configurable: true });
    document.documentElement.style.removeProperty("--titlebar-height");
  }
});

it("moves and zooms an undocked window from its title bar by the window's label, never the main window", async () => {
  // WebKit sends the undocked page's IPC as the main window's, so Tauri's
  // own drag regions there would move the main window.
  const kind = backend.kind;
  Object.defineProperty(backend, "kind", { value: "tauri", configurable: true });
  const drag = vi.spyOn(backend, "startPanelWindowDrag");
  const zoom = vi.spyOn(backend, "togglePanelWindowZoom");
  await setAlpha([]);
  const [one] = await streamIds();
  const { panelWindow, opened } = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    const label = String(opened.mock.calls[0]?.[1]);
    const doc = panelWindow.document;
    const bar = doc.body.querySelector(":scope > .window-titlebar");
    expect(bar?.hasAttribute("data-tauri-drag-region")).toBe(false);
    const press = (type: string, detail: number, button = 0, at = { x: 200, y: 20 }) =>
      bar?.dispatchEvent(
        new MouseEvent(type, {
          bubbles: true,
          cancelable: true,
          detail,
          button,
          clientX: at.x,
          clientY: at.y,
        }),
      );
    press("mousedown", 1, 2);
    expect(drag).not.toHaveBeenCalled();
    press("mousedown", 1);
    expect(drag).toHaveBeenCalledExactlyOnceWith(label);
    press("mouseup", 1);
    // The second click of a double-click zooms on release, and doesn't drag.
    press("mousedown", 2);
    expect(drag).toHaveBeenCalledOnce();
    expect(zoom).not.toHaveBeenCalled();
    press("mouseup", 2);
    expect(zoom).toHaveBeenCalledExactlyOnceWith(label);
    // Moving before the release cancels the zoom, as on macOS.
    press("mousedown", 1);
    press("mouseup", 1);
    press("mousedown", 2);
    press("mouseup", 2, 0, { x: 204, y: 20 });
    expect(zoom).toHaveBeenCalledOnce();
    // A release with no double-click press before it doesn't zoom.
    press("mouseup", 2);
    expect(zoom).toHaveBeenCalledOnce();
  } finally {
    stream.close();
    drag.mockRestore();
    zoom.mockRestore();
    Object.defineProperty(backend, "kind", { value: kind, configurable: true });
  }
});

it("keeps Tauri's drag regions in an undocked window from acting, since they'd move the main window", async () => {
  const kind = backend.kind;
  Object.defineProperty(backend, "kind", { value: "tauri", configurable: true });
  await setAlpha([]);
  const [one] = await streamIds();
  const { panelWindow } = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    const doc = panelWindow.document;
    // Stands in for Tauri's drag.js, which listens on the document.
    const reached: string[] = [];
    const listen = (event: Event) => {
      if (event.target instanceof Element) reached.push(`${event.type} ${event.target.id}`);
    };
    doc.addEventListener("mousedown", listen);
    doc.addEventListener("mouseup", listen);
    const header = doc.createElement("header");
    header.setAttribute("data-tauri-drag-region", "deep");
    header.innerHTML = `<span id="deep"></span><div data-tauri-drag-region="false"><span id="opted-out"></span></div>`;
    // The page's own handlers under a drag region still get the press.
    const own: string[] = [];
    const listenOwn = (event: Event) => {
      own.push(event.type);
    };
    header.addEventListener("mousedown", listenOwn);
    header.addEventListener("mouseup", listenOwn);
    const plain = doc.createElement("span");
    plain.id = "plain";
    doc.body.append(header, plain);
    const press = (id: string, button = 0) => {
      for (const type of ["mousedown", "mouseup"])
        doc.getElementById(id)?.dispatchEvent(new MouseEvent(type, { bubbles: true, button }));
    };
    press("deep");
    press("opted-out");
    press("plain");
    press("deep", 2);
    expect(reached).toEqual([
      "mousedown opted-out",
      "mouseup opted-out",
      "mousedown plain",
      "mouseup plain",
      "mousedown deep",
      "mouseup deep",
    ]);
    expect(own).toEqual(["mousedown", "mouseup", "mousedown", "mouseup", "mousedown", "mouseup"]);
    doc.removeEventListener("mousedown", listen);
    doc.removeEventListener("mouseup", listen);
    header.remove();
    plain.remove();
  } finally {
    stream.close();
    Object.defineProperty(backend, "kind", { value: kind, configurable: true });
  }
});

it("draws no title bar in the browser preview, which has no window buttons", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const { panelWindow } = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(panelWindow.document)).toEqual(["Code"]);
    expect(panelWindow.document.querySelector(".window-titlebar")).toBeNull();
  } finally {
    stream.close();
  }
});

it("offers Undock for Design, whose view follows it", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one);
  try {
    expect(tabMenu(stream.host, "Design").map((item) => item.textContent)).toEqual([
      "Hide panel",
      "Undock",
    ]);
  } finally {
    stream.close();
  }
});

/**
 * Stands in for an undocked window. The app's run on the main window's
 * JavaScript; this one shares the test's page, and its dock is drawn there.
 */
function fakePanelWindow() {
  const events = new EventTarget();
  const close = vi.fn(() => {
    events.dispatchEvent(new Event("pagehide"));
  });
  const own: Record<PropertyKey, unknown> = {
    close,
    addEventListener: events.addEventListener.bind(events),
    removeEventListener: events.removeEventListener.bind(events),
    dispatchEvent: events.dispatchEvent.bind(events),
  };
  const panelWindow = new Proxy(window, {
    get: (target, key): unknown => {
      if (key in own) return own[key];
      const value: unknown = Reflect.get(target, key);
      return value;
    },
  });
  const opened = vi.spyOn(window, "open").mockReturnValue(panelWindow);
  return { panelWindow, close, opened };
}

/** The tabs in the undocked window's dock. */
const tabsIn = (doc: Document) =>
  [...doc.querySelectorAll(".stream-tool-window-root .dv-tab[role='tab']")].map((tab) =>
    label(tab),
  );
const docked = (host: HTMLElement) =>
  groups(host)
    .flat()
    .map((name) => name.replace("*", ""));

it("moves an undocked panel into its window's own dock, and back", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one);
  const { panelWindow, close } = fakePanelWindow();
  const closeNative = vi.spyOn(backend, "closePanelWindow");
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(panelWindow.document)).toEqual(["Code"]);
    expect(docked(stream.host)).not.toContain("Code");
    // The View menu still counts it as open.
    const openPanels = currentToolsMenu().flatMap((entry) =>
      entry.type === "item" ? [entry.label] : entry.type === "heading" ? [`# ${entry.label}`] : [],
    );
    expect(openPanels.slice(0, openPanels.indexOf("# Layout"))).toContain("Code");
    expect(openPanels).not.toContain("# Hidden panels");

    act(() => {
      panelWindow.document
        .querySelector<HTMLButtonElement>(".stream-tool-window-root .dock-tab-more")
        ?.click();
    });
    const back = [
      ...panelWindow.document.querySelectorAll<HTMLButtonElement>(
        ".dock-tab-menu [role='menuitem']",
      ),
    ].find((item) => item.textContent === "Dock");
    act(() => {
      back?.click();
    });
    await settle();
    expect(docked(stream.host)).toContain("Code");
    // The emptied window closes. A native window doesn't close for
    // \`window.close()\` from the main window, so the app closes it too.
    expect(close).toHaveBeenCalled();
    expect(closeNative).toHaveBeenCalledWith(expect.stringMatching(/^panel-/));
  } finally {
    closeNative.mockRestore();
    stream.close();
  }
});

it("puts an undocked window's panels back in the main window when it closes", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one);
  const { panelWindow } = fakePanelWindow();
  try {
    const undock = tabMenu(stream.host, "Activity").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(panelWindow.document)).toEqual(["Activity"]);
    act(() => {
      panelWindow.dispatchEvent(new Event("pagehide"));
    });
    await settle();
    expect(docked(stream.host)).toContain("Activity");
  } finally {
    stream.close();
  }
});

it("keeps track of an undocked window's dock when effects mount twice, as in the app", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const stream = await open(one, { strict: true });
  const { panelWindow } = fakePanelWindow();
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(panelWindow.document)).toEqual(["Code"]);
    const labels = currentToolsMenu().flatMap((entry) =>
      entry.type === "item" ? [entry.label] : entry.type === "heading" ? [`# ${entry.label}`] : [],
    );
    expect(labels).not.toContain("# Hidden panels");
  } finally {
    stream.close();
  }
});

it("sends Panels menu updates one at a time, so an older one can't land last", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const send = backend.setToolsMenu.bind(backend);
  let inFlight = 0;
  let most = 0;
  // Each update takes a moment, as a real request to the app does.
  const spy = vi.spyOn(backend, "setToolsMenu").mockImplementation(async (entries) => {
    inFlight += 1;
    most = Math.max(most, inFlight);
    await new Promise((resolve) => setTimeout(resolve, 5));
    await send(entries);
    inFlight -= 1;
  });
  const stream = await open(one, { strict: true });
  try {
    await settle(100);
    expect(most).toBe(1);
    expect(currentToolsMenu()).not.toEqual([]);
  } finally {
    stream.close();
    spy.mockRestore();
  }
});

it("keeps undocked windows open between streams, then fills them again", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const { panelWindow, close } = fakePanelWindow();
  const first = await open(one);
  const undock = tabMenu(first.host, "Code").find((item) => item.textContent === "Undock");
  act(() => {
    undock?.click();
  });
  act(() => {
    panelWindow.dispatchEvent(new Event("load"));
  });
  await settle();
  expect(tabsIn(panelWindow.document)).toEqual(["Code"]);

  // No stream open: the window stays, empty, and says so.
  first.close();
  expect(close).not.toHaveBeenCalled();
  expect(tabsIn(panelWindow.document)).toEqual([]);
  expect(panelWindow.document.querySelector(".stream-tool-window-empty")?.textContent).toContain(
    "No stream open",
  );

  // The next stream puts its panels back where they were.
  const second = await open(two);
  try {
    expect(tabsIn(panelWindow.document)).toEqual(["Code"]);
    expect(docked(second.host)).not.toContain("Code");
  } finally {
    second.close();
  }
});

it("remembers undocked windows with the layout, through the app closing, and opens them again", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const first = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      first.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(first.panelWindow.document)).toEqual(["Code"]);
    // The app going away closes its windows, which mustn't bring their
    // panels home and save that.
    act(() => {
      closePanelWindows();
    });
    await settle();
  } finally {
    stream.close();
  }
  expect(JSON.stringify(rememberedToolLayout("workflow"))).toContain('"windows"');

  const second = fakePanelWindow();
  // The spy fakePanelWindow set up.
  const opened = vi.spyOn(window, "open");
  const again = await open(one);
  try {
    expect(opened).toHaveBeenCalledWith(
      expect.stringMatching(/left=.*top=/),
      expect.stringMatching(/^panel-/),
      expect.stringMatching(/width=\d+,height=\d+/),
    );
    act(() => {
      second.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(second.panelWindow.document)).toEqual(["Code"]);
    expect(docked(again.host)).not.toContain("Code");
  } finally {
    again.close();
  }
});

it("keeps an undocked window of only Pull Request for GitHub streams", async () => {
  await setAlpha([]);
  const [github] = await streamIds();
  const created = await localStream();
  const first = fakePanelWindow();
  const stream = await open(github);
  const undock = tabMenu(stream.host, "Pull Request").find((item) => item.textContent === "Undock");
  act(() => {
    undock?.click();
  });
  act(() => {
    first.panelWindow.dispatchEvent(new Event("load"));
  });
  await settle();
  expect(tabsIn(first.panelWindow.document)).toEqual(["Pull Request"]);
  stream.close();

  // The local stream has nothing for the window, so it closes.
  const local = await open(created.stream.id);
  try {
    expect(first.close).toHaveBeenCalled();
    pressTab(local.host, "Code");
    await settle(50);
  } finally {
    local.close();
  }
  expect(JSON.stringify(rememberedToolLayout("workflow"))).toMatch(/"windows".*"pull-request"/);

  // A GitHub stream opens it again.
  const second = fakePanelWindow();
  const opened = vi.spyOn(window, "open");
  opened.mockClear();
  const again = await open(github);
  try {
    expect(opened).toHaveBeenCalled();
    act(() => {
      second.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(second.panelWindow.document)).toEqual(["Pull Request"]);
    expect(docked(again.host)).not.toContain("Pull Request");
  } finally {
    again.close();
  }
});

it("keeps Pull Request in an undocked window it shares, for GitHub streams", async () => {
  await setAlpha([]);
  const [github] = await streamIds();
  const created = await localStream();
  const tool = (id: string, title: string) => ({ id, contentComponent: "tool", title });
  rememberToolLayout("workflow", {
    grid: {
      root: {
        type: "branch",
        data: [
          {
            type: "leaf",
            data: { views: ["context", "workflow", "activity"], activeView: "context", id: "main" },
            size: 1000,
          },
        ],
      },
      width: 1000,
      height: 600,
      orientation: "HORIZONTAL",
    },
    panels: {
      context: tool("context", "Context"),
      workflow: tool("workflow", "Workflow"),
      activity: tool("activity", "Activity"),
    },
    activeGroup: "main",
    sessionsDocked: true,
    windows: [
      {
        left: 100,
        top: 100,
        width: 600,
        height: 500,
        layout: {
          grid: {
            root: {
              type: "branch",
              data: [
                {
                  type: "leaf",
                  data: { views: ["code", "pull-request"], activeView: "code", id: "undocked" },
                  size: 600,
                },
              ],
            },
            width: 600,
            height: 500,
            orientation: "HORIZONTAL",
          },
          panels: {
            code: tool("code", "Code"),
            "pull-request": tool("pull-request", "Pull Request"),
          },
          activeGroup: "undocked",
        },
      },
    ],
  });
  const { panelWindow } = fakePanelWindow();
  const first = await open(github);
  act(() => {
    panelWindow.dispatchEvent(new Event("load"));
  });
  await settle();
  expect(tabsIn(panelWindow.document)).toEqual(["Code", "Pull Request"]);
  first.close();

  const local = await open(created.stream.id);
  try {
    expect(tabsIn(panelWindow.document)).toEqual(["Code"]);
    // Choosing a tab saves the shared layout, with the window as this stream has it.
    pressTab(local.host, "Workflow");
    await settle(50);
  } finally {
    local.close();
  }
  expect(JSON.stringify(rememberedToolLayout("workflow"))).toMatch(/"windows".*"pull-request"/);

  // The window stays open between streams, and a GitHub stream fills it as it was.
  const again = await open(github);
  try {
    expect(tabsIn(panelWindow.document)).toEqual(["Code", "Pull Request"]);
    expect(docked(again.host)).not.toContain("Pull Request");
  } finally {
    again.close();
  }
});

it("enables live edit observation when an undocked window switches to Code", async () => {
  await setAlpha([]);
  const [one] = await streamIds();
  const baseDetail = await backend.streamDetail(one);
  const workingSession = {
    lastMessage: null,
    changedFiles: [],
    commandsRun: 0,
    turns: 1,
    pendingApprovals: 0,
    reviewed: false,
    planning: false,
    session: {
      id: "undocked-live-session",
      streamId: one,
      environmentId: baseDetail.environment?.environment.id ?? "env-live",
      provider: "codex" as const,
      executionPolicy: { kind: "ordinary" as const },
      providerThreadId: "thread-live",
      title: "Build",
      brief: "",
      state: "working" as const,
      stateDetail: null,
      currentTurnId: "turn-1",
      model: null,
      reasoningEffort: null,
      approvalLevel: null,
      reviewedTurnId: null,
      endedAt: null,
      task: null,
      createdAt: 0,
      updatedAt: 0,
    },
  };
  const detailSpy = vi.spyOn(backend, "streamDetail").mockResolvedValue({
    ...baseDetail,
    sessions: [workingSession],
    summary: { ...baseDetail.summary, workingSessions: 1 },
  });
  const attachSpy = vi.spyOn(backend, "attachSession").mockResolvedValue(1);
  const detachSpy = vi.spyOn(backend, "detachSession").mockResolvedValue(undefined);
  const { panelWindow } = fakePanelWindow();
  // Seed a layout with Workflow active in the main window and Context/Code in an undocked window (Context active).
  rememberToolLayout("workflow", {
    grid: {
      root: {
        type: "branch",
        data: [
          {
            type: "leaf",
            data: { views: ["workflow"], activeView: "workflow", id: "main" },
            size: 1000,
          },
        ],
      },
      width: 1000,
      height: 600,
      orientation: "HORIZONTAL",
    },
    panels: {
      workflow: { id: "workflow", contentComponent: "tool", title: "Workflow" },
    },
    activeGroup: "main",
    windows: [
      {
        left: 100,
        top: 100,
        width: 600,
        height: 500,
        layout: {
          grid: {
            root: {
              type: "branch",
              data: [
                {
                  type: "leaf",
                  data: { views: ["context", "code"], activeView: "context", id: "undocked" },
                  size: 600,
                },
              ],
            },
            width: 600,
            height: 500,
            orientation: "HORIZONTAL",
          },
          panels: {
            context: { id: "context", contentComponent: "tool", title: "Context" },
            code: { id: "code", contentComponent: "tool", title: "Code" },
          },
          activeGroup: "undocked",
        },
      },
    ],
  });
  const stream = await open(one);
  try {
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    pressTab(stream.host, "Workflow");
    await settle();
    expect(tabsIn(panelWindow.document)).toEqual(["Context", "Code"]);
    // Main window is on Workflow and undocked window shows Context, so live edits are gated off.
    attachSpy.mockClear();

    // Switching the undocked window from Context to Code must refresh StreamView's codeVisible gate.
    const undockedCodeTab = [...panelWindow.document.querySelectorAll(".dv-tab[role='tab']")].find(
      (tab) => label(tab) === "Code",
    );
    expect(undockedCodeTab).toBeDefined();
    act(() => {
      undockedCodeTab?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
    });
    await settle();

    expect(attachSpy).toHaveBeenCalledWith("undocked-live-session", expect.any(Function));
  } finally {
    detailSpy.mockRestore();
    attachSpy.mockRestore();
    detachSpy.mockRestore();
    stream.close();
  }
});

it("saves undocked windows in the default, and opens them for streams that follow it", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Activity").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      first.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    await chooseTool(stream.host, "Save layout as default");
    act(() => {
      closePanelWindows();
    });
    await settle();
  } finally {
    stream.close();
  }

  const second = fakePanelWindow();
  const other = await open(two);
  try {
    act(() => {
      second.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(second.panelWindow.document)).toEqual(["Activity"]);
    expect(docked(other.host)).not.toContain("Activity");
  } finally {
    other.close();
  }
});

it("leaves every stream's layout alone when a stream closes, and keeps saving while open", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = await open(one, { strict: true });
  await chooseTool(first.host, "Workflow");
  await chooseTool(first.host, "Hide Workflow");
  await chooseTool(first.host, "Reset layout");
  const shown = groups(first.host);
  expect(shown).toEqual(DEFAULT);
  const saved = localStorage.getItem(TOOL_LAYOUT_KEY);
  first.close();
  // Taking the closed stream's dock down isn't a change to its layout.
  expect(localStorage.getItem(TOOL_LAYOUT_KEY)).toBe(saved);

  const second = await open(two, { strict: true });
  try {
    expect(groups(second.host)).toEqual(shown);
    await chooseTool(second.host, "Workflow");
    await chooseTool(second.host, "Hide Workflow");
    expect(localStorage.getItem(TOOL_LAYOUT_KEY)).not.toBe(saved);
  } finally {
    second.close();
  }
});

it("docks undocked panels back on reset, so every stream opens with what's on screen", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const { panelWindow, close } = fakePanelWindow();
  const first = await open(one);
  try {
    const undock = tabMenu(first.host, "Code").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    await chooseTool(first.host, "Workflow");
    await chooseTool(first.host, "Hide Workflow");
    expect(docked(first.host)).not.toContain("Code");
    expect(docked(first.host)).not.toContain("Workflow");

    await chooseTool(first.host, "Reset layout");
    expect(groups(first.host)).toEqual(DEFAULT);
    expect(tabsIn(panelWindow.document)).toEqual([]);
    expect(close).toHaveBeenCalled();
    // What's on screen is now every stream's layout, with no windows.
    expect(rememberedToolLayout("workflow")).not.toBeNull();
    expect(JSON.stringify(rememberedToolLayout("workflow"))).not.toContain('"windows"');

    await chooseTool(first.host, "Save layout as default");
    expect(JSON.stringify(defaultToolLayout("workflow"))).not.toContain('"windows"');
  } finally {
    first.close();
  }

  const opened = vi.spyOn(window, "open");
  opened.mockClear();
  const other = await open(two);
  try {
    expect(groups(other.host)).toEqual(DEFAULT);
    expect(opened).not.toHaveBeenCalled();
  } finally {
    other.close();
  }
  localStorage.removeItem(TOOL_LAYOUT_KEY);
  const fresh = await open(two);
  try {
    expect(groups(fresh.host)).toEqual(DEFAULT);
    expect(opened).not.toHaveBeenCalled();
  } finally {
    fresh.close();
  }
});

it("keeps the default's undocked windows for every stream after a reset", async () => {
  await setAlpha([]);
  const [one, two] = await streamIds();
  const first = fakePanelWindow();
  const stream = await open(one);
  try {
    const undock = tabMenu(stream.host, "Activity").find((item) => item.textContent === "Undock");
    act(() => {
      undock?.click();
    });
    act(() => {
      first.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    await chooseTool(stream.host, "Save layout as default");
    await chooseTool(stream.host, "Workflow");
    await chooseTool(stream.host, "Hide Workflow");

    const reopened = fakePanelWindow();
    await chooseTool(stream.host, "Reset layout");
    expect(first.close).toHaveBeenCalled();
    // The default's window is still opening: every stream's layout keeps it.
    expect(JSON.stringify(rememberedToolLayout("workflow"))).toContain('"windows"');

    act(() => {
      reopened.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(reopened.panelWindow.document)).toEqual(["Activity"]);
    expect(docked(stream.host)).toContain("Workflow");
    expect(docked(stream.host)).not.toContain("Activity");
    expect(JSON.stringify(rememberedToolLayout("workflow"))).toContain('"windows"');
    act(() => {
      closePanelWindows();
    });
    await settle();
  } finally {
    stream.close();
  }

  const next = fakePanelWindow();
  const other = await open(two);
  try {
    act(() => {
      next.panelWindow.dispatchEvent(new Event("load"));
    });
    await settle();
    expect(tabsIn(next.panelWindow.document)).toEqual(["Activity"]);
    expect(docked(other.host)).toContain("Workflow");
    expect(docked(other.host)).not.toContain("Activity");
  } finally {
    other.close();
  }
});

it("demotes right-pane primary actions when a visible approval card already owns the primary CTA", async () => {
  await setAlpha([]);
  const streams = await mockBackend.listStreams();
  const search = streams.find((item) => item.stream.title === "Search by instructor");
  if (!search) throw new Error("Expected Search by instructor preview stream");
  const realDetail = await mockBackend.streamDetail(search.stream.id);
  const firstSession = realDetail.sessions[0];
  if (!firstSession) throw new Error("Expected a session on Search by instructor");
  const sessionId = firstSession.session.id;

  // Simulate an open approval card on the visible session while the PR tab
  // still has an unpushed commit (`Push to #95`): the header demotes its
  // `Review approval` interrupt because the card is already open, so right-pane
  // primary CTAs must also demote instead of competing with the approval card.
  vi.spyOn(backend, "streamDetail").mockResolvedValue({
    ...realDetail,
    sessions: realDetail.sessions.map((entry, index) =>
      index === 0 ? { ...entry, pendingApprovals: 1 } : entry,
    ),
    attachedWorkflow: {
      ...realDetail.attachedWorkflow,
      actions: [
        {
          id: "review-approval",
          label: "Review approval",
          action: { kind: "open_session", sessionId },
          source: { kind: "interrupt" },
          primary: true,
          unavailable: null,
          provider: null,
          caution: null,
        },
      ],
    },
  });

  const stream = await open(search.stream.id);
  try {
    pressTab(stream.host, "Pull Request");
    await settle();

    const pushButton = [...stream.host.querySelectorAll<HTMLButtonElement>("button")].find(
      (button) => button.textContent.trim().startsWith("Push to #"),
    );
    expect(pushButton).toBeDefined();
    expect(pushButton?.dataset["variant"]).toBe("outline");
  } finally {
    stream.close();
  }
});

/** A document from any window, where `instanceof Document` is false. */
function isDocument(value: unknown): value is Document {
  return isNode(value) && value.nodeType === Node.DOCUMENT_NODE;
}

it("keeps drag regions in an undocked window's own realm from acting", () => {
  const other = new Window();
  const docValue: unknown = other.document;
  if (!isDocument(docValue)) throw new Error("Expected Document");
  const doc = docValue;
  // Stands in for Tauri's drag.js, which listens on the document.
  const reached: string[] = [];
  const listen = (event: Event) => {
    const target: unknown = event.target;
    if (target instanceof other.Element) reached.push(`${event.type} ${target.id}`);
  };
  doc.addEventListener("mousedown", listen);
  doc.addEventListener("mouseup", listen);
  const header = other.document.createElement("header");
  header.setAttribute("data-tauri-drag-region", "deep");
  header.innerHTML = `<span id="deep"></span><div data-tauri-drag-region="false"><span id="opted-out"></span></div>`;
  const plain = other.document.createElement("span");
  plain.id = "plain";
  other.document.body.append(header, plain);

  // The undocked window's Element is distinct from the main window's.
  vi.stubGlobal("Element", function MainWindowElement() {
    return undefined;
  });
  try {
    expect(header instanceof globalThis.Element).toBe(false);
    ignoreDragRegions(doc);
    for (const id of ["deep", "opted-out", "plain"])
      for (const type of ["mousedown", "mouseup"])
        other.document
          .getElementById(id)
          ?.dispatchEvent(new other.MouseEvent(type, { bubbles: true, button: 0 }));
  } finally {
    vi.unstubAllGlobals();
  }
  expect(reached).toEqual([
    "mousedown opted-out",
    "mouseup opted-out",
    "mousedown plain",
    "mouseup plain",
  ]);
});

it("resyncs clipped dock tabs on scroll events from an undocked window's realm", () => {
  const other = new Window();
  const root = other.document.createElement("div");
  const strip = other.document.createElement("div");
  strip.className = "dv-tabs-container";
  other.document.body.append(root);
  root.append(strip);

  const tabs = [0, 1, 2].map((index) => {
    const tab = other.document.createElement("div");
    tab.className = "dv-tab";
    tab.setAttribute("role", "tab");
    tab.setAttribute("aria-selected", index === 0 ? "true" : "false");
    strip.append(tab);
    return tab;
  });

  Object.defineProperty(strip, "clientWidth", { configurable: true, value: 200 });
  let scrollLeft = 0;
  Object.defineProperty(strip, "scrollLeft", {
    configurable: true,
    get: () => scrollLeft,
    set: (value: number) => {
      scrollLeft = value;
    },
  });
  strip.getBoundingClientRect = () => new other.DOMRect(0, 0, 200, 32);
  tabs.forEach((tab, index) => {
    tab.getBoundingClientRect = () => new other.DOMRect(index * 100 - scrollLeft, 0, 100, 32);
  });

  const frames: FrameRequestCallback[] = [];
  Object.defineProperty(other, "requestAnimationFrame", {
    configurable: true,
    value: (callback: FrameRequestCallback) => {
      frames.push(callback);
      return frames.length;
    },
  });
  Object.defineProperty(other, "cancelAnimationFrame", {
    configurable: true,
    value: () => undefined,
  });

  const rootElement: unknown = root;
  if (!(rootElement instanceof HTMLElement)) throw new Error("Expected HTMLElement");

  // Simulate an undocked window whose HTMLElement constructor is distinct from
  // the main window's global HTMLElement.
  vi.stubGlobal("HTMLElement", function MainWindowHTMLElement() {
    return undefined;
  });
  expect(strip instanceof globalThis.HTMLElement).toBe(false);
  expect(strip instanceof other.HTMLElement).toBe(true);

  const disposable = { dispose: () => undefined };
  const fakeApi: Pick<
    DockviewApi,
    "onDidLayoutChange" | "onDidActivePanelChange" | "onDidAddPanel" | "onDidRemovePanel"
  > = {
    onDidLayoutChange: () => disposable,
    onDidActivePanelChange: () => disposable,
    onDidAddPanel: () => disposable,
    onDidRemovePanel: () => disposable,
  };

  const stop = watchDockTabOverflow(rootElement, fakeApi);
  try {
    // Run the initial scheduled sync: tab 2 is outside [0..200].
    frames.shift()?.(0);
    expect(tabs[0]?.dataset["dockTabClipped"]).toBeUndefined();
    expect(tabs[2]?.dataset["dockTabClipped"]).toBe("true");

    // Simulate scrolling in the undocked window so tab 0 scrolls out and tab 2 scrolls in.
    scrollLeft = 100;
    strip.dispatchEvent(new other.Event("scroll"));
    expect(frames.length).toBe(1);
    frames.shift()?.(16);
    expect(tabs[0]?.dataset["dockTabClipped"]).toBe("true");
    expect(tabs[2]?.dataset["dockTabClipped"]).toBeUndefined();
  } finally {
    stop();
    void other.happyDOM.close();
  }
});

/** The grid's top-level groups after the built-in layout: their ids, sizes and views. */
function builtInLayout(items: string[], active: string, sessionsOnRight = false, share = 0.5) {
  const layouts: Parameters<DockviewApi["fromJSON"]>[0][] = [];
  applyBuiltInToolLayout(
    {
      width: 1000,
      height: 600,
      fromJSON: (data) => {
        layouts.push(data);
      },
    },
    items.map((value) => ({ value, label: value })),
    active,
    sessionsOnRight,
    share,
  );
  const [layout] = layouts;
  if (!layout) throw new Error("Expected a layout");
  const nodes = layout.grid.root.data;
  if (!Array.isArray(nodes)) throw new Error("Expected a branch");
  return {
    activeGroup: layout.activeGroup,
    groups: nodes.map(({ data, size }) => {
      if (Array.isArray(data)) throw new Error("Expected a leaf");
      return { id: data.id, size, views: data.views };
    }),
  };
}

it("lays out Sessions beside the tools, on the side asked for", () => {
  expect(builtInLayout(["sessions", "context", "code"], "context", false, 0.6)).toEqual({
    activeGroup: "tools",
    groups: [
      { id: "sessions", size: 400, views: ["sessions"] },
      { id: "tools", size: 600, views: ["context", "code"] },
    ],
  });
  const onRight = builtInLayout(["sessions", "context"], "sessions", true);
  expect(onRight.groups.map((group) => group.id)).toEqual(["tools", "sessions"]);
  expect(onRight.activeGroup).toBe("sessions");
});

it("gives the tools the full width when there's no Sessions tool", () => {
  expect(builtInLayout(["workflow"], "workflow")).toEqual({
    activeGroup: "tools",
    groups: [{ id: "tools", size: 1000, views: ["workflow"] }],
  });
  expect(builtInLayout(["code", "context"], "code")).toEqual({
    activeGroup: "tools",
    groups: [
      { id: "tools", size: 500, views: ["code"] },
      { id: "tools-context", size: 500, views: ["context"] },
    ],
  });
  expect(builtInLayout(["context", "code", "terminal"], "code").groups).toEqual([
    { id: "tools", size: 1000, views: ["context", "code", "terminal"] },
  ]);
});
