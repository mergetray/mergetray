import { WEBSITE_DEMO } from "../lib/websiteDemo";
import {
  focusManager,
  MutationObserver,
  mutationOptions,
  skipToken,
  keepPreviousData,
  queryOptions,
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
  type Query,
  type QueryKey,
} from "@tanstack/react-query";
import {
  createContext,
  createElement,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { applyAgentPreference, withAgentPreferences } from "../lib/agentPreference";

import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { ApprovalId } from "../bindings/ApprovalId";
import type { AttentionChange } from "../bindings/AttentionChange";
import type { CodeScope } from "../bindings/CodeScope";
import type { DeviceId } from "../bindings/DeviceId";
import type { DingusSkinId } from "../bindings/DingusSkinId";
import { assistantNameOf } from "../lib/dingus/assistantName";
import type { MetricsGrain } from "../bindings/MetricsGrain";
import type { PullRequest } from "../bindings/PullRequest";
import type { PullRequestId } from "../bindings/PullRequestId";
import type { RemoteAccessState } from "../bindings/RemoteAccessState";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RemotePairTarget } from "../bindings/RemotePairTarget";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { ReviewCommentId } from "../bindings/ReviewCommentId";
import type { ServerId } from "../bindings/ServerId";
import type { SimulatorInput } from "../bindings/SimulatorInput";
import type { SessionDetail } from "../bindings/SessionDetail";
import type { SessionId } from "../bindings/SessionId";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Stream } from "../bindings/Stream";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import type { StreamRunId } from "../bindings/StreamRunId";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { TerminalId } from "../bindings/TerminalId";
import type { TriggerId } from "../bindings/TriggerId";
import type { UpdateStatus } from "../bindings/UpdateStatus";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowRun } from "../bindings/WorkflowRun";
import type { WorkflowRunId } from "../bindings/WorkflowRunId";
import {
  hasReadableStreams,
  isLocalOnlyAction,
  mergePullRequests,
  mergeStreams,
  mergeWovenRepositories,
  remoteDeviceIdOf,
} from "../lib/devices";
import { canChangeMachine, type MachineRepositories } from "../lib/newStreamTarget";
import { markNew, takeNew } from "../lib/newStream";
import { noteHandEdit } from "../lib/handEdits";
import { findModel } from "../lib/modelOptions";
import { utcOffsetMinutes } from "../lib/metrics";
import { parseAppZoom } from "../lib/zoom";
import { apiErrorOf, backend } from "./index";
import { actionFeedback } from "./actionFeedback";
import { optimisticStreams, optimisticComments, pendingActions } from "./optimistic";

const StreamDeviceContext = createContext<DeviceId | undefined>(undefined);

/** Scopes in-stream queries and actions to the stream's owning device. */
export function StreamDeviceProvider({
  deviceId,
  children,
}: {
  deviceId: DeviceId | undefined;
  children: ReactNode;
}) {
  return createElement(StreamDeviceContext.Provider, { value: deviceId }, children);
}

/** The owning remote device of the surrounding stream view, or `undefined` when local. */
export function useStreamDeviceContext(): DeviceId | undefined {
  return useContext(StreamDeviceContext);
}

interface DeviceRegistry {
  localDeviceId: DeviceId | undefined;
  streams: Map<StreamId, DeviceId | undefined>;
  sessions: Map<SessionId, DeviceId | undefined>;
  terminals: Map<TerminalId, DeviceId | undefined>;
  pullRequests: Map<PullRequestId, DeviceId | undefined>;
  reviewComments: Map<ReviewCommentId, DeviceId | undefined>;
  approvals: Map<ApprovalId, DeviceId | undefined>;
  streamRuns: Map<StreamRunId, DeviceId | undefined>;
  workflowRuns: Map<WorkflowRunId, DeviceId | undefined>;
  repositories: Map<RepositoryId, DeviceId | undefined>;
  remoteRepositoriesCache: Map<DeviceId, RepositoryView[]>;
  remoteStreamsCache: Map<DeviceId, StreamSummary[]>;
  remotePullRequestsCache: Map<DeviceId, PullRequest[]>;
  listeners: Set<() => void>;
  version: number;
}

const deviceRegistries = new WeakMap<QueryClient, DeviceRegistry>();

function registryOf(client: QueryClient): DeviceRegistry {
  let registry = deviceRegistries.get(client);
  if (registry === undefined) {
    registry = {
      localDeviceId: undefined,
      streams: new Map(),
      sessions: new Map(),
      terminals: new Map(),
      pullRequests: new Map(),
      reviewComments: new Map(),
      approvals: new Map(),
      streamRuns: new Map(),
      workflowRuns: new Map(),
      repositories: new Map(),
      remoteRepositoriesCache: new Map(),
      remoteStreamsCache: new Map(),
      remotePullRequestsCache: new Map(),
      listeners: new Set(),
      version: 0,
    };
    deviceRegistries.set(client, registry);
  }
  return registry;
}

async function loadRemoteConnections(
  client: QueryClient,
): Promise<{ connections: RemoteHostConnectionStatus[]; failed: boolean }> {
  try {
    return { connections: await backend.remoteConnections(), failed: false };
  } catch {
    return {
      connections:
        client.getQueryData<RemoteHostConnectionStatus[]>(queryKeys.remoteConnections) ?? [],
      failed: true,
    };
  }
}

function setMapEntry<K>(map: Map<K, DeviceId | undefined>, key: K, value: DeviceId | undefined) {
  if (map.has(key) && map.get(key) === value) return false;
  map.set(key, value);
  return true;
}

function notifyRegistry(registry: DeviceRegistry) {
  registry.version += 1;
  for (const listener of registry.listeners) listener();
}

function recordStreamSummaries(
  client: QueryClient,
  summaries: readonly StreamSummary[],
  deviceId: DeviceId | undefined,
) {
  const registry = registryOf(client);
  let changed = false;
  if (deviceId === undefined && registry.localDeviceId === undefined) {
    const first = summaries[0];
    if (first !== undefined) {
      registry.localDeviceId = first.deviceId;
      changed = true;
    }
  }
  for (const summary of summaries) {
    if (setMapEntry(registry.streams, summary.stream.id, deviceId)) changed = true;
    for (const exec of summary.status.execution) {
      if (setMapEntry(registry.sessions, exec.sessionId, deviceId)) changed = true;
    }
    for (const source of summary.unreadSources) {
      if (source.type === "session_output") {
        if (setMapEntry(registry.sessions, source.sessionId, deviceId)) changed = true;
      }
    }
  }
  if (changed) notifyRegistry(registry);
}

function recordStreamDetail(
  client: QueryClient,
  detail: StreamDetail,
  deviceId: DeviceId | undefined,
) {
  const registry = registryOf(client);
  let changed = false;
  if (deviceId === undefined && registry.localDeviceId === undefined) {
    registry.localDeviceId = detail.summary.deviceId;
    changed = true;
  }
  const allSummaries = [
    detail.summary,
    ...detail.ancestors,
    ...detail.descendants.map((d) => d.summary),
  ];
  for (const summary of allSummaries) {
    if (setMapEntry(registry.streams, summary.stream.id, deviceId)) changed = true;
  }
  for (const entry of detail.sessions) {
    if (setMapEntry(registry.sessions, entry.session.id, deviceId)) changed = true;
  }
  for (const terminal of detail.terminals) {
    if (setMapEntry(registry.terminals, terminal.session.id, deviceId)) changed = true;
  }
  if (detail.pullRequest !== null) {
    if (setMapEntry(registry.pullRequests, detail.pullRequest.id, deviceId)) changed = true;
  }
  if (detail.attachedWorkflow.run !== null) {
    if (setMapEntry(registry.streamRuns, detail.attachedWorkflow.run.id, deviceId)) changed = true;
  }
  if (detail.repository !== null) {
    if (setMapEntry(registry.repositories, detail.repository.repository.id, deviceId)) {
      changed = true;
    }
  }
  if (changed) notifyRegistry(registry);
}

function recordSessionDetail(
  client: QueryClient,
  detail: SessionDetail,
  deviceId: DeviceId | undefined,
) {
  const registry = registryOf(client);
  let changed = false;
  if (setMapEntry(registry.sessions, detail.summary.session.id, deviceId)) changed = true;
  for (const approval of detail.approvals) {
    if (setMapEntry(registry.approvals, approval.id, deviceId)) changed = true;
  }
  if (changed) notifyRegistry(registry);
}

function recordStreamCode(
  client: QueryClient,
  code: StreamCode | null,
  deviceId: DeviceId | undefined,
) {
  if (code === null) return;
  const registry = registryOf(client);
  let changed = false;
  for (const file of code.files) {
    for (const comment of file.comments) {
      if (setMapEntry(registry.reviewComments, comment.id, deviceId)) changed = true;
    }
  }
  for (const comment of code.unlistedComments) {
    if (setMapEntry(registry.reviewComments, comment.id, deviceId)) changed = true;
  }
  if (changed) notifyRegistry(registry);
}

function recordWorkflowRuns(
  client: QueryClient,
  runs: readonly WorkflowRun[],
  deviceId: DeviceId | undefined,
) {
  const registry = registryOf(client);
  let changed = false;
  for (const run of runs) {
    if (setMapEntry(registry.workflowRuns, run.id, deviceId)) changed = true;
  }
  if (changed) notifyRegistry(registry);
}

function recordActionOutcome(
  client: QueryClient,
  outcome: ActionOutcome,
  deviceId: DeviceId | undefined,
) {
  const registry = registryOf(client);
  let changed = false;
  if (
    outcome.type === "stream_created" ||
    outcome.type === "stream_edited" ||
    outcome.type === "stream_moved"
  ) {
    if (setMapEntry(registry.streams, outcome.stream.id, deviceId)) changed = true;
  } else if (
    outcome.type === "session_started" ||
    outcome.type === "session_updated" ||
    outcome.type === "session_message_queued"
  ) {
    if (setMapEntry(registry.streams, outcome.stream.id, deviceId)) changed = true;
    if (setMapEntry(registry.sessions, outcome.session.id, deviceId)) changed = true;
  } else if (outcome.type === "terminal_opened" || outcome.type === "terminal_closed") {
    if (setMapEntry(registry.streams, outcome.stream.id, deviceId)) changed = true;
    if (setMapEntry(registry.terminals, outcome.terminal.id, deviceId)) changed = true;
  } else if (outcome.type === "pull_request_recorded" || outcome.type === "pull_request_updated") {
    if (setMapEntry(registry.streams, outcome.stream.id, deviceId)) changed = true;
    if (setMapEntry(registry.pullRequests, outcome.pullRequest.id, deviceId)) changed = true;
  } else if (outcome.type === "review_comments_changed") {
    if (setMapEntry(registry.streams, outcome.stream.id, deviceId)) changed = true;
    if (setMapEntry(registry.reviewComments, outcome.commentId, deviceId)) changed = true;
  } else if (outcome.type === "stream_run_updated") {
    if (setMapEntry(registry.streamRuns, outcome.run.id, deviceId)) changed = true;
  } else if (outcome.type === "workflow_run_updated") {
    if (setMapEntry(registry.workflowRuns, outcome.run.id, deviceId)) changed = true;
  } else if (outcome.type === "repository_registered") {
    if (setMapEntry(registry.repositories, outcome.repository.id, deviceId)) changed = true;
  }
  if (changed) notifyRegistry(registry);
}

