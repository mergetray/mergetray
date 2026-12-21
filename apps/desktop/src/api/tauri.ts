import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";

import type { SessionEvent } from "../bindings/SessionEvent";
import type { LinearHandoff } from "../bindings/LinearHandoff";
import type { LinkEvent } from "../bindings/LinkEvent";
import type { RemoteConnectionChange } from "../bindings/RemoteConnectionChange";
import type { TerminalEvent } from "../bindings/TerminalEvent";

import { BackendError, toApiError, type Backend, type PanelWindowPlace } from "./backend";

const PREVIEW_CURSOR = "preview-cursor";
const STATE_CHANGED = "mergetray://state-changed";
const STREAM_GIT_CHANGED = "mergetray://stream-git-changed";
const STREAM_FILES_CHANGED = "mergetray://stream-files-changed";
const REMOTE_CONNECTION_CHANGED = "mergetray://remote-connection-changed";
const LINEAR_HANDOFF = "mergetray://linear-handoff";
const LINK = "mergetray://link";
const TOOL_MENU = "mergetray://tool-menu";
const PANEL_WINDOW_MOVED = "mergetray://panel-window-moved";

interface PanelWindowMoved {
  label: string;
  place: PanelWindowPlace;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw new BackendError(toApiError(error));
  }
}

