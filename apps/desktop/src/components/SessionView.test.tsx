// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Action } from "../bindings/Action";
import type { SessionDetail } from "../bindings/SessionDetail";
import type { SessionEvent } from "../bindings/SessionEvent";
import type { SessionComposer } from "./SessionComposer";
import * as format from "../lib/format";
import { handOff } from "../lib/chatMotion";
import { pendingMessages } from "../lib/pendingMessages";
import * as transcript from "../lib/transcript";
import { queryKeys } from "../api/queries";
import { SessionView } from "./SessionView";
import { readSessionDraft, updateSessionDraft } from "./useSessionDraft";

const mutate = vi.fn<(action: Action) => void>();
const mutateAsync = vi.fn<(action: Action) => Promise<unknown>>();
let onSessionEvent: ((event: SessionEvent) => void) | undefined;
vi.mock("../api", async (original) => {
  const api = await original<typeof import("../api")>();
  return {
    ...api,
    backend: {
      attachSession: vi.fn((_id: string, listener: (event: SessionEvent) => void) => {
        onSessionEvent = listener;
        return Promise.resolve(1);
      }),
      detachSession: vi.fn(),
    },
  };
});
/** Read the session from the query cache, as the app does, rather than from `detail`. */
let fromCache = false;
vi.mock("../api/queries", async (original) => {
  const queries = await original<typeof import("../api/queries")>();
  const fixture = () => ({
    data: { ...detail },
    isSuccess: true,
    isPending: false,
    isError: false,
  });
  return {
    ...queries,
    useSessionDetail: (id: string) => (fromCache ? queries.useSessionDetail(id) : fixture()),
    useDispatch: () => ({ mutate, mutateAsync, isPending: false }),
  };
});
const composerRender = vi.fn(() => null);
let composer: ComponentProps<typeof SessionComposer>;
vi.mock("./SessionComposer", () => ({
  SessionComposer: (props: ComponentProps<typeof SessionComposer>) => {
    composer = props;
    return composerRender();
  },
}));

const detail: SessionDetail = {
  refillResumeAt: null,
  eventWatch: null,
  readSources: [],
  unreadSources: [],
  terminal: null,
  items: [],
  turns: [],
  approvals: [],
  queuedMessages: [],
  taskResult: null,
  suggestion: null,
  commands: { kind: "available" },
  summary: {
    lastMessage: null,
    changedFiles: [],
    commandsRun: 0,
    turns: 0,
    pendingApprovals: 0,
    reviewed: false,
    planning: false,
    session: {
      id: "session",
      streamId: "stream",
      environmentId: "environment",
      provider: "codex",
      executionPolicy: { kind: "ordinary" },
      providerThreadId: "thread",
      title: "Session",
      brief: "Context",
      state: "working",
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
    },
  },
};

// Supply layout measurements and resize notifications that happy-dom does not calculate.
const observers = new Set<{ targets: Set<Element>; notify: () => void }>();
let height: number;
let top: number;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let scroller: HTMLDivElement;
const update = async (run: () => void) => {
  await act(async () => {
    run();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
};
const resize = (element: Element) => {
  for (const observer of observers) if (observer.targets.has(element)) observer.notify();
};
/** The reader scrolls, by hand: a wheel gesture, then the scroll it makes. */
const scroll = (value: number) => {
  scroller.dispatchEvent(new WheelEvent("wheel", { bubbles: true }));
  scroller.scrollTop = value;
  scroller.dispatchEvent(new Event("scroll"));
};

async function mountSession(
  sessions = [detail.summary.session],
  client = new QueryClient(),
  chat = false,
  onNewSession?: () => void,
) {
  root = createRoot(host);
  await update(() => {
    root.render(
      <QueryClientProvider client={client}>
        <SessionView
          sessionId="session"
          sessions={sessions}
          reviewCode={null}
          onShowComment={() => undefined}
          chat={chat}
          onNewSession={onNewSession}
        />
      </QueryClientProvider>,
    );
  });
  const found = host.querySelector(".session-scroll");
  if (!(found instanceof HTMLDivElement)) throw new Error("Missing transcript");
  scroller = found;
}

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  height = 1000;
  top = 0;
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(() => height);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "scrollTop", "get").mockImplementation(() => top);
  vi.spyOn(HTMLElement.prototype, "scrollTop", "set").mockImplementation((value) => {
    top = Math.max(0, Math.min(value, height - 400));
  });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      targets = new Set<Element>();
      constructor(public notify: () => void) {
        observers.add(this);
      }
      observe(element: Element) {
        this.targets.add(element);
      }
      disconnect() {
        this.targets.clear();
      }
    },
  );
  host = document.createElement("div");
  document.body.append(host);
  await mountSession();
});
afterEach(async () => {
  await update(() => {
    root.unmount();
  });
  host.remove();
  detail.turns = [];
  detail.items = [];
  detail.approvals = [];
  detail.queuedMessages = [];
  detail.suggestion = null;
  detail.eventWatch = null;
  detail.commands = { kind: "available" };
  detail.summary.session.provider = "codex";
  detail.summary.session.state = "working";
  detail.summary.session.currentTurnId = null;
  mutate.mockReset();
  mutateAsync.mockReset();
  composerRender.mockClear();
  onSessionEvent = undefined;
  fromCache = false;
  localStorage.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  observers.clear();
});

