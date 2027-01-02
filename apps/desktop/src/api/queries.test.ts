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
import type { Action } from "../bindings/Action";
import type { DeviceId } from "../bindings/DeviceId";
import type { ModelOption } from "../bindings/ModelOption";
import type { PullRequest } from "../bindings/PullRequest";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { Settings } from "../bindings/Settings";
import type { Stream } from "../bindings/Stream";
import type { StreamSummary } from "../bindings/StreamSummary";
import { BackendError, type Backend } from "./backend";
import {
  dispatchOptions,
  GIT_REFRESH_MS,
  MODELS_STALE_MS,
  queryKeys,
  requestStateRefresh,
  useConnectRemoteHost,
  useDisconnectRemoteHost,
  StreamDeviceProvider,
  useAttachedWorkflows,
  useCreateStreamOnDevice,
  useDispatch,
  useLocalStreams,
  useModels,
  useMoveStreamToMachine,
  usePairRemoteHost,
  usePromptCommands,
  usePromptFiles,
  usePullRequests,
  useSnoozeWakeups,
  useStateChangeSubscription,
  useSessionDetail,
  useStreamDetail,
  useStreams,
  resolveStreamDevice,
  useWovenRepositories,
} from "./queries";
import { pendingActions } from "./optimistic";
import { actionFeedback } from "./actionFeedback";
import { isNew, markNew, takeNew } from "../lib/newStream";

const dispatch = vi.hoisted(() => vi.fn<Backend["dispatch"]>());
const streamDetail = vi.hoisted(() => vi.fn<Backend["streamDetail"]>());
const sessionDetail = vi.hoisted(() => vi.fn<Backend["sessionDetail"]>());
const listModels = vi.hoisted(() => vi.fn<Backend["listModels"]>());
const listStreams = vi.hoisted(() => vi.fn<Backend["listStreams"]>());
const listPullRequests = vi.hoisted(() => vi.fn<Backend["listPullRequests"]>());
const listRepositories = vi.hoisted(() => vi.fn<Backend["listRepositories"]>());
const remoteConnections = vi.hoisted(() => vi.fn<Backend["remoteConnections"]>());
const promptCommands = vi.hoisted(() => vi.fn<Backend["promptCommands"]>());
const searchPromptFiles = vi.hoisted(() => vi.fn<Backend["searchPromptFiles"]>());
const attachedWorkflows = vi.hoisted(() => vi.fn<Backend["attachedWorkflows"]>());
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
      sessionDetail: (...args: Parameters<Backend["sessionDetail"]>) =>
        sessionDetail.getMockImplementation()
          ? sessionDetail(...args)
          : mockBackend.sessionDetail(...args),
      listModels,
      listStreams: (...args: Parameters<Backend["listStreams"]>) =>
        listStreams.getMockImplementation()
          ? listStreams(...args)
          : mockBackend.listStreams(...args),
      listPullRequests: (...args: Parameters<Backend["listPullRequests"]>) =>
        listPullRequests.getMockImplementation()
          ? listPullRequests(...args)
          : mockBackend.listPullRequests(...args),
      listRepositories: (...args: Parameters<Backend["listRepositories"]>) =>
        listRepositories.getMockImplementation()
          ? listRepositories(...args)
          : mockBackend.listRepositories(...args),
      remoteConnections: (...args: Parameters<Backend["remoteConnections"]>) =>
        remoteConnections.getMockImplementation()
          ? remoteConnections(...args)
          : mockBackend.remoteConnections(...args),
      promptCommands: (...args: Parameters<Backend["promptCommands"]>) =>
        promptCommands.getMockImplementation()
          ? promptCommands(...args)
          : mockBackend.promptCommands(...args),
      searchPromptFiles: (...args: Parameters<Backend["searchPromptFiles"]>) =>
        searchPromptFiles.getMockImplementation()
          ? searchPromptFiles(...args)
          : mockBackend.searchPromptFiles(...args),
      attachedWorkflows: (...args: Parameters<Backend["attachedWorkflows"]>) =>
        attachedWorkflows.getMockImplementation()
          ? attachedWorkflows(...args)
          : mockBackend.attachedWorkflows(...args),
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
  sessionDetail.mockReset();
  listModels.mockReset();
  listStreams.mockReset();
  listPullRequests.mockReset();
  listRepositories.mockReset();
  remoteConnections.mockReset();
  promptCommands.mockReset();
  searchPromptFiles.mockReset();
  attachedWorkflows.mockReset();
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
  kind: "delivery",
  pinnedAt: null,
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
  updateChannel: "stable",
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

it("shows a pull request follow-up quickly in the sidebar and that stream's header only", async () => {
  const { mockBackend } = await import("./mock");
  const samplePr = (await mockBackend.listPullRequests())[0];
  if (!samplePr) throw new Error("expected mock pull request");
  vi.useFakeTimers();
  const pullRequest: PullRequest = { ...samplePr, streamId: "a" };
  const client = new QueryClient();
  const fetches = { streams: 0, acted: 0, other: 0 };
  const watch = (queryKey: readonly unknown[], counter: keyof typeof fetches) => {
    client.setQueryData(queryKey, "before");
    return new QueryObserver(client, {
      queryKey,
      queryFn: () => {
        fetches[counter] += 1;
        return Promise.resolve("after");
      },
      staleTime: Infinity,
    }).subscribe(() => undefined);
  };
  const stops = [
    watch(queryKeys.streams, "streams"),
    watch(queryKeys.stream("a"), "acted"),
    watch(queryKeys.stream("b"), "other"),
  ];
  const settle = async () => {
    requestStateRefresh(client);
    await vi.advanceTimersByTimeAsync(200);
  };
  const mutation = new MutationObserver(client, dispatchOptions(client, { quiet: true }));
  const outcome = {
    type: "pull_request_updated",
    stream,
    pullRequest,
    repliesError: null,
  } as const;

  // Reading a pull request leaves nothing on GitHub to follow up.
  dispatch.mockResolvedValueOnce(outcome);
  const reading = mutation.mutate({ type: "refresh_pull_request", pullRequestId: pullRequest.id });
  await vi.advanceTimersByTimeAsync(1000);
  await reading;
  Object.assign(fetches, { streams: 0, acted: 0, other: 0 });
  await settle();
  expect(fetches).toEqual({ streams: 0, acted: 0, other: 0 });
  await vi.advanceTimersByTimeAsync(1000);

  dispatch.mockResolvedValueOnce(outcome);
  const pushing = mutation.mutate({ type: "push_pull_request", streamId: "a" });
  await vi.advanceTimersByTimeAsync(1000);
  await pushing;
  Object.assign(fetches, { streams: 0, acted: 0, other: 0 });
  await settle();
  expect(fetches).toEqual({ streams: 1, acted: 1, other: 0 });
  await vi.advanceTimersByTimeAsync(1000);
  expect(fetches.other).toBe(1);

  // The follow-up ends with the core's.
  await vi.advanceTimersByTimeAsync(20_000);
  Object.assign(fetches, { streams: 0, acted: 0, other: 0 });
  await settle();
  expect(fetches).toEqual({ streams: 0, acted: 0, other: 0 });
  await vi.advanceTimersByTimeAsync(1000);
  for (const stop of stops) stop();
  client.clear();
});