function cachedStreamDeviceId(item: unknown, streamId: StreamId): DeviceId | undefined {
  if (typeof item !== "object" || item === null || !("stream" in item) || !("deviceId" in item)) {
    return undefined;
  }
  const { stream, deviceId } = item;
  if (
    typeof stream !== "object" ||
    stream === null ||
    !("id" in stream) ||
    stream.id !== streamId ||
    typeof deviceId !== "string"
  ) {
    return undefined;
  }
  return deviceId;
}

/** Resolves a stream's remote `DeviceId` (`undefined` for local) from cached queries. */
/**
 * A device recorded for a stream, or what it holds, is read through
 * `remoteDeviceIdOf`: one recorded as this Mac's own id before the app knew
 * that id still counts as local.
 */
export function resolveStreamDevice(
  client: QueryClient,
  streamId: StreamId,
  fallback?: DeviceId,
): DeviceId | undefined {
  const registry = registryOf(client);
  if (registry.streams.has(streamId))
    return remoteDeviceIdOf(registry.streams.get(streamId), registry.localDeviceId);
  const cached: unknown = client.getQueryData(queryKeys.streams);
  if (Array.isArray(cached)) {
    const items: readonly unknown[] = cached;
    for (const item of items) {
      const owner = cachedStreamDeviceId(item, streamId);
      if (owner !== undefined) return remoteDeviceIdOf(owner, registry.localDeviceId);
    }
  }
  return remoteDeviceIdOf(fallback, registry.localDeviceId);
}

/** Resolves a session's remote `DeviceId` (`undefined` for local) from cached queries. */
export function resolveSessionDevice(
  client: QueryClient,
  sessionId: SessionId,
  fallback?: DeviceId,
): DeviceId | undefined {
  const registry = registryOf(client);
  if (registry.sessions.has(sessionId))
    return remoteDeviceIdOf(registry.sessions.get(sessionId), registry.localDeviceId);
  return remoteDeviceIdOf(fallback, registry.localDeviceId);
}

/** Resolves a terminal's remote `DeviceId` (`undefined` for local) from cached queries. */
export function resolveTerminalDevice(
  client: QueryClient,
  terminalId: TerminalId,
  fallback?: DeviceId,
): DeviceId | undefined {
  const registry = registryOf(client);
  if (registry.terminals.has(terminalId))
    return remoteDeviceIdOf(registry.terminals.get(terminalId), registry.localDeviceId);
  return remoteDeviceIdOf(fallback, registry.localDeviceId);
}

function resolveActionDevice(
  client: QueryClient,
  action: Action,
  explicit?: DeviceId,
  fallback?: DeviceId,
): DeviceId | undefined {
  if (isLocalOnlyAction(action)) return undefined;
  const registry = registryOf(client);
  if (explicit !== undefined) return remoteDeviceIdOf(explicit, registry.localDeviceId);
  if (action.type === "create_stream") {
    return action.parentId === null
      ? undefined
      : resolveStreamDevice(client, action.parentId, fallback);
  }
  if (action.type === "set_parent") {
    if (action.parentId !== null) return resolveStreamDevice(client, action.parentId, fallback);
    const first = action.streamIds[0];
    return first === undefined ? fallback : resolveStreamDevice(client, first, fallback);
  }
  if ("streamId" in action) return resolveStreamDevice(client, action.streamId, fallback);
  if ("sessionId" in action) return resolveSessionDevice(client, action.sessionId, fallback);
  if ("terminalId" in action) return resolveTerminalDevice(client, action.terminalId, fallback);
  if ("approvalId" in action) {
    return registry.approvals.has(action.approvalId)
      ? remoteDeviceIdOf(registry.approvals.get(action.approvalId), registry.localDeviceId)
      : remoteDeviceIdOf(fallback, registry.localDeviceId);
  }
  if ("commentId" in action) {
    return registry.reviewComments.has(action.commentId)
      ? remoteDeviceIdOf(registry.reviewComments.get(action.commentId), registry.localDeviceId)
      : remoteDeviceIdOf(fallback, registry.localDeviceId);
  }
  if ("pullRequestId" in action) {
    return registry.pullRequests.has(action.pullRequestId)
      ? remoteDeviceIdOf(registry.pullRequests.get(action.pullRequestId), registry.localDeviceId)
      : remoteDeviceIdOf(fallback, registry.localDeviceId);
  }
  if ("runId" in action) {
    if (registry.streamRuns.has(action.runId))
      return remoteDeviceIdOf(registry.streamRuns.get(action.runId), registry.localDeviceId);
    if (registry.workflowRuns.has(action.runId))
      return remoteDeviceIdOf(registry.workflowRuns.get(action.runId), registry.localDeviceId);
    return remoteDeviceIdOf(fallback, registry.localDeviceId);
  }
  if ("repositoryId" in action && action.repositoryId !== null) {
    return registry.repositories.has(action.repositoryId)
      ? remoteDeviceIdOf(registry.repositories.get(action.repositoryId), registry.localDeviceId)
      : remoteDeviceIdOf(fallback, registry.localDeviceId);
  }
  return undefined;
}

function useRegistryVersion(client: QueryClient): number {
  const registry = registryOf(client);
  return useSyncExternalStore(
    useCallback(
      (listener) => {
        registry.listeners.add(listener);
        return () => {
          registry.listeners.delete(listener);
        };
      },
      [registry],
    ),
    () => registry.version,
    () => registry.version,
  );
}

/** Subscribes to the remote `DeviceId` owning `streamId`, or `undefined` when local. */
export function useStreamDevice(streamId: StreamId | null): DeviceId | undefined {
  const client = useQueryClient();
  const contextDevice = useStreamDeviceContext();
  useRegistryVersion(client);
  if (streamId === null) return undefined;
  return resolveStreamDevice(client, streamId, contextDevice);
}

/** Subscribes to the remote `DeviceId` owning `sessionId`, or `undefined` when local. */
export function useSessionDevice(sessionId: SessionId | null): DeviceId | undefined {
  const client = useQueryClient();
  const contextDevice = useStreamDeviceContext();
  useRegistryVersion(client);
  if (sessionId === null) return undefined;
  return resolveSessionDevice(client, sessionId, contextDevice);
}

/** Subscribes to the remote `DeviceId` owning `terminalId`, or `undefined` when local. */
export function useTerminalDevice(terminalId: TerminalId | null): DeviceId | undefined {
  const client = useQueryClient();
  const contextDevice = useStreamDeviceContext();
  useRegistryVersion(client);
  if (terminalId === null) return undefined;
  return resolveTerminalDevice(client, terminalId, contextDevice);
}

function withDeviceKey<T extends readonly unknown[]>(
  base: T,
  deviceId?: DeviceId,
): T | readonly [...T, DeviceId] {
  return deviceId === undefined ? base : ([...base, deviceId] as const);
}

export const queryKeys = {
  reviewers: (id: StreamId, deviceId?: DeviceId) =>
    withDeviceKey(["reviewers", id] as const, deviceId),
  observationTools: ["observationTools"] as const,
  deviceObservationTools: (deviceId?: DeviceId) =>
    withDeviceKey(["observationTools"] as const, deviceId),
  pullRequestDraft: (id: StreamId, deviceId?: DeviceId) =>
    withDeviceKey(["pull-request-draft", id] as const, deviceId),
  mergeMethods: (id: StreamId, deviceId?: DeviceId) =>
    withDeviceKey(["merge-methods", id] as const, deviceId),
  promptCommands: (id: StreamId, provider: SessionProvider, deviceId?: DeviceId) =>
    withDeviceKey(["prompt-commands", id, provider] as const, deviceId),
  promptFiles: (
    id: StreamId,
    provider: SessionProvider,
    search: string | null,
    deviceId?: DeviceId,
  ) => withDeviceKey(["prompt-files", id, provider, search] as const, deviceId),
  sessionImage: (id: SessionId | null, href: string, deviceId?: DeviceId) =>
    withDeviceKey(["session-image", id, href] as const, deviceId),
  pullRequestAvatar: (url: string | null, deviceId?: DeviceId) =>
    withDeviceKey(["pull-request-avatar", url] as const, deviceId),
  attachedImage: (path: string, deviceId?: DeviceId) =>
    withDeviceKey(["attached-image", path] as const, deviceId),
  commentImage: (url: string, deviceId?: DeviceId) =>
    withDeviceKey(["comment-image", url] as const, deviceId),
  appUpdateStatus: ["app-update-status"] as const,
  sessionSuggestion: (id: SessionId, turnId: string | undefined, deviceId?: DeviceId) =>
    withDeviceKey(["session-suggestion", id, turnId] as const, deviceId),
  streamCode: (id: StreamId, scope: CodeScope, deviceId?: DeviceId) =>
    withDeviceKey(["stream-code", id, scope] as const, deviceId),
  streamWorkflowRuns: (id: StreamId, deviceId?: DeviceId) =>
    withDeviceKey(["stream-workflow-runs", id] as const, deviceId),
  repositories: ["repositories"] as const,
  wovenRepositories: ["repositories", "woven"] as const,
  connectedMachineRepositories: (connectedKey: string) =>
    ["repositories", "connected-machines", connectedKey] as const,
  deviceRepositories: (deviceId?: DeviceId) =>
    withDeviceKey(["repositories", "device"] as const, deviceId),
  settings: ["settings"] as const,
  deviceSettings: (deviceId?: DeviceId) => withDeviceKey(["settings"] as const, deviceId),
  deviceIdentity: ["device-identity"] as const,
  remoteAccessState: ["remote-access-state"] as const,
  remoteConnections: ["remote-connections"] as const,
  tailscaleDiscovery: ["tailscale-discovery"] as const,
  streams: ["streams"] as const,
  localStreams: ["streams", "local"] as const,
  pullRequests: ["pull-requests"] as const,
  oracleStream: ["oracle-stream"] as const,
  oracleChats: (query: string) => ["oracle-chats", query] as const,
  dingusPrompt: ["dingus-prompt"] as const,
  dingusSkins: ["dingus-skins"] as const,
  stream: (id: StreamId, deviceId?: DeviceId) => withDeviceKey(["stream", id] as const, deviceId),
  contextHistory: (id: StreamId, deviceId?: DeviceId) =>
    withDeviceKey(["context-history", id] as const, deviceId),
  environment: (id: StreamId, deviceId?: DeviceId) =>
    withDeviceKey(["environment", id] as const, deviceId),
  preview: (id: StreamId, deviceId?: DeviceId) => withDeviceKey(["preview", id] as const, deviceId),
  simulatorDevice: (id: StreamId, serverId: ServerId, udid: string) =>
    ["simulator-device", id, serverId, udid] as const,
  session: (id: SessionId, deviceId?: DeviceId) =>
    withDeviceKey(["session", id] as const, deviceId),
  models: (provider: SessionProvider, deviceId?: DeviceId) =>
    withDeviceKey(["models", provider] as const, deviceId),
  actionLog: ["action-log"] as const,
  diagnostics: ["diagnostics"] as const,
  interfaceZoom: ["interfaceZoom"] as const,
  launchTelemetryStatus: ["launch-telemetry-status"] as const,
  agentTools: ["agent-tools"] as const,
  setupStatus: ["setup-status"] as const,
  runningSetupTerminals: ["running-setup-terminals"] as const,
  worktrees: ["worktrees"] as const,
  runningTerminals: ["running-terminals"] as const,
  workflows: ["workflows"] as const,
  attachedWorkflows: ["attachedWorkflows"] as const,
  deviceAttachedWorkflows: (deviceId?: DeviceId) =>
    withDeviceKey(["attachedWorkflows"] as const, deviceId),
  sharedNodes: ["sharedNodes"] as const,
  workflow: (id: WorkflowId | undefined, deviceId?: DeviceId) =>
    withDeviceKey(["workflow", id] as const, deviceId),
  workflowExport: (id: WorkflowId | undefined) => ["workflow-export", id] as const,
  workflowValidation: (definition: WorkflowDefinition) =>
    ["workflow-validation", definition] as const,
  metrics: (days: number, grain: MetricsGrain) => ["metrics", days, grain] as const,
  triggers: ["triggers"] as const,
  deliveries: (id: TriggerId) => ["deliveries", id] as const,
  voiceStatus: ["voice-status"] as const,
  notificationStatus: ["notification-status"] as const,
};