it("batches live text until the next frame and drops buffered text on completion", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.summary.session.currentTurnId = "turn";
  let frame: FrameRequestCallback | undefined;
  const requestFrame = vi.fn((callback: FrameRequestCallback) => {
    frame = callback;
    return 1;
  });
  vi.stubGlobal("requestAnimationFrame", requestFrame);
  vi.stubGlobal("cancelAnimationFrame", () => {
    frame = undefined;
  });
  await mountSession();
  const streaming = () => scroller.querySelector(".message-streaming");
  await update(() => onSessionEvent?.({ type: "agent_delta", itemId: "message", delta: "Hello " }));
  await update(() => onSessionEvent?.({ type: "agent_delta", itemId: "message", delta: "world" }));
  expect(streaming()).toBeNull();
  expect(requestFrame).toHaveBeenCalledTimes(1);
  await update(() => frame?.(16));
  expect(streaming()?.textContent).toContain("Hello world");

  await update(() => {
    onSessionEvent?.({ type: "agent_delta", itemId: "message", delta: "!" });
    onSessionEvent?.({
      type: "item_completed",
      record: {
        itemId: "message",
        turnId: "turn",
        completedAt: 2,
        item: { type: "agent_message", text: "Hello world!", finalAnswer: true },
      },
    });
  });
  await update(() => frame?.(32));
  expect(streaming()).toBeNull();
});

it("says what an idle session waits for, and cancels it", async () => {
  const remount = async () => {
    await update(() => {
      root.unmount();
    });
    await mountSession();
  };
  const watch = {
    filter: { sessionIds: ["a", "b"], streamIds: ["c"], runIds: [], kinds: null },
    cursor: 1,
    status: "armed",
    reason: null,
    wakeups: 0,
  } as const;
  detail.eventWatch = {
    ...watch,
    filter: { ...watch.filter, sessionIds: ["a", "b"], streamIds: ["c"], runIds: [] },
  };
  await remount();
  expect(host.textContent).not.toContain("Waiting for");

  detail.summary.session.state = "idle";
  await remount();
  expect(host.textContent).toContain(
    "Waiting for 2 sessions and 1 stream. MergeTray will wake this session when there's news.",
  );
  const cancel = [...host.querySelectorAll("button")].find((b) => b.textContent === "Cancel");
  await update(() => cancel?.click());
  expect(mutate).toHaveBeenCalledWith({ type: "cancel_event_watch", sessionId: "session" });

  detail.eventWatch = {
    ...detail.eventWatch,
    status: "stopped",
    reason: "Stopped after 10 wakeups.",
  };
  await remount();
  expect(host.textContent).toContain("Stopped after 10 wakeups.");
  expect(host.textContent).not.toContain("Waiting for");
});

it("shows a wakeup as from MergeTray, not the person", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn", status: "completed", startedAt: 1, completedAt: 2, error: null },
  ];
  detail.items = [
    {
      itemId: "person",
      turnId: "turn",
      completedAt: 1,
      item: { type: "user_message", text: "MergeTray: fix the sidebar" },
    },
    {
      itemId: "wake",
      turnId: "turn",
      completedAt: 1,
      item: {
        type: "user_message",
        text: "MergeTray: something you were watching happened.\n\nEvents:\n- session_failed",
      },
    },
  ];
  await mountSession();
  expect([...host.querySelectorAll(".message-user .prose")].map((el) => el.textContent)).toEqual([
    "MergeTray: fix the sidebar",
  ]);
  expect(host.textContent).toContain("MergeTray woke this session.");
  expect(host.textContent).not.toContain("session_failed");
  const details = [...host.querySelectorAll("button")].find(
    (b) => b.textContent === "Show details",
  );
  await update(() => details?.click());
  expect(host.textContent).toContain("session_failed");
});

it("follows content growth until the reader scrolls up and resumes at the bottom", async () => {
  expect(top).toBe(600);
  await update(() => {
    height = 1200;
    // A layout scroll event with no upward movement must not cancel following.
    scroller.dispatchEvent(new Event("scroll"));
  });
  expect(host.querySelector(".jump-latest")).toBeNull();
  await update(() => {
    resize(scroller);
  });
  expect(top).toBe(800);
  await update(() => {
    scroll(500);
  });
  expect(host.querySelector(".jump-latest")).not.toBeNull();
  await update(() => {
    height = 1400;
    resize(scroller);
  });
  expect(top).toBe(500);
  await update(() => {
    scroll(1000);
  });
  expect(host.querySelector(".jump-latest")).toBeNull();
  await update(() => {
    height = 1600;
    resize(scroller);
  });
  expect(top).toBe(1200);
});

it("lets a held scrollbar stop following, however long it's held first", async () => {
  let now = 1000;
  vi.spyOn(performance, "now").mockImplementation(() => now);
  await update(() => {
    scroller.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
  });
  now += 5000;
  await update(() => {
    top = 300;
    scroller.dispatchEvent(new Event("scroll"));
  });
  expect(top).toBe(300);
  expect(host.querySelector(".jump-latest")).not.toBeNull();
  // Let go anywhere, and back at the bottom: content moving the scroll isn't the reader.
  await update(() => {
    top = 600;
    scroller.dispatchEvent(new Event("scroll"));
    document.body.dispatchEvent(new PointerEvent("pointerup", { bubbles: true }));
  });
  now += 5000;
  await update(() => {
    top = 500;
    scroller.dispatchEvent(new Event("scroll"));
  });
  expect(top).toBe(600);
  expect(host.querySelector(".jump-latest")).toBeNull();
});

/** Play animation frames by hand. */
function stubFrames() {
  let frame: FrameRequestCallback | undefined;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frame = callback;
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {
    frame = undefined;
  });
  return (time: number) =>
    update(() => {
      const run = frame;
      frame = undefined;
      run?.(time);
    });
}

