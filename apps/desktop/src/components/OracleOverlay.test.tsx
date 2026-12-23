// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Action } from "../bindings/Action";
import type { AgentTools } from "../bindings/AgentTools";
import type { ReadSource } from "../bindings/ReadSource";
import type { Session } from "../bindings/Session";
import type { SessionState } from "../bindings/SessionState";
import type { Settings } from "../bindings/Settings";
import type { StreamDetail } from "../bindings/StreamDetail";
import { mockBackend } from "../api/mock";
import { PREVIEW_FADE } from "../lib/previewBounds";
import { OracleOverlay } from "./OracleOverlay";
import { TextArea } from "./TextArea";

const mutate =
  vi.fn<(action: Action, options?: { onSuccess?: (outcome: unknown) => void }) => void>();
let mockDetail: StreamDetail | null = null;
let mockSettings: Settings;
let mockTools: { tools: AgentTools | undefined; error: Error | null };

const sessionViewMounts: string[] = [];

vi.mock("../api", () => ({
  apiErrorOf: (error: unknown) => ({
    kind: "invalid",
    message: error instanceof Error ? error.message : String(error),
    detail: null,
  }),
}));

vi.mock("../api/queries", () => ({
  useSettings: () => ({ data: mockSettings, isLoading: false, isError: false, error: null }),
  useOracleStream: () => ({ data: mockDetail, isLoading: false, isError: false, error: null }),
  useDispatch: () => ({ mutate, isPending: false, isError: false, error: null }),
}));

vi.mock("../lib/useSetupTools", () => ({ useSetupTools: () => mockTools }));

vi.mock("./SessionView", () => ({
  isActive: (state: SessionState) =>
    state === "starting" ||
    state === "working" ||
    state === "waiting_for_approval" ||
    state === "waiting_for_input",
  SessionView: ({ sessionId }: { sessionId: string }) => {
    const [initialId] = useState(() => {
      sessionViewMounts.push(sessionId);
      return sessionId;
    });
    return <div data-testid="session-view" data-session={sessionId} data-mounted-for={initialId} />;
  },
}));

vi.mock("./SessionComposer", () => ({
  SessionComposer: ({
    text,
    onTextChange,
    files,
    setFiles,
    onSubmit,
  }: {
    text: string;
    onTextChange: (next: string) => void;
    files: string[];
    setFiles: (next: string[] | ((current: string[]) => string[])) => void;
    onSubmit: () => void;
  }) => (
    <div data-testid="new-chat-composer">
      <TextArea label="Ask Dingus" value={text} onChange={onTextChange} />
      <div data-testid="attached-files">{files.join(",")}</div>
      <button
        type="button"
        data-testid="attach-file"
        onClick={() => {
          setFiles((current) => [...current, "/tmp/spec.md"]);
        }}
      >
        Attach
      </button>
      <button type="button" data-testid="send-chat" onClick={onSubmit}>
        Send
      </button>
    </div>
  ),
}));

function makeSession(id: string, title: string, state: SessionState = "idle"): Session {
  return {
    id,
    streamId: "oracle-stream",
    environmentId: "oracle-env",
    provider: "codex",
    executionPolicy: { kind: "ordinary" },
    providerThreadId: `thread-${id}`,
    title,
    brief: "",
    state,
    stateDetail: null,
    currentTurnId: null,
    model: null,
    reasoningEffort: null,
    approvalLevel: null,
    reviewedTurnId: null,
    endedAt: null,
    task: null,
    createdAt: 0,
    updatedAt: 0,
  };
}

function makeDetail(
  base: StreamDetail,
  sessions: Session[],
  intent: string,
  revision: number,
  unreadSources: ReadSource[] = [],
): StreamDetail {
  return {
    ...base,
    summary: {
      ...base.summary,
      unreadSources,
      status: {
        ...base.summary.status,
        unreadSources,
      },
      stream: {
        ...base.summary.stream,
        intent,
      },
    },
    sessions: sessions.map((session) => ({
      session,
      lastMessage: null,
      changedFiles: [],
      commandsRun: 0,
      turns: 1,
      pendingApprovals: 0,
      reviewed: false,
      planning: false,
    })),
    context: {
      ...base.context,
      revision,
    },
  };
}

