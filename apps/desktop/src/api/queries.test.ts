// @vitest-environment happy-dom
import { act, createElement, useEffect, useState, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import {
  MutationObserver,
  QueryClient,
  QueryClientProvider,
  QueryObserver,
} from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import type { ModelOption } from "../bindings/ModelOption";
import type { Settings } from "../bindings/Settings";
import type { Stream } from "../bindings/Stream";
import type { Backend } from "./backend";
import {
  dispatchOptions,
  GIT_REFRESH_MS,
  MODELS_STALE_MS,
  queryKeys,
  requestStateRefresh,
  useConnectRemoteHost,
  useDisconnectRemoteHost,
  useDispatch,
  useModels,
  usePairRemoteHost,
  useSnoozeWakeups,
  useStateChangeSubscription,
  useStreamDetail,
} from "./queries";
import { pendingActions } from "./optimistic";
import { actionFeedback } from "./actionFeedback";

const dispatch = vi.hoisted(() => vi.fn<Backend["dispatch"]>());
const streamDetail = vi.hoisted(() => vi.fn<Backend["streamDetail"]>());
const listModels = vi.hoisted(() => vi.fn<Backend["listModels"]>());
const onStateChanged = vi.hoisted(() => vi.fn<Backend["onStateChanged"]>());
const onStreamGitChanged = vi.hoisted(() => vi.fn<Backend["onStreamGitChanged"]>());
const onStreamFilesChanged = vi.hoisted(() => vi.fn<Backend["onStreamFilesChanged"]>());
const onRemoteConnectionChanged = vi.hoisted(() => vi.fn<Backend["onRemoteConnectionChanged"]>());
const pairRemoteHost = vi.hoisted(() => vi.fn<Backend["pairRemoteHost"]>());
const connectRemoteHost = vi.hoisted(() => vi.fn<Backend["connectRemoteHost"]>());
const disconnectRemoteHost = vi.hoisted(() => vi.fn<Backend["disconnectRemoteHost"]>());
vi.mock("./index", async () => {
  const { mockBackend } = await import("./mock");
  const { apiErrorOf } = await import("./backend");
  return {
    backend: {
      ...mockBackend,
      dispatch,
      streamDetail,
      listModels,
      onStateChanged,
      onStreamGitChanged,
      onStreamFilesChanged,
      onRemoteConnectionChanged,
      pairRemoteHost,
      connectRemoteHost,
      disconnectRemoteHost,
    },
    apiErrorOf,
  };
});

let root: ReturnType<typeof createRoot> | undefined;
function mount(client: QueryClient, Probe: () => ReactNode, host = document.createElement("div")) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const mounted = createRoot(host);
  root = mounted;
  act(() => {
    mounted.render(createElement(QueryClientProvider, { client }, createElement(Probe)));
  });
}

afterEach(() => {
  act(() => root?.unmount());
  root = undefined;
  vi.unstubAllGlobals();
  dispatch.mockReset();
  streamDetail.mockReset();
  listModels.mockReset();
  onStateChanged.mockReset();
  onStreamGitChanged.mockReset();
  onStreamFilesChanged.mockReset();
  onRemoteConnectionChanged.mockReset();
  pairRemoteHost.mockReset();
  connectRemoteHost.mockReset();
  disconnectRemoteHost.mockReset();
  for (const entry of actionFeedback.snapshot()) actionFeedback.dismiss(entry.id);
  vi.useRealTimers();
});
const delay = (ms: number) =>
  new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });
const stream: Stream = {
  id: "a",
  title: "Before",
  intent: "",
  repositoryId: null,
  parentId: null,
  origin: "user",
  attention: "active",
  snoozedUntil: null,
  snoozedAt: null,
  snoozeScope: null,
  wokenAt: null,
  parentRelation: "work",
  closure: null,
  note: null,
  workType: null,
  deviceId: "mock-device",
  createdAt: 0,
  updatedAt: 0,
};

const settings: Settings = {
  defaultAgent: null,
  theme: "dark",
  colorVision: "standard",
  notificationsEnabled: true,
  notificationSound: true,
  notifyWhenFocused: false,
  activitySnoozeDays: 7,
  snoozeMorningHour: 8,
  alphaFeatures: [],
  launchTelemetry: "enabled",
  hiddenModels: [],
  modelSelections: [],
  approvalLevels: [],
  automaticStepLimit: 2,
  allowCrossStreamReadsMcp: false,
  allowCrossStreamOrchestrationMcp: false,
  allowWorkflowRunsMcp: false,
  allowWorkflowConfigurationMcp: false,
  allowAutomaticFullAccess: false,
  sessionReuse: [],
  workflowClassifier: null,
  oracle: null,
};