const clickLatest = () =>
  update(() => {
    const button = host.querySelector(".jump-latest");
    expect(button).not.toBeNull();
    button?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });

it("slides down to the latest message, even as more arrives, then follows", async () => {
  const play = stubFrames();
  await update(() => {
    scroll(100);
  });
  await clickLatest();
  expect(top).toBe(100);
  await play(1000);
  await play(1150);
  expect(top).toBeGreaterThan(100);
  expect(top).toBeLessThan(600);
  await update(() => {
    scroller.dispatchEvent(new Event("scroll"));
    height = 1400;
  });
  await play(5000);
  expect(top).toBe(1000);
  expect(host.querySelector(".jump-latest")).toBeNull();
  await update(() => {
    height = 1600;
    resize(scroller);
  });
  expect(top).toBe(1200);
});

it("slides to the latest message where the page scrolls smoothly", async () => {
  const play = stubFrames();
  await update(() => {
    scroll(100);
  });
  // `scroll-behavior: smooth`: a plain write only starts moving, and an instant one lands.
  const jump = (value: number) => {
    top = Math.max(0, Math.min(value, height - 400));
  };
  vi.spyOn(HTMLElement.prototype, "scrollTop", "set").mockImplementation(() => undefined);
  vi.spyOn(HTMLElement.prototype, "scrollTo").mockImplementation((to: unknown) => {
    if (typeof to !== "object" || to === null || !("behavior" in to && "top" in to)) return;
    if (to.behavior === "instant") jump(Number(to.top));
  });
  await clickLatest();
  await play(1000);
  await play(1150);
  expect(top).toBeGreaterThan(100);
  await play(5000);
  expect(top).toBe(600);
  expect(host.querySelector(".jump-latest")).toBeNull();
});

it("stops sliding to the latest message when the reader scrolls", async () => {
  const play = stubFrames();
  await update(() => {
    scroll(100);
  });
  await clickLatest();
  await play(1000);
  await play(1150);
  await update(() => {
    scroll(50);
  });
  await play(5000);
  expect(top).toBe(50);
  expect(host.querySelector(".jump-latest")).not.toBeNull();
});

it("slides with the frames of the window the transcript is in", async () => {
  const mainFrame = vi.fn(() => 1);
  vi.stubGlobal("requestAnimationFrame", mainFrame);
  await update(() => {
    scroll(100);
  });
  let frame: FrameRequestCallback | undefined;
  // An undocked panel's window.
  const panel = {
    ResizeObserver: window.ResizeObserver,
    requestAnimationFrame: (callback: FrameRequestCallback) => {
      frame = callback;
      return 1;
    },
    cancelAnimationFrame: () => {
      frame = undefined;
    },
  };
  Object.defineProperty(scroller, "ownerDocument", {
    configurable: true,
    value: { defaultView: panel },
  });
  await clickLatest();
  for (const time of [1000, 2000]) {
    await update(() => {
      const run = frame;
      frame = undefined;
      run?.(time);
    });
  }
  expect(top).toBe(600);
  expect(mainFrame).not.toHaveBeenCalled();
});

it("jumps straight to the latest message with reduced motion", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  await update(() => {
    scroll(100);
  });
  await clickLatest();
  expect(top).toBe(600);
  expect(host.querySelector(".jump-latest")).toBeNull();
});