/** Whether macOS lets MergeTray notify. Rechecked on focus, so it updates after System Settings. */
export const useNotificationStatus = () =>
  useQuery({
    queryKey: queryKeys.notificationStatus,
    queryFn: () => backend.notificationStatus(),
    refetchOnWindowFocus: "always",
  });

export function useRequestNotificationPermission() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => backend.requestNotificationPermission(),
    onSuccess: (status) => {
      client.setQueryData(queryKeys.notificationStatus, status);
    },
  });
}

export function useSendTestNotification() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: () => backend.sendTestNotification(),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: queryKeys.notificationStatus });
    },
  });
}

export function useOpenNotificationSettings() {
  return useMutation({ mutationFn: () => backend.openNotificationSettings() });
}

/** Whether Dingus's voice is set up: a key saved, and his voice. Never the key itself. */
export function useVoiceStatus(enabled = true) {
  return useQuery({
    queryKey: queryKeys.voiceStatus,
    queryFn: () => backend.voiceStatus(),
    enabled,
  });
}

/** Asks the core afresh whether an OpenAI key is saved, for the mic button. */
export function useCheckVoiceKey(): () => Promise<boolean> {
  const client = useQueryClient();
  return useCallback(async () => {
    const status = await client.query({
      queryKey: queryKeys.voiceStatus,
      queryFn: () => backend.voiceStatus(),
      staleTime: 0,
    });
    return status.key === "saved";
  }, [client]);
}

export function useRepositories(deviceId?: DeviceId) {
  const client = useQueryClient();
  return useQuery({
    queryKey:
      deviceId === undefined ? queryKeys.repositories : queryKeys.deviceRepositories(deviceId),
    queryFn: async () => {
      const views =
        deviceId === undefined
          ? await backend.listRepositories()
          : await backend.listRepositories(deviceId);
      const registry = registryOf(client);
      let changed = false;
      for (const view of views) {
        if (setMapEntry(registry.repositories, view.repository.id, deviceId)) changed = true;
      }
      if (changed) notifyRegistry(registry);
      return views;
    },
  });
}

/**
 * Local repositories plus repositories from connected (and cached-offline)
 * remote hosts, woven so Sidebar and Overview group matching GitHub repos.
 */
export function useWovenRepositories() {
  const client = useQueryClient();
  const streams = useStreams();
  return useQuery({
    queryKey: queryKeys.wovenRepositories,
    queryFn: async () => {
      const [local, { connections, failed: connectionsFailed }] = await Promise.all([
        backend.listRepositories(),
        loadRemoteConnections(client),
      ]);
      const registry = registryOf(client);
      let changed = false;
      for (const view of local) {
        if (setMapEntry(registry.repositories, view.repository.id, undefined)) changed = true;
      }
      const readable = connections.filter(hasReadableStreams);
      if (!connectionsFailed) {
        const readableIds = new Set(readable.map((conn) => conn.deviceId));
        for (const cachedId of [...registry.remoteRepositoriesCache.keys()]) {
          if (!readableIds.has(cachedId)) registry.remoteRepositoriesCache.delete(cachedId);
        }
      }
      const connected = connections.filter((conn) => conn.state.state === "connected");
      const fetched = await Promise.allSettled(
        connected.map(async (conn) => ({
          deviceId: conn.deviceId,
          views: await backend.listRepositories(conn.deviceId),
        })),
      );
      for (const result of fetched) {
        if (result.status !== "fulfilled") continue;
        const { deviceId, views } = result.value;
        registry.remoteRepositoriesCache.set(deviceId, views);
        for (const view of views) {
          if (setMapEntry(registry.repositories, view.repository.id, deviceId)) changed = true;
        }
      }
      if (changed) notifyRegistry(registry);
      const remoteBatches =
        connectionsFailed && readable.length === 0 && registry.remoteRepositoriesCache.size > 0
          ? [...registry.remoteRepositoriesCache.values()]
          : readable.map((conn) => registry.remoteRepositoriesCache.get(conn.deviceId) ?? []);
      return { local, remoteBatches };
    },
    select: ({ local, remoteBatches }) =>
      mergeWovenRepositories(local, remoteBatches, streams.data ?? []),
  });
}

/**
 * This Mac plus every currently connected remote host, each paired with its own
 * registered repositories, for the "New stream on…" machine selector.
 */
export function useConnectedMachineRepositories() {
  const client = useQueryClient();
  const connections = useRemoteConnections();
  const connected = (connections.data ?? []).filter((conn) => conn.state.state === "connected");
  const connectedKey = connected.map((conn) => `${conn.deviceId}:${conn.name}`).join("|");
  return useQuery({
    queryKey: queryKeys.connectedMachineRepositories(connectedKey),
    placeholderData: keepPreviousData,
    queryFn: async (): Promise<MachineRepositories[]> => {
      const [local, ...remoteResults] = await Promise.all([
        backend.listRepositories(),
        ...connected.map(async (conn) => ({
          conn,
          views: await backend.listRepositories(conn.deviceId).catch(() => null),
        })),
      ]);
      const registry = registryOf(client);
      let changed = false;
      for (const view of local) {
        if (setMapEntry(registry.repositories, view.repository.id, undefined)) changed = true;
      }
      const machines: MachineRepositories[] = [
        { deviceId: undefined, name: "This Mac", repositories: local },
      ];
      for (const entry of remoteResults) {
        if (entry.views === null) continue;
        registry.remoteRepositoriesCache.set(entry.conn.deviceId, entry.views);
        for (const view of entry.views) {
          if (setMapEntry(registry.repositories, view.repository.id, entry.conn.deviceId)) {
            changed = true;
          }
        }
        machines.push({
          deviceId: entry.conn.deviceId,
          name: entry.conn.name,
          repositories: entry.views,
        });
      }
      if (changed) notifyRegistry(registry);
      return machines;
    },
  });
}

export function useSettings(deviceId?: DeviceId) {
  const actions = usePendingActions();
  return useQuery({
    queryKey: deviceId === undefined ? queryKeys.settings : queryKeys.deviceSettings(deviceId),
    queryFn: () => (deviceId === undefined ? backend.settings() : backend.settings(deviceId)),
    select: (settings) =>
      deviceId !== undefined
        ? settings
        : actions.reduce((current, action) => {
            if (action.type === "set_settings")
              return withAgentPreferences(current, action.settings);
            if (action.type === "set_agent_preference")
              return applyAgentPreference(current, action.preference);
            return current;
          }, settings),
  });
}

export function useDeviceIdentity() {
  const client = useQueryClient();
  return useQuery({
    queryKey: queryKeys.deviceIdentity,
    queryFn: async () => {
      const identity = await backend.deviceIdentity();
      const registry = registryOf(client);
      if (registry.localDeviceId !== identity.id) {
        registry.localDeviceId = identity.id;
        notifyRegistry(registry);
      }
      return identity;
    },
  });
}

export const useRemoteAccessState = () =>
  useQuery({
    queryKey: queryKeys.remoteAccessState,
    queryFn: () => backend.remoteAccessState(),
  });

export const useRemoteConnections = () =>
  useQuery({
    queryKey: queryKeys.remoteConnections,
    queryFn: () => backend.remoteConnections(),
  });

/** Live Tailscale status and discovered tailnet peers. Rechecked on focus or manual refresh. */
export const useTailscaleDiscovery = (enabled = true) =>
  useQuery({
    queryKey: queryKeys.tailscaleDiscovery,
    queryFn: () => backend.tailscaleDiscovery(),
    refetchOnWindowFocus: "always",
    enabled,
  });

export function usePairRemoteHost() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({ target, code }: { target: RemotePairTarget; code: string }) =>
      backend.pairRemoteHost(target, code),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: queryKeys.remoteConnections });
      void client.invalidateQueries({ queryKey: queryKeys.remoteAccessState });
    },
  });
}

export function useConnectRemoteHost() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (deviceId: DeviceId) => backend.connectRemoteHost(deviceId),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: queryKeys.remoteConnections });
      void client.invalidateQueries({ queryKey: queryKeys.remoteAccessState });
    },
  });
}

export function useDisconnectRemoteHost() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (deviceId: DeviceId) => backend.disconnectRemoteHost(deviceId),
    onSettled: () => {
      void client.invalidateQueries({ queryKey: queryKeys.remoteConnections });
      void client.invalidateQueries({ queryKey: queryKeys.remoteAccessState });
    },
  });
}

function usePendingActions() {
  return useSyncExternalStore(pendingActions.subscribe, pendingActions.snapshot);
}

/**
 * Whether a new Type is still saving for this stream, from any control. Saves
 * can finish out of order, so only one runs at a time.
 */
export function useStreamKindSaving(streamId: StreamId): boolean {
  return usePendingActions().some(
    (action) => action.type === "set_stream_kind" && action.streamId === streamId,
  );
}

/** Local-only stream list for local surfaces (Settings, Workflows, Action Log). */
export function useLocalStreams() {
  const client = useQueryClient();
  const actions = usePendingActions();
  return useQuery({
    queryKey: queryKeys.localStreams,
    queryFn: async () => {
      const local = await backend.listStreams();
      recordStreamSummaries(client, local, undefined);
      return local;
    },
    select: (streams) => (actions.length === 0 ? streams : optimisticStreams(streams, actions)),
  });
}

/** Woven stream list: local streams plus connected and cached-offline remote streams. */
export function useStreams() {
  const client = useQueryClient();
  const actions = usePendingActions();
  return useQuery({
    queryKey: queryKeys.streams,
    queryFn: async () => {
      const [local, { connections, failed: connectionsFailed }] = await Promise.all([
        backend.listStreams(),
        loadRemoteConnections(client),
      ]);
      recordStreamSummaries(client, local, undefined);
      const registry = registryOf(client);
      const readable = connections.filter(hasReadableStreams);
      if (!connectionsFailed) {
        const readableIds = new Set(readable.map((conn) => conn.deviceId));
        for (const cachedId of [...registry.remoteStreamsCache.keys()]) {
          if (!readableIds.has(cachedId)) registry.remoteStreamsCache.delete(cachedId);
        }
      }
      if (readable.length === 0) {
        return connectionsFailed && registry.remoteStreamsCache.size > 0
          ? mergeStreams(local, [...registry.remoteStreamsCache.values()])
          : local;
      }
      const remoteResults = await Promise.allSettled(
        readable.map(async (conn) => ({
          deviceId: conn.deviceId,
          streams: await backend.listStreams(conn.deviceId),
        })),
      );
      const remoteBatches: StreamSummary[][] = [];
      for (const [index, conn] of readable.entries()) {
        const result = remoteResults[index];
        if (result?.status === "fulfilled") {
          registry.remoteStreamsCache.set(conn.deviceId, result.value.streams);
          recordStreamSummaries(client, result.value.streams, conn.deviceId);
          remoteBatches.push(result.value.streams);
        } else {
          const cached = registry.remoteStreamsCache.get(conn.deviceId);
          if (cached !== undefined) remoteBatches.push(cached);
        }
      }
      return mergeStreams(local, remoteBatches);
    },
    select: (streams) => (actions.length === 0 ? streams : optimisticStreams(streams, actions)),
  });
}

