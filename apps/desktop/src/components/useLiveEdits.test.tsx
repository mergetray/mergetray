// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { CodeFile } from "../bindings/CodeFile";
import type { SessionEvent } from "../bindings/SessionEvent";
import type { SessionSummary } from "../bindings/SessionSummary";
import type { StreamCode } from "../bindings/StreamCode";
import { streamCodeQuery } from "../api/queries";
import { useLiveEdits } from "./useLiveEdits";

function makeStreamCode(
  files: CodeFile[],
  options: { baseCommit?: string; operationInProgress?: boolean } = {},
): StreamCode {
  return {
    branch: "feature",
    baseBranch: "main",
    baseCommit: options.baseCommit ?? "abc123",
    commits: [],
    uncommittedFiles: files.length,
    stagedFiles: 0,
    unstagedFiles: files.length,
    untrackedFiles: 0,
    files,
    excludedPaths: [],
    lastTurn: null,
    reviews: [],
    openComments: 0,
    unlistedComments: [],
    operationInProgress: options.operationInProgress ?? false,
    merged: null,
  };
}

function makeFile(path: string, text: string, conflicted = false): CodeFile {
  return {
    path,
    oldPath: null,
    isNew: false,
    staging: "unstaged",
    binary: false,
    conflicted,
    additions: 1,
    deletions: 0,
    hunks: [
      {
        header: "@@ -1,1 +1,1 @@",
        lines: [{ kind: "addition", oldLine: null, newLine: 1, text }],
      },
    ],
    comments: [],
  };
}

const streamCode = vi.fn<() => Promise<StreamCode>>(() => Promise.resolve(makeStreamCode([])));
let sessionListener: ((event: SessionEvent) => void) | undefined;
const attachSession = vi.fn((_id: string, listener: (event: SessionEvent) => void) => {
  sessionListener = listener;
  return Promise.resolve(1);
});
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
  planning: false,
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
  streamCode.mockReset();
  streamCode.mockImplementation(() => Promise.resolve(makeStreamCode([])));
  attachSession.mockClear();
  detachSession.mockClear();
  sessionListener = undefined;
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

