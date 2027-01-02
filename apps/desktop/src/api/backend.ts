import type { ObservationTool } from "../bindings/ObservationTool";
import type { LinkEvent } from "../bindings/LinkEvent";
import type { MergeMethods } from "../bindings/MergeMethods";
import type { PullRequestDraft } from "../bindings/PullRequestDraft";
import type { PullRequest } from "../bindings/PullRequest";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { ActionRecord } from "../bindings/ActionRecord";
import type { ContextVersion } from "../bindings/ContextVersion";
import type { DeviceId } from "../bindings/DeviceId";
import type { DeviceIdentity } from "../bindings/DeviceIdentity";
import type { RemoteAccessState } from "../bindings/RemoteAccessState";
import type { RemoteConnectionChange } from "../bindings/RemoteConnectionChange";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RemotePairTarget } from "../bindings/RemotePairTarget";
import type { TailscaleDiscovery } from "../bindings/TailscaleDiscovery";
import type { ApiError } from "../bindings/ApiError";
import type { AgentTools } from "../bindings/AgentTools";
import type { SetupStatus } from "../bindings/SetupStatus";
import type { Diagnostics } from "../bindings/Diagnostics";
import type { EnvironmentInspection } from "../bindings/EnvironmentInspection";
import type { StreamPreviews } from "../bindings/StreamPreviews";
import type { ServerId } from "../bindings/ServerId";
import type { SimulatorDevice } from "../bindings/SimulatorDevice";
import type { SimulatorFeed } from "../bindings/SimulatorFeed";
import type { Metrics } from "../bindings/Metrics";
import type { MetricsQuery } from "../bindings/MetricsQuery";
import type { LinearHandoff } from "../bindings/LinearHandoff";
import type { ModelOption } from "../bindings/ModelOption";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { RepositoryInspection } from "../bindings/RepositoryInspection";
import type { SourceResolution } from "../bindings/SourceResolution";
import type { CodeScope } from "../bindings/CodeScope";
import type { StreamCode } from "../bindings/StreamCode";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { StreamId } from "../bindings/StreamId";
import type { WorktreesView } from "../bindings/WorktreesView";
import type { SessionDetail } from "../bindings/SessionDetail";
import type { SessionEvent } from "../bindings/SessionEvent";
import type { SessionId } from "../bindings/SessionId";
import type { HearingEvent } from "../bindings/HearingEvent";
import type { VoiceEvent } from "../bindings/VoiceEvent";
import type { VoiceStatus } from "../bindings/VoiceStatus";
import type { NotificationStatus } from "../bindings/NotificationStatus";
import type { Settings } from "../bindings/Settings";
import type { DingusPrompt } from "../bindings/DingusPrompt";
import type { OracleChatPage } from "../bindings/OracleChatPage";
import type { DingusSkinDraft } from "../bindings/DingusSkinDraft";
import type { DingusSkinId } from "../bindings/DingusSkinId";
import type { DingusSkins } from "../bindings/DingusSkins";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { TerminalEvent } from "../bindings/TerminalEvent";
import type { TerminalId } from "../bindings/TerminalId";
import type { RunningTerminal } from "../bindings/RunningTerminal";

import type { PromptCommand } from "../bindings/PromptCommand";
import type { PromptFile } from "../bindings/PromptFile";
import type { TriggerDelivery } from "../bindings/TriggerDelivery";
import type { TriggerId } from "../bindings/TriggerId";
import type { TriggerSummary } from "../bindings/TriggerSummary";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { WorkflowProblem } from "../bindings/WorkflowProblem";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowView } from "../bindings/WorkflowView";

/**
 * Files dragged from Finder over the window. Positions are CSS pixels in the
 * viewport, like `clientX` and `clientY`.
 */
type FileDragEvent =
  | { type: "over"; x: number; y: number }
  | { type: "drop"; paths: string[]; x: number; y: number }
  | { type: "leave" };