it.each([
  ["an active", "in_progress", null],
  ["a completed", "completed", 5],
] as const)("shows images above the work in %s turn", async (_label, status, completedAt) => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [{ turnId: "turn", status, startedAt: 1, completedAt, error: null }];
  detail.summary.session.currentTurnId = status === "in_progress" ? "turn" : null;
  detail.summary.session.state = status === "in_progress" ? "working" : "idle";
  detail.items = [
    {
      itemId: "prompt",
      turnId: "turn",
      completedAt: 1,
      item: { type: "user_message", text: "Look at this" },
    },
    {
      itemId: "thinking",
      turnId: "turn",
      completedAt: 2,
      item: { type: "reasoning", summary: "Reading the screenshot" },
    },
    {
      itemId: "image",
      turnId: "turn",
      completedAt: 3,
      item: { type: "tool_image", source: "/tmp/shot.png" },
    },
    {
      itemId: "answer",
      turnId: "turn",
      completedAt: 4,
      item: { type: "agent_message", text: "Done looking", finalAnswer: true },
    },
  ];
  await mountSession();
  const turn = host.querySelector(".conversation-turn");
  const image = turn?.querySelector('[alt="Tool image"], [title="/tmp/shot.png"]');
  const work = turn?.querySelector(".turn-work");
  const answer = [...(turn?.querySelectorAll(".message") ?? [])].find((node) =>
    node.textContent.includes("Done looking"),
  );
  if (!image || !work || !answer) throw new Error("Missing turn parts");
  expect(work.contains(image)).toBe(false);
  expect(image.compareDocumentPosition(work) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(work.compareDocumentPosition(answer) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("says up front when a session can't run commands and hands the follow-up to a new one", async () => {
  expect(host.textContent).not.toContain("Can't run commands");
  await update(() => {
    root.unmount();
  });
  detail.summary.session.provider = "claude_code";
  detail.summary.session.state = "idle";
  detail.commands = {
    kind: "unavailable",
    reason: "Automatic Claude Code steps can't run commands on this computer.",
  };
  updateSessionDraft("session", () => ({ draft: "Run cargo fmt", files: [], choice: null }));
  const onNewSession = vi.fn();
  await mountSession([detail.summary.session], new QueryClient(), false, onNewSession);
  expect(host.textContent).toContain(
    "Can't run commands. Automatic Claude Code steps can't run commands on this computer.",
  );
  const button = [...host.querySelectorAll("button")].find(
    (candidate) => candidate.textContent === "New session",
  );
  await update(() => {
    button?.click();
  });
  expect(onNewSession).toHaveBeenCalledOnce();
  expect(readSessionDraft("new:stream")).toMatchObject({
    agent: "claude_code",
    draft: "Run cargo fmt",
  });
  expect(readSessionDraft("session").draft).toBe("");
});

it("shows why a queued message wasn't sent and sends it again", async () => {
  await update(() => {
    root.unmount();
  });
  detail.summary.session.state = "idle";
  detail.queuedMessages = [
    { id: "held", text: "Run the tests", files: [], sendError: "Folder is missing.", createdAt: 1 },
    { id: "behind", text: "Then commit", files: [], sendError: null, createdAt: 2 },
  ];
  await mountSession();
  const [held, behind] = host.querySelectorAll(".queued-message");
  expect(held?.textContent).toContain("Held");
  expect(held?.textContent).toContain("Folder is missing.");
  expect(behind?.textContent).toContain("Queued · paused");
  const sendAgain = [...host.querySelectorAll("button")].filter(
    (button) => button.textContent === "Send again",
  );
  expect(sendAgain).toHaveLength(1);
  await update(() => {
    sendAgain[0]?.click();
  });
  expect(mutate).toHaveBeenCalledWith({
    type: "send_queued_message",
    sessionId: "session",
    messageId: "held",
  });
});

it("does not re-render the composer when streaming tokens arrive", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.summary.session.currentTurnId = "turn";
  let frame: FrameRequestCallback | undefined;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frame = callback;
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {
    frame = undefined;
  });
  await mountSession();
  const rendersAfterMount = composerRender.mock.calls.length;

  for (const chunk of ["Hello ", "world", "\n```js\n", "const x = 1;"]) {
    await update(() => onSessionEvent?.({ type: "agent_delta", itemId: "message", delta: chunk }));
    await update(() => frame?.(16));
  }

  expect(scroller.querySelector(".message-streaming")?.textContent).toContain("const x = 1;");
  expect(composerRender).toHaveBeenCalledTimes(rendersAfterMount);
});

it("keeps the turn subtree mounted when the active turn finishes", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.items = [
    {
      itemId: "answer",
      turnId: "turn",
      completedAt: 2,
      item: {
        type: "agent_message",
        text: "```mermaid\ngraph TD;\nA-->B;\n```",
        finalAnswer: true,
      },
    },
  ];
  detail.summary.session.currentTurnId = "turn";
  detail.summary.session.state = "working";

  const client = new QueryClient();
  root = createRoot(host);
  const renderView = () => {
    root.render(
      <QueryClientProvider client={client}>
        <SessionView
          sessionId="session"
          sessions={[detail.summary.session]}
          reviewCode={null}
          onShowComment={() => undefined}
        />
      </QueryClientProvider>,
    );
  };
  await update(renderView);

  const toggleButton = () =>
    [...host.querySelectorAll("button")].find(
      (button) => button.textContent === "Source" || button.textContent === "Diagram",
    );
  expect(toggleButton()?.textContent).toBe("Source");

  await update(() => {
    toggleButton()?.click();
  });
  expect(toggleButton()?.textContent).toBe("Diagram");

  // Turn settles: currentTurnId becomes null while the same turn stays in the list.
  detail.turns = [
    { turnId: "turn", status: "completed", startedAt: 1, completedAt: 3, error: null },
  ];
  detail.summary.session.currentTurnId = null;
  detail.summary.session.state = "idle";
  await update(renderView);

  expect(toggleButton()?.textContent).toBe("Diagram");
  client.clear();
});

it("forgets commands that were running before the session was attached again", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.summary.session.currentTurnId = "turn";
  await mountSession();
  await update(() =>
    onSessionEvent?.({
      type: "item_started",
      itemId: "command",
      item: {
        type: "command",
        command: "make widgets",
        description: null,
        cwd: "/",
        status: "in_progress",
        exitCode: null,
        output: "",
        outputTruncated: false,
      },
    }),
  );
  expect(host.textContent).toContain("make widgets");
  await update(() => onSessionEvent?.({ type: "snapshot", streaming: [] }));
  expect(host.textContent).not.toContain("make widgets");
});

it("leads a command with the agent's description and keeps the command one click away", async () => {
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.summary.session.currentTurnId = "turn";
  await update(() => {
    root.unmount();
  });
  await mountSession();
  await update(() =>
    onSessionEvent?.({
      type: "item_started",
      itemId: "command",
      item: {
        type: "command",
        command: "cd /long/worktree && make widgets",
        description: "Build the widgets",
        cwd: "/",
        status: "in_progress",
        exitCode: null,
        output: "",
        outputTruncated: false,
      },
    }),
  );
  expect(host.textContent).toContain("Running: Build the widgets");
  expect(host.textContent).not.toContain("make widgets");
  const row = [...host.querySelectorAll<HTMLButtonElement>(".command-line")].find((button) =>
    button.textContent.includes("Build the widgets"),
  );
  expect(row).toBeDefined();
  await update(() => {
    row?.click();
  });
  expect(host.querySelector(".command-text")?.textContent).toBe(
    "$ cd /long/worktree && make widgets",
  );
});

