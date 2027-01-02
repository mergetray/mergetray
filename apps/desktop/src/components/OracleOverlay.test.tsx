// @vitest-environment happy-dom
import { act, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Action } from "../bindings/Action";
import type { AgentTools } from "../bindings/AgentTools";
import type { ContextProposal } from "../bindings/ContextProposal";
import type { ContextVersion } from "../bindings/ContextVersion";
import type { OracleChatHit } from "../bindings/OracleChatHit";
import type { OracleChatPage } from "../bindings/OracleChatPage";
import type { ReadSource } from "../bindings/ReadSource";
import type { Session } from "../bindings/Session";
import type { SessionState } from "../bindings/SessionState";
import type { Settings } from "../bindings/Settings";
import type { StreamDetail } from "../bindings/StreamDetail";
import { mockBackend } from "../api/mock";
import { askDingus } from "../lib/askDingus";
import { PREVIEW_FADE } from "../lib/previewBounds";
import { useComposerVoice } from "./composerVoice";
import { OracleOverlay } from "./OracleOverlay";
import { TextArea } from "./TextArea";
import { readSessionDraft, updateSessionDraft } from "./useSessionDraft";

const mutate =
  vi.fn<(action: Action, options?: { onSuccess?: (outcome: unknown) => void }) => void>();
const mutateAsync = vi.fn<(action: Action) => Promise<unknown>>();
/** The app-wide notice for a failed action. */
const globalNotice = vi.fn<(error: unknown) => void>();
const loadSession = vi.fn(() => Promise.resolve());
let mockDetail: StreamDetail | null = null;
let mockSettings: Settings;
let mockTools: { tools: AgentTools | undefined; error: Error | null };
let mockOracleChats: ((query: string) => OracleChatPage[]) | null = null;
let mockContextHistory: ContextVersion[] = [];
const fetchMoreChats = vi.fn(() => Promise.resolve());
const oracleChatsQueries: string[] = [];

const sessionViewMounts: string[] = [];

vi.mock("../api", () => ({
  apiErrorOf: (error: unknown) => ({
    kind: "invalid",
    message: error instanceof Error ? error.message : String(error),
    detail: null,
  }),
}));

vi.mock("../api/queries", () => ({
  useInterfaceZoom: () => 1,
  useSettings: () => ({ data: mockSettings, isLoading: false, isError: false, error: null }),
  useOracleStream: () => ({ data: mockDetail, isLoading: false, isError: false, error: null }),
  useOracleChats: (query: string, enabled = true) => {
    if (enabled) oracleChatsQueries.push(query);
    const pages: OracleChatPage[] =
      mockOracleChats !== null
        ? mockOracleChats(query)
        : [
            {
              items: (mockDetail?.sessions ?? []).map(({ session }): OracleChatHit => ({
                session,
                snippet: null,
                matchedAt: null,
              })),
              total: mockDetail?.sessions.length ?? 0,
              hasMore: false,
            },
          ];
    const last = pages[pages.length - 1];
    return {
      data: { pages },
      isLoading: false,
      isPending: false,
      isError: false,
      error: null,
      hasNextPage: last?.hasMore ?? false,
      isFetchingNextPage: false,
      fetchNextPage: fetchMoreChats,
    };
  },
  useContextHistory: () => ({
    data: mockContextHistory,
    isPending: false,
    isError: false,
    error: null,
  }),
  useDispatch: (_onError?: unknown, dispatch?: { errorNotice?: "inline" | "global" }) => {
    const [failure, setFailure] = useState<unknown>(null);
    const mounted = useRef(true);
    useEffect(() => {
      mounted.current = true;
      return () => {
        mounted.current = false;
      };
    }, []);
    return {
      mutate,
      mutateAsync: (action: Action) =>
        mutateAsync(action).catch((error: unknown) => {
          // The shared notice outlives the component; its own error doesn't.
          if (dispatch?.errorNotice === "global") globalNotice(error);
          if (mounted.current) setFailure(error);
          throw error;
        }),
      isPending: false,
      isError: failure !== null,
      error: failure,
    };
  },
  useLoadSession: () => loadSession,
  useCheckVoiceKey: () => () => Promise.resolve(false),
  useActiveDingusSkin: () => null,
  useAssistantName: () => "Dingus",
}));

const dingus = vi.hoisted(() => ({
  whirl: vi.fn(),
  bounce: vi.fn(),
  setMood: vi.fn(),
  dispose: vi.fn(),
}));
vi.mock("../lib/dingus/host", () => ({ mountDingus: vi.fn(() => Promise.resolve(dingus)) }));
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
    return (
      <div data-testid="session-view" data-session={sessionId} data-mounted-for={initialId}>
        <div className="session-scroll">
          <pre data-testid="nested-scroller" />
        </div>
        {createPortal(<p data-testid="session-dialog" />, document.body)}
      </div>
    );
  },
}));

vi.mock("./SessionComposer", () => ({
  SessionComposer: ({
    text,
    onTextChange,
    files,
    setFiles,
    onSubmit,
    autoFocus,
  }: {
    text: string;
    onTextChange: (next: string) => void;
    files: string[];
    setFiles: (next: string[] | ((current: string[]) => string[])) => void;
    onSubmit: () => void;
    autoFocus?: boolean;
  }) => (
    <div data-testid="new-chat-composer">
      <TextArea
        label="Ask Dingus"
        value={text}
        onChange={onTextChange}
        autoFocus={autoFocus === true}
      />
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
      <button
        type="button"
        data-testid="clear-files"
        onClick={() => {
          setFiles([]);
        }}
      >
        Clear
      </button>
      <button type="button" data-testid="send-chat" onClick={onSubmit}>
        Send
      </button>
      <ComposerMic />
    </div>
  ),
}));