it("coalesces agent notifications and delivers changes arriving during a slow refresh", async () => {
  vi.useFakeTimers();
  const client = new QueryClient();
  let state = "working";
  const fetch = vi.fn(async () => {
    const snapshot = state;
    await delay(1000);
    return snapshot;
  });
  client.setQueryData(queryKeys.streams, "before");
  const query = new QueryObserver(client, {
    queryKey: queryKeys.streams,
    queryFn: fetch,
    staleTime: Infinity,
  });
  const stop = query.subscribe(() => undefined);
  for (let i = 0; i < 60; i++) requestStateRefresh(client);
  await vi.advanceTimersByTimeAsync(1000);
  expect(fetch).toHaveBeenCalledTimes(1);
  state = "needs approval";
  for (let i = 0; i < 60; i++) {
    requestStateRefresh(client);
    await vi.advanceTimersByTimeAsync(10);
  }
  expect(fetch).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(400);
  expect(client.getQueryData(queryKeys.streams)).toBe("working");
  await vi.advanceTimersByTimeAsync(2250);
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(client.getQueryData(queryKeys.streams)).toBe("needs approval");
  stop();
  client.clear();
});

it("inspects a worktree with git at most every ten seconds while an agent works", async () => {
  vi.useFakeTimers();
  const client = new QueryClient();
  client.setQueryData(queryKeys.environment("a"), "before");
  client.setQueryData(queryKeys.streams, "before");
  const inspect = vi.fn(() => Promise.resolve("inspected"));
  const streamsFetch = vi.fn(() => Promise.resolve("streams"));
  const environment = new QueryObserver(client, {
    queryKey: queryKeys.environment("a"),
    queryFn: inspect,
    staleTime: Infinity,
  });
  const streams = new QueryObserver(client, {
    queryKey: queryKeys.streams,
    queryFn: streamsFetch,
    staleTime: Infinity,
  });
  const stopEnvironment = environment.subscribe(() => undefined);
  const stopStreams = streams.subscribe(() => undefined);
  for (let i = 0; i < 100; i++) {
    requestStateRefresh(client);
    await vi.advanceTimersByTimeAsync(100);
  }
  expect(inspect).toHaveBeenCalledTimes(1);
  expect(streamsFetch.mock.calls.length).toBeGreaterThanOrEqual(9);
  stopEnvironment();
  stopStreams();
  client.clear();
});

it("keeps an optimistic action through delayed dispatch and revalidation, then clears it", async () => {
  vi.useFakeTimers();
  const action = { type: "set_attention", streamId: "a", change: { state: "done" } } as const;
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  dispatch.mockImplementationOnce(async () => {
    await delay(1000);
    return { type: "attention_set", stream: { ...stream, attention: "done" } };
  });
  client.setQueryData(queryKeys.streams, ["before"]);
  const query = new QueryObserver(client, {
    queryKey: queryKeys.streams,
    queryFn: async () => {
      await delay(2000);
      return ["after"];
    },
    staleTime: Infinity,
  });
  const stop = query.subscribe(() => undefined);
  const mutation = new MutationObserver(client, dispatchOptions(client));
  const result = mutation.mutate(action);
  await vi.advanceTimersByTimeAsync(0);
  expect(pendingActions.snapshot()).toEqual([action]);
  // A stale state-change refresh must not drop the overlay.
  client.setQueryData(queryKeys.streams, ["before"]);
  expect(pendingActions.snapshot()).toEqual([action]);
  await vi.advanceTimersByTimeAsync(1000);
  expect(query.getCurrentResult().isFetching).toBe(true);
  expect(mutation.getCurrentResult().status).toBe("success");
  expect(pendingActions.snapshot()).toEqual([action]);
  await vi.advanceTimersByTimeAsync(2000);
  await result;
  expect(client.getQueryData(queryKeys.streams)).toEqual(["after"]);
  expect(pendingActions.snapshot()).toEqual([]);
  stop();
  client.clear();
});