/** Types and sends a message whose dispatch settles when the test says so. */
async function sendMessage(text: string) {
  let resolve: (outcome: unknown) => void = () => undefined;
  let reject: (error: Error) => void = () => undefined;
  mutateAsync.mockReturnValueOnce(
    new Promise((onSent, onFailed) => {
      resolve = onSent;
      reject = onFailed;
    }),
  );
  await update(() => {
    composer.onTextChange(text);
  });
  await update(() => {
    composer.onSubmit();
  });
  return { resolve, reject };
}
const remount = async () => {
  await update(() => {
    root.unmount();
  });
  await mountSession();
};
const messages = () =>
  [...host.querySelectorAll(".message-user .prompt-content")].map((node) => node.textContent);

it("shows a follow-up at once and swaps in the recorded message", async () => {
  detail.summary.session.state = "idle";
  await remount();
  const sent = await sendMessage("Now add tests");
  expect(messages()).toEqual(["Now add tests"]);
  expect(host.textContent).toContain("Starting Codex…");
  expect(composer.text).toBe("");
  expect(composer.disabled).toBe(true);

  // Leaving and coming back while it's still sending keeps it.
  await remount();
  expect(messages()).toEqual(["Now add tests"]);
  expect(composer.disabled).toBe(true);

  await update(() => {
    sent.resolve({});
  });
  expect(messages()).toEqual(["Now add tests"]);

  // Codex reports the turn before the message in it.
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.summary.session.state = "working";
  detail.summary.session.currentTurnId = "turn";
  await remount();
  expect(messages()).toEqual(["Now add tests"]);
  expect(host.querySelectorAll(".conversation-turn")).toHaveLength(1);

  detail.items = [
    {
      itemId: "prompt",
      turnId: "turn",
      completedAt: 1,
      item: { type: "user_message", text: "Now add tests" },
    },
  ];
  await remount();
  expect(messages()).toEqual(["Now add tests"]);
});

it("takes back a follow-up that failed to send, even after leaving the session", async () => {
  detail.summary.session.state = "idle";
  await remount();
  const sent = await sendMessage("Now add tests");
  await update(() => {
    root.unmount();
  });
  await update(() => {
    sent.reject(new Error("The worktree is missing."));
  });
  await mountSession();
  expect(messages()).toEqual([]);
  expect(composer.text).toBe("Now add tests");
  expect(composer.disabled).toBe(false);
  await update(() => {
    composer.onTextChange("");
  });
});

it("shows a steer inside the turn it steers", async () => {
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.summary.session.currentTurnId = "turn";
  await remount();
  const sent = await sendMessage("Use the release build");
  expect(host.querySelectorAll(".conversation-turn")).toHaveLength(1);
  expect(messages()).toEqual(["Use the release build"]);
  await update(() => {
    sent.reject(new Error("Codex is not running."));
  });
  expect(messages()).toEqual([]);
  await update(() => {
    composer.onTextChange("");
  });
});

it("keeps the transcript's fetch time when a live item joins it", async () => {
  await update(() => {
    root.unmount();
  });
  const client = new QueryClient();
  const key = queryKeys.session("session");
  client.setQueryData(key, detail, { updatedAt: 5 });
  await mountSession(undefined, client);
  await update(() =>
    onSessionEvent?.({
      type: "item_completed",
      record: {
        itemId: "late",
        turnId: "turn",
        completedAt: 2,
        item: { type: "reasoning", summary: "Late" },
      },
    }),
  );
  expect(client.getQueryData<SessionDetail>(key)?.items).toHaveLength(1);
  // The summary is still the one fetched then, so it can't settle a newer send.
  expect(client.getQueryState(key)?.dataUpdatedAt).toBe(5);
  client.clear();
});

it("shows every follow-up whose turn hasn't been reported", async () => {
  detail.summary.session.state = "idle";
  await remount();
  const first = await sendMessage("First");
  await update(() => {
    first.resolve({});
  });
  const second = await sendMessage("Second");
  expect(messages()).toEqual(["First", "Second"]);
  await update(() => {
    second.reject(new Error("Codex is still working."));
  });
  expect(messages()).toEqual(["First"]);
  await update(() => {
    composer.onTextChange("");
    pendingMessages.clear("session");
  });
});

it("shows a message sent while the session starts, before it has a turn", async () => {
  detail.summary.session.state = "starting";
  detail.turns = [
    { turnId: "old", status: "completed", startedAt: 1, completedAt: 2, error: null },
  ];
  detail.items = [
    { itemId: "p", turnId: "old", completedAt: 1, item: { type: "user_message", text: "Before" } },
  ];
  await remount();
  const sent = await sendMessage("One more thing");
  expect(messages()).toEqual(["Before", "One more thing"]);
  await update(() => {
    sent.reject(new Error("This session has no active turn to steer."));
  });
  await update(() => {
    composer.onTextChange("");
  });
});

