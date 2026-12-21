import { WEBSITE_DEMO } from "../lib/websiteDemo";
import {
  focusManager,
  MutationObserver,
  mutationOptions,
  skipToken,
  keepPreviousData,
  queryOptions,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
  type Query,
} from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import { applyAgentPreference, withAgentPreferences } from "../lib/agentPreference";

import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { AttentionChange } from "../bindings/AttentionChange";
import type { Stream } from "../bindings/Stream";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Action } from "../bindings/Action";
import type { DeviceId } from "../bindings/DeviceId";
import type { RemotePairTarget } from "../bindings/RemotePairTarget";
import type { TriggerId } from "../bindings/TriggerId";
import type { SessionId } from "../bindings/SessionId";
import type { StreamId } from "../bindings/StreamId";
import type { UpdateStatus } from "../bindings/UpdateStatus";
import type { CodeScope } from "../bindings/CodeScope";
import { noteHandEdit } from "../lib/handEdits";
import { findModel } from "../lib/modelOptions";
import { utcOffsetMinutes } from "../lib/metrics";
import { backend } from "./index";
import { actionFeedback } from "./actionFeedback";
import { optimisticStreams, optimisticComments, pendingActions } from "./optimistic";

export const queryKeys = {
  reviewers: (id: StreamId) => ["reviewers", id] as const,
  observationTools: ["observationTools"] as const,
  pullRequestDraft: (id: StreamId) => ["pull-request-draft", id] as const,
  mergeMethods: (id: StreamId) => ["merge-methods", id] as const,
  promptCommands: (id: StreamId, provider: SessionProvider) =>
    ["prompt-commands", id, provider] as const,
  promptFiles: (id: StreamId, provider: SessionProvider, search: string | null) =>
    ["prompt-files", id, provider, search] as const,
  sessionImage: (id: SessionId | null, href: string) => ["session-image", id, href] as const,
  pullRequestAvatar: (url: string | null) => ["pull-request-avatar", url] as const,
  commentImage: (url: string) => ["comment-image", url] as const,
  appUpdateStatus: ["app-update-status"] as const,
  sessionSuggestion: (id: SessionId, turnId: string | undefined) =>
    ["session-suggestion", id, turnId] as const,
  streamCode: (id: StreamId, scope: CodeScope) => ["stream-code", id, scope] as const,
  streamWorkflowRuns: (id: StreamId) => ["stream-workflow-runs", id] as const,
  repositories: ["repositories"] as const,
  settings: ["settings"] as const,
  deviceIdentity: ["device-identity"] as const,
  remoteAccessState: ["remote-access-state"] as const,
  remoteConnections: ["remote-connections"] as const,
  tailscaleDiscovery: ["tailscale-discovery"] as const,
  streams: ["streams"] as const,
  oracleStream: ["oracle-stream"] as const,
  stream: (id: StreamId) => ["stream", id] as const,
  contextHistory: (id: StreamId) => ["context-history", id] as const,
  environment: (id: StreamId) => ["environment", id] as const,
  preview: (id: StreamId) => ["preview", id] as const,
  session: (id: SessionId) => ["session", id] as const,
  models: (provider: SessionProvider) => ["models", provider] as const,
  actionLog: ["action-log"] as const,
  diagnostics: ["diagnostics"] as const,
  launchTelemetryStatus: ["launch-telemetry-status"] as const,
  agentTools: ["agent-tools"] as const,
  setupStatus: ["setup-status"] as const,
  runningSetupTerminals: ["running-setup-terminals"] as const,
  worktrees: ["worktrees"] as const,
  runningTerminals: ["running-terminals"] as const,
  workflows: ["workflows"] as const,
  attachedWorkflows: ["attachedWorkflows"] as const,
  sharedNodes: ["sharedNodes"] as const,
  workflow: (id: WorkflowId | undefined) => ["workflow", id] as const,
  workflowExport: (id: WorkflowId | undefined) => ["workflow-export", id] as const,
  workflowValidation: (definition: WorkflowDefinition) =>
    ["workflow-validation", definition] as const,
  metrics: (days: number) => ["metrics", days] as const,
  triggers: ["triggers"] as const,
  deliveries: (id: TriggerId) => ["deliveries", id] as const,
};