it("reverts a failed edit immediately without removing another pending action", async () => {
  vi.useFakeTimers();
  const client = new QueryClient();
  dispatch
    .mockImplementationOnce(async () => {
      await delay(1000);
      throw new Error("Dispatch failed");
    })
    .mockImplementationOnce(async () => {
      await delay(3000);
      return { type: "stream_edited", stream: { ...stream, id: "b", title: "New" } };
    });
  const first = new MutationObserver(client, dispatchOptions(client));
  const second = new MutationObserver(client, dispatchOptions(client));
  const edit = { type: "edit_stream", streamId: "b", title: "New", intent: null } as const;
  const failed = first
    .mutate({ type: "end_session", sessionId: "session" })
    .catch((error: unknown) => error);
  const succeeded = second.mutate(edit);
  await vi.advanceTimersByTimeAsync(0);
  expect(pendingActions.snapshot()).toHaveLength(2);
  await vi.advanceTimersByTimeAsync(1000);
  expect(await failed).toEqual(new Error("Dispatch failed"));
  expect(pendingActions.snapshot()).toEqual([edit]);
  await vi.advanceTimersByTimeAsync(2000);
  await succeeded;
  expect(pendingActions.snapshot()).toEqual([]);
  client.clear();
});

it("serializes model saves through refresh and awaits settlement on success and failure", async () => {
  vi.useFakeTimers();
  const client = new QueryClient();
  const first = { type: "set_settings", settings } as const;
  const second: typeof first = {
    type: "set_settings",
    settings: { ...settings, hiddenModels: [{ provider: "codex", model: "model" }] },
  };
  const failed = new Error("Could not save model settings");
  dispatch
    .mockResolvedValueOnce({ type: "settings_saved", settings })
    .mockRejectedValueOnce(failed);

  client.setQueryData(queryKeys.settings, settings);
  const stop = new QueryObserver(client, {
    queryKey: queryKeys.settings,
    staleTime: Infinity,
    queryFn: async () => {
      await delay(100);
      return settings;
    },
  }).subscribe(() => undefined);
  const onSettled = vi.fn(async () => {
    await delay(100);
  });
  const onError = vi.fn();
  function Probe() {
    const { mutateAsync } = useDispatch(onError, { scope: { id: "model-visibility" }, onSettled });
    useEffect(() => {
      void mutateAsync(first);
      void mutateAsync(second).catch(() => undefined);
    }, [mutateAsync]);
    return null;
  }
  mount(client, Probe);
  try {
    await act(() => vi.advanceTimersByTimeAsync(50));
    expect(dispatch.mock.calls).toEqual([[first]]);
    expect(onSettled).not.toHaveBeenCalled();

    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(onSettled).toHaveBeenCalledTimes(1);
    expect(pendingActions.snapshot()).toEqual([second]);
    expect(dispatch.mock.calls).toEqual([[first]]);

    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(dispatch.mock.calls).toEqual([[first], [second]]);
    expect(onError).toHaveBeenCalledExactlyOnceWith(failed);
    expect(onSettled).toHaveBeenCalledTimes(1);

    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(onSettled).toHaveBeenCalledTimes(2);
    expect(pendingActions.snapshot()).toEqual([]);
    expect(client.isMutating()).toBe(1);

    await act(() => vi.advanceTimersByTimeAsync(100));
    expect(client.isMutating()).toBe(0);
    expect(onSettled).toHaveBeenCalledTimes(2);
  } finally {
    stop();
    client.clear();
  }
});

it("does not poll streamDetail every 15 seconds while focused", async () => {
  const { mockBackend } = await import("./mock");
  const streams = await mockBackend.listStreams();
  const target = streams.find((entry) => entry.stream.repositoryId !== null);
  expect(target).toBeDefined();
  if (target === undefined) return;
  const streamId = target.stream.id;
  const fixture = await mockBackend.streamDetail(streamId);
  vi.useFakeTimers();
  vi.spyOn(document, "hasFocus").mockReturnValue(true);
  const localFixture = {
    ...fixture,
    pullRequest: null,
    environment: fixture.environment ?? {
      environment: {
        id: "env-1",
        streamId,
        repositoryId: target.stream.repositoryId,
        kind: "worktree" as const,
        path: "/tmp/worktree",
        branch: "mergetray/test",
        baseRef: "origin/main",
        baseCommit: "abc123",
        state: "active" as const,
        createdAt: 0,
        retiredAt: null,
      },
      health: { state: "ready" as const },
    },
  };
  streamDetail.mockResolvedValue(localFixture);

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  function Probe() {
    useStreamDetail(streamId);
    return null;
  }
  mount(client, Probe);
  try {
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(streamDetail).toHaveBeenCalledTimes(1);

    await act(() => vi.advanceTimersByTimeAsync(GIT_REFRESH_MS * 3));
    expect(streamDetail).toHaveBeenCalledTimes(1);
  } finally {
    client.clear();
  }
});