/** The session as Dingus shows it: a chat, with a bubble per message. */
async function mountChat() {
  await update(() => {
    root.unmount();
  });
  const client = new QueryClient();
  await mountSession(undefined, client, true);
  return () => mountAgain(client);
}
async function mountAgain(client: QueryClient) {
  await update(() => {
    root.render(
      <QueryClientProvider client={client}>
        <SessionView
          sessionId="session"
          sessions={[{ ...detail.summary.session }]}
          reviewCode={null}
          onShowComment={() => undefined}
          chat
        />
      </QueryClientProvider>,
    );
  });
}
const replies = () => [...host.querySelectorAll(".chat-reply")];
const prompt = {
  itemId: "prompt",
  turnId: "turn",
  completedAt: 1,
  item: { type: "user_message", text: "Hi" },
} as const;
const reply = (text: string, finalAnswer = true) => ({
  itemId: "message",
  turnId: "turn",
  completedAt: 2,
  item: { type: "agent_message" as const, text, finalAnswer },
});
function startTurn() {
  detail.turns = [
    { turnId: "turn", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.items = [prompt];
  detail.summary.session.state = "working";
  detail.summary.session.currentTurnId = "turn";
}
/** Play enough frames for everything received so far to be typed. */
async function typeAll(play: (time: number) => Promise<void>, from: number) {
  for (let time = from; time < from + 4000; time += 40) await play(time);
}

it("keeps one bubble in a chat from the typing dots to the finished reply", async () => {
  detail.summary.session.provider = "claude_code";
  startTurn();
  const play = stubFrames();
  const rerender = await mountChat();
  const [bubble] = replies();
  expect(replies()).toHaveLength(1);
  expect(bubble?.querySelector(".chat-dots")).not.toBeNull();
  expect(host.querySelector(".turn-work")).toBeNull();

  await update(() =>
    onSessionEvent?.({ type: "agent_delta", itemId: "message", delta: "Hello there my " }),
  );
  await play(1000);
  await typeAll(play, 1016);
  expect(replies()).toEqual([bubble]);
  expect(bubble?.querySelector(".chat-dots")).toBeNull();
  expect(bubble?.querySelector(".prose")?.textContent).toBe("Hello there my");
  // Nothing to copy until it's all there.
  expect(bubble?.querySelector(".reply-actions")).toBeNull();

  detail.items = [prompt, reply("Hello there my friend")];
  detail.turns = [
    { turnId: "turn", status: "completed", startedAt: 1, completedAt: 3, error: null },
  ];
  detail.summary.session.state = "idle";
  detail.summary.session.currentTurnId = null;
  await rerender();
  await typeAll(play, 6000);
  expect(replies()).toEqual([bubble]);
  expect(bubble?.querySelector(".prose")?.textContent).toBe("Hello there my friend");
  expect(bubble?.querySelector(".reply-actions")).not.toBeNull();
});

it("types a chat reply on a few words at a time, even when it arrives whole", async () => {
  startTurn();
  const play = stubFrames();
  const rerender = await mountChat();
  const text = "One two three four five six seven eight nine ten. ".repeat(6).trim();
  detail.items = [prompt, reply(text)];
  await rerender();
  for (let time = 0; time < 240; time += 40) await play(time);
  const partial = replies()[0]?.querySelector(".prose")?.textContent ?? "";
  expect(partial.length).toBeGreaterThan(0);
  expect(partial.length).toBeLessThan(text.length);
  expect(text.startsWith(partial)).toBe(true);
  await typeAll(play, 240);
  expect(replies()[0]?.querySelector(".prose")?.textContent).toBe(text);
});

it("shows earlier chat replies at once, and new ones too with reduced motion", async () => {
  startTurn();
  detail.items = [prompt, reply("Already here")];
  stubFrames();
  await mountChat();
  expect(replies()[0]?.querySelector(".prose")?.textContent).toBe("Already here");

  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  detail.items = [prompt];
  const rerender = await mountChat();
  detail.items = [prompt, reply("All of it")];
  await rerender();
  expect(replies()[0]?.querySelector(".prose")?.textContent).toBe("All of it");
});

it("keeps a chat's messages out of its steps, which stay closed", async () => {
  startTurn();
  detail.items = [
    prompt,
    {
      itemId: "run",
      turnId: "turn",
      completedAt: 2,
      item: {
        type: "command",
        command: "ls",
        description: null,
        cwd: "",
        status: "completed",
        exitCode: 0,
        output: "",
        outputTruncated: false,
      },
    },
    { ...reply("Looking around", false), itemId: "note", completedAt: 3 },
    { ...prompt, itemId: "steer", completedAt: 4, item: { type: "user_message", text: "Go on" } },
  ];
  await mountChat();
  const work = host.querySelector(".turn-work");
  expect(work?.querySelector("button")?.getAttribute("aria-expanded")).toBe("false");
  const bubbles = [...host.querySelectorAll(".conversation-turn > .message")];
  expect(bubbles.map((node) => node.querySelector(".prose")?.textContent)).toEqual([
    "Hi",
    "Looking around",
    "Go on",
  ]);
});

it("keeps a sent chat bubble in place as its turn is reported", async () => {
  detail.summary.session.state = "idle";
  const rerender = await mountChat();
  const sent = await sendMessage("Hi");
  const bubble = host.querySelector(".message-user");
  expect(bubble).not.toBeNull();
  const dots = replies()[0];
  expect(dots?.querySelector(".chat-dots")).not.toBeNull();
  await update(() => {
    sent.resolve({});
  });
  startTurn();
  await rerender();
  expect(host.querySelector(".message-user")).toBe(bubble);
  expect(replies()).toEqual([dots]);
});

it("doesn't go back to typing dots after a chat's final reply", async () => {
  startTurn();
  detail.items = [prompt, reply("That's all")];
  await mountChat();
  await act(() => new Promise((resolve) => setTimeout(resolve, 1700)));
  expect(replies()).toHaveLength(1);
});

it.each(["", " \n"])("leaves out a chat's finished reply with no words (%j)", async (text) => {
  startTurn();
  detail.items = [prompt, reply(text)];
  detail.turns = [
    { turnId: "turn", status: "completed", startedAt: 1, completedAt: 3, error: null },
  ];
  detail.summary.session.state = "idle";
  detail.summary.session.currentTurnId = null;
  await mountChat();
  expect(replies()).toEqual([]);

  detail.items = [prompt, { ...reply("Here it is"), itemId: "real" }, reply(text)];
  await mountChat();
  expect(replies().map((node) => node.querySelector(".prose")?.textContent)).toEqual([
    "Here it is",
  ]);
  expect(host.querySelector(".chat-dots")).toBeNull();
});

it.each([
  ["takes the cursor when it's still in the new chat", "chat", true],
  ["takes the cursor when it's nowhere", "nothing", true],
  ["leaves the cursor where someone is typing outside the chat", "outside", false],
] as const)("%s", async (_label, place, takes) => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  const newChat = document.createElement("div");
  const inChat = document.createElement("textarea");
  newChat.append(inChat);
  const outside = document.createElement("textarea");
  document.body.append(newChat, outside);
  try {
    inChat.focus();
    handOff("session", newChat);
    // The session's view can come much later than the hand-off.
    if (place === "outside") outside.focus();
    else if (place === "nothing") inChat.blur();
    await mountChat();
    expect(composer.autoFocus).toBe(takes);
  } finally {
    newChat.remove();
    outside.remove();
  }
});

it("hides the typing dots while a chat waits on the person", async () => {
  startTurn();
  detail.summary.session.state = "waiting_for_approval";
  await mountChat();
  expect(host.querySelector(".chat-dots")).toBeNull();
});

it("keeps a finished message on screen as its record replaces its live text", async () => {
  startTurn();
  await update(() => {
    root.unmount();
  });
  fromCache = true;
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  client.setQueryData(queryKeys.session("session"), { ...detail });
  const play = stubFrames();
  await mountSession(undefined, client);
  await update(() => onSessionEvent?.({ type: "agent_delta", itemId: "message", delta: "Hello" }));
  await play(16);
  const shown = () =>
    [...host.querySelectorAll(".message")].filter((node) => node.textContent.includes("Hello"));
  expect(shown()).toHaveLength(1);
  expect(host.querySelector(".message-streaming")).not.toBeNull();
  act(() => {
    onSessionEvent?.({ type: "item_completed", record: reply("Hello") });
  });
  // The live text stays until the view has the record.
  expect(shown()).toHaveLength(1);
  await update(() => undefined);
  expect(host.querySelector(".message-streaming")).toBeNull();
  expect(shown()).toHaveLength(1);
  client.clear();
});

it("does not re-render settled turns when an item completes in the active turn", async () => {
  await update(() => {
    root.unmount();
  });
  fromCache = true;
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  const multiTurn: SessionDetail = {
    ...detail,
    turns: [
      { turnId: "turn-1", status: "completed", startedAt: 1, completedAt: 10, error: null },
      { turnId: "turn-2", status: "completed", startedAt: 20, completedAt: 30, error: null },
      { turnId: "turn-3", status: "in_progress", startedAt: 40, completedAt: null, error: null },
    ],
    items: [
      {
        itemId: "p1",
        turnId: "turn-1",
        completedAt: 2,
        item: { type: "user_message", text: "One" },
      },
      {
        itemId: "a1",
        turnId: "turn-1",
        completedAt: 9,
        item: { type: "agent_message", text: "Done 1", finalAnswer: true },
      },
      {
        itemId: "p2",
        turnId: "turn-2",
        completedAt: 21,
        item: { type: "user_message", text: "Two" },
      },
      {
        itemId: "a2",
        turnId: "turn-2",
        completedAt: 29,
        item: { type: "agent_message", text: "Done 2", finalAnswer: true },
      },
      {
        itemId: "p3",
        turnId: "turn-3",
        completedAt: 41,
        item: { type: "user_message", text: "Three" },
      },
      {
        itemId: "t3-early",
        turnId: "turn-3",
        completedAt: 42,
        item: { type: "tool_call", name: "read_file", detail: "src/early.ts", status: "completed" },
      },
      {
        itemId: "t3-reason",
        turnId: "turn-3",
        completedAt: 43,
        item: { type: "reasoning", summary: "Checking next file." },
      },
    ],
    summary: {
      ...detail.summary,
      session: { ...detail.summary.session, state: "working", currentTurnId: "turn-3" },
    },
  };
  client.setQueryData(queryKeys.session("session"), multiTurn);
  const changeTotalsSpy = vi.spyOn(transcript, "changeTotals");
  const describeSpy = vi.spyOn(transcript, "describeActivity");
  try {
    await mountSession([multiTurn.summary.session], client);
    changeTotalsSpy.mockClear();
    describeSpy.mockClear();
    composerRender.mockClear();

    await update(() => {
      onSessionEvent?.({
        type: "item_completed",
        record: {
          itemId: "t3-call",
          turnId: "turn-3",
          completedAt: 44,
          item: { type: "tool_call", name: "read_file", detail: "src/app.ts", status: "completed" },
        },
      });
    });

    // Only the active turn (turn-3) and its new tool group should render; settled turns, earlier groups, and composer stay skipped.
    expect(changeTotalsSpy).toHaveBeenCalledTimes(1);
    expect(describeSpy).toHaveBeenCalledTimes(1);
    expect(composerRender).not.toHaveBeenCalled();
  } finally {
    changeTotalsSpy.mockRestore();
    describeSpy.mockRestore();
    client.clear();
  }
});

it("defers building collapsed turn activity groups until opened", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn-1", status: "completed", startedAt: 1, completedAt: 10, error: null },
  ];
  detail.items = [
    {
      itemId: "p1",
      turnId: "turn-1",
      completedAt: 2,
      item: { type: "user_message", text: "Check" },
    },
    {
      itemId: "c1",
      turnId: "turn-1",
      completedAt: 4,
      item: { type: "tool_call", name: "read_file", detail: "src/a.ts", status: "completed" },
    },
    {
      itemId: "c2",
      turnId: "turn-1",
      completedAt: 5,
      item: { type: "tool_call", name: "read_file", detail: "src/b.ts", status: "completed" },
    },
    {
      itemId: "a1",
      turnId: "turn-1",
      completedAt: 9,
      item: { type: "agent_message", text: "Checked.", finalAnswer: true },
    },
  ];
  detail.summary.session.state = "idle";
  detail.summary.session.currentTurnId = null;
  const describeSpy = vi.spyOn(transcript, "describeActivity");
  try {
    await mountSession();
    expect(describeSpy).not.toHaveBeenCalled();

    const toggle = host.querySelector<HTMLButtonElement>(".turn-work button");
    expect(toggle).not.toBeNull();
    await update(() => {
      toggle?.click();
    });
    expect(describeSpy).toHaveBeenCalledTimes(1);
    expect(host.querySelector(".activity-group")?.textContent).toContain("Used 2 tools");
  } finally {
    describeSpy.mockRestore();
  }
});