/** Woven pull request list: local plus connected and cached-offline remote pull requests. */
export function usePullRequests() {
  const client = useQueryClient();
  return useQuery({
    queryKey: queryKeys.pullRequests,
    queryFn: async () => {
      const [local, { connections, failed: connectionsFailed }] = await Promise.all([
        backend.listPullRequests(),
        loadRemoteConnections(client),
      ]);
      const registry = registryOf(client);
      let changed = false;
      for (const pr of local) {
        if (setMapEntry(registry.pullRequests, pr.id, undefined)) changed = true;
      }
      const readable = connections.filter(hasReadableStreams);
      if (!connectionsFailed) {
        const readableIds = new Set(readable.map((conn) => conn.deviceId));
        for (const cachedId of [...registry.remotePullRequestsCache.keys()]) {
          if (!readableIds.has(cachedId)) registry.remotePullRequestsCache.delete(cachedId);
        }
      }
      if (readable.length === 0) {
        if (changed) notifyRegistry(registry);
        return connectionsFailed && registry.remotePullRequestsCache.size > 0
          ? mergePullRequests(local, [...registry.remotePullRequestsCache.values()])
          : local;
      }
      const remoteResults = await Promise.allSettled(
        readable.map(async (conn) => ({
          deviceId: conn.deviceId,
          pulls: await backend.listPullRequests(conn.deviceId),
        })),
      );
      const remoteBatches: PullRequest[][] = [];
      for (const [index, conn] of readable.entries()) {
        const result = remoteResults[index];
        if (result?.status === "fulfilled") {
          registry.remotePullRequestsCache.set(conn.deviceId, result.value.pulls);
          for (const pr of result.value.pulls) {
            if (setMapEntry(registry.pullRequests, pr.id, conn.deviceId)) changed = true;
          }
          remoteBatches.push(result.value.pulls);
        } else {
          const cached = registry.remotePullRequestsCache.get(conn.deviceId);
          if (cached !== undefined) remoteBatches.push(cached);
        }
      }
      if (changed) notifyRegistry(registry);
      return mergePullRequests(local, remoteBatches);
    },
  });
}

export function useDingusPrompt() {
  return useQuery({
    queryKey: queryKeys.dingusPrompt,
    queryFn: () => backend.dingusPrompt(),
    refetchOnWindowFocus: "always",
  });
}

export function useDingusSkins() {
  return useQuery({ queryKey: queryKeys.dingusSkins, queryFn: () => backend.dingusSkins() });
}

/** The skin Dingus wears, or null for the wizard. */
export function useActiveDingusSkin() {
  const { data } = useDingusSkins();
  return data?.skins.find((skin) => skin.id === data.active) ?? null;
}

/**
 * What the assistant is called: the skin in use's name, or Dingus in the wizard.
 * Every place the interface names the assistant takes it from here, so choosing
 * or renaming a skin renames it everywhere.
 */
export function useAssistantName() {
  return assistantNameOf(useActiveDingusSkin());
}

/** Has the default agent write or revise a skin. Nothing is saved. */
export function useGenerateDingusSkin() {
  return useMutation({
    mutationFn: ({
      description,
      previous,
      feedback,
    }: {
      description: string;
      previous: string | null;
      feedback: string | null;
    }) => backend.generateDingusSkin(description, previous, feedback),
  });
}

export const saveDingusSkinFile = (skinId: DingusSkinId) => backend.saveDingusSkinFile(skinId);
export const pickDingusSkinFile = () => backend.pickDingusSkinFile();

export function useOracleStream() {
  return useQuery({
    queryKey: queryKeys.oracleStream,
    queryFn: () => backend.oracleStream(),
    refetchOnWindowFocus: "always",
  });
}

const ORACLE_CHATS_PAGE_SIZE = 20;

/** Past Dingus conversations, paginated and optionally filtered by FTS5 search. */
export function useOracleChats(query: string, enabled = true) {
  const trimmed = query.trim();
  return useInfiniteQuery({
    queryKey: queryKeys.oracleChats(trimmed),
    initialPageParam: 0,
    queryFn: ({ pageParam }) =>
      backend.oracleChats(trimmed === "" ? null : trimmed, ORACLE_CHATS_PAGE_SIZE, pageParam),
    getNextPageParam: (lastPage, allPages) =>
      lastPage.hasMore ? allPages.reduce((count, page) => count + page.items.length, 0) : undefined,
    placeholderData: keepPreviousData,
    enabled,
  });
}

// Notify queries on window focus while keeping TanStack's visibility-based polling.
focusManager.setEventListener((onFocus) => {
  if (typeof document === "undefined") return;
  const notify = () => {
    onFocus();
  };
  window.addEventListener("focus", notify);
  document.addEventListener("visibilitychange", notify);
  return () => {
    window.removeEventListener("focus", notify);
    document.removeEventListener("visibilitychange", notify);
  };
});

function subscribeToWindowFocus(notify: () => void) {
  const unsubscribe = focusManager.subscribe(notify);
  window.addEventListener("blur", notify);
  return () => {
    unsubscribe();
    window.removeEventListener("blur", notify);
  };
}

const hasWindowFocus = () => !document.hidden && document.hasFocus();

function useWindowFocus() {
  return useSyncExternalStore(subscribeToWindowFocus, hasWindowFocus, () => false);
}

export function useStreamDetail(id: StreamId) {
  const actions = usePendingActions();
  const client = useQueryClient();
  const deviceId = useStreamDevice(id);
  const registry = registryOf(client);
  const streamsState = client.getQueryState(queryKeys.streams);
  const awaitingInitialStreams =
    !registry.streams.has(id) &&
    streamsState?.status === "pending" &&
    streamsState.fetchStatus === "fetching";
  const query = useQuery({
    queryKey: queryKeys.stream(id, deviceId),
    queryFn: async () => {
      const detail =
        deviceId === undefined
          ? await backend.streamDetail(id)
          : await backend.streamDetail(id, deviceId);
      recordStreamDetail(client, detail, deviceId);
      return detail;
    },
    enabled: !awaitingInitialStreams,
    refetchOnWindowFocus: "always",
    select: (detail) => {
      if (actions.length === 0) return detail;
      const projected = new Map(
        optimisticStreams(
          [
            detail.summary,
            ...detail.ancestors,
            ...detail.descendants.map((descendant) => descendant.summary),
          ],
          actions,
        ).map((summary) => [summary.stream.id, summary]),
      );
      return {
        ...detail,
        summary: projected.get(id) ?? detail.summary,
        commentStates: optimisticComments(detail.commentStates, id, actions),
        sessions: detail.sessions.map((summary) =>
          actions.some(
            (action) => action.type === "end_session" && action.sessionId === summary.session.id,
          )
            ? { ...summary, session: { ...summary.session, endedAt: Date.now() } }
            : summary,
        ),
        ancestors: detail.ancestors.map((summary) => projected.get(summary.stream.id) ?? summary),
        descendants: detail.descendants.map((descendant) => ({
          ...descendant,
          summary: projected.get(descendant.summary.stream.id) ?? descendant.summary,
        })),
      };
    },
  });
  const detail = query.data;
  const hasEnvironment = detail?.environment !== null && detail !== undefined;
  const workingSessions = detail?.summary.workingSessions;
  const totalTurns = detail?.sessions.reduce((sum, entry) => sum + entry.turns, 0);
  const previousActivity = useRef<{
    id: StreamId;
    workingSessions: number;
    totalTurns: number;
  } | null>(null);
  // Refresh git inspection right away when an agent turn settles, ahead of the
  // 10-second throttled state-change refresh.
  useEffect(() => {
    if (workingSessions === undefined || totalTurns === undefined) return;
    const prev = previousActivity.current;
    previousActivity.current = { id, workingSessions, totalTurns };
    if (
      hasEnvironment &&
      prev?.id === id &&
      workingSessions === 0 &&
      (prev.workingSessions > 0 || totalTurns !== prev.totalTurns)
    ) {
      void client.invalidateQueries({ queryKey: queryKeys.environment(id, deviceId), exact: true });
    }
  }, [client, deviceId, hasEnvironment, id, totalTurns, workingSessions]);
  return query;
}

/** The context doc's versions, newest first. */
export function useContextHistory(streamId: StreamId) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.contextHistory(streamId, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.contextHistory(streamId)
        : backend.contextHistory(streamId, deviceId),
  });
}

export const useActionLog = () =>
  useQuery({ queryKey: queryKeys.actionLog, queryFn: () => backend.actionLog(200) });

/**
 * Inspects a worktree with git and refreshes cached git facts for stream detail.
 * Tab switches within `GIT_REFRESH_MS` reuse the cached result; focus, 15s
 * polling while focused, actions, and settled agent turns refresh it.
 */
export function useEnvironmentInspection(streamId: StreamId, enabled: boolean) {
  const focused = useWindowFocus();
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.environment(streamId, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.inspectEnvironment(streamId)
        : backend.inspectEnvironment(streamId, deviceId),
    enabled,
    staleTime: GIT_REFRESH_MS,
    refetchOnWindowFocus: "always",
    refetchInterval: focused ? GIT_REFRESH_MS : false,
  });
}

/** Check startup output frequently until its address has been observed. */
const PREVIEW_STARTING_MS = 1000;

export function useStreamPreviews(streamId: StreamId) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.preview(streamId, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.streamPreviews(streamId)
        : backend.streamPreviews(streamId, deviceId),
    refetchInterval: (query) =>
      query.state.data?.servers.some((preview) => preview.state.state === "starting")
        ? PREVIEW_STARTING_MS
        : false,
  });
}

/**
 * The simulator a stream's server runs in. Asked again when the window comes
 * back, so installing AXe in a terminal turns tapping on.
 */
export function useSimulatorDevice(streamId: StreamId, serverId: ServerId, udid: string) {
  return useQuery({
    queryKey: queryKeys.simulatorDevice(streamId, serverId, udid),
    queryFn: () => backend.simulatorDevice(streamId, serverId),
    refetchOnWindowFocus: "always",
  });
}

/**
 * Taps and types in a stream's simulator. Each is an action like any other,
 * but changes nothing views show, so it refreshes none of them and shows no
 * progress; its caller shows failures. Inputs to one server go one at a
 * time, in order, so Return can't land before the text typed ahead of it.
 */
export function useSimulatorInput(streamId: StreamId, serverId: ServerId) {
  return useMutation({
    scope: { id: `simulator-input:${streamId}:${serverId}` },
    mutationFn: (input: SimulatorInput) =>
      backend.dispatch({ type: "simulator_input", streamId, serverId, input }),
  });
}

/** How often git-backed views re-read the worktree while they're open. */
export const GIT_REFRESH_MS = 15_000;

export const streamCodeQuery = (streamId: StreamId, scope: CodeScope, deviceId?: DeviceId) =>
  queryOptions({
    queryKey: queryKeys.streamCode(streamId, scope, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.streamCode(streamId, scope)
        : backend.streamCode(streamId, scope, deviceId),
    staleTime: GIT_REFRESH_MS,
  });

/** The stream's code in one scope: everything since the base, what's uncommitted, or one commit. */
export function useStreamCode(streamId: StreamId, scope: CodeScope) {
  const client = useQueryClient();
  const focused = useWindowFocus();
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    ...streamCodeQuery(streamId, scope, deviceId),
    queryFn: async () => {
      const code =
        deviceId === undefined
          ? await backend.streamCode(streamId, scope)
          : await backend.streamCode(streamId, scope, deviceId);
      recordStreamCode(client, code, deviceId);
      return code;
    },
    // Switching lenses keeps the last one showing until the next arrives.
    placeholderData: keepPreviousData,
    // Git changes made outside the app (a terminal, an editor, an agent) show up.
    refetchOnWindowFocus: "always",
    refetchInterval: focused ? GIT_REFRESH_MS : false,
  });
}