describe("OracleOverlay", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;
  let baseDetail: StreamDetail;

  beforeEach(async () => {
    localStorage.clear();
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    // Close instantly by default; the poof test turns motion back on.
    setReducedMotion(true);
    for (const method of ["showPopover", "hidePopover"]) {
      Object.defineProperty(HTMLElement.prototype, method, {
        configurable: true,
        value: () => undefined,
      });
    }
    mutate.mockReset();
    sessionViewMounts.length = 0;
    await mockBackend.dispatch({ type: "ensure_oracle_stream" });
    const oracle = await mockBackend.oracleStream();
    if (oracle === null) throw new Error("Expected mock oracle stream");
    baseDetail = oracle;
    mockSettings = {
      ...(await mockBackend.settings()),
      oracle: {
        provider: "codex",
        model: null,
        effort: null,
        approvalLevel: null,
        voice: null,
      },
    };
    mockTools = {
      tools: { codex: "/bin/codex", claude: "/bin/claude", pi: null, agy: null },
      error: null,
    };
    mockDetail = makeDetail(
      baseDetail,
      [makeSession("sess-a", "Conversation A"), makeSession("sess-b", "Conversation B")],
      "Initial memory",
      1,
    );
    host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
  });

  afterEach(() => {
    act(() => {
      root.unmount();
    });
    host.remove();
    // Poof clouds clear on a timer; don't let them leak into the next test.
    for (const layer of document.querySelectorAll(".poof-smoke")) layer.remove();
  });

  function setReducedMotion(reduce: boolean) {
    vi.stubGlobal("matchMedia", (query: string) => ({
      matches: reduce && query.includes("prefers-reduced-motion"),
      media: query,
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
  }

  const flyoutEl = () => host.querySelector<HTMLElement>('aside[aria-label="Dingus the Oracle"]');

  /** Play every running animation on the flyout to its end and let the close settle. */
  async function finishPoof() {
    const flyout = flyoutEl();
    expect(flyout).not.toBeNull();
    await act(async () => {
      for (const animation of flyout?.getAnimations() ?? []) animation.finish();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }

  it("poofs the flyout away, then unmounts it and hands focus back to the FAB", async () => {
    setReducedMotion(false);
    renderOverlay();
    const fab = host.querySelector<HTMLButtonElement>('button[aria-label^="Open Dingus"]');
    fab?.focus();
    click(fab);
    expect(flyoutEl()?.contains(document.activeElement)).toBe(true);

    click(host.querySelector('button[aria-label="Close Oracle"]'));
    // Still on screen while the puff plays, but already closed: inert, and focus is back on the FAB.
    const closing = flyoutEl();
    expect(closing).not.toBeNull();
    expect(fab?.getAttribute("aria-expanded")).toBe("false");
    expect(closing?.inert).toBe(true);
    expect(document.activeElement).toBe(fab);

    await finishPoof();
    expect(flyoutEl()).toBeNull();
    expect(document.activeElement).toBe(fab);
  });

  it("keeps the flyout when reopened mid-poof, and only the last close unmounts it", async () => {
    setReducedMotion(false);
    renderOverlay();
    const fab = host.querySelector<HTMLButtonElement>('button[aria-label^="Open Dingus"]');
    fab?.focus();
    click(fab);
    const flyout = flyoutEl();

    click(host.querySelector('button[aria-label="Close Oracle"]'));
    // Reopening mid-poof keeps the same window, usable again.
    click(fab);
    expect(fab?.getAttribute("aria-expanded")).toBe("true");
    expect(flyoutEl()).toBe(flyout);
    expect(flyout?.style.pointerEvents).toBe("");
    expect(flyout?.inert).toBe(false);
    expect(flyout?.contains(document.activeElement)).toBe(true);

    // The cancelled first poof settles without unmounting the reopened window.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(flyoutEl()).toBe(flyout);

    // Closing again: only this poof takes it away.
    click(host.querySelector('button[aria-label="Close Oracle"]'));
    expect(flyoutEl()).toBe(flyout);
    await finishPoof();
    expect(flyoutEl()).toBeNull();
    expect(document.activeElement).toBe(fab);
  });

  it("marks the FAB and the open flyout for the Design view to fade under", () => {
    renderOverlay();
    const fab = host.querySelector<HTMLButtonElement>("button.oracle-fab");
    expect(fab?.matches(`[${PREVIEW_FADE}]`)).toBe(true);
    click(fab);
    expect(flyoutEl()?.matches(`[${PREVIEW_FADE}]`)).toBe(true);
  });

  function renderOverlay() {
    act(() => {
      root.render(<OracleOverlay onOpenSettings={() => undefined} />);
    });
  }

  function click(element: Element | null) {
    expect(element).not.toBeNull();
    act(() => {
      element?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
  }

  function setInputValue(element: HTMLTextAreaElement, value: string) {
    act(() => {
      Reflect.set(HTMLTextAreaElement.prototype, "value", value, element);
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }

  it("remounts SessionView with a fresh instance when switching conversations", () => {
    renderOverlay();
    click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));

    const firstView = host.querySelector('[data-testid="session-view"]');
    expect(firstView?.getAttribute("data-session")).toBe("sess-a");
    expect(firstView?.getAttribute("data-mounted-for")).toBe("sess-a");

    // Open Select menu and pick Conversation B.
    const trigger = host.querySelector('button[aria-label="Oracle conversation"]');
    click(trigger);
    const optionB = Array.from(document.querySelectorAll('[role="option"]')).find(
      (node) => node.textContent === "Conversation B",
    );
    click(optionB ?? null);

    const secondView = host.querySelector('[data-testid="session-view"]');
    expect(secondView?.getAttribute("data-session")).toBe("sess-b");
    expect(secondView?.getAttribute("data-mounted-for")).toBe("sess-b");
    expect(sessionViewMounts).toEqual(["sess-a", "sess-b"]);
  });

  it("preserves new-chat and memory drafts across tab switches and flyout close/reopen", () => {
    mockDetail = makeDetail(baseDetail, [], "Saved memory", 1);
    renderOverlay();
    click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));

    // Type a new-chat prompt and attach a file.
    const chatInput = host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]');
    expect(chatInput).not.toBeNull();
    if (chatInput) {
      setInputValue(chatInput, "Draft prompt for Dingus");
    }
    click(host.querySelector('[data-testid="attach-file"]'));
    expect(host.querySelector('[data-testid="attached-files"]')?.textContent).toBe("/tmp/spec.md");

    // Switch to Memory and edit it without saving.
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    const memoryInput = host.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Oracle memory"]',
    );
    expect(memoryInput).not.toBeNull();
    if (memoryInput) {
      setInputValue(memoryInput, "Unsaved memory notes");
    }

    // Switch back to Chat -> new-chat prompt and attachments survive.
    click(host.querySelector('button[aria-label="Oracle chat"]'));
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]')?.value,
    ).toBe("Draft prompt for Dingus");
    expect(host.querySelector('[data-testid="attached-files"]')?.textContent).toBe("/tmp/spec.md");

    // Close and reopen the flyout -> both drafts still survive.
    click(host.querySelector('button[aria-label="Close Oracle"]'));
    click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]')?.value,
    ).toBe("Draft prompt for Dingus");
    expect(host.querySelector('[data-testid="attached-files"]')?.textContent).toBe("/tmp/spec.md");

    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Oracle memory"]')?.value,
    ).toBe("Unsaved memory notes");

    // Explicit Reset clears the memory draft back to saved text.
    const resetButton = Array.from(host.querySelectorAll("button")).find(
      (btn) => btn.textContent === "Reset",
    );
    click(resetButton ?? null);
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Oracle memory"]')?.value,
    ).toBe("Saved memory");

    // Successful send clears the new-chat draft.
    click(host.querySelector('button[aria-label="Oracle chat"]'));
    mutate.mockImplementation((_action, options) => {
      options?.onSuccess?.({ type: "session_started", session: makeSession("sess-new", "New") });
    });
    click(host.querySelector('[data-testid="send-chat"]'));
    expect(mutate).toHaveBeenCalledTimes(1);
  });

  describe("with no Oracle settings and no default agent", () => {
    const composer = () => host.querySelector('[data-testid="new-chat-composer"]');

    beforeEach(() => {
      mockSettings = { ...mockSettings, defaultAgent: null, oracle: null };
      mockDetail = makeDetail(baseDetail, [], "Saved memory", 1);
    });

    function sendFirstMessage() {
      const input = host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]');
      if (input === null) throw new Error("Expected the new-chat composer");
      setInputValue(input, "Hello");
      click(host.querySelector('[data-testid="send-chat"]'));
    }

    const startedWith = (provider: string) => {
      expect(mutate).toHaveBeenCalledWith(
        expect.objectContaining({ type: "start_session", provider }),
        expect.anything(),
      );
    };

    it("starts with an installed agent when Codex isn't installed", () => {
      mockTools = {
        tools: { codex: null, claude: "/bin/claude", pi: null, agy: null },
        error: null,
      };
      renderOverlay();
      click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));
      sendFirstMessage();
      startedWith("claude_code");
    });

    it("waits to know what is installed before offering a new chat", () => {
      mockTools = { tools: undefined, error: null };
      renderOverlay();
      click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));
      expect(composer()).toBeNull();

      mockTools = { tools: { codex: null, claude: null, pi: "/bin/pi", agy: null }, error: null };
      renderOverlay();
      sendFirstMessage();
      startedWith("pi");
    });

    it("still offers a new chat when the check for agents fails", () => {
      mockTools = { tools: undefined, error: new Error("No tools") };
      renderOverlay();
      click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));
      expect(composer()).not.toBeNull();
    });
  });

  it("keeps dirty memory draft and original baseRevision when a newer revision arrives", () => {
    mockDetail = makeDetail(baseDetail, [], "Saved v1", 1);
    renderOverlay();
    click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));
    click(host.querySelector('button[aria-label="Oracle memory"]'));

    const memoryInput = host.querySelector<HTMLTextAreaElement>(
      'textarea[aria-label="Oracle memory"]',
    );
    expect(memoryInput).not.toBeNull();
    if (memoryInput) {
      setInputValue(memoryInput, "My unsaved edit");
    }

    // Simulate Dingus updating memory remotely while the user has a dirty draft.
    mockDetail = makeDetail(baseDetail, [], "Remote update from Dingus", 2);
    renderOverlay();

    // User's unsaved text must NOT be clobbered.
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Oracle memory"]')?.value,
    ).toBe("My unsaved edit");
    expect(host.textContent).toContain("Memory changed while you were editing");

    // Submitting Save preserves the original baseRevision (1), never silently overwriting v2.
    const form = host.querySelector("form");
    expect(form).not.toBeNull();
    act(() => {
      form?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
    });
    expect(mutate).toHaveBeenCalledWith(
      expect.objectContaining({
        type: "edit_context",
        baseRevision: 1,
        markdown: "My unsaved edit",
      }),
      expect.anything(),
    );

    // Clicking "Load latest" discards the local draft and loads v2.
    const loadLatest = Array.from(host.querySelectorAll("button")).find(
      (btn) => btn.textContent === "Load latest",
    );
    click(loadLatest ?? null);
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Oracle memory"]')?.value,
    ).toBe("Remote update from Dingus");
  });

  it("moves focus into the flyout on open and restores focus on close", () => {
    const outsideButton = document.createElement("button");
    outsideButton.textContent = "Main action";
    document.body.appendChild(outsideButton);
    try {
      renderOverlay();
      outsideButton.focus();
      expect(document.activeElement).toBe(outsideButton);

      // Open via ⌘⇧D with an existing conversation -> focus moves into the flyout.
      act(() => {
        window.dispatchEvent(
          new KeyboardEvent("keydown", { key: "D", metaKey: true, shiftKey: true, bubbles: true }),
        );
      });
      const flyout = host.querySelector('aside[aria-label="Dingus the Oracle"]');
      expect(flyout).not.toBeNull();
      expect(flyout?.contains(document.activeElement)).toBe(true);

      // Closing via Close button restores focus to the previously focused control.
      click(host.querySelector('button[aria-label="Close Oracle"]'));
      expect(document.activeElement).toBe(outsideButton);

      // Opening from the FAB and closing via Escape restores focus to the FAB.
      const fab = host.querySelector<HTMLButtonElement>(
        'button[aria-label="Open Dingus the Oracle"]',
      );
      expect(fab).not.toBeNull();
      fab?.focus();
      click(fab);
      const reopenedFlyout = host.querySelector('aside[aria-label="Dingus the Oracle"]');
      expect(reopenedFlyout?.contains(document.activeElement)).toBe(true);

      act(() => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      });
      expect(document.activeElement).toBe(fab);
    } finally {
      outsideButton.remove();
    }
  });

  it("indicates working, waiting, and unread completed turns on the Oracle FAB", () => {
    // Idle: no active session and no unread turns.
    mockDetail = makeDetail(baseDetail, [makeSession("sess-a", "Chat", "idle")], "Memory", 1, []);
    renderOverlay();
    const fab = () => host.querySelector<HTMLButtonElement>("button.oracle-fab");
    expect(fab()?.getAttribute("data-status")).toBe("idle");
    expect(fab()?.classList.contains("oracle-fab-working")).toBe(false);
    expect(fab()?.classList.contains("oracle-fab-needs-you")).toBe(false);
    expect(fab()?.querySelector(".oracle-fab-aura")).toBeNull();

    // Working: animated working aura and descriptive label.
    mockDetail = makeDetail(
      baseDetail,
      [makeSession("sess-a", "Chat", "working")],
      "Memory",
      1,
      [],
    );
    renderOverlay();
    expect(fab()?.getAttribute("data-status")).toBe("working");
    expect(fab()?.classList.contains("oracle-fab-working")).toBe(true);
    expect(fab()?.classList.contains("oracle-fab-needs-you")).toBe(false);
    expect(fab()?.querySelector(".oracle-fab-aura")).not.toBeNull();
    expect(fab()?.title).toContain("working");

    // Done with a turn (idle + unread output): orange needs-you aura.
    const unreadTurn: ReadSource[] = [
      { type: "session_output", sessionId: "sess-a", turnId: "turn-1" },
    ];
    mockDetail = makeDetail(
      baseDetail,
      [makeSession("sess-a", "Chat", "idle")],
      "Memory",
      1,
      unreadTurn,
    );
    renderOverlay();
    expect(fab()?.getAttribute("data-status")).toBe("unread");
    expect(fab()?.classList.contains("oracle-fab-needs-you")).toBe(true);
    expect(fab()?.classList.contains("oracle-fab-working")).toBe(false);
    expect(fab()?.querySelector(".oracle-fab-aura")).not.toBeNull();
    expect(fab()?.title).toContain("reply");

    // Waiting for approval/input takes precedence over another working session.
    mockDetail = makeDetail(
      baseDetail,
      [
        makeSession("sess-a", "Chat A", "working"),
        makeSession("sess-b", "Chat B", "waiting_for_approval"),
      ],
      "Memory",
      1,
      [],
    );
    renderOverlay();
    expect(fab()?.getAttribute("data-status")).toBe("waiting");
    expect(fab()?.classList.contains("oracle-fab-needs-you")).toBe(true);
    expect(fab()?.title).toContain("waiting for you");

    // Actively working takes precedence over an older unread turn.
    mockDetail = makeDetail(
      baseDetail,
      [makeSession("sess-a", "Chat A", "working"), makeSession("sess-b", "Chat B", "idle")],
      "Memory",
      1,
      [{ type: "session_output", sessionId: "sess-b", turnId: "turn-old" }],
    );
    renderOverlay();
    expect(fab()?.getAttribute("data-status")).toBe("working");
    expect(fab()?.classList.contains("oracle-fab-working")).toBe(true);

    // Clearing unread returns to idle.
    mockDetail = makeDetail(baseDetail, [makeSession("sess-a", "Chat A", "idle")], "Memory", 1, []);
    renderOverlay();
    expect(fab()?.getAttribute("data-status")).toBe("idle");
    expect(fab()?.querySelector(".oracle-fab-aura")).toBeNull();
  });

  describe("dragging the window by its header", () => {
    const FAB_POS_KEY = "mergetray.oracleFabPos";
    const FLYOUT_SIZE_KEY = "mergetray.oracleFlyoutSize";
    const savedSize = JSON.stringify({ width: 400, height: 400 });

    beforeEach(() => {
      vi.stubGlobal("innerWidth", 1320);
      vi.stubGlobal("innerHeight", 860);
      localStorage.setItem(FLYOUT_SIZE_KEY, savedSize);
    });

    const fabEl = () => host.querySelector<HTMLElement>("button.oracle-fab");
    const headerEl = () => host.querySelector<HTMLElement>(".oracle-flyout-header");
    const place = (element: HTMLElement | null) => ({
      left: Number.parseFloat(element?.style.left ?? ""),
      top: Number.parseFloat(element?.style.top ?? ""),
    });

    function pointer(
      element: Element | null,
      type: string,
      x: number,
      y: number,
      init: PointerEventInit = {},
    ) {
      expect(element).not.toBeNull();
      act(() => {
        element?.dispatchEvent(
          new PointerEvent(type, {
            bubbles: true,
            cancelable: true,
            pointerId: 1,
            clientX: x,
            clientY: y,
            ...init,
          }),
        );
      });
    }

    function openOverlay() {
      renderOverlay();
      click(fabEl());
    }

    it("moves the window and Dingus, saves the position, and leaves the saved size alone", () => {
      openOverlay();
      const flyout = place(flyoutEl());
      const fab = place(fabEl());

      pointer(headerEl(), "pointerdown", 100, 400);
      pointer(headerEl(), "pointermove", 150, 340);
      expect(place(flyoutEl())).toEqual({ left: flyout.left + 50, top: flyout.top - 60 });
      expect(place(fabEl())).toEqual({ left: fab.left + 50, top: fab.top - 60 });
      expect(headerEl()?.classList.contains("oracle-flyout-header-dragging")).toBe(true);
      expect(localStorage.getItem(FAB_POS_KEY)).toBeNull();

      pointer(headerEl(), "pointerup", 150, 340);
      expect(headerEl()?.classList.contains("oracle-flyout-header-dragging")).toBe(false);
      expect(JSON.parse(localStorage.getItem(FAB_POS_KEY) ?? "null")).toEqual({
        x: fab.left + 50,
        y: fab.top - 60,
      });
      expect(localStorage.getItem(FLYOUT_SIZE_KEY)).toBe(savedSize);

      // Released: the pointer no longer moves it.
      pointer(headerEl(), "pointermove", 300, 300);
      expect(place(flyoutEl())).toEqual({ left: flyout.left + 50, top: flyout.top - 60 });
    });

    it("keeps the on-screen size of a window that was shrunk to fit", () => {
      const tall = JSON.stringify({ width: 460, height: 1200 });
      localStorage.setItem(FLYOUT_SIZE_KEY, tall);
      localStorage.setItem(FAB_POS_KEY, JSON.stringify({ x: 16, y: 600 }));
      openOverlay();
      const height = flyoutEl()?.style.height;
      pointer(headerEl(), "pointerdown", 100, 100);
      pointer(headerEl(), "pointermove", 100, 150);
      pointer(headerEl(), "pointerup", 100, 150);
      expect(flyoutEl()?.style.height).toBe(height);
      expect(localStorage.getItem(FLYOUT_SIZE_KEY)).toBe(tall);
    });

    it("ignores small movements, other buttons, and presses on header buttons", () => {
      openOverlay();
      const flyout = place(flyoutEl());

      pointer(headerEl(), "pointerdown", 100, 400);
      pointer(headerEl(), "pointermove", 103, 402);
      pointer(headerEl(), "pointerup", 103, 402);
      expect(place(flyoutEl())).toEqual(flyout);

      pointer(headerEl(), "pointerdown", 100, 400, { button: 2 });
      pointer(headerEl(), "pointermove", 200, 300);
      expect(place(flyoutEl())).toEqual(flyout);

      const memory = host.querySelector('button[aria-label="Oracle memory"] svg');
      pointer(memory, "pointerdown", 100, 400);
      pointer(memory, "pointermove", 200, 300);
      pointer(memory, "pointerup", 200, 300);
      expect(place(flyoutEl())).toEqual(flyout);
      expect(localStorage.getItem(FAB_POS_KEY)).toBeNull();
      click(host.querySelector('button[aria-label="Oracle memory"]'));
      expect(host.querySelector('textarea[aria-label="Oracle memory"]')).not.toBeNull();
    });

    it("keeps focus where it is when the header is pressed, but not its buttons", () => {
      openOverlay();
      const press = (element: Element | null) => {
        const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
        act(() => {
          element?.dispatchEvent(event);
        });
        return event.defaultPrevented;
      };
      expect(press(host.querySelector(".oracle-flyout-header h2"))).toBe(true);
      expect(press(host.querySelector('button[aria-label="Oracle memory"]'))).toBe(false);
    });

    it.each(["pointercancel", "lostpointercapture"])("ends the drag on %s", (type) => {
      openOverlay();
      pointer(headerEl(), "pointerdown", 100, 400);
      pointer(headerEl(), "pointermove", 150, 340);
      const moved = place(flyoutEl());
      pointer(headerEl(), type, 150, 340);
      pointer(headerEl(), "pointermove", 300, 300);
      expect(place(flyoutEl())).toEqual(moved);
      expect(localStorage.getItem(FAB_POS_KEY)).not.toBeNull();
    });

    it.each([true, false])(
      "leaves nothing stuck when closed mid-drag (motion: %s)",
      async (motion) => {
        setReducedMotion(!motion);
        openOverlay();
        pointer(headerEl(), "pointerdown", 100, 400);
        pointer(headerEl(), "pointermove", 150, 340);
        const fab = place(fabEl());
        act(() => {
          window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
        });
        expect(JSON.parse(localStorage.getItem(FAB_POS_KEY) ?? "null")).toEqual({
          x: fab.left,
          y: fab.top,
        });
        if (motion) {
          // The window is still poofing away, but no longer follows the pointer.
          pointer(headerEl(), "pointermove", 300, 300);
          expect(place(fabEl())).toEqual(fab);
          await finishPoof();
        }
        expect(flyoutEl()).toBeNull();

        // Dingus still opens the window, which isn't mid-drag, and still drags.
        click(fabEl());
        expect(headerEl()?.classList.contains("oracle-flyout-header-dragging")).toBe(false);
        pointer(fabEl(), "pointerdown", 100, 700);
        pointer(fabEl(), "pointermove", 140, 690);
        pointer(fabEl(), "pointerup", 140, 690);
        expect(place(fabEl())).toEqual({ left: fab.left + 40, top: fab.top - 10 });
      },
    );
  });

  describe("shortcuts", () => {
    const fabEl = () => host.querySelector<HTMLButtonElement>("button.oracle-fab");

    function press(init: KeyboardEventInit, target: EventTarget = document.body) {
      const event = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...init });
      act(() => {
        target.dispatchEvent(event);
      });
      return event;
    }
    const pressD = () => press({ key: "d", metaKey: true });
    const pressShiftD = () => press({ key: "D", metaKey: true, shiftKey: true });

    /** Whether Dingus and his chat are out. */
    const out = () => ({
      dingus: fabEl() !== null && !fabEl()?.inert,
      chat: flyoutEl() !== null && !flyoutEl()?.inert,
    });

    /** Play every running poof to its end and let it settle. */
    async function finishPoofs() {
      await act(async () => {
        for (const element of [fabEl(), flyoutEl()]) {
          for (const animation of element?.getAnimations() ?? []) animation.finish();
        }
        await new Promise((resolve) => setTimeout(resolve, 0));
      });
    }

    function withButton(run: (button: HTMLButtonElement) => void) {
      const button = document.body.appendChild(document.createElement("button"));
      try {
        run(button);
      } finally {
        button.remove();
      }
    }

    it("⌘D hides Dingus with his chat, and brings him back with it open and focused", () => {
      renderOverlay();
      pressShiftD();
      expect(out()).toEqual({ dingus: true, chat: true });
      pressD();
      expect(fabEl()).toBeNull();
      expect(flyoutEl()).toBeNull();
      pressD();
      expect(out()).toEqual({ dingus: true, chat: true });
      expect(flyoutEl()?.contains(document.activeElement)).toBe(true);
    });

    it("⌘D hides Dingus when his chat is closed", () => {
      renderOverlay();
      expect(out()).toEqual({ dingus: true, chat: false });
      pressD();
      expect(fabEl()).toBeNull();
    });

    it("⌘⇧D toggles only the chat, and does nothing while Dingus is hidden", () => {
      renderOverlay();
      pressShiftD();
      expect(out()).toEqual({ dingus: true, chat: true });
      pressShiftD();
      expect(out()).toEqual({ dingus: true, chat: false });
      pressD();
      pressShiftD();
      expect(fabEl()).toBeNull();
      expect(flyoutEl()).toBeNull();
    });

    it("stays hidden after a restart", () => {
      renderOverlay();
      pressD();
      act(() => {
        root.unmount();
      });
      root = createRoot(host);
      renderOverlay();
      expect(fabEl()).toBeNull();
      pressD();
      act(() => {
        root.unmount();
      });
      root = createRoot(host);
      renderOverlay();
      expect(out()).toEqual({ dingus: true, chat: false });
    });

    it("is there with no alpha features on or settings of his own", () => {
      mockSettings = { ...mockSettings, alphaFeatures: [], oracle: null };
      renderOverlay();
      expect(out()).toEqual({ dingus: true, chat: false });
      pressD();
      expect(fabEl()).toBeNull();
      pressD();
      expect(out()).toEqual({ dingus: true, chat: true });
    });

    it("poofs Dingus and his chat away together", async () => {
      setReducedMotion(false);
      renderOverlay();
      pressShiftD();
      pressD();
      expect(fabEl()).not.toBeNull();
      expect(out()).toEqual({ dingus: false, chat: false });
      // On his way out, ⌘⇧D can't call the chat back.
      pressShiftD();
      expect(out()).toEqual({ dingus: false, chat: false });
      await finishPoofs();
      expect(fabEl()).toBeNull();
      expect(flyoutEl()).toBeNull();
    });

    it("⌘D mid-poof brings both back, and only the last hide removes them", async () => {
      setReducedMotion(false);
      renderOverlay();
      pressShiftD();
      const [fab, flyout] = [fabEl(), flyoutEl()];
      pressD();
      pressD();
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 0));
      });
      expect(fabEl()).toBe(fab);
      expect(flyoutEl()).toBe(flyout);
      expect(out()).toEqual({ dingus: true, chat: true });
      expect(flyout?.contains(document.activeElement)).toBe(true);
      pressD();
      await finishPoofs();
      expect(fabEl()).toBeNull();
      expect(flyoutEl()).toBeNull();
    });

    it("returns focus to where it was before the chat opened", () => {
      withButton((button) => {
        renderOverlay();
        button.focus();
        pressShiftD();
        expect(document.activeElement).not.toBe(button);
        pressD();
        expect(document.activeElement).toBe(button);
      });
    });

    it("returns focus past Dingus's button when the chat was opened from it", () => {
      for (const reduce of [true, false]) {
        setReducedMotion(reduce);
        withButton((button) => {
          renderOverlay();
          if (fabEl() === null) pressD();
          if (flyoutEl() !== null) pressShiftD();
          button.focus();
          act(() => {
            fabEl()?.focus();
          });
          click(fabEl());
          expect(flyoutEl()?.contains(document.activeElement)).toBe(true);
          pressD();
          expect(document.activeElement).toBe(button);
        });
      }
    });

    it("leaves focus alone when it had already moved out of the chat", () => {
      withButton((before) => {
        withButton((elsewhere) => {
          renderOverlay();
          before.focus();
          pressShiftD();
          elsewhere.focus();
          pressD();
          expect(document.activeElement).toBe(elsewhere);
        });
      });
    });

    it("ignores held keys, other modifiers, and keys something else handled", () => {
      renderOverlay();
      press({ key: "d", metaKey: true, repeat: true });
      press({ key: "D", metaKey: true, shiftKey: true, repeat: true });
      press({ key: "d", ctrlKey: true });
      press({ key: "D", ctrlKey: true, shiftKey: true });
      press({ key: "d", metaKey: true, altKey: true });
      press({ key: "O", metaKey: true, shiftKey: true });
      expect(out()).toEqual({ dingus: true, chat: false });

      withButton((button) => {
        button.addEventListener("keydown", (event) => {
          event.preventDefault();
        });
        press({ key: "d", metaKey: true }, button);
        press({ key: "D", metaKey: true, shiftKey: true }, button);
      });
      expect(out()).toEqual({ dingus: true, chat: false });
    });

    it("leaves ⌘D to editable rich text, but still toggles the chat from there", () => {
      const editable = document.body.appendChild(document.createElement("div"));
      editable.contentEditable = "true";
      try {
        renderOverlay();
        press({ key: "d", metaKey: true }, editable);
        expect(out()).toEqual({ dingus: true, chat: false });
        press({ key: "D", metaKey: true, shiftKey: true }, editable);
        expect(out()).toEqual({ dingus: true, chat: true });
      } finally {
        editable.remove();
      }
    });
  });
});
