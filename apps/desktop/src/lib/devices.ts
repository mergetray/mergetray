import type { Action } from "../bindings/Action";
import type { DeviceId } from "../bindings/DeviceId";
import type { PullRequest } from "../bindings/PullRequest";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamSummary } from "../bindings/StreamSummary";
import { repositoryWeaveKey } from "./repository";

/** Whether a remote host can currently serve live or cached stream/PR lists. */
export function hasReadableStreams(connection: RemoteHostConnectionStatus): boolean {
  if (connection.state.state === "connected") return true;
  if (!connection.hasCachedStreams) return false;
  return (
    connection.state.state === "reconnecting" ||
    connection.state.state === "offline" ||
    connection.state.state === "connecting"
  );
}

/** Normalizes a device ID for routing: local returns `undefined`, remote returns its `DeviceId`. */
export function remoteDeviceIdOf(
  deviceId: DeviceId | null | undefined,
  localDeviceId: DeviceId | null | undefined,
): DeviceId | undefined {
  if (deviceId === null || deviceId === undefined) return undefined;
  if (localDeviceId !== null && localDeviceId !== undefined && deviceId === localDeviceId) {
    return undefined;
  }
  return deviceId;
}

/** Display name for a non-local stream, or `null` for local streams. */
export function streamDeviceLabel(
  summary: Pick<StreamSummary, "deviceId" | "deviceName">,
  localDeviceId: DeviceId | null | undefined,
  connections: readonly RemoteHostConnectionStatus[] = [],
): string | null {
  if (localDeviceId === null || localDeviceId === undefined) return null;
  if (summary.deviceId === localDeviceId) return null;
  const live = connections.find((conn) => conn.deviceId === summary.deviceId);
  return live?.name ?? summary.deviceName;
}

/** Host name when a non-local stream's machine is genuinely offline, else `null`. */
export function offlineDeviceName(
  summary: Pick<StreamSummary, "deviceId" | "deviceName">,
  localDeviceId: DeviceId | null | undefined,
  connections: readonly RemoteHostConnectionStatus[],
): string | null {
  if (localDeviceId !== null && localDeviceId !== undefined && summary.deviceId === localDeviceId) {
    return null;
  }
  const conn = connections.find((entry) => entry.deviceId === summary.deviceId);
  if (conn?.state.state !== "offline") return null;
  return conn.name || summary.deviceName;
}

/** Merges local streams first, then remote batches, deduplicating by stream ID. */
export function mergeStreams(
  local: readonly StreamSummary[],
  remoteBatches: readonly (readonly StreamSummary[])[],
): StreamSummary[] {
  const seen = new Set<string>();
  const merged: StreamSummary[] = [];
  for (const summary of local) {
    if (seen.has(summary.stream.id)) continue;
    seen.add(summary.stream.id);
    merged.push(summary);
  }
  for (const batch of remoteBatches) {
    for (const summary of batch) {
      if (seen.has(summary.stream.id)) continue;
      seen.add(summary.stream.id);
      merged.push(summary);
    }
  }
  return merged;
}

/** Merges local pull requests first, then remote batches, deduplicating by pull request ID. */
export function mergePullRequests(
  local: readonly PullRequest[],
  remoteBatches: readonly (readonly PullRequest[])[],
): PullRequest[] {
  const seen = new Set<string>();
  const merged: PullRequest[] = [];
  for (const pr of local) {
    if (seen.has(pr.id)) continue;
    seen.add(pr.id);
    merged.push(pr);
  }
  for (const batch of remoteBatches) {
    for (const pr of batch) {
      if (seen.has(pr.id)) continue;
      seen.add(pr.id);
      merged.push(pr);
    }
  }
  return merged;
}

/**
 * Merges local repositories (always kept, first so they represent woven groups)
 * with remote repositories that either share a GitHub owner/repo with a local
 * repository or own at least one visible stream.
 */
export function mergeWovenRepositories(
  local: readonly RepositoryView[],
  remoteBatches: readonly (readonly RepositoryView[])[],
  streams: readonly StreamSummary[],
): RepositoryView[] {
  const seenIds = new Set<string>();
  const localKeys = new Set<string>();
  const activeRepoIds = new Set<string>();
  for (const summary of streams) {
    if (summary.stream.repositoryId !== null) activeRepoIds.add(summary.stream.repositoryId);
  }
  const merged: RepositoryView[] = [];
  for (const view of local) {
    if (seenIds.has(view.repository.id)) continue;
    seenIds.add(view.repository.id);
    localKeys.add(repositoryWeaveKey(view.repository));
    merged.push(view);
  }
  for (const batch of remoteBatches) {
    for (const view of batch) {
      if (seenIds.has(view.repository.id)) continue;
      const key = repositoryWeaveKey(view.repository);
      if (!localKeys.has(key) && !activeRepoIds.has(view.repository.id)) continue;
      seenIds.add(view.repository.id);
      merged.push(view);
    }
  }
  return merged;
}

const LOCAL_ONLY_ACTION_TYPES = new Set<Action["type"]>([
  "save_task_definition",
  "delete_task_definition",
  "set_task_mapping",
  "check_for_updates",
  "update_and_restart",
  "set_settings",
  "set_agent_preference",
  "rename_device",
  "set_open_ai_key",
  "clear_open_ai_key",
  "set_remote_access_config",
  "create_pairing_code",
  "cancel_pairing_code",
  "revoke_paired_device",
  "save_remote_host",
  "remove_remote_host",
  "register_repository",
  "remove_repository",
  "set_repository_commands",
  "set_repository_excluded_files",
  "set_repository_workflow",
  "ensure_oracle_stream",
  "open_setup_terminal",
  "close_setup_terminal",
  "track_pull_request",
  "remove_worktree",
  "prune_worktrees",
  "clean_up_worktrees",
  "create_trigger",
  "edit_trigger",
  "delete_trigger",
  "receive_external_event",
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
  "run_workflow_now",
  "admit_workflow_run",
  "expire_workflow",
  "approve_workflow",
  "save_shared_node",
  "archive_shared_node",
]);

/** Actions belonging strictly to this machine (Oracle, settings, workflows, triggers, worktrees, remote config). */
export function isLocalOnlyAction(action: Action): boolean {
  return LOCAL_ONLY_ACTION_TYPES.has(action.type);
}