it("re-reads a stream's diff as soon as the Design tab writes to its files", async () => {
  let wrote: (streamId: string) => void = () => undefined;
  onStateChanged.mockResolvedValue(() => undefined);
  onStreamGitChanged.mockResolvedValue(() => undefined);
  onRemoteConnectionChanged.mockResolvedValue(() => undefined);
  onStreamFilesChanged.mockImplementation((listener) => {
    wrote = listener;
    return Promise.resolve(() => undefined);
  });
  const client = new QueryClient();
  const keys = [
    queryKeys.streamCode("a", { type: "branch" }),
    queryKeys.streamCode("a", { type: "uncommitted" }),
    queryKeys.environment("a"),
    queryKeys.streamCode("b", { type: "branch" }),
  ];
  for (const key of keys) client.setQueryData(key, null);
  mount(client, () => {
    useStateChangeSubscription();
    return null;
  });
  await act(() => delay(0));
  act(() => {
    wrote("a");
  });
  expect(keys.map((key) => client.getQueryState(key)?.isInvalidated)).toEqual([
    true,
    true,
    true,
    false,
  ]);
});

it("invalidates only the affected stream immediately when onStreamGitChanged fires", async () => {
  onStreamFilesChanged.mockResolvedValue(() => undefined);
  onRemoteConnectionChanged.mockResolvedValue(() => undefined);
  vi.useFakeTimers();
  let emitGitChanged: ((streamId: string) => void) | undefined;
  onStateChanged.mockResolvedValue(() => undefined);
  onStreamGitChanged.mockImplementation((listener) => {
    emitGitChanged = listener;
    return Promise.resolve(() => {
      emitGitChanged = undefined;
    });
  });

  const client = new QueryClient();
  const streamA = vi.fn(() => Promise.resolve("stream-a"));
  const streamB = vi.fn(() => Promise.resolve("stream-b"));
  const envA = vi.fn(() => Promise.resolve("env-a"));
  const streamsFetch = vi.fn(() => Promise.resolve("streams"));
  client.setQueryData(queryKeys.stream("a"), "before-a");
  client.setQueryData(queryKeys.stream("b"), "before-b");
  client.setQueryData(queryKeys.environment("a"), "before-env");
  client.setQueryData(queryKeys.streams, "before-streams");

  const stops = [
    new QueryObserver(client, {
      queryKey: queryKeys.stream("a"),
      queryFn: streamA,
      staleTime: Infinity,
    }).subscribe(() => undefined),
    new QueryObserver(client, {
      queryKey: queryKeys.stream("b"),
      queryFn: streamB,
      staleTime: Infinity,
    }).subscribe(() => undefined),
    new QueryObserver(client, {
      queryKey: queryKeys.environment("a"),
      queryFn: envA,
      staleTime: Infinity,
    }).subscribe(() => undefined),
    new QueryObserver(client, {
      queryKey: queryKeys.streams,
      queryFn: streamsFetch,
      staleTime: Infinity,
    }).subscribe(() => undefined),
  ];

  function Probe() {
    useStateChangeSubscription();
    return null;
  }
  mount(client, Probe);
  try {
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(emitGitChanged).toBeDefined();
    emitGitChanged?.("a");
    await act(() => vi.advanceTimersByTimeAsync(0));

    expect(streamA).toHaveBeenCalledTimes(1);
    expect(streamB).not.toHaveBeenCalled();
    expect(envA).not.toHaveBeenCalled();
    expect(streamsFetch).not.toHaveBeenCalled();
  } finally {
    for (const stop of stops) stop();
    client.clear();
  }
});