it("does not re-evaluate settled tool groups on streaming frames", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn-1", status: "in_progress", startedAt: 1, completedAt: null, error: null },
  ];
  detail.items = [
    {
      itemId: "p1",
      turnId: "turn-1",
      completedAt: 2,
      item: { type: "user_message", text: "Work" },
    },
    {
      itemId: "c1",
      turnId: "turn-1",
      completedAt: 4,
      item: { type: "tool_call", name: "read_file", detail: "src/a.ts", status: "completed" },
    },
  ];
  detail.summary.session.state = "working";
  detail.summary.session.currentTurnId = "turn-1";
  const play = stubFrames();
  const describeSpy = vi.spyOn(transcript, "describeActivity");
  try {
    await mountSession();
    expect(describeSpy).toHaveBeenCalledTimes(1);
    describeSpy.mockClear();

    for (const chunk of ["Hello ", "from ", "streaming ", "agent."]) {
      await update(() => onSessionEvent?.({ type: "agent_delta", itemId: "msg", delta: chunk }));
      await play(16);
    }

    expect(host.querySelector(".message-streaming")?.textContent).toContain(
      "Hello from streaming agent.",
    );
    expect(describeSpy).not.toHaveBeenCalled();
  } finally {
    describeSpy.mockRestore();
  }
});

