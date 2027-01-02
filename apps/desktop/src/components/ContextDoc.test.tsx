// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi, type MockInstance } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { ContextProposal } from "../bindings/ContextProposal";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamLink } from "../bindings/StreamLink";
import { windowOf } from "../lib/realms";
import { ContextDoc } from "./ContextDoc";

interface Entry {
  target: Element;
  isIntersecting: boolean;
}

/** What the fake observers report as in view. */
let seeing: (element: Element) => boolean = () => false;
const observers = new Set<FakeIntersectionObserver>();

/** An `IntersectionObserver` that reports whatever `seeing` says. */
class FakeIntersectionObserver {
  readonly targets = new Set<Element>();
  readonly callback: (entries: Entry[]) => void;
  constructor(callback: (entries: Entry[]) => void) {
    this.callback = callback;
    observers.add(this);
  }
  observe(target: Element) {
    this.targets.add(target);
    this.callback([{ target, isIntersecting: seeing(target) }]);
  }
  unobserve(target: Element) {
    this.targets.delete(target);
  }
  disconnect() {
    this.targets.clear();
    observers.delete(this);
  }
  takeRecords() {
    return [];
  }
  report() {
    if (this.targets.size === 0) return;
    this.callback([...this.targets].map((target) => ({ target, isIntersecting: seeing(target) })));
  }
}

/** Scroll so what `shown` picks is in view. */
function scroll(shown: (element: Element) => boolean) {
  seeing = shown;
  act(() => {
    for (const observer of observers) observer.report();
  });
}

/** Picks the doc's blocks whose text mentions `word`. */
function blocksAbout(word: string) {
  return (element: Element) =>
    element instanceof HTMLElement &&
    element.classList.contains("blk") &&
    element.textContent.toLowerCase().includes(word);
}

const view = windowOf(document);
const nativeObserver = Object.getOwnPropertyDescriptor(view, "IntersectionObserver");
let hidden = false;
let dispatch: MockInstance<typeof backend.dispatch>;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("CSS", { ...globalThis.CSS, highlights: new Map() });
  Object.defineProperty(view, "IntersectionObserver", {
    configurable: true,
    writable: true,
    value: FakeIntersectionObserver,
  });
  Object.defineProperty(document, "visibilityState", {
    configurable: true,
    get: () => (hidden ? "hidden" : "visible"),
  });
  hidden = false;
  seeing = () => false;
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  if (nativeObserver === undefined) Reflect.deleteProperty(view, "IntersectionObserver");
  else Object.defineProperty(view, "IntersectionObserver", nativeObserver);
  Reflect.deleteProperty(document, "visibilityState");
  observers.clear();
  document.body.replaceChildren();
});

const GOAL_AND_PLAN = "## Goal\n\nNew goal\n\n## Plan\n\nSteps";

/** A preview stream's detail. Read before fake timers start: the mock answers on a timer. */
async function baseDetail() {
  const [first] = await mockBackend.listStreams();
  if (!first) throw new Error("Expected a preview stream");
  return mockBackend.streamDetail(first.stream.id);
}

function withDoc(
  base: StreamDetail,
  {
    intent,
    revision,
    proposals,
    links = [],
  }: {
    intent: string;
    revision: number;
    proposals: ContextProposal[];
    links?: StreamLink[];
  },
): StreamDetail {
  return {
    ...base,
    summary: { ...base.summary, stream: { ...base.summary.stream, intent } },
    context: { ...base.context, revision, proposals },
    links,
    contextThreads: [],
  };
}

function edit(
  base: StreamDetail,
  id: string,
  section: string | null,
  revision: number,
  doc: string | null = null,
): ContextProposal {
  return {
    id,
    streamId: base.summary.stream.id,
    sessionId: "session",
    doc,
    section,
    before: null,
    after: "",
    reason: "",
    baseRevision: revision - 1,
    revision,
    batch: "session:turn",
    status: "pending",
    createdAt: 0,
  };
}

function issue(base: StreamDetail, number: number): StreamLink {
  return {
    id: `link-${String(number)}`,
    streamId: base.summary.stream.id,
    role: "related",
    source: {
      kind: "github_issue",
      issue: { repo: { owner: "acme", name: "widgets" }, number },
      snapshot: {
        title: `Issue ${String(number)}`,
        body: "",
        state: "OPEN",
        url: `https://github.com/acme/widgets/issues/${String(number)}`,
        author: null,
        labels: [],
        updatedAt: "2026-01-01T00:00:00Z",
        createdAt: null,
        comments: [],
        reactions: [],
        fetchedAt: 0,
      },
    },
    createdAt: 0,
  };
}

