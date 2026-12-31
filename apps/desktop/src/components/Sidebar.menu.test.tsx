// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { actionFeedback } from "../api/actionFeedback";
import { mockBackend } from "../api/mock";
import type { StreamSummary } from "../bindings/StreamSummary";
import { onAskDingus } from "../lib/askDingus";
import { dateInputValue, localWake } from "../lib/format";
import { openDialog } from "../lib/keyboardTargets";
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

function tomorrow(): string {
  const date = new Date();
  date.setDate(date.getDate() + 1);
  return dateInputValue(date.getTime());
}

function dialog(): HTMLElement {
  const found = openDialog();
  if (found === null) throw new Error("Expected a dialog");
  return found;
}

function dialogButton(text: string): HTMLButtonElement {
  const button = [...dialog().querySelectorAll("button")].find(
    (b) => b.textContent.trim() === text,
  );
  if (!(button instanceof HTMLButtonElement)) throw new Error(`Expected a ${text} button`);
  return button;
}

function dateInput(): HTMLInputElement {
  const input = dialog().querySelector('input[type="date"]');
  if (!(input instanceof HTMLInputElement)) throw new Error("Expected a date input");
  return input;
}

/** Types into a React-controlled input. */
function setValue(input: HTMLInputElement, value: string) {
  act(() => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function openCustom() {
  const custom = [...document.querySelectorAll('[role="menuitem"]')].find(
    (item) => item.textContent.trim() === "Custom…",
  );
  if (!(custom instanceof HTMLElement)) throw new Error("Expected a Custom… item");
  act(() => {
    custom.click();
  });
}

it("snoozes until a custom local date and hour, 9 AM tomorrow by default", async () => {
  const streams = await streamsAB();
  const [first] = streams;
  if (!first) throw new Error("Expected streams");
  const dispatch = vi
    .spyOn(backend, "dispatch")
    .mockResolvedValue({ type: "attention_set", stream: first.stream });
  const { host, cleanup } = await mountSidebar(streams);
  try {
    press(moreOf(host, "a"));
    openCustom();
    await flush();
    expect(document.querySelector('[role="menu"]')).toBeNull();
    expect(dateInput().value).toBe(tomorrow());
    expect(dialog().textContent).toContain("9 AM");

    setValue(dateInput(), "2099-07-04");
    act(() => {
      dialogButton("Snooze").click();
    });
    await flush();

    expect(dispatch.mock.calls.map(([action]) => action)).toEqual([
      {
        type: "set_attention",
        streamId: "a",
        change: { state: "snoozed", until: localWake("2099-07-04", 9), scope: null },
      },
    ]);
    expect(openDialog()).toBeNull();
  } finally {
    cleanup();
  }
});

it("won't snooze until a time that has passed", async () => {
  const dispatch = vi.spyOn(backend, "dispatch");
  const { host, cleanup } = await mountSidebar(await streamsAB());
  try {
    press(moreOf(host, "a"));
    openCustom();
    await flush();
    setValue(dateInput(), "2020-01-01");
    expect(dialogButton("Snooze").disabled).toBe(true);
    expect(dialog().textContent).toContain("Pick a time in the future.");
    setValue(dateInput(), "");
    expect(dialogButton("Snooze").disabled).toBe(true);
    expect(dispatch).not.toHaveBeenCalled();
  } finally {
    cleanup();
  }
});

it("says why when the custom time passes while the dialog is open", async () => {
  const dispatch = vi.spyOn(backend, "dispatch");
  const { host, cleanup } = await mountSidebar(await streamsAB());
  try {
    press(moreOf(host, "a"));
    openCustom();
    await flush();
    setValue(dateInput(), "2099-07-04");
    expect(dialogButton("Snooze").disabled).toBe(false);

    const until = localWake("2099-07-04", 9);
    if (until === null) throw new Error("Expected a wake time");
    vi.spyOn(Date, "now").mockReturnValue(until + 1);
    act(() => {
      dialogButton("Snooze").click();
    });
    await flush();

    expect(dispatch).not.toHaveBeenCalled();
    expect(dialogButton("Snooze").disabled).toBe(true);
    expect(dialog().textContent).toContain("Pick a time in the future.");
  } finally {
    cleanup();
  }
});

it("snoozes every picked stream until the custom time", async () => {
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
    openCustom();
    await flush();
    act(() => {
      dialogButton("Snooze").click();
    });
    await flush();

    const until = localWake(tomorrow(), 9);
    const actions = dispatch.mock.calls.map(([action]) => action);
    expect(actions.map((action) => ("streamId" in action ? action.streamId : null))).toEqual([
      "a",
      "b",
    ]);
    for (const action of actions) {
      expect(action).toMatchObject({
        type: "set_attention",
        change: { state: "snoozed", until, scope: null },
      });
    }
  } finally {
    cleanup();
  }
});

it("puts Ask Dingus first in a stream's menu, and asks him about that stream", async () => {
  const asked = vi.fn();
  const stop = onAskDingus(asked);
  const { host, cleanup } = await mountSidebar(await streamsAB());
  try {
    press(moreOf(host, "b"));
    expect(menuItems()[0]).toBe("Ask Dingus");
    const ask = document.querySelector('[role="menu"] [role="menuitem"]');
    if (!(ask instanceof HTMLElement)) throw new Error("Expected Ask Dingus");
    act(() => {
      ask.click();
    });
    expect(asked).toHaveBeenCalledWith({ id: "b", title: "Stream B" });
    expect(document.querySelector('[role="menu"]')).toBeNull();
  } finally {
    stop();
    cleanup();
  }
});

it("leaves Ask Dingus out when several streams are picked", async () => {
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
    press(moreOf(host, "b"));
    expect(menuItems()).not.toContain("Ask Dingus");
  } finally {
    cleanup();
  }
});