it("runs a deferred completion-triggered read when visible after the session becomes idle", async () => {
  const client = new QueryClient();
  const edited = makeStreamCode([makeFile("src/a.ts", "const a = 1;")]);
  streamCode.mockResolvedValueOnce(makeStreamCode([])).mockResolvedValueOnce(edited);

  let latestEdits: ReturnType<typeof useLiveEdits>["edits"] = [];
  function Probe({ sessions }: { sessions: SessionSummary[] }) {
    const live = useLiveEdits("stream-1", sessions, true);
    latestEdits = live.edits;
    return null;
  }
  root = createRoot(host);
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe sessions={[workingSession]} />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(1);

  // Hide window, receive a completion-triggered turn_diff, then session finishes.
  hidden = true;
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    sessionListener?.({
      type: "item_completed",
      record: {
        itemId: "diff-1",
        turnId: "turn-1",
        completedAt: 1,
        item: { type: "turn_diff", changes: [] },
      },
    });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(1);

  const idleSession: SessionSummary = {
    ...workingSession,
    session: { ...workingSession.session, state: "idle", currentTurnId: null },
  };
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe sessions={[idleSession]} />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(1);

  // Returning to the window runs the pending completion read once.
  hidden = false;
  await act(async () => {
    document.dispatchEvent(new Event("visibilitychange"));
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(streamCode).toHaveBeenCalledTimes(2);
  expect(latestEdits.some((edit) => edit.path === "src/a.ts")).toBe(true);
  client.clear();
});

it("clears in-progress file marks when observation stops", async () => {
  const client = new QueryClient();
  let latestEdits: ReturnType<typeof useLiveEdits>["edits"] = [];
  function Probe({ enabled }: { enabled: boolean }) {
    const live = useLiveEdits("stream-1", [workingSession], enabled);
    latestEdits = live.edits;
    return null;
  }
  root = createRoot(host);
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  await act(async () => {
    sessionListener?.({
      type: "item_started",
      itemId: "fc-1",
      item: {
        type: "file_change",
        status: "in_progress",
        changes: [{ path: "src/app.ts", kind: "update", additions: 0, deletions: 0, diff: null }],
      },
    });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(latestEdits).toHaveLength(1);
  expect(latestEdits[0]?.status).toBe("in_progress");

  // Closing the Code panel disables observation and reconciles in-progress marks.
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled={false} />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(latestEdits).toHaveLength(0);
  client.clear();
});

it("ignores a late worktree read from a superseded observation", async () => {
  const client = new QueryClient();
  const branchKey = streamCodeQuery("stream-1", { type: "branch" }).queryKey;
  let resolveOld: ((value: StreamCode) => void) | undefined;
  const stale = makeStreamCode([makeFile("src/stale.ts", "stale")]);
  const fresh = makeStreamCode([makeFile("src/fresh.ts", "fresh")]);

  streamCode
    // Observation 1 baseline
    .mockResolvedValueOnce(makeStreamCode([]))
    // Observation 1 in-flight poll that resolves late
    .mockImplementationOnce(
      () =>
        new Promise<StreamCode>((resolve) => {
          resolveOld = resolve;
        }),
    )
    // Observation 2 baseline
    .mockResolvedValueOnce(makeStreamCode([]))
    // Observation 2 fresh read
    .mockResolvedValueOnce(fresh);

  function Probe({ enabled }: { enabled: boolean }) {
    useLiveEdits("stream-1", [workingSession], enabled);
    return null;
  }
  root = createRoot(host);
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  // Trigger second read in observation 1 (leaves it in-flight).
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(resolveOld).toBeDefined();

  // Disable then re-enable observation -> starts observation 2.
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled={false} />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe enabled />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(0);
  });
  // Trigger observation 2's fresh diff write.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(client.getQueryData(branchKey)).toEqual(fresh);

  // Now the superseded observation 1 read resolves late — must NOT overwrite fresh data.
  await act(async () => {
    resolveOld?.(stale);
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(client.getQueryData(branchKey)).toEqual(fresh);
  client.clear();
});

it("skips worktree polling and session attachment for merge conflict and branch update tasks", async () => {
  const client = new QueryClient();
  const conflictSession: SessionSummary = {
    ...workingSession,
    session: {
      ...workingSession.session,
      task: {
        kind: "definition",
        number: 215,
        definitionId: "def-1",
        purpose: "resolve_merge_conflicts",
        snapshot: null,
        commentIds: [],
      },
    },
  };
  let latestEdits: ReturnType<typeof useLiveEdits>["edits"] = [];
  function Probe() {
    const live = useLiveEdits("stream-1", [conflictSession], true);
    latestEdits = live.edits;
    return null;
  }
  root = createRoot(host);
  await act(async () => {
    root?.render(
      <QueryClientProvider client={client}>
        <Probe />
      </QueryClientProvider>,
    );
    await vi.advanceTimersByTimeAsync(10_000);
  });
  expect(streamCode).not.toHaveBeenCalled();
  expect(attachSession).not.toHaveBeenCalled();
  expect(latestEdits).toEqual([]);
  client.clear();
});

it("pauses animations during a git merge conflict and resumes cleanly without animating the merge", async () => {
  const client = new QueryClient();
  const branchKey = streamCodeQuery("stream-1", { type: "branch" }).queryKey;
  const before = makeStreamCode([makeFile("src/ours.ts", "ours v1")], {
    baseCommit: "base-1",
    operationInProgress: false,
  });
  const conflicted = makeStreamCode(
    [makeFile("src/ours.ts", "<<<<<<< HEAD", true), makeFile("src/other.ts", "noise")],
    { baseCommit: "base-1", operationInProgress: true },
  );
  const stagedMerge = makeStreamCode([makeFile("src/ours.ts", "resolved")], {
    baseCommit: "base-1",
    operationInProgress: true,
  });
  const merged = makeStreamCode([makeFile("src/ours.ts", "resolved")], {
    baseCommit: "base-2",
    operationInProgress: false,
  });
  const followUp = makeStreamCode(
    [makeFile("src/ours.ts", "resolved"), makeFile("src/new.ts", "after merge")],
    { baseCommit: "base-2", operationInProgress: false },
  );

  streamCode
    .mockResolvedValueOnce(before)
    .mockResolvedValueOnce(conflicted)
    .mockResolvedValueOnce(stagedMerge)
    .mockResolvedValueOnce(merged)
    .mockResolvedValueOnce(followUp);

  let latestEdits: ReturnType<typeof useLiveEdits>["edits"] = [];
  function Probe() {
    const live = useLiveEdits("stream-1", [workingSession], true);
    latestEdits = live.edits;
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
  expect(latestEdits).toEqual([]);

  // Merge hits conflicts: no animations queued, query data still updates.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(latestEdits).toEqual([]);
  expect(client.getQueryData(branchKey)).toEqual(conflicted);

  // Edit tool events while paused do not add in-progress marks.
  await act(async () => {
    sessionListener?.({
      type: "item_started",
      itemId: "fc-conflict",
      item: {
        type: "file_change",
        status: "in_progress",
        changes: [{ path: "src/ours.ts", kind: "update", additions: 0, deletions: 0, diff: null }],
      },
    });
    await vi.advanceTimersByTimeAsync(0);
  });
  expect(latestEdits).toEqual([]);

  // Conflict staged, MERGE_HEAD still present: still paused, no animations.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(latestEdits).toEqual([]);
  expect(client.getQueryData(branchKey)).toEqual(stagedMerge);

  // Merge committed: snaps to post-merge state without animating.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(4000);
  });
  expect(latestEdits).toEqual([]);
  expect(client.getQueryData(branchKey)).toEqual(merged);

  // Subsequent normal edit on the new base animates as usual.
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(latestEdits.map((edit) => edit.path)).toEqual(["src/new.ts"]);
  client.clear();
});

it("snaps without animating when baseCommit changes between polls", async () => {
  const client = new QueryClient();
  const branchKey = streamCodeQuery("stream-1", { type: "branch" }).queryKey;
  const before = makeStreamCode([makeFile("src/a.ts", "v1")], {
    baseCommit: "base-1",
    operationInProgress: false,
  });
  const afterFastMerge = makeStreamCode([makeFile("src/a.ts", "v2")], {
    baseCommit: "base-2",
    operationInProgress: false,
  });
  streamCode.mockResolvedValueOnce(before).mockResolvedValueOnce(afterFastMerge);

  let latestEdits: ReturnType<typeof useLiveEdits>["edits"] = [];
  function Probe() {
    const live = useLiveEdits("stream-1", [workingSession], true);
    latestEdits = live.edits;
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
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(latestEdits).toEqual([]);
  expect(client.getQueryData(branchKey)).toEqual(afterFastMerge);
  client.clear();
});

it("clears queued typing animations if a git operation starts mid-animation", async () => {
  const client = new QueryClient();
  const initial = makeStreamCode([], { baseCommit: "base-1", operationInProgress: false });
  const edited = makeStreamCode([makeFile("src/a.ts", "export const x = 1;")], {
    baseCommit: "base-1",
    operationInProgress: false,
  });
  const merging = makeStreamCode([makeFile("src/a.ts", "<<<<<<< HEAD", true)], {
    baseCommit: "base-1",
    operationInProgress: true,
  });
  streamCode
    .mockResolvedValueOnce(initial)
    .mockResolvedValueOnce(edited)
    .mockResolvedValueOnce(merging);

  let latestEdits: ReturnType<typeof useLiveEdits>["edits"] = [];
  function Probe() {
    const live = useLiveEdits("stream-1", [workingSession], true);
    latestEdits = live.edits;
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
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(latestEdits).toHaveLength(1);

  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000);
  });
  expect(latestEdits).toEqual([]);
  client.clear();
});