/**
 * A session's items are only ever added. One the cache has but a fetch lacks was
 * heard live after the fetch read the transcript, so it stays: dropping it would
 * take a reply off the screen until the next refresh.
 */
function withItemsHeardMeanwhile(
  detail: SessionDetail,
  cached: SessionDetail | undefined,
): SessionDetail {
  if (cached === undefined) return detail;
  const read = new Set(detail.items.map((record) => record.itemId));
  const heard = cached.items.filter((record) => !read.has(record.itemId));
  return heard.length === 0 ? detail : { ...detail, items: [...detail.items, ...heard] };
}

function sessionDetailQuery(client: QueryClient, sessionId: SessionId, deviceId?: DeviceId) {
  return {
    queryKey: queryKeys.session(sessionId, deviceId),
    queryFn: async () => {
      const read =
        deviceId === undefined
          ? await backend.sessionDetail(sessionId)
          : await backend.sessionDetail(sessionId, deviceId);
      const detail = withItemsHeardMeanwhile(
        read,
        client.getQueryData<SessionDetail>(queryKeys.session(sessionId, deviceId)),
      );
      recordSessionDetail(client, detail, deviceId);
      return detail;
    },
  };
}

export function useSessionDetail(sessionId: SessionId) {
  const client = useQueryClient();
  const deviceId = useSessionDevice(sessionId);
  return useQuery(sessionDetailQuery(client, sessionId, deviceId));
}

/** Loads a session on this device ahead of showing it, so its view opens complete. */
export function useLoadSession(): (sessionId: SessionId) => Promise<void> {
  const client = useQueryClient();
  return async (sessionId) => {
    // The view reports a failed load itself.
    await client.query(sessionDetailQuery(client, sessionId)).catch(() => undefined);
  };
}

/** Agents update themselves while the app runs, and their models change with them. */
export const MODELS_STALE_MS = 10 * 60_000;
/** Unlisted models each client has already rechecked a list for. */
const recheckedModels = new WeakMap<QueryClient, Set<string>>();

/**
 * The models an agent offers. A `current` model missing from the list suggests
 * the agent has updated, so the list is rechecked, once for each such model.
 */
export function useModels(
  provider: SessionProvider,
  current: string | null = null,
  deviceId?: DeviceId,
) {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: queryKeys.models(provider, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.listModels(provider)
        : backend.listModels(provider, deviceId),
    // Antigravity's list follows the signed-in CLI account.
    staleTime: provider === "antigravity" ? 60_000 : MODELS_STALE_MS,
    refetchOnWindowFocus: provider !== "antigravity",
  });
  const unlisted =
    current !== null && query.data !== undefined && findModel(query.data, current) === undefined;
  useEffect(() => {
    if (!unlisted) return;
    const rechecked = recheckedModels.get(client) ?? new Set<string>();
    recheckedModels.set(client, rechecked);
    const key = `${deviceId ?? "local"}:${provider}:${current}`;
    if (rechecked.has(key)) return;
    rechecked.add(key);
    void client.invalidateQueries({ queryKey: queryKeys.models(provider, deviceId) });
  }, [client, deviceId, provider, current, unlisted]);
  return query;
}

export const useMetrics = (days: number, grain: MetricsGrain) =>
  useQuery({
    queryKey: queryKeys.metrics(days, grain),
    queryFn: () =>
      backend.metrics({ days, repositoryId: null, utcOffsetMinutes: utcOffsetMinutes(), grain }),
    refetchInterval: 30_000,
    placeholderData: (previous) => previous,
  });

export const useAttachedWorkflows = (deviceId?: DeviceId) =>
  useQuery({
    queryKey:
      deviceId === undefined
        ? queryKeys.attachedWorkflows
        : queryKeys.deviceAttachedWorkflows(deviceId),
    queryFn: () =>
      deviceId === undefined ? backend.attachedWorkflows() : backend.attachedWorkflows(deviceId),
  });
export const useSharedNodes = () =>
  useQuery({ queryKey: queryKeys.sharedNodes, queryFn: () => backend.sharedNodes() });

export const useWorkflows = () =>
  useQuery({ queryKey: queryKeys.workflows, queryFn: () => backend.listWorkflows() });

export function useStreamWorkflowRuns(streamId: StreamId) {
  const client = useQueryClient();
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.streamWorkflowRuns(streamId, deviceId),
    queryFn: async () => {
      const runs =
        deviceId === undefined
          ? await backend.streamWorkflowRuns(streamId)
          : await backend.streamWorkflowRuns(streamId, deviceId);
      recordWorkflowRuns(client, runs, deviceId);
      return runs;
    },
  });
}

export const useWorkflow = (id: WorkflowId | undefined, deviceId?: DeviceId) =>
  useQuery({
    queryKey: queryKeys.workflow(id, deviceId),
    queryFn:
      id === undefined
        ? skipToken
        : () => (deviceId === undefined ? backend.workflow(id) : backend.workflow(id, deviceId)),
  });

export const useWorkflowExport = (id: WorkflowId | undefined) =>
  useQuery({
    queryKey: queryKeys.workflowExport(id),
    queryFn: id === undefined ? skipToken : () => backend.exportWorkflow(id),
    gcTime: 0,
  });

export const saveWorkflowYaml = (id: WorkflowId) => backend.saveWorkflowYaml(id);
export const pickWorkflowYaml = () => backend.pickWorkflowYaml();

export const useWorkflowValidation = (definition: WorkflowDefinition) =>
  useQuery({
    queryKey: queryKeys.workflowValidation(definition),
    queryFn: () => backend.validateWorkflow(definition),
    retry: false,
    gcTime: 0,
    placeholderData: (previous) => previous,
  });

export const useTriggers = () =>
  useQuery({ queryKey: queryKeys.triggers, queryFn: () => backend.listTriggers() });

export const useTriggerDeliveries = (id: TriggerId) =>
  useQuery({
    queryKey: queryKeys.deliveries(id),
    queryFn: () => backend.triggerDeliveries(id, 50),
  });

export const useWorktrees = () =>
  useQuery({ queryKey: queryKeys.worktrees, queryFn: () => backend.worktrees() });

export const useRunningTerminals = () =>
  useQuery({ queryKey: queryKeys.runningTerminals, queryFn: () => backend.runningTerminals() });

/**
 * The app's zoom level (1 is actual size), kept current as View → Zoom In
 * and Zoom Out change it.
 */
export function useInterfaceZoom(): number {
  const client = useQueryClient();
  useEffect(() => {
    let stop: (() => void) | undefined;
    let stopped = false;
    void backend
      .onZoom((level) => {
        client.setQueryData(queryKeys.interfaceZoom, level);
      })
      .then((unsubscribe) => {
        if (stopped) unsubscribe();
        else stop = unsubscribe;
      });
    return () => {
      stopped = true;
      stop?.();
    };
  }, [client]);
  const { data } = useQuery({
    queryKey: queryKeys.interfaceZoom,
    queryFn: () => backend.interfaceZoom(),
    staleTime: Infinity,
  });
  // Until the answer comes back, the level Rust set before the page ran,
  // not 1, which would undo it for a frame.
  return data ?? parseAppZoom(document.documentElement.style.getPropertyValue("--app-zoom"));
}

export const useDiagnostics = () =>
  useQuery({
    queryKey: queryKeys.diagnostics,
    queryFn: () => backend.diagnostics(),
    staleTime: Infinity,
  });

/**
 * Where Codex and Claude Code are now. Asked again whenever the window
 * regains focus, since a person may have just installed one elsewhere.
 */
export const useAgentTools = (enabled = true) =>
  useQuery({
    queryKey: queryKeys.agentTools,
    queryFn: () => backend.agentTools(),
    refetchOnWindowFocus: "always",
    enabled,
  });

/** Live onboarding status of coding agents, Git, and GitHub CLI. */
export const useSetupStatus = (enabled = true) =>
  useQuery({
    queryKey: queryKeys.setupStatus,
    queryFn: () => backend.setupStatus(),
    refetchOnWindowFocus: "always",
    enabled,
  });

/** Setup terminals whose shell is still running, refreshed when one ends. */
export const useRunningSetupTerminals = () =>
  useQuery({
    queryKey: queryKeys.runningSetupTerminals,
    queryFn: () => backend.runningSetupTerminals(),
  });

/** Repository collaborators rarely change during a session. */
const REVIEWERS_STALE_MS = 5 * 60_000;

export function useReviewers(streamId: StreamId) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.reviewers(streamId, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.listReviewers(streamId)
        : backend.listReviewers(streamId, deviceId),
    staleTime: REVIEWERS_STALE_MS,
  });
}

export const useObservationTools = (enabled: boolean, deviceId?: DeviceId) =>
  useQuery({
    queryKey:
      deviceId === undefined
        ? queryKeys.observationTools
        : queryKeys.deviceObservationTools(deviceId),
    queryFn: () =>
      deviceId === undefined ? backend.observationTools() : backend.observationTools(deviceId),
    enabled,
    retry: false,
  });

export function usePullRequestDraft(streamId: StreamId) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.pullRequestDraft(streamId, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.draftPullRequest(streamId)
        : backend.draftPullRequest(streamId, deviceId),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  });
}

/** Repository merge settings rarely change; merging refreshes the preferred method. */
const MERGE_METHODS_STALE_MS = 10 * 60_000;

export function useMergeMethods(streamId: StreamId, enabled = true) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.mergeMethods(streamId, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.listMergeMethods(streamId)
        : backend.listMergeMethods(streamId, deviceId),
    staleTime: MERGE_METHODS_STALE_MS,
    enabled,
  });
}

export function usePromptCommands(streamId: StreamId, provider: SessionProvider, enabled: boolean) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.promptCommands(streamId, provider, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.promptCommands(streamId, provider)
        : backend.promptCommands(streamId, provider, deviceId),
    enabled,
    staleTime: 60_000,
    retry: false,
  });
}

export function usePromptFiles(
  streamId: StreamId,
  provider: SessionProvider,
  search: string | null,
  enabled: boolean,
) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.promptFiles(streamId, provider, search, deviceId),
    queryFn: () =>
      deviceId === undefined
        ? backend.searchPromptFiles(streamId, provider, search ?? "")
        : backend.searchPromptFiles(streamId, provider, search ?? "", deviceId),
    enabled,
    staleTime: 5_000,
    retry: false,
  });
}

export function useSessionImage(sessionId: SessionId | null, href: string, enabled: boolean) {
  const deviceId = useSessionDevice(sessionId);
  return useQuery({
    queryKey: queryKeys.sessionImage(sessionId, href, deviceId),
    queryFn: () =>
      sessionId === null
        ? Promise.resolve(null)
        : deviceId === undefined
          ? backend.sessionImage(sessionId, href)
          : backend.sessionImage(sessionId, href, deviceId),
    enabled: enabled && sessionId !== null,
    retry: false,
    staleTime: Infinity,
  });
}

/** An image attached to an unsent message, read from the stream's device. Read
 * again each time it's attached, since the file can change on disk. */
export function useAttachedImage(streamId: StreamId, path: string, enabled: boolean) {
  const deviceId = useStreamDevice(streamId);
  return useQuery({
    queryKey: queryKeys.attachedImage(path, deviceId),
    queryFn: () =>
      deviceId === undefined ? backend.attachedImage(path) : backend.attachedImage(path, deviceId),
    enabled,
    retry: false,
    staleTime: 0,
  });
}