/** The composer's mic, there whenever the panel offers voice. */
function ComposerMic() {
  const voice = useComposerVoice();
  if (voice === null) return null;
  return (
    <button type="button" title="Talk to Dingus">
      Talk
    </button>
  );
}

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
    globalNotice.mockReset();
    mutateAsync.mockReset();
    fetchMoreChats.mockReset();
    mockOracleChats = null;
    mockContextHistory = [];
    oracleChatsQueries.length = 0;
    // Still on its way, until a test settles it.
    mutateAsync.mockReturnValue(new Promise(() => undefined));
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

  it("spins and bounces Dingus when the chat is closed from its controls", async () => {
    renderOverlay();
    // Let his scene load.
    await act(async () => {
      for (let i = 0; i < 5; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
    });
    click(host.querySelector("button.oracle-fab"));
    dingus.whirl.mockClear();
    dingus.bounce.mockClear();
    click(host.querySelector('button[aria-label="Close Oracle"]'));
    expect(dingus.whirl).toHaveBeenCalledTimes(1);
    expect(dingus.bounce).toHaveBeenCalledTimes(1);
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
      root.render(<OracleOverlay onAddVoiceKey={() => undefined} />);
    });
  }

  function click(element: Element | null) {
    expect(element).not.toBeNull();
    act(() => {
      element?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
  }

  /** Runs something that settles a promise, and lets what follows from it finish. */
  async function settle(run: () => void) {
    await act(async () => {
      run();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }

  function pickConversation(title: string) {
    click(host.querySelector('button[title="Past chats"]'));
    const option = Array.from(document.querySelectorAll('[role="menuitem"]')).find(
      (node) => node.textContent === title,
    );
    click(option ?? null);
  }

  function setInputValue(element: HTMLTextAreaElement, value: string) {
    act(() => {
      Reflect.set(HTMLTextAreaElement.prototype, "value", value, element);
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
    });
  }

  it("grows the transcript's top fade as it scrolls away from the first message", () => {
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    const scroller = host.querySelector<HTMLElement>(".session-scroll");
    const nested = host.querySelector<HTMLElement>('[data-testid="nested-scroller"]');
    if (scroller === null || nested === null) throw new Error("Expected the transcript");
    const scrollTo = (element: HTMLElement, top: number) => {
      act(() => {
        element.scrollTop = top;
        element.dispatchEvent(new Event("scroll"));
      });
    };
    const fade = () => scroller.style.getPropertyValue("--oracle-fade");
    const content = host.querySelector<HTMLElement>(".oracle-flyout-content");
    const shadeTop = () => content?.style.getPropertyValue("--oracle-shade-top");
    Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 200 });

    scrollTo(scroller, 40);
    expect(fade()).toBe("40px");
    // The chat's shade starts where the fade ends.
    expect(shadeTop()).toBe("40px");
    scrollTo(scroller, 900);
    expect(fade()).toBe("96px");
    // Like the mask, it takes no more than 35% of a short transcript.
    expect(shadeTop()).toBe("70px");
    // A code block scrolling inside a bubble leaves the fade alone.
    scrollTo(nested, 10);
    expect(fade()).toBe("96px");
    expect(nested.style.getPropertyValue("--oracle-fade")).toBe("");
    // Rubber-banding past the top never goes negative.
    scrollTo(scroller, -20);
    expect(fade()).toBe("0px");
    expect(shadeTop()).toBe("0px");

    // Leaving the transcript puts the shade back over the whole chat.
    scrollTo(scroller, 60);
    expect(shadeTop()).toBe("60px");
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(shadeTop()).toBe("");
  });

  it("keeps the shade's top with the fade as the transcript shrinks without scrolling", () => {
    // What each observer watches, so a resize reaches only the transcript's.
    const watching = new Map<Element, () => void>();
    const resize = (element: Element) => {
      act(() => {
        watching.get(element)?.();
      });
    };
    const disconnected = vi.fn();
    const original = window.ResizeObserver;
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(private readonly callback: () => void) {}
        observe(element: Element) {
          watching.set(element, this.callback);
        }
        unobserve() {
          // Nothing to stop watching.
        }
        disconnect() {
          disconnected();
        }
      },
    );
    try {
      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      const scroller = host.querySelector<HTMLElement>(".session-scroll");
      const content = host.querySelector<HTMLElement>(".oracle-flyout-content");
      if (scroller === null || content === null) throw new Error("Expected the transcript");
      Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 400 });
      act(() => {
        scroller.scrollTop = 900;
        scroller.dispatchEvent(new Event("scroll"));
      });
      expect(content.style.getPropertyValue("--oracle-shade-top")).toBe("96px");

      // The composer grows, and the fade's 35% cap with it shrinks.
      Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 100 });
      resize(scroller);
      expect(content.style.getPropertyValue("--oracle-shade-top")).toBe("35px");
      expect(disconnected).not.toHaveBeenCalled();

      // A transcript that's gone stops being watched.
      scroller.remove();
      resize(scroller);
      expect(disconnected).toHaveBeenCalledTimes(1);
    } finally {
      vi.stubGlobal("ResizeObserver", original);
    }
  });

  it("puts past chats in the controls only when there are some", () => {
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    const controls = () => host.querySelector('[role="group"][aria-label="Dingus controls"]');
    const picker = () => controls()?.querySelector('button[title="Past chats"]');
    expect(picker()).not.toBeNull();
    expect(picker()).toBeDefined();
    expect(host.querySelector('button[aria-label^="Voice"]')).toBeNull();

    // Memory has no chats to pick.
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(picker()).toBeNull();
    click(host.querySelector('button[aria-label="Oracle memory"]'));

    mockDetail = makeDetail(baseDetail, [makeSession("sess-a", "Conversation A")], "Memory", 1);
    renderOverlay();
    expect(controls()).not.toBeNull();
    expect(picker()).toBeNull();
  });

  it("slides the controls out beside Dingus only as the chat opens", () => {
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    const controls = host.querySelector<HTMLElement>('[aria-label="Dingus controls"]');
    if (controls === null) throw new Error("Expected the controls");
    // Beside his face, not above the chat, and still over the Design view.
    expect(controls.closest(".oracle-flyout-content")).toBeNull();
    expect(flyoutEl()?.contains(controls)).toBe(true);
    expect(controls.matches(`[${PREVIEW_FADE}]`)).toBe(true);
    expect(controls.hasAttribute("data-arriving")).toBe(true);

    // Buttons that come back with the Chat tab are just there.
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(controls.hasAttribute("data-arriving")).toBe(false);
  });

  const pressEscape = () => {
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
  };

  const loadDingus = async () => {
    await act(async () => {
      for (let i = 0; i < 5; i += 1) await new Promise((resolve) => setTimeout(resolve, 0));
    });
  };

  function pointer(element: Element | null, type: string, clientX = 0, clientY = 0) {
    if (element === null) throw new Error(`Expected something to send ${type} to`);
    act(() => {
      element.dispatchEvent(
        new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, clientX, clientY }),
      );
    });
  }

  it("stays open when the app is pressed while undocked", async () => {
    const outside = document.createElement("div");
    outside.innerHTML =
      '<div class="app-chrome"><button id="chrome">Chrome</button></div>' +
      '<div class="sidebar-slot"><button id="sidebar">Sidebar</button></div>' +
      '<main class="main"><button id="tab">Tab</button></main>' +
      '<div role="dialog"><button id="ok">Ok</button></div>';
    document.body.appendChild(outside);
    try {
      renderOverlay();
      await loadDingus();
      click(host.querySelector("button.oracle-fab"));
      dingus.whirl.mockClear();

      for (const selector of ["#chrome", "#sidebar", "#tab", "#ok"]) {
        const target = outside.querySelector<HTMLElement>(selector);
        target?.focus();
        pointer(target, "pointerdown");
        pointer(target, "pointerup");
        expect(flyoutEl()).not.toBeNull();
        expect(document.activeElement).toBe(target);
      }
      expect(dingus.whirl).not.toHaveBeenCalled();
    } finally {
      outside.remove();
    }
  });

  it("moves Dingus when the chat is dragged, but not by its buttons or text fields", () => {
    mockDetail = makeDetail(baseDetail, [], "Memory", 1);
    localStorage.setItem("mergetray.oracleFlyoutSize", JSON.stringify({ width: 400, height: 400 }));
    renderOverlay();
    const fab = host.querySelector<HTMLButtonElement>("button.oracle-fab");
    click(fab);
    const flyout = flyoutEl();
    if (flyout === null || fab === null) throw new Error("Expected the open chat");
    flyout.setPointerCapture = () => undefined;
    const drag = (element: Element | null) => {
      pointer(element, "pointerdown", 100, 400);
      pointer(element, "pointermove", 180, 360);
      pointer(element, "pointerup", 180, 360);
    };
    const start = { left: fab.style.left, top: fab.style.top };
    drag(host.querySelector("textarea"));
    drag(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(fab.style.left).toBe(start.left);

    drag(host.querySelector('[data-testid="new-chat-composer"]'));
    expect(Number.parseFloat(fab.style.left)).toBe(Number.parseFloat(start.left) + 80);
    expect(Number.parseFloat(fab.style.top)).toBe(Number.parseFloat(start.top) - 40);
    expect(localStorage.getItem("mergetray.oracleFabPos")).not.toBeNull();
    // Dragging the chat doesn't swallow the next click on Dingus.
    click(fab);
    expect(flyoutEl()).toBeNull();
  });

  describe("full screen", () => {
    const fabEl = () => host.querySelector<HTMLButtonElement>("button.oracle-fab");
    const scrim = () => host.querySelector(".oracle-scrim[data-shown]");
    const toggle = (name: "Expand" | "Collapse") =>
      host.querySelector(`button[aria-label="${name} Oracle"]`);

    it("expands over a blurred app and collapses back to where Dingus was", () => {
      renderOverlay();
      click(fabEl());
      const home = { left: fabEl()?.style.left, width: flyoutEl()?.style.width };
      const view = host.querySelector('[data-testid="session-view"]');
      expect(scrim()).toBeNull();
      // Just left of Close.
      expect(toggle("Expand")?.nextElementSibling?.getAttribute("aria-label")).toBe("Close Oracle");

      click(toggle("Expand"));
      const chatLeft = Number.parseFloat(flyoutEl()?.style.left ?? "");
      expect(fabEl()?.style.left).toBe(`${String(chatLeft + 10)}px`);
      expect(flyoutEl()?.hasAttribute("data-expanded")).toBe(true);
      expect(host.querySelector(".oracle-resize-handle")).toBeNull();
      // The Design tab's native page hides under the blur too.
      expect(scrim()?.matches(`[${PREVIEW_FADE}]`)).toBe(true);
      // The same chat, not a fresh one.
      expect(host.querySelector('[data-testid="session-view"]')).toBe(view);

      click(toggle("Collapse"));
      expect(scrim()).toBeNull();
      expect(host.querySelector(`.oracle-scrim[${PREVIEW_FADE}]`)).toBeNull();
      expect(fabEl()?.style.left).toBe(home.left);
      expect(flyoutEl()?.style.width).toBe(home.width);
      expect(host.querySelector(".oracle-resize-handle")).not.toBeNull();
    });

    it("keeps focus out of the app behind the blur", () => {
      const main = document.createElement("main");
      main.className = "main";
      const behind = document.createElement("button");
      main.appendChild(behind);
      document.body.appendChild(main);
      try {
        renderOverlay();
        click(fabEl());
        act(() => {
          behind.focus();
        });
        expect(document.activeElement).toBe(behind);
        click(toggle("Expand"));
        expect(flyoutEl()?.contains(document.activeElement)).toBe(true);
        act(() => {
          behind.focus();
        });
        expect(flyoutEl()?.contains(document.activeElement)).toBe(true);
      } finally {
        main.remove();
      }
    });

    it("keeps Dingus in place when dragged, and his saved place", () => {
      renderOverlay();
      click(fabEl());
      click(toggle("Expand"));
      const fab = fabEl();
      if (fab === null) throw new Error("Expected Dingus");
      fab.setPointerCapture = () => undefined;
      const left = fab.style.left;
      act(() => {
        for (const [type, clientX] of [
          ["pointerdown", 0],
          ["pointermove", 90],
          ["pointerup", 90],
        ] as const) {
          fab.dispatchEvent(new PointerEvent(type, { bubbles: true, pointerId: 1, clientX }));
        }
      });
      expect(fab.style.left).toBe(left);
      expect(localStorage.getItem("mergetray.oracleFabPos")).toBeNull();
    });

    it("collapses on Esc, then closes on the next", () => {
      renderOverlay();
      click(fabEl());
      click(toggle("Expand"));
      pressEscape();
      expect(flyoutEl()?.hasAttribute("data-expanded")).toBe(false);
      pressEscape();
      expect(flyoutEl()).toBeNull();
    });

    it("closes with a spin when the blur is clicked", async () => {
      renderOverlay();
      await loadDingus();
      click(fabEl());
      click(toggle("Expand"));
      dingus.whirl.mockClear();
      click(scrim());
      expect(flyoutEl()).toBeNull();
      expect(dingus.whirl).toHaveBeenCalledTimes(1);
    });

    it("stays full screen until the close finishes, then reopens at the usual size", async () => {
      setReducedMotion(false);
      renderOverlay();
      click(fabEl());
      const home = fabEl()?.style.left;
      click(toggle("Expand"));
      const centered = fabEl()?.style.left;
      click(host.querySelector('button[aria-label="Close Oracle"]'));
      // The blur clears as the chat poofs away into Dingus, who then heads home.
      expect(scrim()).toBeNull();
      expect(fabEl()?.style.left).toBe(centered);
      await finishPoof();
      expect(fabEl()?.style.left).toBe(home);

      click(fabEl());
      expect(flyoutEl()?.hasAttribute("data-expanded")).toBe(false);
    });
  });

  describe("docked", () => {
    const fabEl = () => host.querySelector<HTMLButtonElement>("button.oracle-fab");
    const slot = (side: string) => host.querySelector<HTMLElement>(`.oracle-dock-${side}`);
    const isOpen = (side: string) => slot(side)?.hasAttribute("data-open") === true;
    const escape = () => {
      act(() => {
        document.body.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
        );
      });
    };
    function choose(label: string) {
      click(host.querySelector('.oracle-dock-menu button[aria-haspopup="menu"]'));
      const item = [...host.querySelectorAll<HTMLElement>('[role="menuitem"]')].find(
        (element) => element.textContent === label,
      );
      if (item === undefined) throw new Error(`Expected a ${label} menu item`);
      click(item);
    }

    it("docks either side with the same chat, then floats where Dingus was", () => {
      renderOverlay();
      click(fabEl());
      const home = fabEl()?.style.left;
      const view = host.querySelector('[data-testid="session-view"]');

      choose("Dock right");
      expect(isOpen("right")).toBe(true);
      expect(isOpen("left")).toBe(false);
      expect(flyoutEl()?.style.left).toBe(`${String(window.innerWidth - 400)}px`);
      expect(host.querySelector(".oracle-resize-handle")).toBeNull();

      choose("Dock left");
      expect(isOpen("left")).toBe(true);
      expect(isOpen("right")).toBe(false);
      expect(flyoutEl()?.style.left).toBe("0px");
      expect(host.querySelector('[data-testid="session-view"]')).toBe(view);

      choose("Undock");
      expect(isOpen("left")).toBe(false);
      expect(fabEl()?.style.left).toBe(home);
      expect(flyoutEl()).not.toBeNull();
    });

    it("stays open when the app is pressed or on Esc, and closes from Dingus", () => {
      localStorage.setItem("mergetray.oracleDock", "left");
      const main = document.body.appendChild(document.createElement("main"));
      main.className = "main";
      try {
        renderOverlay();
        act(() => {
          main.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0 }));
        });
        escape();
        expect(isOpen("left")).toBe(true);
        click(fabEl());
        expect(isOpen("left")).toBe(false);
        expect(flyoutEl()).toBeNull();
        click(fabEl());
        expect(isOpen("left")).toBe(true);
      } finally {
        main.remove();
      }
    });

    it("comes back docked after a restart without taking focus, unless it was closed", () => {
      localStorage.setItem("mergetray.oracleDock", "right");
      renderOverlay();
      expect(isOpen("right")).toBe(true);
      expect(flyoutEl()?.contains(document.activeElement)).toBe(false);
      click(host.querySelector('button[aria-label="Close Oracle"]'));
      act(() => {
        root.unmount();
      });
      root = createRoot(host);
      renderOverlay();
      expect(isOpen("right")).toBe(false);
      expect(flyoutEl()).toBeNull();
    });

    it("leaves focus alone after a restart with no conversations, until someone starts one", () => {
      localStorage.setItem("mergetray.oracleDock", "right");
      const sessions = mockDetail;
      mockDetail = makeDetail(baseDetail, [], "", 1);
      renderOverlay();
      expect(askInput()).not.toBeNull();
      expect(flyoutEl()?.contains(document.activeElement)).toBe(false);
      mockDetail = sessions;
      renderOverlay();
      click(host.querySelector('button[aria-label="New Oracle conversation"]'));
      expect(document.activeElement).toBe(askInput());
    });

    it("has the sidebar give way only while it's docked and open", () => {
      vi.stubGlobal("innerWidth", 960);
      const onSidebarLimit = vi.fn<(max: number) => void>();
      act(() => {
        root.render(
          <OracleOverlay
            sidebarWidth={560}
            onSidebarLimit={onSidebarLimit}
            onAddVoiceKey={() => undefined}
          />,
        );
      });
      click(fabEl());
      expect(onSidebarLimit).toHaveBeenLastCalledWith(560);
      choose("Dock right");
      // 960 less a 360 dock and 320 for the view.
      expect(onSidebarLimit).toHaveBeenLastCalledWith(280);
      click(host.querySelector('button[aria-label="Close Oracle"]'));
      expect(onSidebarLimit).toHaveBeenLastCalledWith(560);
    });

    it("resizes from its inner edge and remembers the width", () => {
      localStorage.setItem("mergetray.oracleDock", "right");
      renderOverlay();
      const resizer = slot("right")?.querySelector<HTMLElement>('[role="separator"]');
      act(() => {
        resizer?.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
      });
      expect(flyoutEl()?.style.width).toBe("416px");
      expect(localStorage.getItem("mergetray.oracleDockWidth")).toBe("416");
    });

    it("goes back to the dock from full screen", () => {
      localStorage.setItem("mergetray.oracleDock", "left");
      renderOverlay();
      click(host.querySelector('button[aria-label="Expand Oracle"]'));
      expect(flyoutEl()?.hasAttribute("data-expanded")).toBe(true);
      escape();
      expect(flyoutEl()?.hasAttribute("data-expanded")).toBe(false);
      expect(flyoutEl()?.style.left).toBe("0px");
      expect(isOpen("left")).toBe(true);
    });
  });

  it("puffs smoke over the visible chat rather than the empty space around it", () => {
    setReducedMotion(false);
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    for (const layer of document.querySelectorAll(".poof-smoke")) layer.remove();
    const content = host.querySelector<HTMLElement>(".oracle-flyout-content");
    if (content === null) throw new Error("Expected the chat's content");
    content.getBoundingClientRect = () => new DOMRect(20, 500, 400, 180);

    click(host.querySelector('button[aria-label="Close Oracle"]'));
    const smoke = document.querySelector<HTMLElement>(".poof-smoke");
    expect(smoke?.style.top).toBe("500px");
    expect(smoke?.style.height).toBe("180px");
  });

  describe("resizing", () => {
    const SIZE_KEY = "mergetray.oracleFlyoutSize";
    const savedSize = (): unknown => JSON.parse(localStorage.getItem(SIZE_KEY) ?? "null");

    /** Open the chat with its content at `share` of the box's height. */
    function openAt(share: number) {
      // Taller than the test window has room for, so the box is shorter than the saved height.
      localStorage.setItem(SIZE_KEY, JSON.stringify({ width: 460, height: 2000 }));
      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      const content = host.querySelector<HTMLElement>(".oracle-flyout-content");
      if (content === null) throw new Error("Expected the chat's content");
      const boxHeight = Number.parseFloat(flyoutEl()?.style.height ?? "");
      expect(boxHeight).toBeGreaterThan(400);
      Object.defineProperty(content, "offsetHeight", {
        configurable: true,
        value: Math.round(boxHeight * share),
      });
      return boxHeight;
    }

    function handle(edge: string) {
      const element = host.querySelector<HTMLElement>(`.oracle-resize-${edge}`);
      if (element === null) throw new Error(`Expected the ${edge} resize handle`);
      element.setPointerCapture = () => undefined;
      element.hasPointerCapture = () => false;
      return element;
    }

    function drag(edge: string, dx: number, dy: number) {
      const element = handle(edge);
      const fire = (type: string, clientX: number, clientY: number) => {
        act(() => {
          element.dispatchEvent(
            new PointerEvent(type, { bubbles: true, button: 0, pointerId: 1, clientX, clientY }),
          );
        });
      };
      fire("pointerdown", 100, 100);
      fire("pointermove", 100 + dx, 100 + dy);
      fire("pointerup", 100 + dx, 100 + dy);
    }

    it("leaves the saved height alone when the chat is shorter than its box", () => {
      openAt(0.3);
      drag("n", 0, 100);
      expect(savedSize()).toEqual({ width: 460, height: 2000 });
      // The corner still changes the width.
      drag("ne", 40, 100);
      expect(savedSize()).toEqual({ width: 500, height: 2000 });
    });

    it("changes the height when the chat fills its box", () => {
      const boxHeight = openAt(1);
      drag("n", 0, 100);
      expect(savedSize()).toEqual({ width: 460, height: boxHeight - 100 });
    });

    it("keeps the saved height when only the width is dragged", () => {
      openAt(1);
      drag("e", 40, 0);
      expect(savedSize()).toEqual({ width: 500, height: 2000 });
    });

    it("goes back to the default size when the corner is double-clicked", () => {
      openAt(1);
      drag("corner", 40, 40);
      expect(savedSize()).not.toBeNull();
      act(() => {
        handle("corner").dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
      });
      expect(savedSize()).toBeNull();
      expect(flyoutEl()?.style.width).toBe("460px");
    });

    it("shows which handles can't change the height", () => {
      openAt(0.3);
      const corner = handle("ne");
      expect(corner.hasAttribute("data-fixed-height")).toBe(false);
      act(() => {
        corner.dispatchEvent(new PointerEvent("pointerover", { bubbles: true }));
      });
      expect(corner.hasAttribute("data-fixed-height")).toBe(true);
    });
  });

  it("remounts SessionView with a fresh instance when switching conversations", () => {
    renderOverlay();
    click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));

    const firstView = host.querySelector('[data-testid="session-view"]');
    expect(firstView?.getAttribute("data-session")).toBe("sess-a");
    expect(firstView?.getAttribute("data-mounted-for")).toBe("sess-a");

    pickConversation("Conversation B");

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
    click(host.querySelector('button[aria-label="Oracle memory"]'));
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
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    click(host.querySelector('[data-testid="send-chat"]'));
    expect(mutateAsync).toHaveBeenCalledTimes(1);
    expect(
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]')?.value,
    ).toBe("");
  });

  /** Start sessions by hand: each send waits for the returned `succeed` or `fail`. */
  function holdStart() {
    const settle: { resolve: (outcome: unknown) => void; reject: (error: Error) => void }[] = [];
    mutateAsync.mockImplementation(
      () =>
        new Promise((resolve, reject) => {
          settle.push({ resolve, reject });
        }),
    );
    const last = () => {
      const start = settle.at(-1);
      if (start === undefined) throw new Error("Expected a session to be starting");
      return start;
    };
    const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
    return {
      succeed: (session: Session) =>
        act(async () => {
          last().resolve({ type: "session_started", session });
          await flush();
        }),
      fail: () =>
        act(async () => {
          last().reject(new Error("No worktree"));
          await flush();
        }),
    };
  }
  const askInput = () =>
    host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]');
  const attached = () => host.querySelector('[data-testid="attached-files"]')?.textContent;
  const shownSession = () =>
    host.querySelector('[data-testid="session-view"]')?.getAttribute("data-session");
  function sendFirst(text: string) {
    const input = askInput();
    if (input === null) throw new Error("Expected the new-chat composer");
    setInputValue(input, text);
    click(host.querySelector('[data-testid="attach-file"]'));
    click(host.querySelector('[data-testid="send-chat"]'));
  }
  function clearDraft() {
    const input = askInput();
    if (input !== null) setInputValue(input, "");
    act(() => {
      for (const button of host.querySelectorAll('[data-testid="clear-files"]'))
        button.dispatchEvent(new MouseEvent("click", { bubbles: true }));
    });
  }

  it("gives back a first message that failed to start while the chat was closed", async () => {
    mockDetail = makeDetail(baseDetail, [], "", 1);
    const start = holdStart();
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    sendFirst("What changed today?");
    click(host.querySelector('button[aria-label="Close Oracle"]'));
    expect(flyoutEl()).toBeNull();
    await start.fail();
    expect(globalNotice).toHaveBeenCalledExactlyOnceWith(new Error("No worktree"));
    click(host.querySelector("button.oracle-fab"));
    expect(askInput()?.value).toBe("What changed today?");
    expect(attached()).toBe("/tmp/spec.md");
    clearDraft();
  });

  it("keeps a first message on screen across a look at Memory, and what's typed after it", async () => {
    mockDetail = makeDetail(baseDetail, [], "", 1);
    const start = holdStart();
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    sendFirst("What changed today?");
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(host.querySelector(".message-user")?.textContent).toContain("What changed today?");

    const input = askInput();
    if (input) setInputValue(input, "And yesterday?");
    await start.fail();
    expect(host.querySelector(".message-user")).toBeNull();
    expect(askInput()?.value).toBe("What changed today?\n\nAnd yesterday?");
    expect(attached()).toBe("/tmp/spec.md");
    clearDraft();
  });

  it("shows a started session after a look at Memory, but not over another choice", async () => {
    const sessions = [
      makeSession("sess-a", "Conversation A"),
      makeSession("sess-b", "Conversation B"),
    ];
    const started = makeSession("sess-new", "New");
    const start = holdStart();
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));

    click(host.querySelector('button[aria-label="New Oracle conversation"]'));
    sendFirst("First");
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    mockDetail = makeDetail(baseDetail, [started, ...sessions], "", 1);
    renderOverlay();
    await start.succeed(started);
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(shownSession()).toBe("sess-new");

    click(host.querySelector('button[aria-label="New Oracle conversation"]'));
    sendFirst("Second");
    expect(host.querySelector(".message-user")?.textContent).toContain("Second");
    pickConversation("Conversation B");
    await start.succeed(started);
    expect(shownSession()).toBe("sess-b");
  });

  it("shows a new chat's first message at once, and until its session is ready", async () => {
    mockDetail = makeDetail(baseDetail, [], "", 1);
    renderOverlay();
    click(host.querySelector('button[aria-label="Open Dingus the Oracle"]'));
    const input = () =>
      host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Dingus"]');
    const composer = input();
    if (composer) setInputValue(composer, "What changed today?");
    const start = holdStart();
    click(host.querySelector('[data-testid="send-chat"]'));
    const bubble = () => host.querySelector(".message-user");
    expect(bubble()?.textContent).toContain("What changed today?");
    expect(host.querySelector(".chat-dots")).not.toBeNull();
    expect(input()).toBe(composer);
    expect(input()?.value).toBe("");

    // It didn't start: the message goes back to the composer.
    await start.fail();
    expect(bubble()).toBeNull();
    expect(input()?.value).toBe("What changed today?");
    expect(globalNotice).toHaveBeenCalledExactlyOnceWith(new Error("No worktree"));
    expect(flyoutEl()?.textContent).not.toContain("No worktree");

    click(host.querySelector('[data-testid="send-chat"]'));
    const session = makeSession("sess-new", "New");
    mockDetail = makeDetail(baseDetail, [session], "", 1);
    renderOverlay();
    expect(host.querySelector('[data-testid="session-view"]')).toBeNull();
    let loaded: () => void = () => undefined;
    loadSession.mockReturnValueOnce(
      new Promise((resolve) => {
        loaded = () => {
          resolve(undefined);
        };
      }),
    );
    await start.succeed(session);
    expect(bubble()).not.toBeNull();
    await settle(() => {
      loaded();
    });
    expect(host.querySelector('[data-testid="session-view"]')?.getAttribute("data-session")).toBe(
      "sess-new",
    );
  });

  it("gives the message back when only a file is attached before it fails to start", async () => {
    mockDetail = makeDetail(baseDetail, [], "", 1);
    const start = holdStart();
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    sendFirst("What changed today?");
    click(host.querySelector('[data-testid="attach-file"]'));
    await start.fail();
    expect(askInput()?.value).toBe("What changed today?");
    // Both had the same file.
    expect(attached()).toBe("/tmp/spec.md");
    clearDraft();
  });

  it("gives the message and files back when it fails to start with Memory open", async () => {
    mockDetail = makeDetail(baseDetail, [], "", 1);
    const start = holdStart();
    renderOverlay();
    click(host.querySelector("button.oracle-fab"));
    sendFirst("What changed today?");
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(askInput()).toBeNull();
    await start.fail();
    expect(globalNotice).toHaveBeenCalledExactlyOnceWith(new Error("No worktree"));
    click(host.querySelector('button[aria-label="Oracle memory"]'));
    expect(host.querySelector(".message-user")).toBeNull();
    expect(askInput()?.value).toBe("What changed today?");
    expect(attached()).toBe("/tmp/spec.md");
    clearDraft();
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
      expect(mutateAsync).toHaveBeenCalledWith(
        expect.objectContaining({ type: "start_session", provider }),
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

  describe("default size", () => {
    const SIZE_KEY = "mergetray.oracleFlyoutSize";
    const height = () => Number.parseFloat(flyoutEl()?.style.height ?? "");
    const resizeWindow = (innerHeight: number) => {
      act(() => {
        vi.stubGlobal("innerHeight", innerHeight);
        window.dispatchEvent(new Event("resize"));
      });
    };
    const dragHandle = (edge: string, dx: number, dy: number) => {
      const element = host.querySelector<HTMLElement>(`.oracle-resize-${edge}`);
      if (element === null) throw new Error(`Expected the ${edge} resize handle`);
      for (const [type, x, y] of [
        ["pointerdown", 100, 100],
        ["pointermove", 100 + dx, 100 + dy],
        ["pointerup", 100 + dx, 100 + dy],
      ] as const)
        pointer(element, type, x, y);
    };

    beforeEach(() => {
      vi.stubGlobal("innerWidth", 1320);
      vi.stubGlobal("innerHeight", 800);
      localStorage.removeItem(SIZE_KEY);
      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
    });

    it("is 60% of the window's height, and follows it", () => {
      expect(height()).toBe(480);
      resizeWindow(1000);
      expect(height()).toBe(600);
    });

    it("keeps following the window after the chat is dragged", () => {
      const chat = host.querySelector(".oracle-flyout-content");
      pointer(chat, "pointerdown", 100, 400);
      pointer(chat, "pointermove", 160, 380);
      pointer(chat, "pointerup", 160, 380);
      resizeWindow(1000);
      expect(height()).toBe(600);
    });

    it("keeps following the window's height after only the width is changed", () => {
      dragHandle("e", 60, 0);
      expect(flyoutEl()?.style.width).toBe("520px");
      expect(JSON.parse(localStorage.getItem(SIZE_KEY) ?? "null")).toEqual({ width: 520 });
      resizeWindow(1000);
      expect(height()).toBe(600);
      act(() => {
        root.unmount();
      });
      root = createRoot(host);
      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      expect([flyoutEl()?.style.width, height()]).toEqual(["520px", 600]);
    });

    it("gives way to a height someone chose", () => {
      // A chat that fills its box, so its height can be dragged.
      const chat = host.querySelector(".oracle-flyout-content");
      if (chat !== null) Object.defineProperty(chat, "offsetHeight", { value: 480 });
      dragHandle("n", 0, -100);
      expect(height()).toBe(580);
      resizeWindow(1000);
      expect(height()).toBe(580);
    });
  });

  describe("dragging the window by the chat", () => {
    const FAB_POS_KEY = "mergetray.oracleFabPos";
    const FLYOUT_SIZE_KEY = "mergetray.oracleFlyoutSize";
    const savedSize = JSON.stringify({ width: 400, height: 400 });

    beforeEach(() => {
      vi.stubGlobal("innerWidth", 1320);
      vi.stubGlobal("innerHeight", 860);
      localStorage.setItem(FLYOUT_SIZE_KEY, savedSize);
    });

    const fabEl = () => host.querySelector<HTMLElement>("button.oracle-fab");
    const chatEl = () => host.querySelector<HTMLElement>(".oracle-flyout-content");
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

      pointer(chatEl(), "pointerdown", 100, 400);
      pointer(chatEl(), "pointermove", 150, 340);
      expect(place(flyoutEl())).toEqual({ left: flyout.left + 50, top: flyout.top - 60 });
      expect(place(fabEl())).toEqual({ left: fab.left + 50, top: fab.top - 60 });
      expect(flyoutEl()?.hasAttribute("data-dragging")).toBe(true);
      expect(localStorage.getItem(FAB_POS_KEY)).toBeNull();

      pointer(chatEl(), "pointerup", 150, 340);
      expect(flyoutEl()?.hasAttribute("data-dragging")).toBe(false);
      expect(JSON.parse(localStorage.getItem(FAB_POS_KEY) ?? "null")).toEqual({
        x: fab.left + 50,
        y: fab.top - 60,
      });
      expect(localStorage.getItem(FLYOUT_SIZE_KEY)).toBe(savedSize);

      // Released: the pointer no longer moves it.
      pointer(chatEl(), "pointermove", 300, 300);
      expect(place(flyoutEl())).toEqual({ left: flyout.left + 50, top: flyout.top - 60 });
    });

    it("stays put when a dialog opened from the chat is pressed", () => {
      openOverlay();
      const flyout = place(flyoutEl());
      const dialog = document.querySelector('[data-testid="session-dialog"]');
      pointer(dialog, "pointerdown", 100, 400);
      pointer(dialog, "pointermove", 150, 340);
      expect(place(flyoutEl())).toEqual(flyout);
      expect(flyoutEl()?.hasAttribute("data-dragging")).toBe(false);
    });

    it("keeps the on-screen size of a window that was shrunk to fit", () => {
      const tall = JSON.stringify({ width: 460, height: 1200 });
      localStorage.setItem(FLYOUT_SIZE_KEY, tall);
      localStorage.setItem(FAB_POS_KEY, JSON.stringify({ x: 16, y: 600 }));
      openOverlay();
      const height = flyoutEl()?.style.height;
      pointer(chatEl(), "pointerdown", 100, 100);
      pointer(chatEl(), "pointermove", 100, 150);
      pointer(chatEl(), "pointerup", 100, 150);
      expect(flyoutEl()?.style.height).toBe(height);
      expect(localStorage.getItem(FLYOUT_SIZE_KEY)).toBe(tall);
    });

    it("moves a short chat by the part that shows, and leaves it room to grow", () => {
      localStorage.setItem(FLYOUT_SIZE_KEY, JSON.stringify({ width: 400, height: 700 }));
      openOverlay();
      const chat = chatEl();
      if (chat !== null) Object.defineProperty(chat, "offsetHeight", { value: 200 });
      const fab = place(fabEl());
      const height = flyoutEl()?.style.height;
      pointer(chat, "pointerdown", 100, 700);
      pointer(chat, "pointermove", 100, 500);
      expect(place(fabEl())).toEqual({ left: fab.left, top: fab.top - 200 });
      pointer(chat, "pointermove", 100, 700);
      pointer(chat, "pointerup", 100, 700);
      expect(flyoutEl()?.style.height).toBe(height);
    });

    it("ignores small movements, other buttons, and presses on buttons", () => {
      openOverlay();
      const flyout = place(flyoutEl());

      pointer(chatEl(), "pointerdown", 100, 400);
      pointer(chatEl(), "pointermove", 103, 402);
      pointer(chatEl(), "pointerup", 103, 402);
      expect(place(flyoutEl())).toEqual(flyout);

      pointer(chatEl(), "pointerdown", 100, 400, { button: 2 });
      pointer(chatEl(), "pointermove", 200, 300);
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

    it("keeps focus where it is when the chat is pressed, but not its buttons", () => {
      openOverlay();
      const press = (element: Element | null) => {
        const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
        act(() => {
          element?.dispatchEvent(event);
        });
        return event.defaultPrevented;
      };
      expect(press(host.querySelector(".oracle-flyout-body"))).toBe(true);
      expect(press(host.querySelector('button[aria-label="Oracle memory"]'))).toBe(false);
    });

    it.each(["pointercancel", "lostpointercapture"])("ends the drag on %s", (type) => {
      openOverlay();
      pointer(chatEl(), "pointerdown", 100, 400);
      pointer(chatEl(), "pointermove", 150, 340);
      const moved = place(flyoutEl());
      pointer(chatEl(), type, 150, 340);
      pointer(chatEl(), "pointermove", 300, 300);
      expect(place(flyoutEl())).toEqual(moved);
      expect(localStorage.getItem(FAB_POS_KEY)).not.toBeNull();
    });

    it.each([true, false])(
      "leaves nothing stuck when closed mid-drag (motion: %s)",
      async (motion) => {
        setReducedMotion(!motion);
        openOverlay();
        pointer(chatEl(), "pointerdown", 100, 400);
        pointer(chatEl(), "pointermove", 150, 340);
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
          pointer(chatEl(), "pointermove", 300, 300);
          expect(place(fabEl())).toEqual(fab);
          await finishPoof();
        }
        expect(flyoutEl()).toBeNull();

        // Dingus still opens the window, which isn't mid-drag, and still drags.
        click(fabEl());
        expect(flyoutEl()?.hasAttribute("data-dragging")).toBe(false);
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

    it("offers the mic in his chat with no alpha features on or settings of his own", () => {
      mockSettings = { ...mockSettings, alphaFeatures: [], oracle: null };
      mockDetail = makeDetail(baseDetail, [], "Saved memory", 1);
      renderOverlay();
      pressShiftD();
      expect(host.querySelector('[data-testid="new-chat-composer"]')).not.toBeNull();
      expect(host.querySelector('button[title="Talk to Dingus"]')).not.toBeNull();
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

  describe("asked about a stream", () => {
    const STREAM = "0f8e6f8c-3c1e-4a49-9d4b-1c2f3e4d5a6b";
    const chip = `[Fix login](mergetray://stream/${STREAM}) `;
    const composerText = () =>
      host.querySelector<HTMLTextAreaElement>('[data-testid="new-chat-composer"] textarea')?.value;
    const ask = () => {
      act(() => {
        askDingus({ id: STREAM, title: "Fix login" });
      });
    };

    afterEach(() => {
      updateSessionDraft("oracle:new", () => ({ draft: "", files: [], choice: null }));
      updateSessionDraft("sess-a", () => ({ draft: "", files: [], choice: null }));
    });

    it("opens his chat with the stream as a chip in the composer, ready to type", () => {
      mockDetail = makeDetail(baseDetail, [], "Memory", 1);
      renderOverlay();
      expect(flyoutEl()).toBeNull();
      ask();
      expect(flyoutEl()).not.toBeNull();
      expect(composerText()).toBe(chip);
      expect(document.activeElement).toBe(
        host.querySelector('[data-testid="new-chat-composer"] textarea'),
      );
      // Asked again about the same stream, it's there once.
      ask();
      expect(composerText()).toBe(chip);
    });

    it("keeps what was typed, after the chip", () => {
      mockDetail = makeDetail(baseDetail, [], "Memory", 1);
      updateSessionDraft("oracle:new", (current) => ({ ...current, draft: "what's left?" }));
      renderOverlay();
      ask();
      expect(composerText()).toBe(`${chip}what's left?`);
    });

    it("brings him back when he's hidden", () => {
      mockDetail = makeDetail(baseDetail, [], "Memory", 1);
      localStorage.setItem("mergetray.oracleHidden", "true");
      renderOverlay();
      expect(host.querySelector("button.oracle-fab")).toBeNull();
      ask();
      expect(host.querySelector("button.oracle-fab")).not.toBeNull();
      expect(composerText()).toBe(chip);
    });

    it("puts the chip in the conversation that's showing", () => {
      renderOverlay();
      ask();
      expect(host.querySelector('[data-testid="session-view"]')?.getAttribute("data-session")).toBe(
        "sess-a",
      );
      expect(readSessionDraft("sess-a").draft).toBe(chip);
    });

    it("goes back to the chat from Memory", () => {
      mockDetail = makeDetail(baseDetail, [], "Memory", 1);
      renderOverlay();
      act(() => {
        host
          .querySelector("button.oracle-fab")
          ?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
      });
      click(host.querySelector('button[aria-label="Oracle memory"]'));
      expect(composerText()).toBeUndefined();
      ask();
      expect(composerText()).toBe(chip);
    });
  });

  describe("Past chats search and pagination", () => {
    function setSearchValue(element: HTMLInputElement, value: string) {
      act(() => {
        Reflect.set(HTMLInputElement.prototype, "value", value, element);
        element.dispatchEvent(new Event("input", { bubbles: true }));
        element.dispatchEvent(new Event("change", { bubbles: true }));
      });
    }

    it("searches past chats, renders snippets, loads more, and opens chats older than the 20-session detail window", () => {
      const older = makeSession("sess-25", "Billing migration checklist", "idle");
      older.updatedAt = 1_798_850_000_000;
      let loadedPages = 1;
      mockOracleChats = (query) => {
        if (query.trim() === "billing") {
          return [
            {
              items: [
                {
                  session: older,
                  snippet: "…quarterly billing migration plan…",
                  matchedAt: 1_798_850_000_000,
                },
              ],
              total: 1,
              hasMore: false,
            },
          ];
        }
        const page1: OracleChatPage = {
          items: (mockDetail?.sessions ?? []).map(({ session }) => ({
            session,
            snippet: null,
            matchedAt: null,
          })),
          total: 25,
          hasMore: loadedPages === 1,
        };
        if (loadedPages === 1) return [page1];
        return [
          page1,
          {
            items: [{ session: older, snippet: null, matchedAt: null }],
            total: 25,
            hasMore: false,
          },
        ];
      };
      fetchMoreChats.mockImplementation(() => {
        loadedPages = 2;
        return Promise.resolve();
      });

      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      click(host.querySelector('button[title="Past chats"]'));

      // Load more button appears when more than 20 chats exist.
      const loadMore = Array.from(document.querySelectorAll("button")).find((button) =>
        button.textContent.includes("Load more"),
      );
      expect(loadMore).toBeDefined();
      click(loadMore ?? null);
      expect(fetchMoreChats).toHaveBeenCalledTimes(1);

      // Typing in the search input queries FTS5 and shows the snippet for chat #25.
      const search = document.querySelector<HTMLInputElement>(
        'input[aria-label="Search past chats"]',
      );
      expect(search).not.toBeNull();
      if (search !== null) setSearchValue(search, "billing");
      expect(oracleChatsQueries).toContain("billing");
      expect(document.body.textContent).toContain("quarterly billing migration plan");

      // Selecting chat #25 (which is NOT in detail.sessions!) opens it cleanly.
      const hit = Array.from(document.querySelectorAll('[role="menuitem"]')).find((node) =>
        node.textContent.includes("Billing migration checklist"),
      );
      expect(hit).toBeDefined();
      click(hit ?? null);
      expect(host.querySelector('[data-testid="session-view"]')?.getAttribute("data-session")).toBe(
        "sess-25",
      );
    });

    it("closes the past chats popover on Escape without closing Dingus", () => {
      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      click(host.querySelector('button[title="Past chats"]'));
      expect(document.querySelector('input[aria-label="Search past chats"]')).not.toBeNull();

      act(() => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      });
      expect(document.querySelector('input[aria-label="Search past chats"]')).toBeNull();
      expect(host.querySelector('aside[aria-label="Dingus the Oracle"]')).not.toBeNull();
    });
  });

  describe("Memory unreviewed edits and revision history", () => {
    function makeProposal(
      id: string,
      section: string,
      before: string | null,
      after: string,
      reason: string,
      revision: number,
      sessionId = "sess-a",
    ): ContextProposal {
      return {
        id,
        streamId: baseDetail.summary.stream.id,
        sessionId,
        doc: null,
        section,
        before,
        after,
        reason,
        baseRevision: revision - 1,
        revision,
        batch: `${sessionId}:turn-1`,
        status: "pending",
        createdAt: 1_798_850_000_000,
      };
    }

    it("surfaces unreviewed memory edits with accept/undo and bulk actions", () => {
      const p1 = makeProposal(
        "prop-1",
        "How they talk",
        null,
        "- Keep answers short.",
        "Learned preferred tone",
        2,
        "sess-a",
      );
      const p2 = makeProposal(
        "prop-2",
        "Preferences",
        "- Squash merges.",
        "- Squash merges.\n- Prefer pnpm.",
        "Noted package manager",
        3,
        "sess-b",
      );
      mockDetail = {
        ...makeDetail(
          baseDetail,
          [makeSession("sess-a", "Tone chat"), makeSession("sess-b", "Tooling chat")],
          "## Preferences\n\n- Squash merges.\n- Prefer pnpm.\n\n## How they talk\n\n- Keep answers short.",
          3,
        ),
        context: {
          revision: 3,
          proposals: [p1, p2],
        },
      };

      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      const memoryButton = host.querySelector('button[aria-label="Oracle memory"]');
      expect(memoryButton?.getAttribute("title")).toBe("Memory (unreviewed edits)");
      click(memoryButton);

      expect(host.textContent).toContain("Unreviewed edits");
      expect(host.textContent).toContain("How they talk");
      expect(host.textContent).toContain("Learned preferred tone");
      expect(host.textContent).toContain("Prefer pnpm.");

      // Individual Accept and Undo dispatch the exact proposal id.
      const acceptButtons = Array.from(host.querySelectorAll("button")).filter(
        (btn) => btn.textContent === "Accept",
      );
      const undoButtons = Array.from(host.querySelectorAll("button")).filter(
        (btn) => btn.textContent === "Undo",
      );
      expect(acceptButtons.length).toBe(2);
      expect(undoButtons.length).toBe(2);

      // Proposals render newest-first, so index 0 is prop-2.
      click(acceptButtons[0] ?? null);
      expect(mutate).toHaveBeenCalledWith({
        type: "accept_context_edits",
        streamId: baseDetail.summary.stream.id,
        proposalIds: ["prop-2"],
      });

      click(undoButtons[1] ?? null);
      expect(mutate).toHaveBeenCalledWith({
        type: "undo_context_edits",
        streamId: baseDetail.summary.stream.id,
        proposalIds: ["prop-1"],
      });

      // Bulk Accept all and Undo all dispatch all pending proposal ids.
      const acceptAll = Array.from(host.querySelectorAll("button")).find(
        (btn) => btn.textContent === "Accept all",
      );
      const undoAll = Array.from(host.querySelectorAll("button")).find(
        (btn) => btn.textContent === "Undo all",
      );
      click(acceptAll ?? null);
      expect(mutate).toHaveBeenCalledWith({
        type: "accept_context_edits",
        streamId: baseDetail.summary.stream.id,
        proposalIds: ["prop-1", "prop-2"],
      });
      click(undoAll ?? null);
      expect(mutate).toHaveBeenCalledWith({
        type: "undo_context_edits",
        streamId: baseDetail.summary.stream.id,
        proposalIds: ["prop-1", "prop-2"],
      });

      // Clicking the session link on an edit jumps straight to that chat.
      const sessionLink = Array.from(host.querySelectorAll("button")).find(
        (btn) => btn.textContent === "Tooling chat",
      );
      click(sessionLink ?? null);
      expect(host.querySelector('[data-testid="session-view"]')?.getAttribute("data-session")).toBe(
        "sess-b",
      );
    });

    it("toggles revision history, restores earlier versions, and opens the authoring chat", () => {
      mockDetail = makeDetail(
        baseDetail,
        [makeSession("sess-a", "First chat"), makeSession("sess-b", "Later chat")],
        "Updated memory v2",
        2,
      );
      mockContextHistory = [
        {
          revision: 2,
          markdown: "Updated memory v2",
          actor: "agent",
          sessionId: "sess-b",
          review: "pending",
          proposalId: "prop-2",
          action: "agent_edit_context",
          sections: ["Preferences"],
          reason: "Added pnpm preference",
          restoredFrom: null,
          createdAt: 1_798_850_100_000,
        },
        {
          revision: 1,
          markdown: "Initial memory v1",
          actor: "human",
          sessionId: null,
          review: null,
          proposalId: null,
          action: "edit_context",
          sections: [],
          reason: "Update Oracle memory",
          restoredFrom: null,
          createdAt: 1_798_850_000_000,
        },
      ];

      renderOverlay();
      click(host.querySelector("button.oracle-fab"));
      click(host.querySelector('button[aria-label="Oracle memory"]'));

      const historyToggle = Array.from(host.querySelectorAll("button")).find((btn) =>
        btn.textContent.includes("History · v2"),
      );
      expect(historyToggle).toBeDefined();
      click(historyToggle ?? null);

      expect(host.textContent).toContain("Added pnpm preference");
      expect(host.textContent).toContain("Updated memory v2");

      // Select version 1 and restore it.
      const v1Button = Array.from(host.querySelectorAll("button.ctx-version")).find((btn) =>
        btn.textContent.includes("v1"),
      );
      click(v1Button ?? null);
      const restore = Array.from(host.querySelectorAll("button")).find(
        (btn) => btn.textContent === "Restore",
      );
      click(restore ?? null);
      expect(mutate).toHaveBeenCalledWith({
        type: "restore_context_version",
        streamId: baseDetail.summary.stream.id,
        revision: 1,
        baseRevision: 2,
      });

      // Select version 2 and click its authoring session link to jump to that chat.
      const v2Button = Array.from(host.querySelectorAll("button.ctx-version")).find((btn) =>
        btn.textContent.includes("v2"),
      );
      click(v2Button ?? null);
      const chatLink = Array.from(host.querySelectorAll("button.ctx-link")).find(
        (btn) => btn.textContent === "Later chat",
      );
      click(chatLink ?? null);
      expect(host.querySelector('[data-testid="session-view"]')?.getAttribute("data-session")).toBe(
        "sess-b",
      );
    });
  });
});