export const useRepositories = () =>
  useQuery({ queryKey: queryKeys.repositories, queryFn: () => backend.listRepositories() });

export function useSettings() {
  const actions = usePendingActions();
  return useQuery({
    queryKey: queryKeys.settings,
    queryFn: () => backend.settings(),
    select: (settings) =>
      actions.reduce((current, action) => {
        if (action.type === "set_settings") return withAgentPreferences(current, action.settings);
        if (action.type === "set_agent_preference")
          return applyAgentPreference(current, action.preference);
        return current;
      }, settings),
  });
}

export const useDeviceIdentity = () =>
  useQuery({ queryKey: queryKeys.deviceIdentity, queryFn: () => backend.deviceIdentity() });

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

export function useStreams() {
  const actions = usePendingActions();
  return useQuery({
    queryKey: queryKeys.streams,
    queryFn: () => backend.listStreams(),
    select: (streams) => (actions.length === 0 ? streams : optimisticStreams(streams, actions)),
  });
}

export function useOracleStream(enabled = true) {
  return useQuery({
    queryKey: queryKeys.oracleStream,
    queryFn: () => backend.oracleStream(),
    enabled,
    refetchOnWindowFocus: "always",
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
  const query = useQuery({
    queryKey: queryKeys.stream(id),
    queryFn: () => backend.streamDetail(id),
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
      void client.invalidateQueries({ queryKey: queryKeys.environment(id), exact: true });
    }
  }, [client, hasEnvironment, id, totalTurns, workingSessions]);
  return query;
}

/** The context doc's versions, newest first. */
export const useContextHistory = (streamId: StreamId) =>
  useQuery({
    queryKey: queryKeys.contextHistory(streamId),
    queryFn: () => backend.contextHistory(streamId),
  });

export const useActionLog = () =>
  useQuery({ queryKey: queryKeys.actionLog, queryFn: () => backend.actionLog(200) });

/**
 * Inspects a worktree with git and refreshes cached git facts for stream detail.
 * Tab switches within `GIT_REFRESH_MS` reuse the cached result; focus, 15s
 * polling while focused, actions, and settled agent turns refresh it.
 */
export function useEnvironmentInspection(streamId: StreamId, enabled: boolean) {
  const focused = useWindowFocus();
  return useQuery({
    queryKey: queryKeys.environment(streamId),
    queryFn: () => backend.inspectEnvironment(streamId),
    enabled,
    staleTime: GIT_REFRESH_MS,
    refetchOnWindowFocus: "always",
    refetchInterval: focused ? GIT_REFRESH_MS : false,
  });
}

/** Check startup output frequently until its address has been observed. */
const PREVIEW_STARTING_MS = 1000;

export const useStreamPreview = (streamId: StreamId) =>
  useQuery({
    queryKey: queryKeys.preview(streamId),
    queryFn: () => backend.streamPreview(streamId),
    refetchInterval: (query) =>
      query.state.data?.state === "starting" ? PREVIEW_STARTING_MS : false,
  });

/** How often git-backed views re-read the worktree while they're open. */
export const GIT_REFRESH_MS = 15_000;

export const streamCodeQuery = (streamId: StreamId, scope: CodeScope) =>
  queryOptions({
    queryKey: queryKeys.streamCode(streamId, scope),
    queryFn: () => backend.streamCode(streamId, scope),
    staleTime: GIT_REFRESH_MS,
  });

/** The stream's code in one scope: everything since the base, what's uncommitted, or one commit. */
export function useStreamCode(streamId: StreamId, scope: CodeScope) {
  const focused = useWindowFocus();
  return useQuery({
    ...streamCodeQuery(streamId, scope),
    // Switching lenses keeps the last one showing until the next arrives.
    placeholderData: keepPreviousData,
    // Git changes made outside the app (a terminal, an editor, an agent) show up.
    refetchOnWindowFocus: "always",
    refetchInterval: focused ? GIT_REFRESH_MS : false,
  });
}

export const useSessionDetail = (sessionId: SessionId) =>
  useQuery({
    queryKey: queryKeys.session(sessionId),
    queryFn: () => backend.sessionDetail(sessionId),
  });

/** Agents update themselves while the app runs, and their models change with them. */
export const MODELS_STALE_MS = 10 * 60_000;
/** Unlisted models each client has already rechecked a list for. */
const recheckedModels = new WeakMap<QueryClient, Set<string>>();

/**
 * The models an agent offers. A `current` model missing from the list suggests
 * the agent has updated, so the list is rechecked, once for each such model.
 */
export function useModels(provider: SessionProvider, current: string | null = null) {
  const client = useQueryClient();
  const query = useQuery({
    queryKey: queryKeys.models(provider),
    queryFn: () => backend.listModels(provider),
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
    const key = `${provider}:${current}`;
    if (rechecked.has(key)) return;
    rechecked.add(key);
    void client.invalidateQueries({ queryKey: queryKeys.models(provider) });
  }, [client, provider, current, unlisted]);
  return query;
}

export const useMetrics = (days: number) =>
  useQuery({
    queryKey: queryKeys.metrics(days),
    queryFn: () =>
      backend.metrics({ days, repositoryId: null, utcOffsetMinutes: utcOffsetMinutes() }),
    refetchInterval: 30_000,
    placeholderData: (previous) => previous,
  });

export const useAttachedWorkflows = () =>
  useQuery({
    queryKey: queryKeys.attachedWorkflows,
    queryFn: () => backend.attachedWorkflows(),
  });
export const useSharedNodes = () =>
  useQuery({ queryKey: queryKeys.sharedNodes, queryFn: () => backend.sharedNodes() });

export const useWorkflows = () =>
  useQuery({ queryKey: queryKeys.workflows, queryFn: () => backend.listWorkflows() });

export const useStreamWorkflowRuns = (streamId: StreamId) =>
  useQuery({
    queryKey: queryKeys.streamWorkflowRuns(streamId),
    queryFn: () => backend.streamWorkflowRuns(streamId),
  });

export const useWorkflow = (id: WorkflowId | undefined) =>
  useQuery({
    queryKey: queryKeys.workflow(id),
    queryFn: id === undefined ? skipToken : () => backend.workflow(id),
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

export const useReviewers = (streamId: StreamId) =>
  useQuery({
    queryKey: queryKeys.reviewers(streamId),
    queryFn: () => backend.listReviewers(streamId),
    staleTime: REVIEWERS_STALE_MS,
  });

export const useObservationTools = (enabled: boolean) =>
  useQuery({
    queryKey: queryKeys.observationTools,
    queryFn: () => backend.observationTools(),
    enabled,
    retry: false,
  });

export const usePullRequestDraft = (streamId: StreamId) =>
  useQuery({
    queryKey: queryKeys.pullRequestDraft(streamId),
    queryFn: () => backend.draftPullRequest(streamId),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  });

/** Repository merge settings rarely change; merging refreshes the preferred method. */
const MERGE_METHODS_STALE_MS = 10 * 60_000;

export const useMergeMethods = (streamId: StreamId, enabled = true) =>
  useQuery({
    queryKey: queryKeys.mergeMethods(streamId),
    queryFn: () => backend.listMergeMethods(streamId),
    staleTime: MERGE_METHODS_STALE_MS,
    enabled,
  });

export const usePromptCommands = (
  streamId: StreamId,
  provider: SessionProvider,
  enabled: boolean,
) =>
  useQuery({
    queryKey: queryKeys.promptCommands(streamId, provider),
    queryFn: () => backend.promptCommands(streamId, provider),
    enabled,
    staleTime: 60_000,
    retry: false,
  });

export const usePromptFiles = (
  streamId: StreamId,
  provider: SessionProvider,
  search: string | null,
  enabled: boolean,
) =>
  useQuery({
    queryKey: queryKeys.promptFiles(streamId, provider, search),
    queryFn: () => backend.searchPromptFiles(streamId, provider, search ?? ""),
    enabled,
    staleTime: 5_000,
    retry: false,
  });

export const useSessionImage = (sessionId: SessionId | null, href: string, enabled: boolean) =>
  useQuery({
    queryKey: queryKeys.sessionImage(sessionId, href),
    queryFn: () =>
      sessionId === null ? Promise.resolve(null) : backend.sessionImage(sessionId, href),
    enabled: enabled && sessionId !== null,
    retry: false,
    staleTime: Infinity,
  });

/** An image in a pull request comment, loaded by the core, as a data URL. */
export const useCommentImage = (url: string, enabled: boolean) =>
  useQuery({
    queryKey: queryKeys.commentImage(url),
    queryFn: () => backend.commentImage(url),
    enabled,
    retry: false,
    staleTime: Infinity,
  });

/** Load a GitHub image through the core, from the cache `useCommentImage` fills. */
export function useLoadCommentImage(): (url: string) => Promise<string> {
  const client = useQueryClient();
  return useCallback(
    (url: string) =>
      client.query({
        queryKey: queryKeys.commentImage(url),
        queryFn: () => backend.commentImage(url),
        retry: false,
        staleTime: Infinity,
      }),
    [client],
  );
}

/** A GitHub avatar as a data URL; null while it loads, or when there's none. */
export const usePullRequestAvatar = (url: string | null) =>
  useQuery({
    queryKey: queryKeys.pullRequestAvatar(url),
    queryFn: () => (url === null ? Promise.resolve(null) : backend.pullRequestAvatar(url)),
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
  const { mutateAsync } = useDispatch(undefined, { quiet: true });
  return useQuery({
    queryKey: queryKeys.sessionSuggestion(sessionId, turnId),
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
const APP_UPDATE_ACTIONS = new Set<Action["type"]>(["check_for_updates", "update_and_restart"]);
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
  "set_settings",
]);

function matchesActionStream(queryKey: readonly unknown[], action: Action): boolean {
  if (!("streamId" in action)) return true;
  return queryKey[1] === action.streamId;
}

function shouldInvalidateAfterAction(queryKey: readonly unknown[], action: Action): boolean {
  const head = String(queryKey[0]);
  if (overlaidViews.some((key) => key[0] === head)) return false;
  if (ACTION_STATIC_SKIP.has(head)) return false;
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
  void client.invalidateQueries({
    predicate: (query) => shouldInvalidateAfterAction(query.queryKey, action),
  });
  return Promise.all(overlaidViews.map((queryKey) => client.invalidateQueries({ queryKey })));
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

async function executeQuietAction(client: QueryClient, action: Action) {
  const observer = new MutationObserver(client, dispatchOptions(client, { quiet: true }));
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
  { quiet = false, optimistic = true, errorNotice = "inline", onSettled }: DispatchOptions = {},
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
    onSuccess: (outcome) => {
      if (outcome.type === "device_renamed") {
        client.setQueryData(queryKeys.deviceIdentity, outcome.device);
      }
    },
    onError: (_error, _action, token) => {
      if (token?.optimistic !== undefined) pendingActions.remove(token.optimistic);
    },
    mutationFn: (action: Action) => backend.dispatch(action),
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
  const options = dispatchOptions(useQueryClient(), dispatch);
  return useMutation({
    ...options,
    ...(scope === undefined ? {} : { scope }),
    onError: (error, action, token, context) => {
      options.onError?.(error, action, token, context);
      onError?.(error);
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
      const delay =
        !WEBSITE_DEMO &&
        [queryKeys.environment("")[0], "stream-code"].includes(String(query.queryKey[0]))
          ? ENVIRONMENT_REFRESH_MS
          : STATE_REFRESH_MS;
      let dirty = false;
      let scheduled = false;
      const refresh = () => {
        dirty = true;
        if (scheduled) return;
        scheduled = true;
        setTimeout(() => {
          dirty = false;
          // Let in-flight fetches settle, then deliver changes received during them.
          void client
            .invalidateQueries({ queryKey: query.queryKey, exact: true }, { cancelRefetch: false })
            .finally(() => {
              scheduled = false;
              if (dirty) refresh();
            });
        }, delay);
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
        void client.invalidateQueries({ queryKey: queryKeys.stream(streamId), exact: true });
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