/** An image in a pull request comment, loaded by the core, as a data URL. */
export const useCommentImage = (url: string, enabled: boolean, deviceId?: DeviceId) =>
  useQuery({
    queryKey: queryKeys.commentImage(url, deviceId),
    queryFn: () =>
      deviceId === undefined ? backend.commentImage(url) : backend.commentImage(url, deviceId),
    enabled,
    retry: false,
    staleTime: Infinity,
  });

/** Load a GitHub image through the core, from the cache `useCommentImage` fills. */
export function useLoadCommentImage(deviceId?: DeviceId): (url: string) => Promise<string> {
  const client = useQueryClient();
  return useCallback(
    (url: string) =>
      client.query({
        queryKey: queryKeys.commentImage(url, deviceId),
        queryFn: () =>
          deviceId === undefined ? backend.commentImage(url) : backend.commentImage(url, deviceId),
        retry: false,
        staleTime: Infinity,
      }),
    [client, deviceId],
  );
}

/** A GitHub avatar as a data URL; null while it loads, or when there's none. */
export const usePullRequestAvatar = (url: string | null, deviceId?: DeviceId) =>
  useQuery({
    queryKey: queryKeys.pullRequestAvatar(url, deviceId),
    queryFn: () =>
      url === null
        ? Promise.resolve(null)
        : deviceId === undefined
          ? backend.pullRequestAvatar(url)
          : backend.pullRequestAvatar(url, deviceId),
    enabled: url !== null,
    retry: false,
    staleTime: Infinity,
  });

export const useLaunchTelemetryStatus = () =>
  useQuery({
    queryKey: queryKeys.launchTelemetryStatus,
    queryFn: () => backend.launchTelemetryStatus(),
    staleTime: Infinity,
  });

export const useAppUpdateStatus = (
  refetchInterval?: (query: Query<UpdateStatus>) => number | false,
) =>
  useQuery({
    queryKey: queryKeys.appUpdateStatus,
    queryFn: () => backend.updateStatus(),
    ...(refetchInterval && { refetchInterval }),
  });

export function useSessionSuggestion(
  sessionId: SessionId,
  turnId: string | undefined,
  enabled: boolean,
) {
  const deviceId = useSessionDevice(sessionId);
  const { mutateAsync } = useDispatch(undefined, { quiet: true });
  return useQuery({
    queryKey: queryKeys.sessionSuggestion(sessionId, turnId, deviceId),
    queryFn:
      turnId === undefined
        ? skipToken
        : () => mutateAsync({ type: "suggest_session_follow_up", sessionId, turnId }),
    enabled,
    staleTime: "static",
    gcTime: Infinity,
    retry: false,
    retryOnMount: false,
  });
}

/** Views that show pending actions, so an action's overlay waits for them. */
const overlaidViews = [queryKeys.streams, ["stream"], queryKeys.settings] as const;

/** Content-addressed, startup-static, or one-shot queries never invalidated by background refreshes or actions. */
const NEVER_INVALIDATE_QUERIES = new Set<string>([
  queryKeys.sessionImage(null, "")[0],
  queryKeys.pullRequestAvatar(null)[0],
  queryKeys.commentImage("")[0],
  queryKeys.attachedImage("")[0],
  "mermaid",
  queryKeys.sessionSuggestion("", undefined)[0],
  queryKeys.pullRequestDraft("")[0],
]);

/** External/process metadata queries not mutated by ordinary actions. */
const ACTION_STATIC_SKIP = new Set<string>([
  ...NEVER_INVALIDATE_QUERIES,
  queryKeys.models("codex")[0],
  queryKeys.observationTools[0],
  queryKeys.diagnostics[0],
]);

/** Actions that can change a stream's available or preferred merge methods. */
const MERGE_METHODS_ACTIONS = new Set<Action["type"]>(["merge_pull_request", "move_stream"]);
/** Actions that can change which repository's reviewers apply to a stream. */
const REVIEWERS_ACTIONS = new Set<Action["type"]>([
  "move_stream",
  "attach_pull_request",
  "link_pull_request",
  "create_pull_request",
]);
/** Actions that can change app update status. */
const APP_UPDATE_ACTIONS = new Set<Action["type"]>([
  "check_for_updates",
  "update_and_restart",
  // Choosing a channel drops the other channel's update.
  "set_settings",
]);
/** Actions that can change launch telemetry status (such as clearing or creating the install ID). */
const LAUNCH_TELEMETRY_ACTIONS = new Set<Action["type"]>(["set_settings"]);
/** Actions that can change discovered local agent CLIs. */
const AGENT_TOOLS_ACTIONS = new Set<Action["type"]>(["close_setup_terminal"]);
/** Actions that can change Tailscale host/client status. */
const TAILSCALE_DISCOVERY_ACTIONS = new Set<Action["type"]>(["set_remote_access_config"]);
/** Actions that can change the saved remote hosts list. */
const REMOTE_CONNECTIONS_ACTIONS = new Set<Action["type"]>([
  "save_remote_host",
  "remove_remote_host",
]);
/** Actions that can change git worktree or environment inspection state. */
const ENVIRONMENT_ACTIONS = new Set<Action["type"]>([
  "create_stream",
  "move_stream",
  "discard_stream",
  "commit_changes",
  "stage_files",
  "unstage_files",
  "ensure_environment",
  "pull_latest",
  "use_local_checkout",
  "retire_environment",
  "release_environment",
  "recreate_environment",
  "create_pull_request",
  "attach_pull_request",
  "link_pull_request",
  "refresh_pull_request",
  "push_pull_request",
  "update_pull_request",
  "merge_pull_request",
  "close_pull_request",
  "reopen_pull_request",
  "remove_worktree",
  "prune_worktrees",
  "clean_up_worktrees",
  "remove_repository",
  "set_repository_excluded_files",
  "run_repository_command",
  "start_preview",
  "close_terminal",
  "resolve_approval",
]);
/** Actions that can change stream code diffs, commits, or review comments. */
const STREAM_CODE_ACTIONS = new Set<Action["type"]>([
  ...ENVIRONMENT_ACTIONS,
  "add_review_comment",
  "add_review_finding",
  "report_review_coverage",
  "reply_to_review_comment",
  "edit_review_comment",
  "clear_review_comments",
  "sync_review_comments_to_github",
  "delete_review_comment",
  "set_review_comment_status",
  "update_review_comment",
  "dismiss_review_threads",
  "post_agent_review",
  "resolve_review_threads",
  "address_pull_request_comments",
  "start_local_review",
  "prepare_pull_request",
  "re_review_pull_request",
  "start_workflow_in_stream",
]);
/** Actions that can change prompt slash commands or worktree file autocomplete results. */
const PROMPT_AUTOCOMPLETE_ACTIONS = new Set<Action["type"]>([
  ...ENVIRONMENT_ACTIONS,
  "set_repository_agent_config_trust",
  "set_repository_commands",
]);
/** Actions that can change workflow validation outcomes. */
const WORKFLOW_VALIDATION_ACTIONS = new Set<Action["type"]>([
  "save_task_definition",
  "delete_task_definition",
  "set_task_mapping",
  "register_repository",
  "remove_repository",
  "create_trigger",
  "edit_trigger",
  "delete_trigger",
  "save_trigger_source",
  "enable_trigger_source",
  "pause_trigger_source",
  "delete_trigger_source",
  "create_workflow",
  "create_attached_workflow",
  "copy_workflow",
  "import_workflow",
  "edit_workflow",
  "enable_workflow",
  "pause_workflow",
  "archive_workflow",
  "approve_workflow",
  "save_shared_node",
  "archive_shared_node",
  "resolve_approval",
  "set_settings",
]);

function matchesActionStream(queryKey: readonly unknown[], action: Action): boolean {
  if (!("streamId" in action)) return true;
  return queryKey[1] === action.streamId;
}

/** Only these change whether a key is saved or which voice he uses (reading it asks the Keychain). */
const VOICE_STATUS_ACTIONS = new Set<Action["type"]>([
  "set_open_ai_key",
  "clear_open_ai_key",
  "set_settings",
]);

function shouldInvalidateAfterAction(queryKey: readonly unknown[], action: Action): boolean {
  const head = String(queryKey[0]);
  if (overlaidViews.some((key) => key[0] === head)) return false;
  if (ACTION_STATIC_SKIP.has(head)) return false;
  if (head === queryKeys.voiceStatus[0]) return VOICE_STATUS_ACTIONS.has(action.type);
  if (head === queryKeys.mergeMethods("")[0]) return MERGE_METHODS_ACTIONS.has(action.type);
  if (head === queryKeys.reviewers("")[0]) return REVIEWERS_ACTIONS.has(action.type);
  if (head === queryKeys.appUpdateStatus[0]) return APP_UPDATE_ACTIONS.has(action.type);
  if (head === queryKeys.launchTelemetryStatus[0]) return LAUNCH_TELEMETRY_ACTIONS.has(action.type);
  if (head === queryKeys.agentTools[0] || head === queryKeys.setupStatus[0])
    return AGENT_TOOLS_ACTIONS.has(action.type);
  if (head === queryKeys.tailscaleDiscovery[0]) return TAILSCALE_DISCOVERY_ACTIONS.has(action.type);
  if (head === queryKeys.remoteConnections[0]) return REMOTE_CONNECTIONS_ACTIONS.has(action.type);
  if (head === "workflow-validation") return WORKFLOW_VALIDATION_ACTIONS.has(action.type);
  if (head === queryKeys.environment("")[0]) {
    return ENVIRONMENT_ACTIONS.has(action.type) && matchesActionStream(queryKey, action);
  }
  if (head === "stream-code") {
    return STREAM_CODE_ACTIONS.has(action.type) && matchesActionStream(queryKey, action);
  }
  if (
    head === queryKeys.promptCommands("", "codex")[0] ||
    head === queryKeys.promptFiles("", "codex", null)[0]
  ) {
    return PROMPT_AUTOCOMPLETE_ACTIONS.has(action.type) && matchesActionStream(queryKey, action);
  }
  return true;
}

/**
 * Refreshes views after an action and resolves once the overlaid views on
 * screen are fresh. Ones not on screen refetch when next shown. Other shown
 * views refresh without holding the action.
 */
function refreshAfterAction(client: QueryClient, action: Action) {
  const overlaid = Promise.all(
    overlaidViews.map((queryKey) => client.invalidateQueries({ queryKey })),
  );
  void client.invalidateQueries({
    predicate: (query) => shouldInvalidateAfterAction(query.queryKey, action),
  });
  return overlaid;
}

/**
 * Dispatches an action. Views refresh afterwards, success or failure. The
 * dispatch command sends no state-change notification; this is the refresh.
 */
interface DispatchOptions {
  quiet?: boolean;
  /** Skip the shared overlay when the caller already displays a local draft. */
  optimistic?: boolean;
  /** Inline owners render mutation.error; opt in when there is no inline error surface. */
  errorNotice?: "inline" | "global";
  /** Explicit target device override; defaults to the action's owning device. */
  deviceId?: DeviceId;
  /** Fallback device from surrounding stream context when the action's ID isn't indexed yet. */
  fallbackDeviceId?: DeviceId;
  /** Runs after the shared refresh and is awaited before the mutation settles. */
  onSettled?: () => void | Promise<void>;
}

interface ArchiveTarget {
  streamId: StreamId;
  restore: AttentionChange;
}