it("brings forward a refresh already waiting when a pull request follow-up starts", async () => {
  const { mockBackend } = await import("./mock");
  const samplePr = (await mockBackend.listPullRequests())[0];
  if (!samplePr) throw new Error("expected mock pull request");
  vi.useFakeTimers();
  // A stream no other test follows up, so only this action opens its window.
  const pullRequest: PullRequest = { ...samplePr, streamId: "c" };
  const client = new QueryClient();
  let fetches = 0;
  client.setQueryData(queryKeys.stream("c"), "before");
  const stop = new QueryObserver(client, {
    queryKey: queryKeys.stream("c"),
    queryFn: () => {
      fetches += 1;
      return Promise.resolve("after");
    },
    staleTime: Infinity,
  }).subscribe(() => undefined);
  const mutation = new MutationObserver(client, dispatchOptions(client, { quiet: true }));

  // 0ms: a change waits the usual second.
  requestStateRefresh(client);
  // 10ms: an action on the stream's pull request starts a follow-up.
  dispatch.mockResolvedValueOnce({
    type: "pull_request_updated",
    stream,
    pullRequest,
    repliesError: null,
  });
  const pushing = mutation.mutate({ type: "push_pull_request", streamId: "c" });
  await vi.advanceTimersByTimeAsync(10);
  await pushing;
  fetches = 0;
  // 20ms: the next change doesn't wait behind the second.
  await vi.advanceTimersByTimeAsync(10);
  requestStateRefresh(client);
  await vi.advanceTimersByTimeAsync(100);
  expect(fetches).toBe(1);
  // The first wait was replaced, not kept as well.
  await vi.advanceTimersByTimeAsync(1000);
  expect(fetches).toBe(1);
  stop();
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

function makeRemoteConnection(
  deviceId: string,
  name: string,
  state: RemoteHostConnectionStatus["state"],
  hasCachedStreams = false,
): RemoteHostConnectionStatus {
  return {
    deviceId,
    name,
    address: "100.64.0.2:47323",
    tailscaleNodeId: null,
    state,
    lastConnectedAt: 100,
    hasCachedStreams,
  };
}

function makeRepoView(
  id: string,
  ownerName: { owner: string; name: string } | null,
): RepositoryView {
  return {
    repository: {
      id,
      clonePath: `/tmp/${id}`,
      defaultBranch: "main",
      repo: ownerName,
      launchCommand: "",
      checksCommand: "",
      previewUnavailable: "",
      mergeMethod: null,
      agentConfigTrusted: null,
      postAgentReviewsToGithub: false,
      excludedFiles: [],
      createdAt: 0,
    },
    servers: [],
    health: "ok",
    codexConfigTrusted: false,
  };
}

it("merges local, connected, and cached-offline streams while keeping useLocalStreams local-only", async () => {
  const { mockBackend } = await import("./mock");
  const template = (await mockBackend.listStreams())[0];
  if (!template) throw new Error("expected mock stream");
  const localSummary: StreamSummary = {
    ...template,
    deviceId: "dev-local",
    deviceName: "MacBook",
    stream: { ...template.stream, id: "s-local", title: "Local", deviceId: "dev-local" },
  };
  const studioSummary: StreamSummary = {
    ...template,
    deviceId: "dev-studio",
    deviceName: "Studio",
    stream: { ...template.stream, id: "s-studio", title: "Studio", deviceId: "dev-studio" },
  };
  const offlineSummary: StreamSummary = {
    ...template,
    deviceId: "dev-mini",
    deviceName: "Mini",
    stream: { ...template.stream, id: "s-mini", title: "Mini", deviceId: "dev-mini" },
  };

  remoteConnections.mockResolvedValue([
    makeRemoteConnection("dev-studio", "Studio", {
      state: "connected",
      address: "100.64.0.2:47323",
    }),
    makeRemoteConnection("dev-mini", "Mini", { state: "offline", reason: "sleep" }, true),
    makeRemoteConnection("dev-broken", "Broken", {
      state: "connected",
      address: "100.64.0.3:47323",
    }),
    makeRemoteConnection("dev-disconnected", "Gone", { state: "disconnected" }, true),
  ]);
  listStreams.mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localSummary]);
    if (deviceId === "dev-studio") return Promise.resolve([studioSummary]);
    if (deviceId === "dev-mini") return Promise.resolve([offlineSummary]);
    if (deviceId === "dev-broken") return Promise.reject(new Error("Broken is offline."));
    return Promise.resolve([]);
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let wovenIds: string[] = [];
  let localIds: string[] = [];
  mount(client, () => {
    wovenIds = (useStreams().data ?? []).map((s) => s.stream.id);
    localIds = (useLocalStreams().data ?? []).map((s) => s.stream.id);
    return null;
  });

  await act(() => delay(20));
  expect(wovenIds).toEqual(["s-local", "s-studio", "s-mini"]);
  expect(localIds).toEqual(["s-local"]);
  expect(listStreams).not.toHaveBeenCalledWith("dev-disconnected");
  client.clear();
});

