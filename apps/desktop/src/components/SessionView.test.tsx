// @vitest-environment happy-dom
import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Action } from "../bindings/Action";
import type { SessionDetail } from "../bindings/SessionDetail";
import type { SessionEvent } from "../bindings/SessionEvent";
import type { SessionComposer } from "./SessionComposer";
import { pendingMessages } from "../lib/pendingMessages";
import { queryKeys } from "../api/queries";
import { SessionView } from "./SessionView";

const mutate = vi.fn<(action: Action) => void>();
const mutateAsync = vi.fn<(action: Action) => Promise<unknown>>();
let onSessionEvent: ((event: SessionEvent) => void) | undefined;
vi.mock("../api", () => ({
  backend: {
    attachSession: vi.fn((_id: string, listener: (event: SessionEvent) => void) => {
      onSessionEvent = listener;
      return Promise.resolve(1);
    }),
    detachSession: vi.fn(),
  },
}));
vi.mock("../api/queries", async (original) => ({
  ...(await original<typeof import("../api/queries")>()),
  useSessionDetail: () => ({ data: detail, isSuccess: true, isPending: false, isError: false }),
  useDispatch: () => ({ mutate, mutateAsync, isPending: false }),
}));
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
  readSources: [],
  unreadSources: [],
  terminal: null,
  items: [],
  turns: [],
  approvals: [],
  queuedMessages: [],
  taskResult: null,
  suggestion: null,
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
const scroll = (value: number) => {
  scroller.scrollTop = value;
  scroller.dispatchEvent(new Event("scroll"));
};

async function mountSession(sessions = [detail.summary.session], client = new QueryClient()) {
  root = createRoot(host);
  await update(() => {
    root.render(
      <QueryClientProvider client={client}>
        <SessionView
          sessionId="session"
          sessions={sessions}
          reviewCode={null}
          onShowComment={() => undefined}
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
  detail.summary.session.provider = "codex";
  detail.summary.session.state = "working";
  detail.summary.session.currentTurnId = null;
  mutate.mockReset();
  mutateAsync.mockReset();
  composerRender.mockClear();
  onSessionEvent = undefined;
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