/** The attention change that puts a stream back where it was before archiving. */
export function restoreChangeOf(stream: Stream): AttentionChange {
  if (stream.attention === "snoozed") {
    return {
      state: "snoozed",
      until: stream.snoozedUntil,
      scope: stream.snoozeScope,
    };
  }
  return { state: "active" };
}

async function executeQuietAction(client: QueryClient, action: Action, deviceId?: DeviceId) {
  const observer = new MutationObserver(
    client,
    dispatchOptions(client, {
      quiet: true,
      ...(deviceId === undefined ? {} : { deviceId }),
    }),
  );
  return observer.mutate(action);
}

async function restoreArchivedStreams(
  client: QueryClient,
  targets: readonly ArchiveTarget[],
): Promise<void> {
  if (targets.length === 0) return;
  const single = targets.length === 1 ? targets[0] : undefined;
  const label =
    single !== undefined ? "Restore stream" : `Restore ${String(targets.length)} streams`;
  const done =
    single !== undefined ? "Stream restored" : `Restored ${String(targets.length)} streams`;
  const feedback = actionFeedback.start(label, {
    done,
    streamId: single?.streamId ?? null,
  });
  try {
    // Restore parent-first (reverse of deepest-first archiving).
    for (const target of [...targets].reverse()) {
      await executeQuietAction(client, {
        type: "set_attention",
        streamId: target.streamId,
        change: target.restore,
      });
    }
    actionFeedback.finish(feedback, null);
  } catch (error: unknown) {
    actionFeedback.finish(feedback, error);
  }
}

export function dispatchOptions(
  client: QueryClient,
  {
    quiet = false,
    optimistic = true,
    errorNotice = "inline",
    deviceId,
    fallbackDeviceId,
    onSettled,
  }: DispatchOptions = {},
) {
  return mutationOptions({
    onMutate: (action: Action) => ({
      optimistic: optimistic ? pendingActions.add(action) : undefined,
      feedback: quiet
        ? undefined
        : actionFeedback.start(
            action,
            action.type === "set_attention" && action.change.state === "done"
              ? {
                  action: {
                    label: "Undo",
                    onAction: () =>
                      restoreArchivedStreams(client, [
                        { streamId: action.streamId, restore: { state: "active" } },
                      ]),
                  },
                }
              : undefined,
          ),
    }),
    onSuccess: (outcome, action) => {
      if (
        (outcome.type === "pull_request_recorded" || outcome.type === "pull_request_updated") &&
        !READS_PULL_REQUEST.has(action.type)
      ) {
        followUpPullRequest(outcome.pullRequest.streamId);
      }
      if (outcome.type === "device_renamed") {
        client.setQueryData(queryKeys.deviceIdentity, outcome.device);
      } else if (outcome.type === "pairing_code_created") {
        client.setQueryData<RemoteAccessState>(queryKeys.remoteAccessState, (current) =>
          current === undefined
            ? current
            : {
                ...current,
                activePairingCode: {
                  createdAt: outcome.createdAt,
                  expiresAt: outcome.expiresAt,
                },
              },
        );
      } else if (outcome.type === "pairing_code_cancelled") {
        client.setQueryData<RemoteAccessState>(queryKeys.remoteAccessState, (current) =>
          current === undefined ? current : { ...current, activePairingCode: null },
        );
      }
    },
    onError: (_error, _action, token) => {
      if (token?.optimistic !== undefined) pendingActions.remove(token.optimistic);
    },
    mutationFn: async (action: Action) => {
      const targetDevice = resolveActionDevice(client, action, deviceId, fallbackDeviceId);
      const outcome =
        targetDevice === undefined
          ? await backend.dispatch(action)
          : await backend.dispatch(action, targetDevice);
      recordActionOutcome(client, outcome, targetDevice);
      return outcome;
    },
    // Keep the overlay until fresh authoritative queries have arrived, including
    // refreshes from agent and sync notifications that race the action response.
    onSettled: (_result, error, action, token) => {
      if (token?.feedback !== undefined) {
        if (error !== null && errorNotice === "inline") actionFeedback.dismiss(token.feedback.id);
        else actionFeedback.finish(token.feedback, error);
      }
      // The suggestion's result belongs to the composer query for this turn.
      const refresh =
        action.type === "suggest_session_follow_up"
          ? Promise.resolve()
          : refreshAfterAction(client, action).finally(() => {
              if (error === null && token?.optimistic !== undefined) {
                pendingActions.remove(token.optimistic);
              }
            });
      // Most actions finish before the refresh. Some callers need fresh data
      // before they can finish, such as model saves that hold a local draft.
      return onSettled === undefined
        ? undefined
        : refresh.then(onSettled).catch((settlementError: unknown) => {
            console.error("Action settlement failed", settlementError);
          });
    },
  });
}

export function useDispatch(
  onError?: (error: Error) => void,
  { scope, ...dispatch }: DispatchOptions & { scope?: { id: string } } = {},
) {
  const contextDevice = useStreamDeviceContext();
  const options = dispatchOptions(useQueryClient(), {
    ...(contextDevice === undefined ? {} : { fallbackDeviceId: contextDevice }),
    ...dispatch,
  });
  return useMutation({
    ...options,
    ...(scope === undefined ? {} : { scope }),
    onError: (error, action, token, context) => {
      options.onError?.(error, action, token, context);
      onError?.(error);
    },
  });
}

/** Creates a stream on this Mac or a chosen connected remote host. */
export function useCreateStreamOnDevice() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: ({
      action,
      deviceId,
    }: {
      action: Extract<Action, { type: "create_stream" }>;
      deviceId?: DeviceId | undefined;
    }) => {
      const observer = new MutationObserver(
        client,
        dispatchOptions(client, { ...(deviceId === undefined ? {} : { deviceId }) }),
      );
      return observer.mutate(action);
    },
  });
}

export interface MoveStreamToMachineRequest {
  detail: StreamDetail;
  sourceDeviceId: DeviceId | undefined;
  targetDeviceId: DeviceId | undefined;
  targetRepositoryId: RepositoryId | null;
  targetMachineName: string;
  /** Flushes any in-flight title or context edits before reading the latest stream fields. */
  beforeMove?: () => Promise<void>;
}

/**
 * Moves a fresh, pre-work stream to another connected computer by creating the
 * replacement stream on the target host and removing the old one. Uses
 * revision-checked `edit_context` when clearing source context so concurrent
 * edits are never overwritten, and rolls back partial progress on failure.
 */
export function useMoveStreamToMachine() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: async ({
      detail,
      sourceDeviceId,
      targetDeviceId,
      targetRepositoryId,
      targetMachineName,
      beforeMove,
    }: MoveStreamToMachineRequest): Promise<StreamId> => {
      const feedback = actionFeedback.start(`Move stream to ${targetMachineName}`, {
        done: `Moved to ${targetMachineName}`,
        streamId: detail.summary.stream.id,
      });
      const readSource = () =>
        sourceDeviceId === undefined
          ? backend.streamDetail(detail.summary.stream.id)
          : backend.streamDetail(detail.summary.stream.id, sourceDeviceId);
      let createdId: StreamId | null = null;
      let targetHasIntent = false;
      let targetHasNote = false;
      let targetHasPin = false;
      let sourceIntent = "";
      let sourceNoteText: string | null = null;
      let clearedIntent = false;
      let clearedRevision = 0;
      let clearedNote = false;
      let clearedPin = false;

      const discardReplacement = async () => {
        if (createdId === null) return;
        const replacementId = createdId;
        try {
          if (targetHasIntent) {
            await executeQuietAction(
              client,
              { type: "edit_stream", streamId: replacementId, title: null, intent: "" },
              targetDeviceId,
            );
          }
          if (targetHasNote) {
            await executeQuietAction(
              client,
              { type: "set_note", streamId: replacementId, text: "" },
              targetDeviceId,
            );
          }
          if (targetHasPin) {
            await executeQuietAction(
              client,
              { type: "set_stream_pinned", streamId: replacementId, pinned: false },
              targetDeviceId,
            );
          }
          await executeQuietAction(
            client,
            { type: "discard_stream", streamId: replacementId },
            targetDeviceId,
          );
        } catch {
          // Best-effort cleanup; surface the original move error.
        }
      };

      const restoreSource = async (): Promise<boolean> => {
        if (!clearedIntent && !clearedNote && !clearedPin) return true;
        try {
          if (clearedIntent) {
            try {
              await executeQuietAction(
                client,
                {
                  type: "edit_context",
                  streamId: detail.summary.stream.id,
                  baseRevision: clearedRevision,
                  markdown: sourceIntent,
                  reason: "Restored after failed computer switch",
                },
                sourceDeviceId,
              );
            } catch (restoreError: unknown) {
              // If a concurrent edit already superseded the cleared revision, keep that newer edit.
              if (apiErrorOf(restoreError).kind !== "conflict") throw restoreError;
            }
          }
          if (clearedNote && sourceNoteText !== null) {
            await executeQuietAction(
              client,
              { type: "set_note", streamId: detail.summary.stream.id, text: sourceNoteText },
              sourceDeviceId,
            );
          }
          if (clearedPin) {
            await executeQuietAction(
              client,
              { type: "set_stream_pinned", streamId: detail.summary.stream.id, pinned: true },
              sourceDeviceId,
            );
          }
          return true;
        } catch {
          return false;
        }
      };

      try {
        if (beforeMove !== undefined) await beforeMove();
        const fresh = await readSource();
        if (!canChangeMachine(fresh)) {
          throw new Error("This stream can no longer switch computers.");
        }
        const { stream } = fresh.summary;
        sourceIntent = stream.intent;
        sourceNoteText = stream.note?.text ?? null;
        clearedRevision = fresh.context.revision;
        const title =
          targetRepositoryId === null && stream.title.trim() === ""
            ? "Untitled stream"
            : stream.title;
        const created = await executeQuietAction(
          client,
          {
            type: "create_stream",
            title,
            intent: stream.intent,
            repositoryId: targetRepositoryId,
            parentId: null,
            source: null,
            localCheckout: false,
            kind: stream.kind,
          },
          targetDeviceId,
        );
        if (created.type !== "stream_created") {
          throw new Error("Could not create stream on the target computer.");
        }
        const newId = created.stream.id;
        createdId = newId;
        targetHasIntent = stream.intent.trim() !== "";
        if (stream.workType !== null) {
          await executeQuietAction(
            client,
            { type: "set_work_type", streamId: newId, workType: stream.workType },
            targetDeviceId,
          );
        }
        if (stream.note !== null) {
          await executeQuietAction(
            client,
            { type: "set_note", streamId: newId, text: stream.note.text },
            targetDeviceId,
          );
          targetHasNote = true;
        }
        if (stream.pinnedAt !== null) {
          await executeQuietAction(
            client,
            { type: "set_stream_pinned", streamId: newId, pinned: true },
            targetDeviceId,
          );
          targetHasPin = true;
        }
        // `discard_stream` rejects while intent, note, or pin is set; clear the copied fields first.
        // Use revision-checked `edit_context` so concurrent edits made during target creation are never erased.
        if (stream.intent.trim() !== "") {
          const cleared = await executeQuietAction(
            client,
            {
              type: "edit_context",
              streamId: stream.id,
              baseRevision: fresh.context.revision,
              markdown: "",
              reason: "Moved to another computer",
            },
            sourceDeviceId,
          );
          clearedIntent = true;
          if (cleared.type === "context_changed") {
            clearedRevision = cleared.revision;
          }
        }
        if (stream.note !== null) {
          await executeQuietAction(
            client,
            { type: "set_note", streamId: stream.id, text: "" },
            sourceDeviceId,
          );
          clearedNote = true;
        }
        if (stream.pinnedAt !== null) {
          await executeQuietAction(
            client,
            { type: "set_stream_pinned", streamId: stream.id, pinned: false },
            sourceDeviceId,
          );
          clearedPin = true;
        }
        try {
          await executeQuietAction(
            client,
            { type: "discard_stream", streamId: stream.id },
            sourceDeviceId,
          );
        } catch (error: unknown) {
          if (apiErrorOf(error).kind !== "invalid") throw error;
          // Confirm no concurrent edit landed on the source before falling back to archive.
          const after = await readSource();
          const editedConcurrently =
            after.context.revision !== clearedRevision ||
            after.summary.stream.intent.trim() !== "" ||
            after.summary.stream.note !== null ||
            after.summary.stream.pinnedAt !== null;
          if (editedConcurrently) {
            throw new Error("This stream changed while moving. Try again.", { cause: error });
          }
          // Hidden backend records (e.g. workflow_conditions or a workflow targeting the stream)
          // prevent discard; archive the old stream instead of leaving a duplicate active one.
          await executeQuietAction(
            client,
            { type: "set_attention", streamId: stream.id, change: { state: "done" } },
            sourceDeviceId,
          );
        }
        // Carry untouched-stream auto-discard over to the replacement once the source is removed.
        if (takeNew(stream.id)) markNew(newId);
        actionFeedback.finish(feedback, null);
        return newId;
      } catch (error: unknown) {
        // Restore source first; only remove the replacement once source is confirmed intact
        // so we never discard the only complete copy if source became unreachable mid-cleanup.
        const sourceIntact = await restoreSource();
        if (sourceIntact) await discardReplacement();
        actionFeedback.finish(feedback, error);
        throw error;
      }
    },
  });
}