it("merges local and connected/cached remote pull requests", async () => {
  const { mockBackend } = await import("./mock");
  const samplePr = (await mockBackend.listPullRequests())[0];
  if (!samplePr) throw new Error("expected mock pull request");
  const localPr: PullRequest = { ...samplePr, id: "pr-local", streamId: "s-local" };
  const studioPr: PullRequest = { ...samplePr, id: "pr-studio", streamId: "s-studio" };

  remoteConnections.mockResolvedValue([
    makeRemoteConnection("dev-studio", "Studio", {
      state: "connected",
      address: "100.64.0.2:47323",
    }),
    makeRemoteConnection("dev-failing", "Failing", { state: "offline", reason: "sleep" }, true),
  ]);
  listPullRequests.mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localPr]);
    if (deviceId === "dev-studio") return Promise.resolve([studioPr]);
    return Promise.reject(new Error("Failing is offline."));
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let prIds: string[] = [];
  mount(client, () => {
    prIds = (usePullRequests().data ?? []).map((pr) => pr.id);
    return null;
  });

  await act(() => delay(20));
  expect(prIds).toEqual(["pr-local", "pr-studio"]);
  client.clear();
});

it("keeps last-known remote repositories cached while an offline host still has cached streams", async () => {
  const { mockBackend } = await import("./mock");
  const template = (await mockBackend.listStreams())[0];
  if (!template) throw new Error("expected mock stream");
  const localRepo = makeRepoView("repo-local", { owner: "mergetray", name: "mergetray" });
  const studioRepo = makeRepoView("repo-studio", { owner: "mergetray", name: "mergetray" });
  const studioOnlyRepo = makeRepoView("repo-widgets", { owner: "acme", name: "widgets" });
  const studioStream: StreamSummary = {
    ...template,
    deviceId: "dev-studio",
    deviceName: "Studio",
    stream: {
      ...template.stream,
      id: "s-studio",
      repositoryId: "repo-widgets",
      deviceId: "dev-studio",
    },
  };

  let online = true;
  remoteConnections.mockImplementation(() =>
    Promise.resolve([
      makeRemoteConnection(
        "dev-studio",
        "Studio",
        online
          ? { state: "connected", address: "100.64.0.2:47323" }
          : { state: "offline", reason: "sleep" },
        true,
      ),
    ]),
  );
  listStreams.mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioStream] : []),
  );
  listRepositories.mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localRepo]);
    if (deviceId === "dev-studio" && online) return Promise.resolve([studioRepo, studioOnlyRepo]);
    return Promise.reject(new Error("Studio is offline."));
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let repoIds: string[] = [];
  mount(client, () => {
    useStreams();
    repoIds = (useWovenRepositories().data ?? []).map((view) => view.repository.id);
    return null;
  });

  await act(() => delay(20));
  expect(repoIds).toEqual(["repo-local", "repo-studio", "repo-widgets"]);

  // Studio goes offline: cached remote repos stay available for woven display.
  online = false;
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.wovenRepositories });
    await delay(20);
  });
  expect(repoIds).toEqual(["repo-local", "repo-studio", "repo-widgets"]);
  client.clear();
});

it("routes stream detail, in-stream queries, and actions to the owning remote device", async () => {
  const { mockBackend } = await import("./mock");
  const [template] = await mockBackend.listStreams();
  if (!template) throw new Error("expected mock stream");
  const sampleDetail = await mockBackend.streamDetail(template.stream.id);
  const remoteSummary: StreamSummary = {
    ...template,
    deviceId: "dev-studio",
    deviceName: "Studio",
    stream: { ...template.stream, id: "s-remote", title: "Remote", deviceId: "dev-studio" },
  };
  const remoteDetail = {
    ...sampleDetail,
    summary: remoteSummary,
    sessions: sampleDetail.sessions.map((entry, idx) =>
      idx === 0 ? { ...entry, session: { ...entry.session, id: "sess-remote" } } : entry,
    ),
    terminals: [
      {
        session: {
          id: "term-remote",
          streamId: "s-remote",
          sessionId: null,
          environmentId: "env-1",
          cwd: "/tmp/wt",
          shell: "/bin/zsh",
          startedAt: 0,
          endedAt: null,
          exitCode: null,
          endReason: null,
        },
        running: true,
        tail: [],
      },
    ],
  };

  remoteConnections.mockResolvedValue([
    makeRemoteConnection("dev-studio", "Studio", {
      state: "connected",
      address: "100.64.0.2:47323",
    }),
  ]);
  listStreams.mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [remoteSummary] : []),
  );
  streamDetail.mockResolvedValue(remoteDetail);
  listModels.mockResolvedValue([opusModel("5.5")]);
  promptCommands.mockResolvedValue([]);
  searchPromptFiles.mockResolvedValue([]);
  attachedWorkflows.mockResolvedValue([]);
  dispatch.mockImplementation((action) => {
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: {
          ...stream,
          id: "s-child",
          title: action.title,
          parentId: action.parentId,
          deviceId: "dev-studio",
        },
      });
    }
    return Promise.resolve({ type: "attention_set", stream: remoteSummary.stream });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let send: ReturnType<typeof useDispatch>["mutateAsync"] | undefined;
  mount(client, () => {
    useStreams();
    return createElement(StreamDeviceProvider, {
      deviceId: "dev-studio",
      children: createElement(() => {
        useStreamDetail("s-remote");
        useModels("claude_code", null, "dev-studio");
        usePromptCommands("s-remote", "claude_code", true);
        usePromptFiles("s-remote", "claude_code", "foo", true);
        useAttachedWorkflows("dev-studio");
        send = useDispatch().mutateAsync;
        return null;
      }),
    });
  });

  await act(() => delay(30));

  expect(streamDetail).toHaveBeenCalledWith("s-remote", "dev-studio");
  expect(listModels).toHaveBeenCalledWith("claude_code", "dev-studio");
  expect(promptCommands).toHaveBeenCalledWith("s-remote", "claude_code", "dev-studio");
  expect(searchPromptFiles).toHaveBeenCalledWith("s-remote", "claude_code", "foo", "dev-studio");
  expect(attachedWorkflows).toHaveBeenCalledWith("dev-studio");
  expect(client.getQueryState(queryKeys.stream("s-remote", "dev-studio"))?.data).toBeDefined();
  expect(client.getQueryState(queryKeys.models("claude_code", "dev-studio"))?.data).toBeDefined();

  // Stream, session, terminal, and sub-stream creation actions route to dev-studio.
  await act(async () => {
    await send?.({
      type: "set_attention",
      streamId: "s-remote",
      change: { state: "active" },
    });
    await send?.({ type: "end_session", sessionId: "sess-remote" });
    await send?.({ type: "close_terminal", terminalId: "term-remote" });
    await send?.({
      type: "create_stream",
      title: "Sub",
      intent: "",
      repositoryId: null,
      parentId: "s-remote",
      source: null,
      localCheckout: false,
    });
    // Newly created sub-stream ID is immediately tracked on dev-studio before refetch.
    await send?.({
      type: "set_attention",
      streamId: "s-child",
      change: { state: "active" },
    });
    // Local-only actions stay local even when dispatched from inside a remote stream context.
    await send?.({ type: "set_settings", settings });
  });

  expect(dispatch).toHaveBeenNthCalledWith(
    1,
    { type: "set_attention", streamId: "s-remote", change: { state: "active" } },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    2,
    { type: "end_session", sessionId: "sess-remote" },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    3,
    { type: "close_terminal", terminalId: "term-remote" },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    4,
    {
      type: "create_stream",
      title: "Sub",
      intent: "",
      repositoryId: null,
      parentId: "s-remote",
      source: null,
      localCheckout: false,
    },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    5,
    { type: "set_attention", streamId: "s-child", change: { state: "active" } },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(6, { type: "set_settings", settings });
  client.clear();
});