/** Shows the doc, with dispatches answered at once, or failed with `failure`. */
function mount(detail: StreamDetail, failure: Error | null = null) {
  dispatch = vi.spyOn(backend, "dispatch");
  if (failure === null)
    dispatch.mockResolvedValue({
      type: "context_changed",
      stream: detail.summary.stream,
      revision: detail.context.revision,
    });
  else dispatch.mockRejectedValue(failure);
  const client = new QueryClient();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const render = (next: StreamDetail) => {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <ContextDoc
            detail={next}
            onSelectStream={() => undefined}
            onOpenSession={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
  };
  render(detail);
  const editor = () => {
    const element = host.querySelector<HTMLElement>(".ctx-editor .ed");
    if (element === null) throw new Error("No editor");
    return element;
  };
  return {
    host,
    render,
    editor,
    type: () => {
      act(() => {
        editor().dispatchEvent(new InputEvent("beforeinput", { bubbles: true }));
      });
    },
    close: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
      host.remove();
    },
  };
}

/** The ids each `accept_context_edits` sent so far. */
const cleared = () =>
  dispatch.mock.calls.flatMap(([action]) =>
    action.type === "accept_context_edits" ? [action.proposalIds] : [],
  );

const wait = async (ms: number) => {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
};

it("clears an agent's edit once its own section has been on screen for a second", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const doc = mount(
    withDoc(base, {
      intent: GOAL_AND_PLAN,
      revision: 3,
      proposals: [edit(base, "goal", "Goal", 3), edit(base, "plan", "Plan", 3)],
    }),
  );
  try {
    // Only Goal is in view; Plan is below the fold.
    scroll(blocksAbout("goal"));
    await wait(900);
    expect(cleared()).toEqual([]);
    await wait(200);
    expect(cleared()).toEqual([["goal"]]);
  } finally {
    doc.close();
  }
});

it("waits to clear an edit to a section inside a collapsed toggle until the toggle is open", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const doc = mount(
    withDoc(base, {
      intent: "Intro\n\n<details><summary>More</summary>\n\n## Goal\n\nNew goal\n</details>",
      revision: 3,
      proposals: [edit(base, "goal", "Goal", 3)],
    }),
  );
  try {
    scroll(() => true);
    await wait(5000);
    expect(cleared()).toEqual([]);

    const opener = doc.editor().querySelector<HTMLElement>('[data-ed="toggle"]');
    if (opener === null) throw new Error("No toggle");
    act(() => {
      opener.dispatchEvent(new MouseEvent("click", { bubbles: true, detail: 1 }));
    });
    await wait(0);
    expect(doc.editor().querySelector(".tg-body .blk")).not.toBeNull();
    // The edit inside is highlighted while you see it.
    expect(doc.editor().querySelector(".tg-body .blk.ai-mark")).not.toBeNull();
    await wait(1000);
    expect(cleared()).toEqual([["goal"]]);
  } finally {
    doc.close();
  }
});

it("doesn't clear edits while the doc is off screen or its window is hidden", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const doc = mount(
    withDoc(base, {
      intent: GOAL_AND_PLAN,
      revision: 3,
      proposals: [edit(base, "goal", "Goal", 3)],
    }),
  );
  try {
    await wait(10_000);
    expect(cleared()).toEqual([]);

    hidden = true;
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    scroll(() => true);
    await wait(10_000);
    expect(cleared()).toEqual([]);

    hidden = false;
    act(() => {
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await wait(1000);
    expect(cleared()).toEqual([["goal"]]);
  } finally {
    doc.close();
  }
});

it("waits for an agent's edit to finish typing itself in before its second on screen starts", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  // Each word takes its shortest pause: 100 words type in over 1.8 seconds.
  vi.spyOn(Math, "random").mockReturnValue(0);
  const words = Array.from({ length: 100 }, (_, i) => `step${String(i)}`).join(" ");
  const doc = mount(
    withDoc(base, {
      intent: "## Goal\n\nOld goal\n\n## Plan\n\nSteps",
      revision: 3,
      proposals: [],
    }),
  );
  try {
    // Goal is in view as the agent's edit lands.
    scroll(blocksAbout("goal"));
    doc.render(
      withDoc(base, {
        intent: `## Goal\n\n${words}\n\n## Plan\n\nSteps`,
        revision: 4,
        proposals: [edit(base, "goal", "Goal", 4)],
      }),
    );
    // Past a second on screen, but still typing in.
    await wait(1500);
    expect(cleared()).toEqual([]);
    // Typing ends at 1.8s; the second on screen starts over then. (`act` renders what changed
    // when it ends, so stop there.)
    await wait(300);
    await wait(900);
    expect(cleared()).toEqual([]);
    await wait(200);
    expect(cleared()).toEqual([["goal"]]);
  } finally {
    doc.close();
  }
});

