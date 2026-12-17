// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { SessionSummary } from "../bindings/SessionSummary";
import { useLiveEdits } from "./useLiveEdits";

const streamCode = vi.fn(() =>
  Promise.resolve({
    scope: { type: "branch" as const },
    files: [],
    unlistedComments: [],
    reviews: [],
    commits: [],
    staging: { stagedPaths: [], unstagedPaths: [] },
    turn: null,
  }),
);
const attachSession = vi.fn(() => Promise.resolve(1));
const detachSession = vi.fn(() => Promise.resolve());

vi.mock("../api", () => ({
  backend: {
    streamCode: (...args: Parameters<typeof streamCode>) => streamCode(...args),
    attachSession: (...args: Parameters<typeof attachSession>) => attachSession(...args),
    detachSession: (...args: Parameters<typeof detachSession>) => detachSession(...args),
  },
}));

const workingSession: SessionSummary = {
  lastMessage: null,
  changedFiles: [],
  commandsRun: 0,
  turns: 1,
  pendingApprovals: 0,
  reviewed: false,
  session: {
    id: "session-1",
    streamId: "stream-1",
    environmentId: "env-1",
    provider: "codex",
    executionPolicy: { kind: "ordinary" },
    providerThreadId: "thread-1",
    title: "Build",
    brief: "",
    state: "working",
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

let hidden = false;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot> | undefined;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.useFakeTimers();
  hidden = false;
  Object.defineProperty(document, "hidden", {
    configurable: true,
    get: () => hidden,
  });
  host = document.createElement("div");
  document.body.append(host);
});

afterEach(async () => {
  if (root) {
    const mounted = root;
    await act(async () => {
      mounted.unmount();
      await Promise.resolve();
    });
    root = undefined;
  }
  host.remove();
  streamCode.mockClear();
  attachSession.mockClear();
  detachSession.mockClear();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("skips worktree polling and session attachment when disabled while still reporting active", async () => {
  const client = new QueryClient();
  let lastActive = false;
  function Probe({ enabled }: { enabled: boolean }) {
    const live = useLiveEdits("stream-1", [workingSession], enabled);
    lastActive = live.active;
    return null;
  }
  root = createRoot(host);
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled={false} />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(10_000);
  });
  expect(lastActive).toBe(true);
  expect(streamCode).not.toHaveBeenCalled();
  expect(attachSession).not.toHaveBeenCalled();

  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(1);
  expect(attachSession).toHaveBeenCalledTimes(1);
  client.clear();
});

it("pauses worktree polling while the document is hidden and resumes on visibility", async () => {
  const client = new QueryClient();
  function Probe() {
    useLiveEdits("stream-1", [workingSession], true);
    return null;
  }
  root = createRoot(host);
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(1);

  hidden = true;
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(30_000);
  });
  expect(streamCode).toHaveBeenCalledTimes(1);

  hidden = false;
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(2);
  client.clear();
});