it("keeps a message heard while a session's detail was being fetched", async () => {
  const { mockBackend } = await import("./mock");
  const sessionId = (
    await Promise.all(
      (await mockBackend.listStreams()).map((each) => mockBackend.streamDetail(each.stream.id)),
    )
  ).flatMap((each) => each.sessions)[0]?.session.id;
  if (sessionId === undefined) throw new Error("Expected a session");
  const before = await mockBackend.sessionDetail(sessionId);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  function Probe() {
    useSessionDetail(sessionId ?? "");
    return null;
  }
  sessionDetail.mockResolvedValueOnce(before);
  mount(client, Probe);
  await act(() => delay(0));
  const key = queryKeys.session(sessionId);
  expect(client.getQueryData(key)).toEqual(before);

  // A refresh reads the transcript, then the reply is recorded and heard before the read returns.
  let finish: (detail: typeof before) => void = () => undefined;
  sessionDetail.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const refreshed = client.refetchQueries({ queryKey: key, exact: true });
  await act(() => delay(0));
  const reply = {
    itemId: "heard-reply",
    turnId: before.turns.at(-1)?.turnId ?? "turn",
    item: { type: "agent_message" as const, text: "Heard live.", finalAnswer: true },
    completedAt: Date.now(),
  };
  client.setQueryData<typeof before>(key, (old) =>
    old ? { ...old, items: [...old.items, reply] } : old,
  );
  await act(async () => {
    finish(before);
    await refreshed;
  });

  expect(client.getQueryData<typeof before>(key)?.items.map((record) => record.itemId)).toEqual([
    ...before.items.map((record) => record.itemId),
    "heard-reply",
  ]);
  client.clear();
});

it("counts a stream recorded with this Mac's own device as local, even before it knew which that was", async () => {
  const { mockBackend } = await import("./mock");
  const template = (await mockBackend.listStreams())[0];
  if (!template) throw new Error("expected mock stream");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  // An action sent to this Mac by its id, before the app has learned its own id.
  dispatch.mockResolvedValueOnce({ type: "stream_created", stream: { ...stream, id: "fresh" } });
  const mutation = new MutationObserver(client, dispatchOptions(client, { deviceId: "dev-local" }));
  await mutation.mutate({ type: "set_attention", streamId: "fresh", change: { state: "done" } });
  // Then it learns this Mac is "dev-local".
  listStreams.mockImplementation((deviceId) =>
    Promise.resolve(
      deviceId === undefined
        ? [
            {
              ...template,
              deviceId: "dev-local",
              stream: { ...template.stream, deviceId: "dev-local" },
            },
          ]
        : [],
    ),
  );
  mount(client, () => {
    useLocalStreams();
    return null;
  });
  await act(() => delay(20));
  expect(resolveStreamDevice(client, "fresh")).toBeUndefined();
  client.clear();
});