it("does not re-render the transcript when typing in the composer", async () => {
  await update(() => {
    root.unmount();
  });
  detail.turns = [
    { turnId: "turn-1", status: "completed", startedAt: 1, completedAt: 10, error: null },
  ];
  detail.items = [
    { itemId: "p1", turnId: "turn-1", completedAt: 2, item: { type: "user_message", text: "Hi" } },
    {
      itemId: "a1",
      turnId: "turn-1",
      completedAt: 9,
      item: { type: "agent_message", text: "Hello", finalAnswer: true },
    },
  ];
  detail.summary.session.state = "idle";
  detail.summary.session.currentTurnId = null;
  const startsNewSittingSpy = vi.spyOn(format, "startsNewSitting");
  try {
    await mountSession();
    startsNewSittingSpy.mockClear();

    for (const text of ["a", "ab", "abc"]) {
      await update(() => {
        composer.onTextChange(text);
      });
    }

    expect(composer.text).toBe("abc");
    expect(startsNewSittingSpy).not.toHaveBeenCalled();
  } finally {
    await update(() => {
      composer.onTextChange("");
    });
    startsNewSittingSpy.mockRestore();
  }
});

it("clears stale live streaming text and running tools when a turn ends", async () => {
  await update(() => {
    root.unmount();
  });
  fromCache = true;
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  const setDetail = (next: SessionDetail) => {
    client.setQueryData(queryKeys.session("session"), next);
  };
  setDetail({
    ...detail,
    turns: [
      { turnId: "turn-1", status: "in_progress", startedAt: 1, completedAt: null, error: null },
    ],
    summary: {
      ...detail.summary,
      session: { ...detail.summary.session, state: "working", currentTurnId: "turn-1" },
    },
  });
  const play = stubFrames();
  await mountSession(undefined, client);
  await update(() => {
    onSessionEvent?.({
      type: "agent_delta",
      itemId: "orphan-msg",
      delta: "Orphaned output from turn 1",
    });
    onSessionEvent?.({
      type: "item_started",
      itemId: "orphan-cmd",
      item: {
        type: "command",
        command: "stale-watch",
        description: null,
        cwd: "/",
        status: "in_progress",
        exitCode: null,
        output: "",
        outputTruncated: false,
      },
    });
  });
  await play(16);
  expect(host.textContent).toContain("Orphaned output from turn 1");
  expect(host.textContent).toContain("stale-watch");

  // Turn 1 settles without item_completed for those live entries.
  await update(() => {
    setDetail({
      ...detail,
      turns: [{ turnId: "turn-1", status: "completed", startedAt: 1, completedAt: 5, error: null }],
      summary: {
        ...detail.summary,
        session: { ...detail.summary.session, state: "idle", currentTurnId: null },
      },
    });
  });

  // Turn 2 starts: nothing from turn 1's live buffer may flash into turn 2.
  await update(() => {
    setDetail({
      ...detail,
      turns: [
        { turnId: "turn-1", status: "completed", startedAt: 1, completedAt: 5, error: null },
        { turnId: "turn-2", status: "in_progress", startedAt: 10, completedAt: null, error: null },
      ],
      summary: {
        ...detail.summary,
        session: { ...detail.summary.session, state: "working", currentTurnId: "turn-2" },
      },
    });
  });
  expect(host.textContent).not.toContain("Orphaned output from turn 1");
  expect(host.textContent).not.toContain("stale-watch");
  client.clear();
});