/**
 * Archives one or more streams (deepest-first) with a single calm toast and an
 * Undo button that restores all of them even after the initiating view unmounts.
 */
export function useArchiveStreams() {
  const client = useQueryClient();
  const [isPending, setIsPending] = useState(false);
  const archive = useCallback(
    async (targets: readonly ArchiveTarget[]) => {
      if (targets.length === 0) return;
      const single = targets.length === 1 ? targets[0] : undefined;
      const label =
        single !== undefined ? "Archive stream" : `Archive ${String(targets.length)} streams`;
      const done =
        single !== undefined ? "Stream archived" : `Archived ${String(targets.length)} streams`;
      const feedback = actionFeedback.start(label, {
        done,
        streamId: single?.streamId ?? null,
        action: {
          label: "Undo",
          onAction: () => restoreArchivedStreams(client, targets),
        },
      });
      setIsPending(true);
      try {
        for (const target of targets) {
          await executeQuietAction(client, {
            type: "set_attention",
            streamId: target.streamId,
            change: { state: "done" },
          });
        }
        actionFeedback.finish(feedback, null);
      } catch (error: unknown) {
        actionFeedback.finish(feedback, error);
        throw error;
      } finally {
        setIsPending(false);
      }
    },
    [client],
  );
  return { archive, isPending };
}

/**
 * Runs several actions as one move, with a single toast that names them all
 * ("Snooze 3 streams") rather than one each. Stops at, and rejects with, the
 * first error, which the toast shows.
 */
export function useBatchDispatch() {
  const dispatch = useDispatch(undefined, { quiet: true });
  const run = async (label: string, actions: readonly Action[], done?: string) => {
    const feedback = actionFeedback.start(label, done !== undefined ? { done } : undefined);
    try {
      for (const action of actions) await dispatch.mutateAsync(action);
      actionFeedback.finish(feedback, null);
    } catch (error: unknown) {
      dispatch.reset();
      actionFeedback.finish(feedback, error);
      throw error;
    }
  };
  return { run, isPending: dispatch.isPending };
}

/** setTimeout's longest delay is about 24.8 days; wake at least daily instead. */
const MAX_WAKE_DELAY = 24 * 60 * 60 * 1000;

const SNOOZE_WAKE_VIEWS = [queryKeys.streams, ["stream"]] as const;

/**
 * Refreshes stream views when the earliest timed snooze ends, a stream's or one
 * of its issue comments', so it comes back on its own. (The core decides a snooze has ended when asked; nothing
 * else changes at that moment.)
 */
export function useSnoozeWakeups(streams: readonly StreamSummary[] | undefined) {
  const client = useQueryClient();
  useEffect(() => {
    const now = Date.now();
    const next = (streams ?? [])
      .flatMap((summary) => {
        const wake = summary.status.snooze.effective?.wake;
        return [
          wake === undefined ? null : wake.kind === "time" ? wake.at : wake.fallbackAt,
          summary.commentWakesAt,
        ];
      })
      .filter((until): until is number => until !== null && until > now)
      .reduce<number | null>(
        (earliest, until) => (earliest === null || until < earliest ? until : earliest),
        null,
      );
    if (next === null) return;
    const timer = setTimeout(
      () => {
        for (const queryKey of SNOOZE_WAKE_VIEWS) {
          void client.invalidateQueries({ queryKey });
        }
      },
      Math.min(next - now + 1000, MAX_WAKE_DELAY),
    );
    return () => {
      clearTimeout(timer);
    };
  }, [streams, client]);
}

const stateRefreshes = new WeakMap<Query, () => void>();
/** How long state changes gather before a query refreshes. */
const STATE_REFRESH_MS = 1000;
/**
 * Just after an action on a pull request, the core follows it up on GitHub
 * every few seconds (`pulls/schedule.rs` `FOLLOW_UP_WINDOW`). Show what that
 * finds without the usual gathering delay.
 */
const FOLLOW_UP_REFRESH_MS = 100;
const FOLLOW_UP_WINDOW_MS = 20_000;
/**
 * Actions that read a pull request already on GitHub. Like the core's
 * `follows_up` (`service.rs`), they leave nothing there to settle.
 */
const READS_PULL_REQUEST = new Set<Action["type"]>([
  "attach_pull_request",
  "link_pull_request",
  "track_pull_request",
  "refresh_pull_request",
]);
/** When each stream's pull request follow-up ends. */
const followingUp = new Map<StreamId, number>();
function followUpPullRequest(streamId: StreamId) {
  followingUp.set(streamId, Date.now() + FOLLOW_UP_WINDOW_MS);
}
/**
 * Whether `queryKey` shows a pull request being followed up: the stream list
 * and pull requests (sidebar) while any is, and that stream's own detail
 * (header). Everything else keeps gathering changes as usual, so an agent
 * working elsewhere doesn't refetch the whole app every 100ms.
 */
function showsFollowUp(queryKey: QueryKey): boolean {
  const now = Date.now();
  for (const [streamId, until] of followingUp) {
    if (until <= now) followingUp.delete(streamId);
  }
  if (followingUp.size === 0) return false;
  const [root, id] = queryKey;
  if (root === queryKeys.streams[0] || root === queryKeys.pullRequests[0]) return true;
  return root === queryKeys.stream("")[0] && typeof id === "string" && followingUp.has(id);
}
/** Worktree inspections run git, so a working agent refreshes them less often. */
const ENVIRONMENT_REFRESH_MS = 10_000;
/** Queries that don't need 1s refetching on every background state-changed event. */
const STATE_REFRESH_SKIP = new Set<string>([
  ...NEVER_INVALIDATE_QUERIES,
  queryKeys.diagnostics[0],
  queryKeys.models("codex")[0],
  queryKeys.agentTools[0],
  queryKeys.setupStatus[0],
  queryKeys.tailscaleDiscovery[0],
  queryKeys.appUpdateStatus[0],
  queryKeys.launchTelemetryStatus[0],
  queryKeys.observationTools[0],
  queryKeys.mergeMethods("")[0],
  queryKeys.reviewers("")[0],
  queryKeys.promptCommands("", "codex")[0],
  "workflow-validation",
  "metrics",
]);

/** Coalesce notifications per query so a slow detail fetch cannot hold up the sidebar. */
export function requestStateRefresh(client: QueryClient) {
  for (const query of client.getQueryCache().findAll()) {
    if (STATE_REFRESH_SKIP.has(String(query.queryKey[0]))) continue;
    if (!query.isActive()) {
      void client.invalidateQueries({
        queryKey: query.queryKey,
        exact: true,
        refetchType: "none",
      });
      continue;
    }
    let request = stateRefreshes.get(query);
    if (request === undefined) {
      // The website's demo shows code comments as they're written.
      const slow =
        !WEBSITE_DEMO &&
        [queryKeys.environment("")[0], "stream-code"].includes(String(query.queryKey[0]));
      let dirty = false;
      let refreshing = false;
      let timer: ReturnType<typeof setTimeout> | undefined;
      let dueAt = Infinity;
      const run = () => {
        timer = undefined;
        dueAt = Infinity;
        dirty = false;
        refreshing = true;
        // Let in-flight fetches settle, then deliver changes received during them.
        void client
          .invalidateQueries({ queryKey: query.queryKey, exact: true }, { cancelRefetch: false })
          .finally(() => {
            refreshing = false;
            if (dirty) refresh();
          });
      };
      const refresh = () => {
        dirty = true;
        if (refreshing) return;
        const delay = slow
          ? ENVIRONMENT_REFRESH_MS
          : showsFollowUp(query.queryKey)
            ? FOLLOW_UP_REFRESH_MS
            : STATE_REFRESH_MS;
        const due = Date.now() + delay;
        // A follow-up that started since brings a waiting refresh forward.
        if (timer !== undefined) {
          if (due >= dueAt) return;
          clearTimeout(timer);
        }
        dueAt = due;
        timer = setTimeout(run, delay);
      };
      request = refresh;
      stateRefreshes.set(query, request);
    }
    request();
  }
}

/** Refreshes views whenever the core reports a state or local-git change. */
export function useStateChangeSubscription() {
  const client = useQueryClient();
  useEffect(() => {
    let unsubscribeState: (() => void) | null = null;
    let unsubscribeGit: (() => void) | null = null;
    let unsubscribeFiles: (() => void) | null = null;
    let unsubscribeRemoteConnection: (() => void) | null = null;
    let cancelled = false;
    void backend
      .onStateChanged(() => {
        requestStateRefresh(client);
      })
      .then((stop) => {
        if (cancelled) stop();
        else unsubscribeState = stop;
      });
    void backend
      .onStreamGitChanged((streamId) => {
        void client.invalidateQueries({ queryKey: ["stream", streamId] });
      })
      .then((stop) => {
        if (cancelled) stop();
        else unsubscribeGit = stop;
      });
    // The canvas has the keyboard while someone designs on it, so this window
    // counts as unfocused and doesn't poll git.
    void backend
      .onStreamFilesChanged((streamId) => {
        noteHandEdit(streamId);
        void client.invalidateQueries({ queryKey: ["stream-code", streamId] });
        void client.invalidateQueries({ queryKey: queryKeys.environment(streamId) });
      })
      .then((stop) => {
        if (cancelled) stop();
        else unsubscribeFiles = stop;
      });
    void backend
      .onRemoteConnectionChanged(() => {
        void client.invalidateQueries({ queryKey: queryKeys.remoteConnections });
        void client.invalidateQueries({ queryKey: queryKeys.remoteAccessState });
      })
      .then((stop) => {
        if (cancelled) stop();
        else unsubscribeRemoteConnection = stop;
      });
    return () => {
      cancelled = true;
      unsubscribeState?.();
      unsubscribeGit?.();
      unsubscribeFiles?.();
      unsubscribeRemoteConnection?.();
    };
  }, [client]);
}