export const tauriBackend: Backend = {
  kind: "tauri",
  dispatch: (action) => call("dispatch", { action }),
  settings: () => call("settings"),
  deviceIdentity: () => call("device_identity"),
  remoteAccessState: () => call("remote_access_state"),
  remoteConnections: () => call("remote_connections"),
  tailscaleDiscovery: () => call("tailscale_discovery"),
  pairRemoteHost: (target, code) => call("pair_remote_host", { target, code }),
  connectRemoteHost: (deviceId) => call("connect_remote_host", { deviceId }),
  disconnectRemoteHost: (deviceId) => call("disconnect_remote_host", { deviceId }),
  launchTelemetryStatus: () => call("launch_telemetry_status"),
  updateStatus: () => call("update_status"),
  listRepositories: () => call("list_repositories"),
  listMergeMethods: (streamId) => call("list_merge_methods", { streamId }),
  draftPullRequest: (streamId) => call("draft_pull_request", { streamId }),
  listReviewers: (streamId) => call("list_reviewers", { streamId }),
  listPullRequests: () => call("list_pull_requests"),
  listStreams: () => call("list_streams"),
  oracleStream: () => call("oracle_stream"),
  streamCode: (streamId, scope) => call("stream_code", { streamId, scope }),
  streamDetail: (streamId) => call("stream_detail", { streamId }),
  contextHistory: (streamId) => call("context_history", { streamId }),
  listTriggers: () => call("list_triggers"),
  triggerDeliveries: (triggerId, limit) => call("trigger_deliveries", { triggerId, limit }),
  validateWorkflow: (definition) => call("validate_workflow", { definition }),
  exportWorkflow: (workflowId) => call("export_workflow", { workflowId }),
  saveWorkflowYaml: (workflowId) => call("save_workflow_yaml", { workflowId }),
  pickWorkflowYaml: () => call("pick_workflow_yaml"),
  attachedWorkflows: () => call("attached_workflows"),
  sharedNodes: () => call("shared_nodes"),
  listWorkflows: () => call("list_workflows"),
  streamWorkflowRuns: (streamId) => call("stream_workflow_runs", { streamId }),
  workflow: (workflowId) => call("workflow", { workflowId }),
  actionLog: (limit) => call("action_log", { limit }),
  metrics: (query) => call("metrics", { query }),
  inspectRepository: (path) => call("inspect_repository", { path }),
  resolveSource: (input, repositoryId) => call("resolve_source", { input, repositoryId }),
  inspectEnvironment: (streamId) => call("inspect_environment", { streamId }),
  streamPreview: (streamId) => call("stream_preview", { streamId }),
  async attachTerminal(terminalId, onEvent) {
    const channel = new Channel<TerminalEvent>();
    channel.onmessage = onEvent;
    return call<number | null>("attach_terminal", { terminalId, channel });
  },
  detachTerminal: (terminalId, token) => call("detach_terminal", { terminalId, token }),
  writeTerminal: (terminalId, data) => call("write_terminal", { terminalId, data }),
  resizeTerminal: (terminalId, rows, cols) => call("resize_terminal", { terminalId, rows, cols }),
  sessionImage: (sessionId, path) => call("session_image", { sessionId, path }),
  pullRequestAvatar: (url) => call("pull_request_avatar", { url }),
  commentImage: (url) => call("comment_image", { url }),
  sessionFilePath: (sessionId, path) => call("session_file_path", { sessionId, path }),
  contextImage: (streamId, path) => call("context_image", { streamId, path }),
  sessionDetail: (sessionId) => call("session_detail", { sessionId }),
  async attachSession(sessionId, onEvent) {
    const channel = new Channel<SessionEvent>();
    channel.onmessage = onEvent;
    return call<number>("attach_session", { sessionId, channel });
  },
  detachSession: (sessionId, token) => call("detach_session", { sessionId, token }),
  observationTools: () => call("observation_tools"),
  listModels: (provider) => call("list_models", { provider }),
  focusStream: (streamId) => call("focus_stream", { streamId }),
  promptCommands: (streamId, provider) => call("prompt_commands", { streamId, provider }),
  searchPromptFiles: (streamId, provider, query) =>
    call("search_prompt_files", { streamId, provider, query }),
  diagnostics: () => call("diagnostics"),
  agentTools: () => call("agent_tools"),
  setupStatus: () => call("setup_status"),
  runningSetupTerminals: () => call("running_setup_terminals"),
  worktrees: () => call("worktrees"),
  runningTerminals: () => call("running_terminals"),
  async pickFolder() {
    const selected = await open({ directory: true, multiple: false, title: "Choose a repository" });
    return typeof selected === "string" ? selected : null;
  },
  async pickFiles() {
    const selected = await open({ multiple: true, title: "Attach files to session" });
    return selected === null ? null : typeof selected === "string" ? [selected] : selected;
  },
  async pickImages() {
    const selected = await open({
      multiple: true,
      title: "Add images",
      filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
    });
    return selected ?? [];
  },
  openUrl: (url) => openUrl(url),
  revealPath: (path) => call("reveal_path", { path }),
  clipboardFilePaths: () => call("clipboard_file_paths"),
  windowUnderPointer: () => call("window_under_pointer"),
  closePanelWindow: (label) => call("close_panel_window", { label }),
  panelWindowPlace: (label) => call("panel_window_place", { label }),
  async onPanelWindowMoved(listener) {
    return listen<PanelWindowMoved>(PANEL_WINDOW_MOVED, ({ payload }) => {
      listener(payload.label, payload.place);
    });
  },
  previewView: {
    open: (url, bounds) => call("preview_view_open", { url, bounds }),
    place: (bounds) => call("preview_view_place", { bounds }),
    go: (go) => call("preview_view_go", { go }),
    canvasPort: () => call("preview_canvas_port"),
    onCursor: (listener) =>
      listen<string>(PREVIEW_CURSOR, ({ payload }) => {
        listener(payload);
      }),
    url: () => call("preview_view_url"),
    close: () => call("preview_view_close"),
  },
  async onFileDrag(listener) {
    return getCurrentWebview().onDragDropEvent(({ payload }) => {
      // Tauri labels the position physical, but on macOS wry reports it in
      // points from the webview's top left, which are CSS pixels.
      switch (payload.type) {
        case "enter":
        case "over":
          listener({ type: "over", x: payload.position.x, y: payload.position.y });
          break;
        case "drop":
          listener({
            type: "drop",
            paths: payload.paths,
            x: payload.position.x,
            y: payload.position.y,
          });
          break;
        case "leave":
          listener({ type: "leave" });
          break;
      }
    });
  },
  async onStateChanged(listener) {
    return listen(STATE_CHANGED, () => {
      listener();
    });
  },
  async onStreamGitChanged(listener) {
    return listen<string>(STREAM_GIT_CHANGED, ({ payload }) => {
      listener(payload);
    });
  },
  async onStreamFilesChanged(listener) {
    return listen<string>(STREAM_FILES_CHANGED, ({ payload }) => {
      listener(payload);
    });
  },
  async onRemoteConnectionChanged(listener) {
    return listen<RemoteConnectionChange>(REMOTE_CONNECTION_CHANGED, ({ payload }) => {
      listener(payload);
    });
  },
  async onLink(listener) {
    const deliver = async () => {
      for (const event of await call<LinkEvent[]>("take_links")) listener(event);
    };
    const stop = await listen(LINK, () => {
      void deliver();
    });
    await deliver();
    return stop;
  },
  async onLinearHandoff(listener) {
    const deliver = async () => {
      const handoff = await call<LinearHandoff | null>("take_linear_handoff");
      if (handoff !== null) listener(handoff);
    };
    const stop = await listen(LINEAR_HANDOFF, () => {
      void deliver();
    });
    await deliver();
    return stop;
  },
  setToolsMenu: (entries) => call("set_tools_menu", { entries }),
  async onToolMenu(listener) {
    return listen<string>(TOOL_MENU, ({ payload }) => {
      listener(payload);
    });
  },
};