/** Where the preview view goes, in CSS pixels from the window's top-left corner. */
export interface PreviewBounds {
  /** The window the view goes in: `main`, or an undocked panel's window. */
  window: string;
  x: number;
  y: number;
  width: number;
  height: number;
  /** The height of the window's page (`innerHeight`), which sits below any native title bar. */
  viewportHeight: number;
}

/**
 * The Design tab's page as a native web view laid over the
 * interface. Unlike an iframe, it shows sites that forbid framing. There is
 * one; calls apply to whichever page it shows. `null` bounds hide it.
 */
/** An entry in the native View menu for the open stream. */
export type ToolMenuEntry =
  | { type: "item"; id: string; label: string }
  | { type: "heading"; label: string }
  | { type: "separator" };

/** A change to the app's zoom level (`zoom.rs` `Step`). */
export type ZoomStep = "in" | "out" | "reset";

/**
 * Which of the app's windows is under the pointer (`main`, or an undocked
 * panel's), and where in it from its content's top left. With no window,
 * `x` and `y` are the pointer's place on the screen. In CSS pixels.
 */
export interface PointerSpot {
  window: string | null;
  x: number;
  y: number;
}

/**
 * Where an undocked panel window is: its content's top left (below the title
 * bar) in points, measured down from the main display's top left, the way
 * it's opened. `width` and `height` are its content's size in points, or the
 * default size while the window is too small to use.
 */