it("refreshes environment inspection immediately when active stream work finishes", async () => {
  const { mockBackend } = await import("./mock");
  const streams = await mockBackend.listStreams();
  const target = streams.find((entry) => entry.stream.repositoryId !== null);
  expect(target).toBeDefined();
  if (target === undefined) return;
  const streamId = target.stream.id;
  const base = await mockBackend.streamDetail(streamId);
  vi.useFakeTimers();
  const env = base.environment ?? {
    environment: {
      id: "env-1",
      streamId,
      repositoryId: target.stream.repositoryId,
      kind: "worktree" as const,
      path: "/tmp/worktree",
      branch: "mergetray/test",
      baseRef: "origin/main",
      baseCommit: "abc123",
      state: "active" as const,
      createdAt: 0,
      retiredAt: null,
    },
    health: { state: "ready" as const },
  };
  const working = {
    ...base,
    environment: env,
    summary: { ...base.summary, workingSessions: 1 },
  };
  const idle = {
    ...base,
    environment: env,
    summary: { ...base.summary, workingSessions: 0 },
  };
  streamDetail.mockResolvedValueOnce(working).mockResolvedValueOnce(idle);

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const inspect = vi.fn(() => Promise.resolve("inspected"));
  client.setQueryData(queryKeys.environment(streamId), "before");
  const stopEnv = new QueryObserver(client, {
    queryKey: queryKeys.environment(streamId),
    queryFn: inspect,
    staleTime: Infinity,
  }).subscribe(() => undefined);

  function Probe() {
    useStreamDetail(streamId);
    return null;
  }
  mount(client, Probe);
  try {
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(inspect).not.toHaveBeenCalled();

    await act(async () => {
      await client.invalidateQueries({ queryKey: queryKeys.stream(streamId), exact: true });
    });
    await act(() => vi.advanceTimersByTimeAsync(0));
    expect(inspect).toHaveBeenCalledTimes(1);
  } finally {
    stopEnv();
    client.clear();
  }
});

function watchQuery(client: QueryClient, queryKey: readonly unknown[]) {
  const fetcher = vi.fn(() => Promise.resolve("fresh"));
  client.setQueryData(queryKey, "before");
  const stop = new QueryObserver(client, {
    queryKey,
    queryFn: fetcher,
    staleTime: Infinity,
  }).subscribe(() => undefined);
  return { fetcher, stop };
}

it("does not invalidate static, tool, or unrelated git queries on non-git actions", async () => {
  vi.useFakeTimers();
  dispatch.mockResolvedValueOnce({ type: "sources_read_changed", stream, updated: 1 });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const watched = {
    streams: watchQuery(client, queryKeys.streams),
    stream: watchQuery(client, queryKeys.stream("a")),
    image: watchQuery(client, queryKeys.sessionImage("s", "a.png")),
    avatar: watchQuery(client, queryKeys.pullRequestAvatar("https://example.com/a.png")),
    mermaid: watchQuery(client, ["mermaid", "graph TD; A-->B"]),
    telemetry: watchQuery(client, queryKeys.launchTelemetryStatus),
    suggestion: watchQuery(client, queryKeys.sessionSuggestion("s", "t1")),
    draft: watchQuery(client, queryKeys.pullRequestDraft("a")),
    models: watchQuery(client, queryKeys.models("codex")),
    agentTools: watchQuery(client, queryKeys.agentTools),
    setupStatus: watchQuery(client, queryKeys.setupStatus),
    observationTools: watchQuery(client, queryKeys.observationTools),
    diagnostics: watchQuery(client, queryKeys.diagnostics),
    updates: watchQuery(client, queryKeys.appUpdateStatus),
    promptCommands: watchQuery(client, queryKeys.promptCommands("a", "codex")),
    promptFiles: watchQuery(client, queryKeys.promptFiles("a", "codex", "")),
    environment: watchQuery(client, queryKeys.environment("a")),
    streamCode: watchQuery(client, queryKeys.streamCode("a", { type: "branch" })),
  };
  try {
    const mutation = new MutationObserver(client, dispatchOptions(client));
    await mutation.mutate({
      type: "set_sources_read",
      streamId: "a",
      sources: [],
      read: true,
    });
    await vi.advanceTimersByTimeAsync(0);

    expect(watched.streams.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.stream.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.image.fetcher).not.toHaveBeenCalled();
    expect(watched.avatar.fetcher).not.toHaveBeenCalled();
    expect(watched.mermaid.fetcher).not.toHaveBeenCalled();
    expect(watched.telemetry.fetcher).not.toHaveBeenCalled();
    expect(watched.suggestion.fetcher).not.toHaveBeenCalled();
    expect(watched.draft.fetcher).not.toHaveBeenCalled();
    expect(watched.models.fetcher).not.toHaveBeenCalled();
    expect(watched.agentTools.fetcher).not.toHaveBeenCalled();
    expect(watched.setupStatus.fetcher).not.toHaveBeenCalled();
    expect(watched.observationTools.fetcher).not.toHaveBeenCalled();
    expect(watched.diagnostics.fetcher).not.toHaveBeenCalled();
    expect(watched.updates.fetcher).not.toHaveBeenCalled();
    expect(watched.promptCommands.fetcher).not.toHaveBeenCalled();
    expect(watched.promptFiles.fetcher).not.toHaveBeenCalled();
    expect(watched.environment.fetcher).not.toHaveBeenCalled();
    expect(watched.streamCode.fetcher).not.toHaveBeenCalled();
  } finally {
    for (const entry of Object.values(watched)) entry.stop();
    client.clear();
  }
});