it("clears the edits on screen as soon as you type", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const doc = mount(
    withDoc(base, {
      intent: GOAL_AND_PLAN,
      revision: 3,
      proposals: [edit(base, "goal", "Goal", 3), edit(base, "plan", "Plan", 3)],
    }),
  );
  try {
    scroll(blocksAbout("goal"));
    doc.type();
    // No time passes: only the send's own promise steps run, well before the one-second wait.
    await wait(0);
    expect(cleared()).toEqual([["goal"]]);
  } finally {
    doc.close();
  }
});

it("doesn't clear an edit that landed while you were typing until the editor shows it", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const doc = mount(
    withDoc(base, {
      intent: "## Goal\n\nOld goal\n\n## Plan\n\nSteps",
      revision: 3,
      proposals: [],
    }),
  );
  try {
    act(() => {
      doc.editor().focus();
    });
    expect(document.activeElement).toBe(doc.editor());

    // The agent's edit lands while you're in the doc: the editor keeps your text for now.
    doc.render(
      withDoc(base, {
        intent: GOAL_AND_PLAN,
        revision: 4,
        proposals: [edit(base, "goal", "Goal", 4)],
      }),
    );
    scroll(blocksAbout("goal"));
    doc.type();
    await wait(6000);
    expect(cleared()).toEqual([]);

    // Once you leave the doc, a newer version shows, and the edit with it.
    act(() => {
      doc.editor().blur();
    });
    doc.render(
      withDoc(base, {
        intent: GOAL_AND_PLAN,
        revision: 5,
        proposals: [edit(base, "goal", "Goal", 4)],
      }),
    );
    await wait(1000);
    scroll(blocksAbout("goal"));
    doc.type();
    await wait(0);
    expect(cleared()).toEqual([["goal"]]);
  } finally {
    doc.close();
  }
});

it("shows a failed clear only while that edit is still waiting", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const failure = "Couldn't mark the edits seen";
  const doc = mount(
    withDoc(base, {
      intent: GOAL_AND_PLAN,
      revision: 3,
      proposals: [edit(base, "goal", "Goal", 3)],
    }),
    new Error(failure),
  );
  try {
    scroll(blocksAbout("goal"));
    doc.type();
    await wait(0);
    expect(doc.host.textContent).toContain(failure);

    // Another window cleared it: the error isn't worth showing any more.
    doc.render(withDoc(base, { intent: GOAL_AND_PLAN, revision: 3, proposals: [] }));
    expect(doc.host.textContent).not.toContain(failure);
  } finally {
    doc.close();
  }
});

it("clears an edit to another linked issue's doc only once that doc is showing", async () => {
  const base = await baseDetail();
  vi.useFakeTimers();
  const doc = mount(
    withDoc(base, {
      intent: GOAL_AND_PLAN,
      revision: 3,
      proposals: [edit(base, "other", null, 3, "acme/widgets#14")],
      links: [issue(base, 12), issue(base, 14)],
    }),
  );
  const chip = (reference: string) => {
    const found = [...doc.host.querySelectorAll<HTMLElement>(".issue-bar-linked")].find((item) =>
      item.textContent.includes(reference),
    );
    if (found === undefined) throw new Error(`No ${reference} issue`);
    return found;
  };
  try {
    scroll(() => true);
    await wait(3000);
    expect(cleared()).toEqual([]);

    act(() => {
      chip("acme/widgets#14").click();
    });
    scroll(() => true);
    await wait(1000);
    expect(cleared()).toEqual([["other"]]);
  } finally {
    doc.close();
  }
});

