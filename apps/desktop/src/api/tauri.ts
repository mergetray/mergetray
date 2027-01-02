import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";

import type { DeviceId } from "../bindings/DeviceId";
import type { SessionEvent } from "../bindings/SessionEvent";
import type { SimulatorFeed } from "../bindings/SimulatorFeed";
import type { LinearHandoff } from "../bindings/LinearHandoff";
import type { LinkEvent } from "../bindings/LinkEvent";
import type { RemoteConnectionChange } from "../bindings/RemoteConnectionChange";
import type { TerminalEvent } from "../bindings/TerminalEvent";
import type { HearingEvent } from "../bindings/HearingEvent";
import type { VoiceEvent } from "../bindings/VoiceEvent";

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
const ZOOM = "mergetray://zoom";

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

function deviceArgs(
  args: Record<string, unknown> | undefined,
  deviceId: DeviceId | undefined,
): Record<string, unknown> | undefined {
  if (deviceId === undefined) return args;
  return args === undefined ? { deviceId } : { ...args, deviceId };
}

export const tauriBackend: Backend = {
  kind: "tauri",
  dispatch: (action, deviceId) => call("dispatch", deviceArgs({ action }, deviceId)),
  settings: (deviceId) => call("settings", deviceArgs(undefined, deviceId)),
  deviceIdentity: () => call("device_identity"),
  remoteAccessState: () => call("remote_access_state"),
  remoteConnections: () => call("remote_connections"),
  tailscaleDiscovery: () => call("tailscale_discovery"),
  pairRemoteHost: (target, code) => call("pair_remote_host", { target, code }),
  connectRemoteHost: (deviceId) => call("connect_remote_host", { deviceId }),
  disconnectRemoteHost: (deviceId) => call("disconnect_remote_host", { deviceId }),
  launchTelemetryStatus: () => call("launch_telemetry_status"),
  updateStatus: () => call("update_status"),
  listRepositories: (deviceId) => call("list_repositories", deviceArgs(undefined, deviceId)),
  listMergeMethods: (streamId, deviceId) =>
    call("list_merge_methods", deviceArgs({ streamId }, deviceId)),
  draftPullRequest: (streamId, deviceId) =>
    call("draft_pull_request", deviceArgs({ streamId }, deviceId)),
  listReviewers: (streamId, deviceId) => call("list_reviewers", deviceArgs({ streamId }, deviceId)),
  listPullRequests: (deviceId) => call("list_pull_requests", deviceArgs(undefined, deviceId)),
  listStreams: (deviceId) => call("list_streams", deviceArgs(undefined, deviceId)),
  oracleStream: () => call("oracle_stream"),
  oracleChats: (query, limit, offset) => call("oracle_chats", { query, limit, offset }),
  dingusPrompt: () => call("dingus_prompt"),
  dingusSkins: () => call("dingus_skins"),
  generateDingusSkin: (description, previous, feedback) =>
    call("generate_dingus_skin", { description, previous, feedback }),
  saveDingusSkinFile: (skinId) => call("save_dingus_skin_file", { skinId }),
  pickDingusSkinFile: () => call("pick_dingus_skin_file"),
  streamCode: (streamId, scope, deviceId) =>
    call("stream_code", deviceArgs({ streamId, scope }, deviceId)),
  streamDetail: (streamId, deviceId) => call("stream_detail", deviceArgs({ streamId }, deviceId)),
  contextHistory: (streamId, deviceId) =>
    call("context_history", deviceArgs({ streamId }, deviceId)),
  listTriggers: () => call("list_triggers"),
  triggerDeliveries: (triggerId, limit) => call("trigger_deliveries", { triggerId, limit }),
  validateWorkflow: (definition) => call("validate_workflow", { definition }),
  exportWorkflow: (workflowId) => call("export_workflow", { workflowId }),
  saveWorkflowYaml: (workflowId) => call("save_workflow_yaml", { workflowId }),
  pickWorkflowYaml: () => call("pick_workflow_yaml"),
  attachedWorkflows: (deviceId) => call("attached_workflows", deviceArgs(undefined, deviceId)),
  sharedNodes: () => call("shared_nodes"),
  listWorkflows: (deviceId) => call("list_workflows", deviceArgs(undefined, deviceId)),
  streamWorkflowRuns: (streamId, deviceId) =>
    call("stream_workflow_runs", deviceArgs({ streamId }, deviceId)),
  workflow: (workflowId, deviceId) => call("workflow", deviceArgs({ workflowId }, deviceId)),
  actionLog: (limit) => call("action_log", { limit }),
  metrics: (query) => call("metrics", { query }),
  inspectRepository: (path, deviceId) => call("inspect_repository", deviceArgs({ path }, deviceId)),
  resolveSource: (input, repositoryId, deviceId) =>
    call("resolve_source", deviceArgs({ input, repositoryId }, deviceId)),
  inspectEnvironment: (streamId, deviceId) =>
    call("inspect_environment", deviceArgs({ streamId }, deviceId)),
  streamPreviews: (streamId, deviceId) =>
    call("stream_previews", deviceArgs({ streamId }, deviceId)),
  simulatorDevice: (streamId, serverId) => call("simulator_device", { streamId, serverId }),
  async attachSimulator(streamId, serverId, onFeed) {
    const channel = new Channel<SimulatorFeed>();
    channel.onmessage = onFeed;
    return call<number>("attach_simulator", { streamId, serverId, channel });
  },
  detachSimulator: (token) => call("detach_simulator", { token }),
  async attachTerminal(terminalId, onEvent, deviceId) {
    const channel = new Channel<TerminalEvent>();
    channel.onmessage = onEvent;
    return call<number | null>("attach_terminal", deviceArgs({ terminalId, channel }, deviceId));
  },
  detachTerminal: (terminalId, token, deviceId) =>
    call("detach_terminal", deviceArgs({ terminalId, token }, deviceId)),
  writeTerminal: (terminalId, data, deviceId) =>
    call("write_terminal", deviceArgs({ terminalId, data }, deviceId)),
  resizeTerminal: (terminalId, rows, cols, deviceId) =>
    call("resize_terminal", deviceArgs({ terminalId, rows, cols }, deviceId)),
  sessionImage: (sessionId, path, deviceId) =>
    call("session_image", deviceArgs({ sessionId, path }, deviceId)),
  pullRequestAvatar: (url, deviceId) => call("pull_request_avatar", deviceArgs({ url }, deviceId)),
  commentImage: (url, deviceId) => call("comment_image", deviceArgs({ url }, deviceId)),
  attachedImage: (path, deviceId) => call("attached_image", deviceArgs({ path }, deviceId)),
  uploadStreamFile: (streamId, path, deviceId) =>
    call("upload_stream_file", deviceArgs({ streamId, path }, deviceId)),
  sessionFilePath: (sessionId, path, deviceId) =>
    call("session_file_path", deviceArgs({ sessionId, path }, deviceId)),
  contextImage: (streamId, path, deviceId) =>
    call("context_image", deviceArgs({ streamId, path }, deviceId)),
  sessionDetail: (sessionId, deviceId) =>
    call("session_detail", deviceArgs({ sessionId }, deviceId)),
  async attachSession(sessionId, onEvent, deviceId) {
    const channel = new Channel<SessionEvent>();
    channel.onmessage = onEvent;
    return call<number>("attach_session", deviceArgs({ sessionId, channel }, deviceId));
  },
  detachSession: (sessionId, token, deviceId) =>
    call("detach_session", deviceArgs({ sessionId, token }, deviceId)),
  voiceStatus: () => call("voice_status"),
  async voiceListen(onEvent) {
    const channel = new Channel<HearingEvent>();
    channel.onmessage = onEvent;
    return call<number>("voice_listen", { channel });
  },
  voiceHear: (token, pcm) => call("voice_hear", { token, pcm }),
  voiceEndListening: (token, commit) => call("voice_end_listening", { token, commit }),
  async attachVoice(sessionId, onEvent) {
    const channel = new Channel<VoiceEvent>();
    channel.onmessage = onEvent;
    return call<number>("attach_voice", { sessionId, channel });
  },
  detachVoice: (sessionId, token) => call("detach_voice", { sessionId, token }),
  cancelVoice: (sessionId) => call("cancel_voice", { sessionId }),
  async voiceSample(voice, onEvent) {
    const channel = new Channel<VoiceEvent>();
    channel.onmessage = onEvent;
    await call<null>("voice_sample", { voice, channel });
  },
  openMicrophoneSettings: () => call("open_microphone_settings"),
  notificationStatus: () => call("notification_status"),
  requestNotificationPermission: () => call("request_notification_permission"),
  sendTestNotification: () => call("send_test_notification"),
  openNotificationSettings: () => call("open_notification_settings"),
  observationTools: (deviceId) => call("observation_tools", deviceArgs(undefined, deviceId)),
  listModels: (provider, deviceId) => call("list_models", deviceArgs({ provider }, deviceId)),
  focusStream: (streamId, deviceId) => call("focus_stream", deviceArgs({ streamId }, deviceId)),
  promptCommands: (streamId, provider, deviceId) =>
    call("prompt_commands", deviceArgs({ streamId, provider }, deviceId)),
  searchPromptFiles: (streamId, provider, query, deviceId) =>
    call("search_prompt_files", deviceArgs({ streamId, provider, query }, deviceId)),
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
  startPanelWindowDrag: (label) => call("start_panel_window_drag", { label }),
  togglePanelWindowZoom: (label) => call("toggle_panel_window_zoom", { label }),
  panelWindowPlace: (label) => call("panel_window_place", { label }),
  async onPanelWindowMoved(listener) {
    return listen<PanelWindowMoved>(PANEL_WINDOW_MOVED, ({ payload }) => {
      listener(payload.label, payload.place);
    });
  },
  previewView: {
    open: (url, bounds) => call("preview_view_open", { url, bounds }),
    place: (bounds) => call("preview_view_place", { bounds }),
    veil: (color) => call("preview_view_veil", { color }),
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
  interfaceZoom: () => call("interface_zoom"),
  async onZoom(listener) {
    return listen<number>(ZOOM, ({ payload }) => {
      listener(payload);
    });
  },
  zoom: (step) => call("zoom_step", { step }),
  async onToolMenu(listener) {
    return listen<string>(TOOL_MENU, ({ payload }) => {
      listener(payload);
    });
  },
};