it("preserves last-known remote streams when a readable host fails transiently and clears them on disconnect", async () => {
  const { mockBackend } = await import("./mock");
  const template = (await mockBackend.listStreams())[0];
  if (!template) throw new Error("expected mock stream");
  const localSummary: StreamSummary = {
    ...template,
    deviceId: "dev-local",
    deviceName: "MacBook",
    stream: { ...template.stream, id: "s-local", title: "Local", deviceId: "dev-local" },
  };
  const studioSummary: StreamSummary = {
    ...template,
    deviceId: "dev-studio",
    deviceName: "Studio",
    stream: { ...template.stream, id: "s-studio", title: "Studio", deviceId: "dev-studio" },
  };
  const studioUpdated: StreamSummary = {
    ...studioSummary,
    stream: { ...studioSummary.stream, id: "s-studio-2", title: "Studio 2" },
  };

  let studioState: RemoteHostConnectionStatus["state"] = {
    state: "connected",
    address: "100.64.0.2:47323",
  };
  let studioOutcome: "ok" | "fail" | "updated" = "ok";
  remoteConnections.mockImplementation(() =>
    Promise.resolve([makeRemoteConnection("dev-studio", "Studio", studioState, false)]),
  );
  listStreams.mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localSummary]);
    if (deviceId === "dev-studio") {
      if (studioOutcome === "fail") {
        return Promise.reject(new Error("Too many concurrent requests on this connection."));
      }
      return Promise.resolve([studioOutcome === "updated" ? studioUpdated : studioSummary]);
    }
    return Promise.resolve([]);
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let wovenIds: string[] = [];
  mount(client, () => {
    wovenIds = (useStreams().data ?? []).map((s) => s.stream.id);
    return null;
  });

  await act(() => delay(20));
  expect(wovenIds).toEqual(["s-local", "s-studio"]);

  // A transient fetch failure for a still-readable host must not clear its streams.
  studioOutcome = "fail";
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.streams });
    await delay(20);
  });
  expect(wovenIds).toEqual(["s-local", "s-studio"]);

  // A subsequent successful fetch replaces the cached remote batch.
  studioOutcome = "updated";
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.streams });
    await delay(20);
  });
  expect(wovenIds).toEqual(["s-local", "s-studio-2"]);

  // Disconnecting the host clears its cached remote streams.
  studioState = { state: "disconnected" };
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.streams });
    await delay(20);
  });
  expect(wovenIds).toEqual(["s-local"]);
  client.clear();
});

it("preserves last-known remote pull requests on transient failure and clears them on disconnect", async () => {
  const { mockBackend } = await import("./mock");
  const samplePr = (await mockBackend.listPullRequests())[0];
  if (!samplePr) throw new Error("expected mock pull request");
  const localPr: PullRequest = { ...samplePr, id: "pr-local", streamId: "s-local" };
  const studioPr: PullRequest = { ...samplePr, id: "pr-studio", streamId: "s-studio" };

  let studioState: RemoteHostConnectionStatus["state"] = {
    state: "connected",
    address: "100.64.0.2:47323",
  };
  let failStudio = false;
  remoteConnections.mockImplementation(() =>
    Promise.resolve([makeRemoteConnection("dev-studio", "Studio", studioState, false)]),
  );
  listPullRequests.mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localPr]);
    if (deviceId === "dev-studio") {
      if (failStudio) {
        return Promise.reject(new Error("Too many concurrent requests on this connection."));
      }
      return Promise.resolve([studioPr]);
    }
    return Promise.resolve([]);
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let prIds: string[] = [];
  mount(client, () => {
    prIds = (usePullRequests().data ?? []).map((pr) => pr.id);
    return null;
  });

  await act(() => delay(20));
  expect(prIds).toEqual(["pr-local", "pr-studio"]);

  failStudio = true;
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.pullRequests });
    await delay(20);
  });
  expect(prIds).toEqual(["pr-local", "pr-studio"]);

  studioState = { state: "disconnected" };
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.pullRequests });
    await delay(20);
  });
  expect(prIds).toEqual(["pr-local"]);
  client.clear();
});

it("preserves cached remote streams and repositories when remoteConnections fails transiently", async () => {
  const { mockBackend } = await import("./mock");
  const template = (await mockBackend.listStreams())[0];
  if (!template) throw new Error("expected mock stream");
  const studioRepo = makeRepoView("repo-widgets", { owner: "acme", name: "widgets" });
  const studioStream: StreamSummary = {
    ...template,
    deviceId: "dev-studio",
    deviceName: "Studio",
    stream: {
      ...template.stream,
      id: "s-studio",
      repositoryId: "repo-widgets",
      deviceId: "dev-studio",
    },
  };

  let connectionsFail = false;
  remoteConnections.mockImplementation(() =>
    connectionsFail
      ? Promise.reject(new Error("Temporary IPC error"))
      : Promise.resolve([
          makeRemoteConnection("dev-studio", "Studio", {
            state: "connected",
            address: "100.64.0.2:47323",
          }),
        ]),
  );
  listStreams.mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioStream] : []),
  );
  listRepositories.mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioRepo] : []),
  );

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let wovenIds: string[] = [];
  let repoIds: string[] = [];
  mount(client, () => {
    wovenIds = (useStreams().data ?? []).map((s) => s.stream.id);
    repoIds = (useWovenRepositories().data ?? []).map((view) => view.repository.id);
    return null;
  });

  await act(() => delay(20));
  expect(wovenIds).toEqual(["s-studio"]);
  expect(repoIds).toEqual(["repo-widgets"]);

  connectionsFail = true;
  await act(async () => {
    await client.invalidateQueries({ queryKey: queryKeys.streams });
    await client.invalidateQueries({ queryKey: queryKeys.wovenRepositories });
    await delay(20);
  });
  expect(wovenIds).toEqual(["s-studio"]);
  expect(repoIds).toEqual(["repo-widgets"]);
  client.clear();
});