export interface PanelWindowPlace {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** A theme colour for the native preview view. */
export interface PreviewColor {
  red: number;
  green: number;
  blue: number;
}

export interface PreviewView {
  /** Opens `url`, creating the view if needed. Opening the current page reloads it. */
  open(url: string, bounds: PreviewBounds | null): Promise<void>;
  place(bounds: PreviewBounds | null): Promise<void>;
  /**
   * Fades a layer of `color` in over the page, or with `null` fades it out,
   * so the page fades rather than blinking out when it hides.
   */
  veil(color: PreviewColor | null): Promise<void>;
  go(go: "back" | "forward" | "reload"): Promise<void>;
  /** The local port serving the canvas, which the view can show a page on. */
  canvasPort(): Promise<number>;
  /** Hears which pointer the canvas shows, as a CSS cursor name. */
  onCursor(listener: (cursor: string) => void): Promise<() => void>;
  /** The page's address, in-page routes included; `null` when no view is open. */
  url(): Promise<string | null>;
  /** Ends the page. */
  close(): Promise<void>;
}

/**
 * Everything the interface can ask of the Rust core. The interface has no
 * filesystem, process, or network access of its own; it goes through this.
 */
/** Whether this build and environment can send launch counts, plus the exact payload. */
export type LaunchTelemetryState =
  | { type: "supported" }
  | { type: "local_build" }
  | { type: "isolated_data_dir" }
  | { type: "disabled_by_env"; envVar: string };

interface LaunchTelemetryStatus {
  state: LaunchTelemetryState;
  samplePayload: Record<string, unknown>;
}

export interface Backend {
  readonly kind: "tauri" | "mock";
  /** The only way to change state. Logged in Rust with actor `human`. */
  dispatch(action: Action, deviceId?: DeviceId): Promise<ActionOutcome>;
  settings(deviceId?: DeviceId): Promise<Settings>;
  deviceIdentity(): Promise<DeviceIdentity>;
  remoteAccessState(): Promise<RemoteAccessState>;
  remoteConnections(): Promise<RemoteHostConnectionStatus[]>;
  tailscaleDiscovery(): Promise<TailscaleDiscovery>;
  pairRemoteHost(target: RemotePairTarget, code: string): Promise<RemoteHostConnectionStatus>;
  connectRemoteHost(deviceId: DeviceId): Promise<RemoteHostConnectionStatus>;
  disconnectRemoteHost(deviceId: DeviceId): Promise<RemoteHostConnectionStatus>;
  launchTelemetryStatus(): Promise<LaunchTelemetryStatus>;
  updateStatus(): Promise<import("../bindings/UpdateStatus").UpdateStatus>;
  listRepositories(deviceId?: DeviceId): Promise<RepositoryView[]>;
  /** The merge methods the stream's repository allows, and the one Merge uses. */
  listMergeMethods(streamId: StreamId, deviceId?: DeviceId): Promise<MergeMethods>;
  /** An agent's title and description for the stream's pull request. Writes nothing. */
  draftPullRequest(streamId: StreamId, deviceId?: DeviceId): Promise<PullRequestDraft>;
  /** People who can be asked to review the stream's pull request. */
  listReviewers(streamId: StreamId, deviceId?: DeviceId): Promise<string[]>;
  listPullRequests(deviceId?: DeviceId): Promise<PullRequest[]>;
  listStreams(deviceId?: DeviceId): Promise<StreamSummary[]>;
  oracleStream(): Promise<StreamDetail | null>;
  /** Paginated browsing and full-text search over Dingus's past conversations. Always this Mac's. */
  oracleChats(query: string | null, limit: number, offset: number): Promise<OracleChatPage>;
  /** What a new Dingus conversation would be told, part by part. Always this Mac's. */
  dingusPrompt(): Promise<DingusPrompt>;
  /** The saved Dingus skins and the one in use. Always this Mac's. */
  dingusSkins(): Promise<DingusSkins>;
  /**
   * Has the default agent write a skin from `description`, or revise `previous` as
   * `feedback` asks. Takes minutes; saves nothing.
   */
  generateDingusSkin(
    description: string,
    previous: string | null,
    feedback: string | null,
  ): Promise<DingusSkinDraft>;
  /** Writes a skin to a file the person picks. False when they cancel. */
  saveDingusSkinFile(skinId: DingusSkinId): Promise<boolean>;
  /** A skin file's contents, from a file the person picks, or null when they cancel. */
  pickDingusSkinFile(): Promise<string | null>;
  streamCode(streamId: StreamId, scope: CodeScope, deviceId?: DeviceId): Promise<StreamCode | null>;
  streamDetail(streamId: StreamId, deviceId?: DeviceId): Promise<StreamDetail>;
  /** The stream's context doc versions, newest first. */
  contextHistory(streamId: StreamId, deviceId?: DeviceId): Promise<ContextVersion[]>;
  /** Triggers, with their sources and the variables they offer. */
  listTriggers(): Promise<TriggerSummary[]>;
  /** A trigger's newest `limit` deliveries and what each did. */
  triggerDeliveries(triggerId: TriggerId, limit: number): Promise<TriggerDelivery[]>;
  /** Every shared node once, with the workflows that use it. */
  sharedNodes(): Promise<import("../bindings/SharedNodeView").SharedNodeView[]>;
  /** Every workflow a person can attach to a stream. */
  attachedWorkflows(
    deviceId?: DeviceId,
  ): Promise<import("../bindings/AttachedWorkflowSummary").AttachedWorkflowSummary[]>;
  /** Every saved workflow the editor can open, and what's left to fix in each. */
  listWorkflows(deviceId?: DeviceId): Promise<WorkflowView[]>;
  streamWorkflowRuns(
    streamId: StreamId,
    deviceId?: DeviceId,
  ): Promise<import("../bindings/WorkflowRun").WorkflowRun[]>;
  workflow(workflowId: WorkflowId, deviceId?: DeviceId): Promise<WorkflowView>;
  validateWorkflow(definition: WorkflowDefinition): Promise<WorkflowProblem[]>;
  exportWorkflow(workflowId: WorkflowId): Promise<string>;
  saveWorkflowYaml(workflowId: WorkflowId): Promise<boolean>;
  pickWorkflowYaml(): Promise<string | null>;
  actionLog(limit: number): Promise<ActionRecord[]>;
  /** Counts over a period, where work waits now, and what the agents used. */
  metrics(query: MetricsQuery): Promise<Metrics>;
  inspectRepository(path: string, deviceId?: DeviceId): Promise<RepositoryInspection>;
  resolveSource(
    input: string,
    repositoryId: RepositoryId | null,
    deviceId?: DeviceId,
  ): Promise<SourceResolution>;
  inspectEnvironment(
    streamId: StreamId,
    deviceId?: DeviceId,
  ): Promise<EnvironmentInspection | null>;
  /** The stream's preview server, for the Design tab. */
  streamPreviews(streamId: StreamId, deviceId?: DeviceId): Promise<StreamPreviews>;
  /** The simulator a server runs in: its screen and bezel. On this Mac only. */
  simulatorDevice(streamId: StreamId, serverId: ServerId): Promise<SimulatorDevice>;
  /**
   * Streams a simulator's screen to `onFeed` while it changes, then a
   * `stopped` feed if the screen stops coming on its own. Returns a detach token.
   */
  attachSimulator(
    streamId: StreamId,
    serverId: ServerId,
    onFeed: (feed: SimulatorFeed) => void,
  ): Promise<number>;
  detachSimulator(token: number): Promise<void>;
  /**
   * Streams a terminal to `onEvent`: its scrollback first, then live output
   * (or the saved output and exit, if it has ended).
   */
  attachTerminal(
    terminalId: TerminalId,
    onEvent: (event: TerminalEvent) => void,
    deviceId?: DeviceId,
  ): Promise<number | null>;
  /** Detaches the viewer that got `token`; a newer viewer stays attached. */
  detachTerminal(terminalId: TerminalId, token: number, deviceId?: DeviceId): Promise<void>;
  writeTerminal(terminalId: TerminalId, data: string, deviceId?: DeviceId): Promise<void>;
  resizeTerminal(
    terminalId: TerminalId,
    rows: number,
    cols: number,
    deviceId?: DeviceId,
  ): Promise<void>;
  sessionImage(sessionId: SessionId, path: string, deviceId?: DeviceId): Promise<string>;
  /** A GitHub avatar, from a pull request snapshot's `avatars`, as a data URL. */
  pullRequestAvatar(url: string, deviceId?: DeviceId): Promise<string>;
  /** An https image in a pull request comment, fetched by the core, as a data URL. */
  commentImage(url: string, deviceId?: DeviceId): Promise<string>;
  /** An image attached to an unsent message, by its absolute path, as a data URL. */
  attachedImage(path: string, deviceId?: DeviceId): Promise<string>;
  /**
   * Reads a local file on this computer and uploads its bytes to a remote
   * stream, returning the stored path on that host. Local streams return `path`.
   */
  uploadStreamFile(streamId: StreamId, path: string, deviceId?: DeviceId): Promise<string>;
  /** Resolves a Markdown file link inside a session to a verified path in its worktree. */
  sessionFilePath(sessionId: SessionId, path: string, deviceId?: DeviceId): Promise<string>;
  /** One of the stream's context images (from `add_context_image`) as a data URL. */
  contextImage(streamId: StreamId, path: string, deviceId?: DeviceId): Promise<string>;
  sessionDetail(sessionId: SessionId, deviceId?: DeviceId): Promise<SessionDetail>;
  /**
   * Streams a session's live updates to `onEvent`: text being written now,
   * then deltas, finished items, and change notices. Returns a detach token.
   */
  attachSession(
    sessionId: SessionId,
    onEvent: (event: SessionEvent) => void,
    deviceId?: DeviceId,
  ): Promise<number>;
  detachSession(sessionId: SessionId, token: number, deviceId?: DeviceId): Promise<void>;
  /** Whether Dingus's voice is set up. Never the key itself. Local only. */
  voiceStatus(): Promise<VoiceStatus>;
  /** Starts hearing one turn live; its words come as events. Returns its token. Local only. */
  voiceListen(onEvent: (event: HearingEvent) => void): Promise<number>;
  /** More of what the person is saying: 24 kHz mono 16-bit PCM, base64. Nothing is kept. */
  voiceHear(token: number, pcm: string): Promise<void>;
  /** The turn is over: `commit` to hear its words, or drop it. */
  voiceEndListening(token: number, commit: boolean): Promise<void>;
  /** Plays what Dingus says in `sessionId` as audio events, in order. Returns a detach token. */
  attachVoice(sessionId: SessionId, onEvent: (event: VoiceEvent) => void): Promise<number>;
  detachVoice(sessionId: SessionId, token: number): Promise<void>;
  /** Stops what Dingus is saying (the person talked over him). */
  cancelVoice(sessionId: SessionId): Promise<void>;
  /** Plays the sample line in `voice`. Resolves once it has all been sent. */
  voiceSample(voice: string, onEvent: (event: VoiceEvent) => void): Promise<void>;
  /** Opens System Settings at Privacy → Microphone. */
  openMicrophoneSettings(): Promise<void>;
  /** Whether macOS lets MergeTray notify, and the last failure. This Mac only. */
  notificationStatus(): Promise<NotificationStatus>;
  /** Asks macOS for permission to notify, if it hasn't been asked. */
  requestNotificationPermission(): Promise<NotificationStatus>;
  /** Posts a test notification now. Rejects with macOS's reason when it can't. */
  sendTestNotification(): Promise<void>;
  /** Opens MergeTray's page in System Settings → Notifications. */
  openNotificationSettings(): Promise<void>;
  /** Says which stream is on screen so its pull requests are polled most often. */
  focusStream(streamId: StreamId | null, deviceId?: DeviceId): Promise<void>;
  /** Models an agent offers. Starts Codex if needed. */
  observationTools(deviceId?: DeviceId): Promise<ObservationTool[]>;
  listModels(provider: SessionProvider, deviceId?: DeviceId): Promise<ModelOption[]>;
  promptCommands(
    streamId: StreamId,
    provider: SessionProvider,
    deviceId?: DeviceId,
  ): Promise<PromptCommand[]>;
  searchPromptFiles(
    streamId: StreamId,
    provider: SessionProvider,
    query: string,
    deviceId?: DeviceId,
  ): Promise<PromptFile[]>;
  diagnostics(): Promise<Diagnostics>;
  /** Looks for Codex and Claude Code again, so one installed since startup is found. */
  agentTools(): Promise<AgentTools>;
  /** Live onboarding status of coding agents, Git, and GitHub CLI. */
  setupStatus(): Promise<SetupStatus>;
  /** Setup terminals whose shell is still running. */
  runningSetupTerminals(): Promise<TerminalId[]>;
  /** Every worktree MergeTray can see, sorted by what to do about it. Runs git. */
  worktrees(): Promise<WorktreesView>;
  runningTerminals(): Promise<RunningTerminal[]>;
  pickFolder(): Promise<string | null>;
  pickFiles(): Promise<string[] | null>;
  /** Image files to add to a stream's context, in picked order; empty when cancelled. */
  pickImages(): Promise<string[]>;
  openUrl(url: string): Promise<void>;
  revealPath(path: string): Promise<void>;
  /**
   * Subscribes to files dragged over and dropped on the window. The app gets
   * the dropped files' paths, not their contents. Returns an unsubscribe function.
   */
  onFileDrag(listener: (event: FileDragEvent) => void): Promise<() => void>;
  /**
   * Paths of files copied in Finder, read while the person pastes. The web
   * view only sees their names and icons. Empty when the clipboard has none.
   */
  clipboardFilePaths(): Promise<string[]>;
  /** The native preview view, or `null` where there is none (the browser mock uses an iframe). */
  readonly previewView: PreviewView | null;
  /** Where a panel dragged out of its window was let go. */
  windowUnderPointer(): Promise<PointerSpot>;
  /** Closes an undocked panel window, by its label (`panel-<id>`). */
  closePanelWindow(label: string): Promise<void>;
  /**
   * Moves an undocked panel window with the pointer, by its label, from its
   * drawn title bar. Its page can't use `data-tauri-drag-region`: WebKit sends
   * its IPC as the main window's, so that would move the main window.
   */
  startPanelWindowDrag(label: string): Promise<void>;
  /** Zooms or unzooms an undocked panel window, by its label. */
  togglePanelWindowZoom(label: string): Promise<void>;
  /**
   * Where an undocked panel window is, by its label, or `null` where only the
   * page knows (the browser mock). `window.screenX` and `screenY` can't be
   * used: on macOS, WebKit measures them up from the bottom of the screen.
   */
  panelWindowPlace(label: string): Promise<PanelWindowPlace | null>;
  /**
   * Subscribes to undocked panel windows moving or changing size, with each
   * one's label and new place. Never fires in the browser mock.
   */
  onPanelWindowMoved(
    listener: (label: string, place: PanelWindowPlace) => void,
  ): Promise<() => void>;
  /** Subscribes to state changes made anywhere. Returns an unsubscribe function. */
  onStateChanged(listener: () => void): Promise<() => void>;
  /** Fires with a stream's ID when a git probe observes changed local git facts. */
  onStreamGitChanged(listener: (streamId: StreamId) => void): Promise<() => void>;
  /** Fires with a stream's ID when the Design tab writes to its files. */
  onStreamFilesChanged(listener: (streamId: StreamId) => void): Promise<() => void>;
  /** Fires when a saved remote host's live connection state changes. */
  onRemoteConnectionChanged(
    listener: (change: RemoteConnectionChange) => void,
  ): Promise<() => void>;
  /**
   * Receives views to open (from `mergetray://` links, `mergetray open`, a
   * clicked notification, or the app menu) and how a delivery or a bad link
   * went. Includes any that arrived before subscribing, such as the link
   * that launched the app.
   */
  onLink(listener: (event: LinkEvent) => void): Promise<() => void>;
  /** Receives a draft from Linear's local Custom script. */
  onLinearHandoff(listener: (handoff: LinearHandoff) => void): Promise<() => void>;
  /** Replaces the app's View menu entries (empty when no stream is open). */
  setToolsMenu(entries: ToolMenuEntry[]): Promise<void>;
  /**
   * The app's zoom level (1 is actual size), from View → Zoom In and Zoom
   * Out. Always 1 in the browser mock, where the browser does its own zoom.
   */
  interfaceZoom(): Promise<number>;
  /** Subscribes to the app's zoom level changing. Never fires in the browser mock. */
  onZoom(listener: (level: number) => void): Promise<() => void>;
  /** Zooms every window in, out, or back to actual size, as the View menu does. */
  zoom(step: ZoomStep): Promise<void>;
  /** Subscribes to clicks on the app's View menu items. */
  onToolMenu(listener: (id: string) => void): Promise<() => void>;
}

const API_ERROR_KINDS = new Set(["invalid", "not_found", "conflict", "tool", "source", "internal"]);

function isApiError(value: unknown): value is ApiError {
  if (typeof value !== "object" || value === null) return false;
  if (!("kind" in value) || !("message" in value)) return false;
  return (
    typeof value.kind === "string" &&
    API_ERROR_KINDS.has(value.kind) &&
    typeof value.message === "string"
  );
}

/** Normalizes anything thrown by the backend into an {@link ApiError}. */
export function toApiError(error: unknown): ApiError {
  if (isApiError(error)) return error;
  const message =
    error instanceof Error ? error.message : typeof error === "string" ? error : "Unknown error";
  return {
    kind: "internal",
    message,
    detail: null,
    existingStreamId: null,
    existingRepositoryId: null,
  };
}

/** Thrown by backend calls so callers keep the structured error. */
/** Raises an `ApiError` the way the core would, for the browser mocks. */
export type FailWith = (error: Partial<ApiError> & Pick<ApiError, "kind" | "message">) => never;

export class BackendError extends Error {
  readonly api: ApiError;

  constructor(api: ApiError) {
    super(api.message);
    this.name = "BackendError";
    this.api = api;
  }
}

export function apiErrorOf(error: unknown): ApiError {
  return error instanceof BackendError ? error.api : toApiError(error);
}