it("scopes environment and stream-code invalidation to affected actions and streams", async () => {
  vi.useFakeTimers();
  dispatch
    .mockResolvedValueOnce({ type: "changes_committed", stream, sha: "abc123" })
    .mockResolvedValueOnce({ type: "review_comments_changed", stream, commentId: "c1" })
    .mockResolvedValueOnce({
      type: "update_status_changed",
      status: {
        configured: true,
        currentVersion: "1.0.0",
        phase: "up_to_date",
        update: null,
        downloadedBytes: 0,
        totalBytes: null,
        error: null,
        runningTerminals: 0,
        runningStreams: 0,
      },
    })
    .mockResolvedValueOnce({ type: "setup_terminal_closed", terminalId: "term-1" });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const watched = {
    envA: watchQuery(client, queryKeys.environment("a")),
    envB: watchQuery(client, queryKeys.environment("b")),
    codeA: watchQuery(client, queryKeys.streamCode("a", { type: "branch" })),
    codeB: watchQuery(client, queryKeys.streamCode("b", { type: "branch" })),
    updates: watchQuery(client, queryKeys.appUpdateStatus),
    agentTools: watchQuery(client, queryKeys.agentTools),
    setupStatus: watchQuery(client, queryKeys.setupStatus),
  };
  try {
    const mutation = new MutationObserver(client, dispatchOptions(client));
    await mutation.mutate({
      type: "commit_changes",
      streamId: "a",
      paths: ["src/a.ts"],
      title: "Commit",
      body: "",
      staged: false,
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(watched.envA.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.codeA.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.envB.fetcher).not.toHaveBeenCalled();
    expect(watched.codeB.fetcher).not.toHaveBeenCalled();

    await mutation.mutate({
      type: "add_review_comment",
      streamId: "a",
      path: "src/a.ts",
      side: "new",
      line: 1,
      lineText: "const a = 1;",
      body: "Nice",
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(watched.envA.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.codeA.fetcher).toHaveBeenCalledTimes(2);
    expect(watched.codeB.fetcher).not.toHaveBeenCalled();

    await mutation.mutate({ type: "check_for_updates" });
    await vi.advanceTimersByTimeAsync(0);
    expect(watched.updates.fetcher).toHaveBeenCalledTimes(1);

    await mutation.mutate({ type: "close_setup_terminal", terminalId: "term-1" });
    await vi.advanceTimersByTimeAsync(0);
    expect(watched.agentTools.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.setupStatus.fetcher).toHaveBeenCalledTimes(1);
  } finally {
    for (const entry of Object.values(watched)) entry.stop();
    client.clear();
  }
});

it("invalidates launchTelemetryStatus only after set_settings settles", async () => {
  vi.useFakeTimers();
  dispatch.mockImplementationOnce(async () => {
    await delay(100);
    return { type: "settings_saved", settings };
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const watched = watchQuery(client, queryKeys.launchTelemetryStatus);
  try {
    const mutation = new MutationObserver(client, dispatchOptions(client));
    const pending = mutation.mutate({ type: "set_settings", settings });
    await vi.advanceTimersByTimeAsync(50);
    expect(watched.fetcher).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(50);
    await pending;
    await vi.advanceTimersByTimeAsync(0);
    expect(watched.fetcher).toHaveBeenCalledTimes(1);
  } finally {
    watched.stop();
    client.clear();
  }
});

it("skips diagrams, suggestions, drafts, telemetry, and prompt commands on state refresh while refreshing open file autocomplete", async () => {
  vi.useFakeTimers();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const watched = {
    streams: watchQuery(client, queryKeys.streams),
    mermaid: watchQuery(client, ["mermaid", "graph TD; A-->B"]),
    suggestion: watchQuery(client, queryKeys.sessionSuggestion("s", "t1")),
    telemetry: watchQuery(client, queryKeys.launchTelemetryStatus),
    draft: watchQuery(client, queryKeys.pullRequestDraft("a")),
    promptCommands: watchQuery(client, queryKeys.promptCommands("a", "codex")),
    promptFiles: watchQuery(client, queryKeys.promptFiles("a", "codex", "")),
    tailscaleDiscovery: watchQuery(client, queryKeys.tailscaleDiscovery),
  };
  try {
    requestStateRefresh(client);
    await vi.advanceTimersByTimeAsync(2000);
    expect(watched.streams.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.promptFiles.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.mermaid.fetcher).not.toHaveBeenCalled();
    expect(watched.suggestion.fetcher).not.toHaveBeenCalled();
    expect(watched.telemetry.fetcher).not.toHaveBeenCalled();
    expect(watched.draft.fetcher).not.toHaveBeenCalled();
    expect(watched.promptCommands.fetcher).not.toHaveBeenCalled();
    expect(watched.tailscaleDiscovery.fetcher).not.toHaveBeenCalled();
  } finally {
    for (const entry of Object.values(watched)) entry.stop();
    client.clear();
  }
});

it("only invalidates stream queries when a snooze wakes", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  expect(sample).toBeDefined();
  if (sample === undefined) return;
  vi.useFakeTimers();
  vi.setSystemTime(10_000);
  const waking = {
    ...sample,
    status: {
      ...sample.status,
      snooze: {
        ...sample.status.snooze,
        effective: {
          source: { id: sample.stream.id, title: sample.stream.title },
          scope: "stream" as const,
          snoozedAt: 0,
          wake: { kind: "time" as const, at: 15_000 },
        },
      },
    },
  };
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const watched = {
    streams: watchQuery(client, queryKeys.streams),
    stream: watchQuery(client, queryKeys.stream(sample.stream.id)),
    image: watchQuery(client, queryKeys.sessionImage("s", "a.png")),
    mermaid: watchQuery(client, ["mermaid", "graph TD; A-->B"]),
    environment: watchQuery(client, queryKeys.environment(sample.stream.id)),
  };
  function Probe() {
    useSnoozeWakeups([waking]);
    return null;
  }
  mount(client, Probe);
  try {
    await act(() => vi.advanceTimersByTimeAsync(6_500));
    expect(watched.streams.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.stream.fetcher).toHaveBeenCalledTimes(1);
    expect(watched.image.fetcher).not.toHaveBeenCalled();
    expect(watched.mermaid.fetcher).not.toHaveBeenCalled();
    expect(watched.environment.fetcher).not.toHaveBeenCalled();
  } finally {
    for (const entry of Object.values(watched)) entry.stop();
    client.clear();
  }
});

function opusModel(version: string): ModelOption {
  return {
    id: "opus",
    displayName: `Opus ${version}`,
    resolvedId: `claude-opus-${version.replace(".", "-")}`,
    isDefault: true,
    efforts: [],
    defaultEffort: null,
  };
}

it("rechecks the model list once for each model it doesn't know", async () => {
  vi.useFakeTimers();
  listModels.mockResolvedValue([opusModel("5.5")]);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let choose: (model: string | null) => void = () => undefined;
  const host = document.createElement("div");
  mount(
    client,
    () => {
      const [model, setModel] = useState<string | null>("claude-opus-5-5[1m]");
      choose = setModel;
      // Two pickers for the same session ask once between them.
      useModels("claude_code", model);
      return useModels("claude_code", model).data?.[0]?.displayName;
    },
    host,
  );
  const settle = () => act(() => vi.advanceTimersByTimeAsync(10));
  await settle();
  expect(host.textContent).toBe("Opus 5.5");
  expect(listModels).toHaveBeenCalledTimes(1);

  // Claude Code updated: a session reports a model the list doesn't have.
  listModels.mockResolvedValue([opusModel("5.6")]);
  act(() => {
    choose("claude-opus-5-6");
  });
  await settle();
  expect(host.textContent).toBe("Opus 5.6");
  expect(listModels).toHaveBeenCalledTimes(2);

  // An old pinned model stays unknown, so it's only asked about once.
  for (const model of ["claude-opus-4-6", null, "claude-opus-4-6"]) {
    act(() => {
      choose(model);
    });
    await settle();
  }
  expect(listModels).toHaveBeenCalledTimes(3);
  client.clear();
});

it("rechecks an old model list when the window regains focus", async () => {
  vi.useFakeTimers();
  listModels.mockResolvedValue([opusModel("5.5")]);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, refetchOnWindowFocus: false } },
  });
  mount(client, () => useModels("claude_code").data?.[0]?.displayName);
  const focusAfter = async (ms: number) => {
    await act(() => vi.advanceTimersByTimeAsync(ms));
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    await act(() => vi.advanceTimersByTimeAsync(10));
  };
  await focusAfter(MODELS_STALE_MS / 2);
  expect(listModels).toHaveBeenCalledTimes(1);
  await focusAfter(MODELS_STALE_MS);
  expect(listModels).toHaveBeenCalledTimes(2);
  client.clear();
});

it("invalidates remote connection queries immediately when onRemoteConnectionChanged fires", async () => {
  let emitRemoteChange:
    ((change: { deviceId: string; state: { state: "disconnected" } }) => void) | undefined;
  onStateChanged.mockResolvedValue(() => undefined);
  onStreamGitChanged.mockResolvedValue(() => undefined);
  onStreamFilesChanged.mockResolvedValue(() => undefined);
  onRemoteConnectionChanged.mockImplementation((listener) => {
    emitRemoteChange = (change) => {
      listener(change);
    };
    return Promise.resolve(() => {
      emitRemoteChange = undefined;
    });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const connections = watchQuery(client, queryKeys.remoteConnections);
  const accessState = watchQuery(client, queryKeys.remoteAccessState);
  const streams = watchQuery(client, queryKeys.streams);

  mount(client, () => {
    useStateChangeSubscription();
    return null;
  });
  try {
    await act(() => delay(0));
    act(() => {
      emitRemoteChange?.({ deviceId: "studio-1", state: { state: "disconnected" } });
    });
    await act(() => delay(0));
    expect(connections.fetcher).toHaveBeenCalledTimes(1);
    expect(accessState.fetcher).toHaveBeenCalledTimes(1);
    expect(streams.fetcher).not.toHaveBeenCalled();
  } finally {
    connections.stop();
    accessState.stop();
    streams.stop();
    client.clear();
  }
});

it("invalidates remote connection queries after pair, connect, and disconnect mutations", async () => {
  const hostStatus = {
    deviceId: "studio-1",
    name: "Studio",
    address: "100.64.0.2:47323",
    tailscaleNodeId: "node-studio",
    state: { state: "connected" as const, address: "100.64.0.2:47323" },
    lastConnectedAt: 1000,
    hasCachedStreams: false,
  };
  pairRemoteHost.mockResolvedValue(hostStatus);
  connectRemoteHost.mockResolvedValue(hostStatus);
  disconnectRemoteHost.mockResolvedValue({
    ...hostStatus,
    state: { state: "disconnected" as const },
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const connections = watchQuery(client, queryKeys.remoteConnections);
  const accessState = watchQuery(client, queryKeys.remoteAccessState);
  let pairFn:
    | ((args: { target: { kind: "address"; address: string }; code: string }) => Promise<unknown>)
    | undefined;
  let connectFn: ((deviceId: string) => Promise<unknown>) | undefined;
  let disconnectFn: ((deviceId: string) => Promise<unknown>) | undefined;

  mount(client, () => {
    const pair = usePairRemoteHost();
    const connect = useConnectRemoteHost();
    const disconnect = useDisconnectRemoteHost();
    pairFn = pair.mutateAsync;
    connectFn = connect.mutateAsync;
    disconnectFn = disconnect.mutateAsync;
    return null;
  });

  try {
    await act(async () => {
      await pairFn?.({
        target: { kind: "address", address: "100.64.0.2:47323" },
        code: "ABCD-EFGH",
      });
    });
    expect(connections.fetcher).toHaveBeenCalledTimes(1);
    expect(accessState.fetcher).toHaveBeenCalledTimes(1);

    await act(async () => {
      await disconnectFn?.("studio-1");
    });
    expect(connections.fetcher).toHaveBeenCalledTimes(2);
    expect(accessState.fetcher).toHaveBeenCalledTimes(2);

    await act(async () => {
      await connectFn?.("studio-1");
    });
    expect(connections.fetcher).toHaveBeenCalledTimes(3);
    expect(accessState.fetcher).toHaveBeenCalledTimes(3);
  } finally {
    connections.stop();
    accessState.stop();
    client.clear();
  }
});