it("invalidates overlaid stream views ahead of secondary queries after an action", async () => {
  dispatch.mockResolvedValueOnce({
    type: "attention_set",
    stream: { ...stream, attention: "done" },
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const order: string[] = [];
  const watch = (label: string, queryKey: readonly unknown[]) => {
    client.setQueryData(queryKey, "before");
    return new QueryObserver(client, {
      queryKey,
      queryFn: () => {
        order.push(label);
        return Promise.resolve("after");
      },
      staleTime: Infinity,
    }).subscribe(() => undefined);
  };
  const stops = [
    watch("pullRequests", queryKeys.pullRequests),
    watch("streams", queryKeys.streams),
    watch("stream", queryKeys.stream("a")),
  ];
  try {
    const mutation = new MutationObserver(client, dispatchOptions(client));
    await mutation.mutate({
      type: "set_attention",
      streamId: "a",
      change: { state: "done" },
    });
    expect(order.indexOf("streams")).toBeLessThan(order.indexOf("pullRequests"));
    expect(order.indexOf("stream")).toBeLessThan(order.indexOf("pullRequests"));
  } finally {
    for (const stop of stops) stop();
    client.clear();
  }
});

it("creates a stream on an explicit remote device and registers its ownership immediately", async () => {
  dispatch.mockResolvedValueOnce({
    type: "stream_created",
    stream: {
      ...stream,
      id: "s-new-remote",
      title: "Untitled stream",
      repositoryId: "repo-studio",
      deviceId: "dev-studio",
    },
  });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let create: ReturnType<typeof useCreateStreamOnDevice>["mutateAsync"] | undefined;
  mount(client, () => {
    create = useCreateStreamOnDevice().mutateAsync;
    return null;
  });

  await act(async () => {
    const outcome = await create?.({
      deviceId: "dev-studio",
      action: {
        type: "create_stream",
        title: "",
        intent: "",
        repositoryId: "repo-studio",
        parentId: null,
        source: null,
        localCheckout: false,
      },
    });
    expect(outcome?.type).toBe("stream_created");
  });

  expect(dispatch).toHaveBeenCalledWith(
    {
      type: "create_stream",
      title: "",
      intent: "",
      repositoryId: "repo-studio",
      parentId: null,
      source: null,
      localCheckout: false,
    },
    "dev-studio",
  );
  expect(resolveStreamDevice(client, "s-new-remote")).toBe("dev-studio");
  client.clear();
});

it("moves a fresh stream to another computer, preserving fields and new-stream state", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const sourceDetail = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-local-draft",
        title: "Remote work",
        intent: "Freshly flushed context",
        kind: "issue" as const,
        workType: "Feature",
        note: { text: "Quick note", writtenAt: 900 },
        pinnedAt: 1000,
        parentId: null,
      },
    },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  streamDetail.mockResolvedValueOnce(sourceDetail);
  let sourceIntent = sourceDetail.summary.stream.intent;
  let sourceRevision = sourceDetail.context.revision;
  let sourceNote: { text: string; writtenAt: number } | null = sourceDetail.summary.stream.note;
  let sourcePinnedAt: number | null = sourceDetail.summary.stream.pinnedAt;
  dispatch.mockImplementation((action, deviceId) => {
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: {
          ...sourceDetail.summary.stream,
          id: "s-moved-remote",
          title: action.title,
          intent: action.intent,
          repositoryId: action.repositoryId,
          kind: action.kind ?? "issue",
          deviceId: "dev-studio",
        },
      });
    }
    if (deviceId === undefined) {
      if (action.type === "edit_context") {
        if (action.baseRevision !== sourceRevision) {
          return Promise.reject(
            new BackendError({
              kind: "conflict",
              message: "The context changed.",
              detail: null,
              existingStreamId: null,
              existingRepositoryId: null,
            }),
          );
        }
        sourceIntent = action.markdown.trim();
        sourceRevision += 1;
        return Promise.resolve({
          type: "context_changed",
          stream: { ...sourceDetail.summary.stream, intent: sourceIntent },
          revision: sourceRevision,
        });
      }
      if (action.type === "set_note") {
        sourceNote =
          action.text.trim() === "" ? null : { text: action.text.trim(), writtenAt: 901 };
      }
      if (action.type === "set_stream_pinned") {
        sourcePinnedAt = action.pinned ? 1001 : null;
      }
    }
    if (action.type === "discard_stream") {
      if (sourceIntent.trim() !== "" || sourceNote !== null || sourcePinnedAt !== null) {
        return Promise.reject(
          new BackendError({
            kind: "invalid",
            message: "This stream has work in it. Archive it instead.",
            detail: null,
            existingStreamId: null,
            existingRepositoryId: null,
          }),
        );
      }
      return Promise.resolve({ type: "stream_discarded", streamId: action.streamId });
    }
    return Promise.resolve({
      type: "stream_edited",
      stream: {
        ...sourceDetail.summary.stream,
        id: "streamId" in action ? action.streamId : sourceDetail.summary.stream.id,
      },
    });
  });

  markNew("s-local-draft");
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  let newId: string | undefined;
  await act(async () => {
    newId = await move?.({
      detail: sourceDetail,
      sourceDeviceId: undefined,
      targetDeviceId: "dev-studio",
      targetRepositoryId: "repo-studio",
      targetMachineName: "Mac Studio",
    });
  });

  expect(newId).toBe("s-moved-remote");
  expect(resolveStreamDevice(client, "s-moved-remote")).toBe("dev-studio");
  expect(isNew("s-local-draft")).toBe(false);
  expect(isNew("s-moved-remote")).toBe(true);
  takeNew("s-moved-remote");

  expect(dispatch).toHaveBeenNthCalledWith(
    1,
    {
      type: "create_stream",
      title: "Remote work",
      intent: "Freshly flushed context",
      repositoryId: "repo-studio",
      parentId: null,
      source: null,
      localCheckout: false,
      kind: "issue",
    },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    2,
    { type: "set_work_type", streamId: "s-moved-remote", workType: "Feature" },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    3,
    { type: "set_note", streamId: "s-moved-remote", text: "Quick note" },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(
    4,
    { type: "set_stream_pinned", streamId: "s-moved-remote", pinned: true },
    "dev-studio",
  );
  expect(dispatch).toHaveBeenNthCalledWith(5, {
    type: "edit_context",
    streamId: "s-local-draft",
    baseRevision: sourceDetail.context.revision,
    markdown: "",
    reason: "Moved to another computer",
  });
  expect(dispatch).toHaveBeenNthCalledWith(6, {
    type: "set_note",
    streamId: "s-local-draft",
    text: "",
  });
  expect(dispatch).toHaveBeenNthCalledWith(7, {
    type: "set_stream_pinned",
    streamId: "s-local-draft",
    pinned: false,
  });
  expect(dispatch).toHaveBeenNthCalledWith(8, {
    type: "discard_stream",
    streamId: "s-local-draft",
  });
  client.clear();
});