it("saves the title as it gains or loses all its text, without leaving the field", async () => {
  const base = await baseDetail();
  const doc = mount(withDoc(base, { intent: "", revision: 1, proposals: [] }));
  try {
    const field = doc.host.querySelector<HTMLTextAreaElement>("textarea.doc-title");
    if (field === null) throw new Error("No title field");
    const type = async (value: string) => {
      await act(async () => {
        Reflect.set(HTMLTextAreaElement.prototype, "value", value, field);
        field.dispatchEvent(new Event("input", { bubbles: true }));
        await new Promise((resolve) => setTimeout(resolve, 0));
      });
    };
    const titles = () =>
      dispatch.mock.calls.flatMap(([action]) =>
        action.type === "edit_stream" ? [action.title] : [],
      );
    act(() => {
      field.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    });
    // Cleared while still in the field: the stream is untitled at once. It's
    // sent by name, since a stream without a repository can't have a blank one.
    await type("");
    expect(titles()).toEqual(["Untitled stream"]);
    // The first letter names it at once; the rest waits for leaving the field.
    await type("H");
    expect(titles()).toEqual(["Untitled stream", "H"]);
    await type("Hello");
    expect(titles()).toEqual(["Untitled stream", "H"]);
    await act(async () => {
      field.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(titles()).toEqual(["Untitled stream", "H", "Hello"]);
  } finally {
    doc.close();
  }
});

it("puts the title back on Escape, even once clearing it has saved", async () => {
  const base = await baseDetail();
  const doc = mount(withDoc(base, { intent: "", revision: 1, proposals: [] }));
  try {
    const field = doc.host.querySelector<HTMLTextAreaElement>("textarea.doc-title");
    if (field === null) throw new Error("No title field");
    const original = field.value;
    expect(original).not.toBe("");
    const titles = () =>
      dispatch.mock.calls.flatMap(([action]) =>
        action.type === "edit_stream" ? [action.title] : [],
      );
    act(() => {
      field.focus();
    });
    await act(async () => {
      Reflect.set(HTMLTextAreaElement.prototype, "value", "", field);
      field.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(titles()).toEqual(["Untitled stream"]);
    await act(async () => {
      field.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(titles()).toEqual(["Untitled stream", original]);
    expect(field.value).toBe(original);
  } finally {
    doc.close();
  }
});

it("refuses to move the stream to another computer when a context edit failed to save", async () => {
  Reflect.deleteProperty(view, "IntersectionObserver");
  for (const method of ["showPopover", "hidePopover"]) {
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
  }
  const base = await baseDetail();
  const movable: StreamDetail = {
    ...withDoc(base, { intent: "", revision: 0, proposals: [] }),
    summary: {
      ...base.summary,
      stream: {
        ...base.summary.stream,
        id: "stream-unsaved-move",
        parentId: null,
        intent: "",
      },
    },
    streamWorkflow: { ...base.streamWorkflow, instance: null },
    attachedWorkflow: { ...base.attachedWorkflow, run: null },
    environment: null,
    pullRequest: null,
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    hasStoredFiles: false,
  };
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    {
      deviceId: "dev-studio",
      name: "Mac Studio",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.2:47323" },
      hasCachedStreams: false,
      lastConnectedAt: 0,
    },
  ]);
  vi.spyOn(backend, "listRepositories").mockResolvedValue([]);
  const doc = mount(movable);
  dispatch.mockImplementation((action) => {
    if (action.type === "edit_context") return Promise.reject(new Error("disk full"));
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: { ...movable.summary.stream, id: "should-not-exist" },
      });
    }
    return Promise.resolve({ type: "stream_edited", stream: movable.summary.stream });
  });
  try {
    scroll(() => true);
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    // Paste into the block editor and blur to flush a save that fails.
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "Unsaved important notes");
    await act(async () => {
      const ed = doc.editor();
      ed.focus();
      ed.dispatchEvent(new KeyboardEvent("keydown", { key: "a", metaKey: true }));
      ed.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, clipboardData }));
      ed.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
      ed.blur();
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(dispatch.mock.calls.map(([a]) => a.type)).toContain("edit_context");

    const trigger = doc.host.querySelector<HTMLButtonElement>(
      'button[aria-haspopup="menu"][title="Change computer"]',
    );
    expect(trigger).not.toBeNull();
    await act(async () => {
      trigger?.click();
      await Promise.resolve();
    });
    const options = [...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')];
    expect(options.map((el) => el.textContent)).toEqual(["This Mac", "Mac Studio"]);
    const studioOption = options.find((item) => item.textContent === "Mac Studio");
    expect(studioOption).toBeDefined();
    await act(async () => {
      studioOption?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    // The failed context save was retried and blocked the move without creating a replacement stream.
    expect(dispatch.mock.calls.some(([action]) => action.type === "edit_context")).toBe(true);
    expect(dispatch.mock.calls.some(([action]) => action.type === "create_stream")).toBe(false);
    expect(doc.host.textContent).toContain("disk full");
  } finally {
    doc.close();
  }
});