it("archives the source stream if discard_stream still rejects due to remaining backend records", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const sourceDetail = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-local-workflow-target",
        title: "Targeted stream",
        intent: "",
        workType: null,
        note: null,
        pinnedAt: null,
        parentId: null,
      },
    },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  streamDetail.mockResolvedValue(sourceDetail);
  dispatch.mockImplementation((action) => {
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: {
          ...sourceDetail.summary.stream,
          id: "s-moved-fallback",
          deviceId: "dev-studio",
        },
      });
    }
    if (action.type === "discard_stream") {
      return Promise.reject(
        new BackendError({
          kind: "invalid",
          message: "This stream has work in it. Archive it instead.",
          detail: null,
          existingStreamId: null,
          existingRepositoryId: null,
        }),
      );
    }
    return Promise.resolve({
      type: "attention_set",
      stream: { ...sourceDetail.summary.stream, attention: "done" },
    });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  let newId: string | undefined;
  await act(async () => {
    newId = await move?.({
      detail: sourceDetail,
      sourceDeviceId: undefined,
      targetDeviceId: "dev-studio",
      targetRepositoryId: null,
      targetMachineName: "Mac Studio",
    });
  });

  expect(newId).toBe("s-moved-fallback");
  expect(dispatch).toHaveBeenNthCalledWith(2, {
    type: "discard_stream",
    streamId: "s-local-workflow-target",
  });
  expect(dispatch).toHaveBeenNthCalledWith(3, {
    type: "set_attention",
    streamId: "s-local-workflow-target",
    change: { state: "done" },
  });
  client.clear();
});

it("keeps the source stream intact if creating on the target computer fails", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const sourceDetail = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-local-keep",
        title: "Keep me",
        intent: "Important text",
        workType: null,
        note: null,
        pinnedAt: null,
        parentId: null,
      },
    },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  streamDetail.mockResolvedValueOnce(sourceDetail);
  dispatch.mockRejectedValueOnce(new Error("Mac Studio is offline"));

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  await expect(
    act(async () => {
      await move?.({
        detail: sourceDetail,
        sourceDeviceId: undefined,
        targetDeviceId: "dev-studio",
        targetRepositoryId: null,
        targetMachineName: "Mac Studio",
      });
    }),
  ).rejects.toThrow("Mac Studio is offline");

  expect(dispatch).toHaveBeenCalledTimes(1);
  client.clear();
});

it("aborts and rolls back the replacement if the source context changed during the move", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const sourceDetail = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-concurrent-edit",
        title: "Edited mid-move",
        intent: "Original intent A",
        workType: null,
        note: null,
        pinnedAt: null,
        parentId: null,
      },
    },
    context: { revision: 2, proposals: [] },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  streamDetail.mockResolvedValueOnce(sourceDetail);

  const calls: { action: Action; deviceId: DeviceId | undefined }[] = [];
  dispatch.mockImplementation((action, deviceId) => {
    calls.push({ action, deviceId });
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: {
          ...sourceDetail.summary.stream,
          id: "s-target-rollback",
          intent: action.intent,
          deviceId: "dev-studio",
        },
      });
    }
    if (deviceId === undefined && action.type === "edit_context") {
      // Simulate concurrent edit B bumping revision from 2 to 3.
      return Promise.reject(
        new BackendError({
          kind: "conflict",
          message: "Context changed while editing.",
          detail: null,
          existingStreamId: null,
          existingRepositoryId: null,
        }),
      );
    }
    if (action.type === "discard_stream") {
      return Promise.resolve({ type: "stream_discarded", streamId: action.streamId });
    }
    return Promise.resolve({ type: "stream_edited", stream: sourceDetail.summary.stream });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  await expect(
    act(async () => {
      await move?.({
        detail: sourceDetail,
        sourceDeviceId: undefined,
        targetDeviceId: "dev-studio",
        targetRepositoryId: null,
        targetMachineName: "Mac Studio",
      });
    }),
  ).rejects.toThrow("Context changed while editing.");

  // Source was never discarded or archived, and replacement was cleared and discarded on target.
  expect(
    calls.some(
      (c) =>
        c.deviceId === undefined &&
        (c.action.type === "discard_stream" || c.action.type === "set_attention"),
    ),
  ).toBe(false);
  expect(calls).toContainEqual({
    deviceId: "dev-studio",
    action: { type: "edit_stream", streamId: "s-target-rollback", title: null, intent: "" },
  });
  expect(calls).toContainEqual({
    deviceId: "dev-studio",
    action: { type: "discard_stream", streamId: "s-target-rollback" },
  });
  client.clear();
});

it("cleans up a partially copied replacement if copying note to target fails", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const sourceDetail = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-partial-target",
        title: "Partial target",
        intent: "Keep intact",
        workType: null,
        note: { text: "Copy me", writtenAt: 10 },
        pinnedAt: null,
        parentId: null,
      },
    },
    context: { revision: 1, proposals: [] },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  streamDetail.mockResolvedValueOnce(sourceDetail);

  const calls: { action: Action; deviceId: DeviceId | undefined }[] = [];
  dispatch.mockImplementation((action, deviceId) => {
    calls.push({ action, deviceId });
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: {
          ...sourceDetail.summary.stream,
          id: "s-half-target",
          intent: action.intent,
          deviceId: "dev-studio",
        },
      });
    }
    if (deviceId === "dev-studio" && action.type === "set_note" && action.text !== "") {
      return Promise.reject(new Error("target note failed"));
    }
    if (action.type === "discard_stream") {
      return Promise.resolve({ type: "stream_discarded", streamId: action.streamId });
    }
    return Promise.resolve({ type: "stream_edited", stream: sourceDetail.summary.stream });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  await expect(
    act(async () => {
      await move?.({
        detail: sourceDetail,
        sourceDeviceId: undefined,
        targetDeviceId: "dev-studio",
        targetRepositoryId: null,
        targetMachineName: "Mac Studio",
      });
    }),
  ).rejects.toThrow("target note failed");

  expect(calls.some((c) => c.deviceId === undefined)).toBe(false);
  expect(calls).toContainEqual({
    deviceId: "dev-studio",
    action: { type: "edit_stream", streamId: "s-half-target", title: null, intent: "" },
  });
  expect(calls).toContainEqual({
    deviceId: "dev-studio",
    action: { type: "discard_stream", streamId: "s-half-target" },
  });
  client.clear();
});

it("restores source intent and removes the replacement if source cleanup fails midway", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const sourceDetail = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-partial-source",
        title: "Partial source cleanup",
        intent: "Original context",
        workType: null,
        note: { text: "Important note", writtenAt: 10 },
        pinnedAt: null,
        parentId: null,
      },
    },
    context: { revision: 3, proposals: [] },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  streamDetail.mockResolvedValueOnce(sourceDetail);

  const calls: { action: Action; deviceId: DeviceId | undefined }[] = [];
  dispatch.mockImplementation((action, deviceId) => {
    calls.push({ action, deviceId });
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: {
          ...sourceDetail.summary.stream,
          id: "s-target-cleanup",
          intent: action.intent,
          deviceId: "dev-studio",
        },
      });
    }
    if (deviceId === undefined && action.type === "edit_context") {
      return Promise.resolve({
        type: "context_changed",
        stream: { ...sourceDetail.summary.stream, intent: action.markdown },
        revision: action.baseRevision + 1,
      });
    }
    if (deviceId === undefined && action.type === "set_note" && action.text === "") {
      return Promise.reject(new Error("source note clear failed"));
    }
    if (action.type === "discard_stream") {
      return Promise.resolve({ type: "stream_discarded", streamId: action.streamId });
    }
    return Promise.resolve({
      type: "stream_edited",
      stream: {
        ...sourceDetail.summary.stream,
        id: "streamId" in action ? action.streamId : sourceDetail.summary.stream.id,
      },
    });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  await expect(
    act(async () => {
      await move?.({
        detail: sourceDetail,
        sourceDeviceId: undefined,
        targetDeviceId: "dev-studio",
        targetRepositoryId: null,
        targetMachineName: "Mac Studio",
      });
    }),
  ).rejects.toThrow("source note clear failed");

  // Source intent was restored at the cleared revision (4), and target replacement was discarded.
  expect(calls).toContainEqual({
    deviceId: undefined,
    action: {
      type: "edit_context",
      streamId: "s-partial-source",
      baseRevision: 4,
      markdown: "Original context",
      reason: "Restored after failed computer switch",
    },
  });
  expect(calls).toContainEqual({
    deviceId: "dev-studio",
    action: { type: "discard_stream", streamId: "s-target-cleanup" },
  });
  client.clear();
});

it("refuses to archive an empty source when a concurrent edit arrives before discard", async () => {
  const { mockBackend } = await import("./mock");
  const sample = (await mockBackend.listStreams())[0];
  if (!sample) throw new Error("Expected a mock stream");
  const baseDetail = await mockBackend.streamDetail(sample.stream.id);
  const emptySource = {
    ...baseDetail,
    summary: {
      ...baseDetail.summary,
      stream: {
        ...baseDetail.summary.stream,
        id: "s-empty-race",
        title: "Empty at snapshot",
        intent: "",
        workType: null,
        note: null,
        pinnedAt: null,
        parentId: null,
      },
    },
    context: { revision: 0, proposals: [] },
    sessions: [],
    terminals: [],
    descendants: [],
    links: [],
    contextThreads: [],
    environment: null,
    pullRequest: null,
    streamWorkflow: { ...baseDetail.streamWorkflow, instance: null },
    attachedWorkflow: { ...baseDetail.attachedWorkflow, run: null },
    hasStoredFiles: false,
  };
  const editedSource = {
    ...emptySource,
    summary: {
      ...emptySource.summary,
      stream: { ...emptySource.summary.stream, intent: "Typed B during move" },
    },
    context: { revision: 1, proposals: [] },
  };
  streamDetail.mockResolvedValueOnce(emptySource).mockResolvedValueOnce(editedSource);

  const calls: { action: Action; deviceId: DeviceId | undefined }[] = [];
  dispatch.mockImplementation((action, deviceId) => {
    calls.push({ action, deviceId });
    if (action.type === "create_stream") {
      return Promise.resolve({
        type: "stream_created",
        stream: { ...emptySource.summary.stream, id: "s-race-target", deviceId: "dev-studio" },
      });
    }
    if (deviceId === undefined && action.type === "discard_stream") {
      return Promise.reject(
        new BackendError({
          kind: "invalid",
          message: "This stream has work in it. Archive it instead.",
          detail: null,
          existingStreamId: null,
          existingRepositoryId: null,
        }),
      );
    }
    if (action.type === "discard_stream") {
      return Promise.resolve({ type: "stream_discarded", streamId: action.streamId });
    }
    return Promise.resolve({ type: "stream_edited", stream: emptySource.summary.stream });
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  let move: ReturnType<typeof useMoveStreamToMachine>["mutateAsync"] | undefined;
  mount(client, () => {
    move = useMoveStreamToMachine().mutateAsync;
    return null;
  });

  await expect(
    act(async () => {
      await move?.({
        detail: emptySource,
        sourceDeviceId: undefined,
        targetDeviceId: "dev-studio",
        targetRepositoryId: null,
        targetMachineName: "Mac Studio",
      });
    }),
  ).rejects.toThrow("changed while moving");

  expect(calls.some((c) => c.action.type === "set_attention")).toBe(false);
  expect(calls).toContainEqual({
    deviceId: "dev-studio",
    action: { type: "discard_stream", streamId: "s-race-target" },
  });
  client.clear();
});
