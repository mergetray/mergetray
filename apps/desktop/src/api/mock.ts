import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import type { DingusPrompt } from "../bindings/DingusPrompt";
import type { DingusSkin } from "../bindings/DingusSkin";
import { assistantNameOf, MAX_ASSISTANT_NAME_CHARS } from "../lib/dingus/assistantName";
import { sourceProblems } from "../lib/dingus/source";
import { mockLeftOut, mockSkinSource } from "./mockDingusSkin";
import type { PromptPart } from "../bindings/PromptPart";
import defaultPersonaText from "../../../../crates/core/src/sessions/oracle/persona.md?raw";
import limitsText from "../../../../crates/core/src/sessions/oracle/limits.md?raw";
import styleRulesText from "../../../../crates/core/src/sessions/oracle/style.md?raw";
import operatingText from "../../../../crates/core/src/sessions/oracle/operating.md?raw";
import voiceText from "../../../../crates/core/src/sessions/oracle/voice.md?raw";
import type { AttachedWorkflowView } from "../bindings/AttachedWorkflowView";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { ApprovalLevel } from "../bindings/ApprovalLevel";
import type { StreamWorkflowInstance } from "../bindings/StreamWorkflowInstance";
import type { StreamWorkflowView } from "../bindings/StreamWorkflowView";
import type { RepositoryServer } from "../bindings/RepositoryServer";
import type { ServerId } from "../bindings/ServerId";
import type { ServerSpec } from "../bindings/ServerSpec";
import type { ServerState } from "../bindings/ServerState";
import type { StreamPreviews } from "../bindings/StreamPreviews";
import {
  attachMockSimulator,
  detachMockSimulator,
  isMockSimulatorServer,
  mockSimulatorDevice,
  mockSimulatorInput,
  mockSimulatorUdid,
} from "./mockSimulator";
import { mockPreviewBridge } from "./mockPreviewBridge";
import type { CodeComment } from "../bindings/CodeComment";
import type { CodeReview } from "../bindings/CodeReview";
import type { SessionId } from "../bindings/SessionId";
import {
  mockCode,
  changeMockCode,
  mockComments,
  mockReviews,
  seedMockReview,
  findMockComment,
  addMockReview,
  parseUnifiedDiff,
  setMockCodeChanges,
} from "./mockCode";
import type { UpdateStatus } from "../bindings/UpdateStatus";
import { promptText } from "../lib/pendingMessages";
import { repositoryLabel, repositoryName } from "../lib/repository";
import type { AgentTools } from "../bindings/AgentTools";
import type { SetupStatus } from "../bindings/SetupStatus";
import type { SetupTarget } from "../bindings/SetupTarget";
import type { ToolAuthStatus } from "../bindings/ToolAuthStatus";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { SessionAction } from "../bindings/SessionAction";
import type { PullRequestPreparation } from "../bindings/PullRequestPreparation";
import type { QueuedMessage } from "../bindings/QueuedMessage";
import type { ReadSource } from "../bindings/ReadSource";
import type { SessionDetail } from "../bindings/SessionDetail";
/**
 * In-memory stand-in for the Rust core, used only when the interface runs in a
 * plain browser. It mirrors the core's rules loosely; the Rust tests are the
 * source of truth for behavior. Add `?empty` to the URL to start with no data.
 */
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { ActionRecord } from "../bindings/ActionRecord";
import type { DeviceId } from "../bindings/DeviceId";
import type { DeviceIdentity } from "../bindings/DeviceIdentity";
import type { HearingEvent } from "../bindings/HearingEvent";
import type { VoiceStatus } from "../bindings/VoiceStatus";
import type { NotificationStatus } from "../bindings/NotificationStatus";
import type { RemoteAccessState } from "../bindings/RemoteAccessState";
import type { RemoteConnectionChange } from "../bindings/RemoteConnectionChange";
import type { RemoteConnectionState } from "../bindings/RemoteConnectionState";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RemotePairTarget } from "../bindings/RemotePairTarget";
import type { TailscaleDiscovery } from "../bindings/TailscaleDiscovery";
import type { Event } from "../bindings/Event";
import type { EventPayload } from "../bindings/EventPayload";
import type { EventWatch } from "../bindings/EventWatch";
import type { GithubWatch } from "../bindings/GithubWatch";
import type { TriggerDefinition } from "../bindings/TriggerDefinition";
import type { TriggerDelivery } from "../bindings/TriggerDelivery";
import type { TriggerSourceInput } from "../bindings/TriggerSourceInput";
import type { IssueRef } from "../bindings/IssueRef";
import type { IssueSnapshot } from "../bindings/IssueSnapshot";
import type { LinkedSource } from "../bindings/LinkedSource";
import type { RepoRef } from "../bindings/RepoRef";
import type { SourceInput } from "../bindings/SourceInput";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamId } from "../bindings/StreamId";
import type { Snooze } from "../bindings/Snooze";
import type { SnoozeStatus } from "../bindings/SnoozeStatus";
import type { Stream } from "../bindings/Stream";
import type { StreamRun } from "../bindings/StreamRun";
import type { StreamLink } from "../bindings/StreamLink";
import type { CommentState } from "../bindings/CommentState";
import type { Involvement } from "../bindings/Involvement";
import type { StreamStatus } from "../bindings/StreamStatus";
import type { WakeCondition } from "../bindings/WakeCondition";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { Environment } from "../bindings/Environment";
import type { WorktreeEntry } from "../bindings/WorktreeEntry";
import type { TerminalEvent } from "../bindings/TerminalEvent";
import type { TerminalSession } from "../bindings/TerminalSession";
import type { Approval } from "../bindings/Approval";
import type { DescendantStream } from "../bindings/DescendantStream";
import type { MergeMethod } from "../bindings/MergeMethod";
import type { PullRequest } from "../bindings/PullRequest";
import type { PullRequestSnapshot } from "../bindings/PullRequestSnapshot";
import type { PullRequestTimelineItem } from "../bindings/PullRequestTimelineItem";
import type { Readiness } from "../bindings/Readiness";
import type { RuleId } from "../bindings/RuleId";
import type { WaitingOn } from "../bindings/WaitingOn";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import type { CallToAction } from "../bindings/CallToAction";
import type { NextStep } from "../bindings/NextStep";
import type { AgentTaskKind } from "../bindings/AgentTaskKind";
import type { TaskDefinition } from "../bindings/TaskDefinition";
import type { TaskParameter } from "../bindings/TaskParameter";
import type { AgentTask } from "../bindings/AgentTask";
import type { Session } from "../bindings/Session";
import type { SessionEvent } from "../bindings/SessionEvent";
import type { SessionItem } from "../bindings/SessionItem";
import type { SessionItemRecord } from "../bindings/SessionItemRecord";
import type { FileChangeSummary } from "../bindings/FileChangeSummary";
import type { Settings } from "../bindings/Settings";
import type { SessionSummary } from "../bindings/SessionSummary";
import type { SessionTurn } from "../bindings/SessionTurn";
import { DAY, HOUR } from "../lib/format";
import { writeStored } from "../lib/storage";
import { rememberTab } from "../lib/streamTabs";
import { writeDockCollapsed } from "../lib/workflow/dock";
import { DEMO_SCENE, WEBSITE_DEMO } from "../lib/websiteDemo";
import { sourceFacts } from "../lib/sources";
import { BackendError, type Backend, type FailWith, type ToolMenuEntry } from "./backend";
import { applyCommentChange, newCommentState, previewInInbox } from "./optimistic";
import {
  awaitingAPerson,
  canMerge,
  canMergeWhenReady,
  mergeBlocker,
  needsReviewRequest,
} from "./mockPulls";
import {
  createAttachedWorkflowsMock,
  leadWithNextStep,
  SEMI_AUTOMATIC_WORKFLOW,
  setMockStepMillis,
  setMockSwitchAtOnce,
} from "./mockAttachedWorkflows";
import { latestDoing, TASK_NAMES, workingLabel } from "./mockWorking";
import homepageDiff from "./fixtures/homepage.diff?raw";
import { mockContext } from "./mockContext";
import { mockContextComments } from "./mockContextComments";
import { applyAgentPreference, withAgentPreferences } from "../lib/agentPreference";

import { mockTriggers, TASK_PARAMETERS } from "./mockTriggers";
import { validate, mockWorkflows } from "./mockWorkflows";
import { mockMetrics } from "./mockMetrics";
import coderabbitDescription from "../lib/fixtures/coderabbit-description.md?raw";
import coderabbitReview from "../lib/fixtures/coderabbit-review.md?raw";
import { setTask } from "../lib/markdownTasks";
import { previewSetupProposal } from "../lib/previewSetupProposal";
import { postLabel, waitingToPost } from "../lib/reviewReplies";

/** GitHub avatar addresses for the mock's people and apps; others show initials. */
const MOCK_AVATARS = Object.fromEntries(
  ["ana", "coderabbitai", "demo", "hubot", "mona", "octocat", "vercel", "Copilot"].map((login) => [
    login,
    `https://avatars.githubusercontent.com/${login}?s=64`,
  ]),
);

const repositories: RepositoryView[] = [];
const streams: Stream[] = [];
const links: StreamLink[] = [];

/** The website's picture leaves the workflow's buttons out of the stream header. */
function demoView(view: AttachedWorkflowView, readiness: Readiness): AttachedWorkflowView {
  if (!WEBSITE_DEMO) return { ...view, actions: leadWithNextStep(view.actions, readiness) };
  // The review scene ends on the workflow's next step (Create PR), shown once
  // the run gets there; it never shows Stop or Take over.
  if (DEMO_SCENE === "review" && view.now === "Open the pull request")
    return {
      ...view,
      actions: view.actions.filter((action) => action.source.kind !== "interrupt"),
    };
  return { ...view, actions: [] };
}
const commentStates: CommentState[] = [];
const actions: ActionRecord[] = [];
const events: Event[] = [];
const listeners = new Set<() => void>();
let updateStatus: UpdateStatus = {
  configured: true,
  runningTerminals: 0,
  runningStreams: 0,
  currentVersion: "0.2.98",
  phase: "idle",
  update: null,
  downloadedBytes: 0,
  totalBytes: null,
  error: null,
};
/** The person's own persona for Dingus, or null on the bundled default. */
let dingusPersona: string | null = null;
/** Dingus's saved skins, newest first, and the one in use (null for the wizard). */
let dingusSkins: DingusSkin[] = [];
let activeDingusSkin: string | null = null;

/** The line the core adds when a skin names the assistant. */
function activeSkinNamePart(): PromptPart[] {
  const skin = dingusSkins.find((candidate) => candidate.id === activeDingusSkin);
  return skin === undefined
    ? []
    : [
        {
          title: "Name",
          source: "live",
          text: `The person has named you ${assistantNameOf(skin)}; answer to it.`,
        },
      ];
}

/** Roughly the core's checks (`crates/core/src/dingus_skins.rs`); its tests are the real check. */
function checkedMockSkin(name: string, source: string, picture: string): string {
  const trimmed = name.trim();
  if (trimmed === "") fail({ kind: "invalid", message: "Give the skin a name." });
  if (/\p{Cc}/u.test(trimmed))
    fail({ kind: "invalid", message: "A skin's name has to fit on one line." });
  if (Array.from(trimmed).length > MAX_ASSISTANT_NAME_CHARS)
    fail({
      kind: "invalid",
      message: `A skin's name can be at most ${String(MAX_ASSISTANT_NAME_CHARS)} characters.`,
    });
  const problems = sourceProblems(source);
  if (problems.length > 0) fail({ kind: "invalid", message: problems.join(" ") });
  if (!picture.startsWith("data:image/png;base64,"))
    fail({ kind: "invalid", message: "A skin needs a picture, as a PNG data URL." });
  return trimmed;
}

function mockSkin(id: string): DingusSkin {
  const skin = dingusSkins.find((candidate) => candidate.id === id);
  if (skin === undefined) fail({ kind: "not_found", message: `Dingus skin ${id} does not exist` });
  return skin;
}

function addMockSkin(name: string, description: string, source: string, picture: string) {
  const now = Date.now();
  const skin: DingusSkin = {
    id: crypto.randomUUID(),
    name: checkedMockSkin(name, source, picture),
    description: description.trim(),
    source,
    picture,
    leftOut: mockLeftOut(source),
    createdAt: now,
    updatedAt: now,
  };
  dingusSkins = [skin, ...dingusSkins];
  return skin;
}

/** Roughly what the core composes; the core's tests are the real check. */
function mockDingusPrompt(): DingusPrompt {
  const defaultText = defaultPersonaText.trim();
  const memory = streams.find((s) => s.origin === "oracle")?.intent ?? "";
  const match = /^## How they talk\n([\s\S]*?)(?=^#{1,2} |(?![\s\S]))/m.exec(memory);
  const learned = match?.[1]?.trim() ?? "";
  const style = learned === "" ? null : learned;
  const rest = (match ? memory.replace(match[0], "") : memory).trim();
  const parts: PromptPart[] = [
    {
      title: "Persona",
      source: dingusPersona === null ? "default" : "customized",
      text: dingusPersona ?? defaultText,
    },
    ...activeSkinNamePart(),
    { title: "Hard limits", source: "fixed", text: limitsText.trim() },
    {
      title: "How they talk",
      source: style === null ? "fixed" : "learned",
      text: `${styleRulesText.trim()}\n\n## How they talk\n${style ?? "Nothing learned yet. Start plain, short, and unhurried."}`,
    },
    { title: "How you work", source: "fixed", text: operatingText.trim() },
    { title: "Voice", source: "fixed", text: voiceText.trim() },
  ];
  if (rest !== "")
    parts.push({
      title: "Memory",
      source: "learned",
      text: `Your memory at session start:\n${rest}`,
    });
  parts.push({
    title: "Workspace",
    source: "live",
    text: `Open streams at session start (call list_streams for live details):\n${streams
      .filter((s) => s.origin !== "oracle")
      .slice(0, 25)
      .map((s) => `- [${s.title.replace(/[\\[\]]/g, "\\$&")}](mergetray://stream/${s.id})`)
      .join(
        "\n",
      )}\n\nWorkspace: ~/.mergetray/dev/oracle (persistent Oracle scratch folder, no git repository).`,
  });
  return {
    persona: {
      text: dingusPersona ?? defaultText,
      defaultText,
      customized: dingusPersona !== null,
      defaultChanged: false,
    },
    style,
    parts,
  };
}

let deviceIdentity: DeviceIdentity = {
  id: "00000000-0000-7000-8000-000000000001",
  name: "This Mac",
};
/** Notifications in the browser preview: allowed, with nothing failed. */
function mockNotificationStatus(): NotificationStatus {
  return {
    permission: "allowed",
    banners: true,
    sounds: true,
    lastError: null,
    logPath: "~/Library/Logs/MergeTray/MergeTray-dev.log",
  };
}

/** Whether an OpenAI key is "saved" for Dingus's voice in the browser preview. */
let mockVoiceKey = false;
/** Hearings open in the browser preview, by token. */
const mockHearings = new Map<number, (event: HearingEvent) => void>();
const MOCK_NO_VOICE_KEY = "Add an OpenAI API key to talk to Dingus.";
const MOCK_VOICES = [
  "ballad",
  "alloy",
  "ash",
  "coral",
  "echo",
  "cedar",
  "marin",
  "sage",
  "shimmer",
  "verse",
];
function mockVoiceStatus(): VoiceStatus {
  const picked = settings.oracle?.voice?.voice ?? null;
  return {
    key: mockVoiceKey ? "saved" : "missing",
    available: true,
    voice: picked !== null && MOCK_VOICES.includes(picked) ? picked : "ballad",
    voices: [...MOCK_VOICES],
  };
}
let remoteAccessState: RemoteAccessState = {
  config: { enabled: false, port: 47323, updatedAt: 0 },
  hostStatus: { state: "disabled" },
  activePairingCode: null,
  pairedDevices: [
    {
      deviceId: "00000000-0000-7000-8000-000000000099",
      name: "MacBook Air",
      pairedAt: Date.now() - 3 * 24 * 60 * 60 * 1000,
      lastSeenAt: Date.now() - 25 * 60 * 1000,
    },
  ],
  remoteHosts: [],
};
const mockTailscaleDiscovery: Extract<TailscaleDiscovery, { state: "running" }> = {
  state: "running",
  tailnetName: "example.ts.net",
  selfName: "this-mac",
  selfIp: "100.64.0.1",
  health: [],
  peers: [
    {
      nodeId: "node-studio",
      name: "mac-studio",
      hostName: "Mac-Studio",
      dnsName: "mac-studio.example.ts.net",
      os: "macOS",
      ip: "100.64.0.2",
      online: true,
      active: true,
      lastSeen: null,
    },
    {
      nodeId: "node-mini",
      name: "mac-mini",
      hostName: "Mac-Mini",
      dnsName: "mac-mini.example.ts.net",
      os: "macOS",
      ip: "100.64.0.3",
      online: false,
      active: false,
      lastSeen: "2026-12-20T18:30:00Z",
    },
  ],
};
const mockConnectionStates = new Map<DeviceId, RemoteConnectionState>();
const remoteConnectionListeners = new Set<(change: RemoteConnectionChange) => void>();

function notifyRemoteConnectionChanged(deviceId: DeviceId, state: RemoteConnectionState): void {
  const change: RemoteConnectionChange = { deviceId, state };
  for (const listener of remoteConnectionListeners) listener(change);
}

/** Mock remote hosts have no streams, pull requests, or repositories of their own. */
function isMockRemote(deviceId: DeviceId | undefined): boolean {
  return deviceId !== undefined && deviceId !== deviceIdentity.id;
}

function mockConnectionStatusOf(
  host: RemoteAccessState["remoteHosts"][number],
): RemoteHostConnectionStatus {
  const fallbackAddress =
    host.address ??
    (host.tailscaleNodeId !== null
      ? (() => {
          const peer = mockTailscaleDiscovery.peers.find(
            (candidate) => candidate.nodeId === host.tailscaleNodeId,
          );
          return peer?.ip ? `${peer.ip}:47323` : "100.64.0.2:47323";
        })()
      : "100.64.0.2:47323");
  const state = mockConnectionStates.get(host.deviceId) ?? {
    state: "connected" as const,
    address: fallbackAddress,
  };
  return {
    deviceId: host.deviceId,
    name: host.name,
    address: host.address,
    tailscaleNodeId: host.tailscaleNodeId,
    state,
    lastConnectedAt: host.lastConnectedAt,
    hasCachedStreams: false,
  };
}
let settings: Settings = {
  defaultAgent: null,
  theme: "system",
  colorVision: "standard",
  notificationsEnabled: true,
  notificationSound: true,
  notifyWhenFocused: false,
  activitySnoozeDays: 7,
  snoozeMorningHour: 8,
  automaticStepLimit: 2,
  allowCrossStreamReadsMcp: true,
  allowCrossStreamOrchestrationMcp: true,
  allowWorkflowRunsMcp: true,
  allowWorkflowConfigurationMcp: true,
  allowAutomaticFullAccess: true,
  alphaFeatures: [],
  launchTelemetry: "enabled",
  updateChannel: "stable",
  hiddenModels: [],
  modelSelections: [],
  approvalLevels: [],
  sessionReuse: [],
  workflowClassifier: null,
  oracle: null,
};
/** The core's shipped prompts, mirrored for the browser preview. */
const agentPrompts: { kind: AgentTaskKind; name: string; instructions: string }[] = [
  {
    kind: "review_pull_request",
    name: "Review PR",
    instructions:
      "Review #{{pr_number}} ({{pr_url}}). Pull the latest branch changes, read the PR description " +
      "and diff against its base, and run checks where practical. Report bugs, edge cases, security " +
      "issues, and missing tests (most severe first, with file/line and suggested fix), or say if " +
      "it looks good. Don't edit files, commit, push, or post to GitHub.",
  },
  {
    kind: "resolve_merge_conflicts",
    name: "Resolve conflicts",
    instructions:
      "Resolve merge conflicts on #{{pr_number}} ({{pr_url}}). Fetch the remote and merge the PR's " +
      "base branch into this branch without rebasing, preserving intended behavior from both sides. " +
      "Run checks, commit the merge, and push without force-pushing.",
  },
  {
    kind: "address_review",
    name: "Address review",
    instructions:
      "Address the open review comments on #{{pr_number}} ({{pr_url}}). Assess each comment against " +
      "the current code, fix what's valid, and explain why you skipped any others. Run the project's " +
      "checks and leave changes uncommitted for review. Don't commit, push, or post to GitHub.",
  },
  {
    kind: "fix_failing_checks",
    name: "Fix failing checks",
    instructions:
      "Fix the failing CI checks on #{{pr_number}} ({{pr_url}}). Diagnose each failure, reproduce it " +
      "locally, and fix the underlying cause rather than weakening the check. If a failure is " +
      "unrelated (flaky test or broken base), say so instead of working around it. Run checks and " +
      "leave changes uncommitted for review. Don't commit, push, or post to GitHub.",
  },
  {
    kind: "merge_base_branch",
    name: "Merge base branch",
    instructions:
      "Merge #{{pr_number}}'s base branch into this branch ({{pr_url}}). Stop if the worktree isn't " +
      "clean or isn't on the PR branch. Fetch the remote and merge the base branch without rebasing " +
      "— abort and report if there are conflicts. Run checks and push without force-pushing.",
  },
  {
    kind: "rebase_branch",
    name: "Rebase branch",
    instructions:
      "Rebase #{{pr_number}} onto its base branch ({{pr_url}}). Stop if the worktree isn't clean or " +
      "isn't on the PR branch. Fetch the remote and rebase onto the base branch — abort and report " +
      "if there are conflicts. Run checks and push with `--force-with-lease` (never `--force`).",
  },
];

interface MockTaskCatalog {
  definitions: TaskDefinition[];
  builtIns: [AgentTaskKind, string][];
  parameters: TaskParameter[];
  mappings: { rule: RuleId; definitionId: string | null }[];
}

const taskCatalog: MockTaskCatalog = {
  definitions: agentPrompts.map((prompt, index) => ({
    id: `00000000-0000-7000-8000-${String(index < 4 ? index + 1 : index + 2).padStart(12, "0")}`,
    name: prompt.name,
    revision: 1,
    plainText: false,
    template: prompt.instructions,
    parameters: ["pr_number", "pr_url"],
    executionPolicy: { kind: "ordinary" },
    resultSchema: null,
  })),
  builtIns: agentPrompts.map((prompt, index) => [
    prompt.kind,
    `00000000-0000-7000-8000-${String(index < 4 ? index + 1 : index + 2).padStart(12, "0")}`,
  ]),
  parameters: [...TASK_PARAMETERS],
  mappings: [
    { rule: "pr_conflicts", definitionId: "00000000-0000-7000-8000-000000000002" },
    { rule: "pr_changes_requested", definitionId: "00000000-0000-7000-8000-000000000003" },
    { rule: "pr_checks_failing", definitionId: "00000000-0000-7000-8000-000000000004" },
    { rule: "pr_review_requested_from_you", definitionId: "00000000-0000-7000-8000-000000000001" },
    { rule: "pr_changed_since_your_review", definitionId: "00000000-0000-7000-8000-000000000001" },
  ],
};

taskCatalog.definitions.push({
  id: "00000000-0000-7000-8000-000000000005",
  name: "Review local work",
  plainText: false,
  revision: 1,
  template:
    "Review local work for {{stream_title}}\n\nReview this stream's work before a pull request is opened. Use the repository's default branch as the base and inspect the full branch diff, staged and unstaged changes, and untracked files. Do not pull or require a remote branch. Look for bugs, unhandled edge cases, missing tests, security problems, and code that does not fit the surrounding code. Run the project's checks and tests locally where practical. Report findings most severe first, each with its file and line, the problem, and a suggested fix; say plainly if you found nothing that matters. Don't change, commit, or push code, and don't post anything to GitHub unless I ask.\n\nIntent: {{stream_intent}}",
  parameters: ["stream_title", "stream_intent"],
  executionPolicy: { kind: "ordinary" },
  resultSchema: null,
});

/** A task about one pull request, as the readiness actions start them. */
type PullTask = Extract<AgentTask, { number: number }>;

function taskDefinition(task: PullTask): TaskDefinition {
  const id =
    task.kind === "definition"
      ? task.definitionId
      : taskCatalog.builtIns.find(([kind]) => kind === task.kind)?.[1];
  const definition = taskCatalog.definitions.find((definition) => definition.id === id);
  if (!definition) fail({ kind: "invalid", message: "The task definition no longer exists." });
  return definition;
}

const environments = new Map<string, Environment>();
const pullRequestPreparations = new Map<string, PullRequestPreparation>();
/** Worktrees no stream knows, for the Worktrees page. */
let strayWorktrees: WorktreeEntry[] = [];
let seededStrays = false;

interface MockTerminal {
  session: TerminalSession;
  output: string;
  viewer: ((event: TerminalEvent) => void) | null;
  viewerToken?: number;
  /** The onboarding action a setup terminal completes when Return is pressed. */
  setupTarget?: SetupTarget;
}
const terminals: MockTerminal[] = [];
/** The terminal serving each server in each stream, by `previewKey`. */
const previews = new Map<string, string>();
const previewOwnership = new Set<string>();
const previewKey = (streamId: StreamId, serverId: ServerId) => `${streamId} ${serverId}`;
/** Stands in for a dev server's page; the browser preview runs no servers. */
function mockPreviewUrl(name: string) {
  return `data:text/html,${encodeURIComponent(
    `<!doctype html><script>(${mockPreviewBridge.toString()})()</script><title>${name}</title><body style='font:16px system-ui;display:grid;place-items:center;height:100vh;margin:0;background:#f4f1ea'><main><h1>${name}</h1><p>A stand-in for the stream's dev server.</p><button onclick="this.textContent='Clicked'">Click me</button></main>`,
  )}`;
}

function runningPreview(streamId: StreamId, serverId: ServerId): MockTerminal | undefined {
  const id = previews.get(previewKey(streamId, serverId));
  return terminals.find((t) => t.session.id === id && t.session.endedAt === null);
}

/** Each repository's latest preview setup session; the mock plays its agent. */
const previewSetups = new Map<string, { sessionId: string; working: boolean }>();

function repositoryOf(streamId: StreamId) {
  return repositories.find((view) => view.repository.id === findStream(streamId).repositoryId)
    ?.repository;
}

function serversOf(repositoryId: string | null | undefined): RepositoryServer[] {
  return repositories.find((view) => view.repository.id === repositoryId)?.servers ?? [];
}

function mockServerState(streamId: StreamId, server: RepositoryServer): ServerState {
  const key = previewKey(streamId, server.id);
  const running = runningPreview(streamId, server.id);
  if (running)
    return {
      state: "running",
      terminalId: running.session.id,
      target: isMockSimulatorServer(server.command)
        ? { kind: "simulator", udid: mockSimulatorUdid(key) }
        : { kind: "url", url: mockPreviewUrl(server.name) },
    };
  if (previewOwnership.has(key))
    return {
      state: "cleanup_required",
      teardownCommand: server.teardownCommand,
      terminalId: previews.get(key) ?? null,
      detail: "The preview process ended. Stop the preview to clean up its resources.",
    };
  return { state: "stopped", terminalId: previews.get(key) ?? null };
}

function mockPreviews(streamId: StreamId): StreamPreviews {
  const repository = repositoryOf(streamId);
  const servers = serversOf(repository?.id).map((server) => ({
    server: { ...server },
    archived: false,
    state: mockServerState(streamId, server),
  }));
  if (!repository) return { setup: { state: "not_configured" }, servers };
  const setup = previewSetups.get(repository.id);
  const working = setup?.working
    ? {
        sessionId: setup.sessionId,
        streamId:
          mockSessions.find((item) => item.session.id === setup.sessionId)?.session.streamId ??
          streamId,
      }
    : null;
  // Saved servers stay startable while an agent works them out again.
  if (servers.length > 0) return { setup: { state: "ready", rediscovering: working }, servers };
  if (working) return { setup: { state: "setting_up", ...working }, servers };
  if (repository.previewUnavailable)
    return { setup: { state: "unavailable", reason: repository.previewUnavailable }, servers };
  return { setup: { state: "not_configured" }, servers };
}

/** Saves `specs` as the repository's servers, keeping ids by id, then by name. */
function saveMockServers(view: RepositoryView, specs: ServerSpec[]) {
  const names = new Set<string>();
  for (const spec of specs) {
    const name = spec.name.trim();
    if (!name) fail({ kind: "invalid", message: "Every server needs a name." });
    if (names.has(name.toLowerCase()))
      fail({
        kind: "invalid",
        message: `Two servers are named "${name}". Give each its own name.`,
      });
    names.add(name.toLowerCase());
    if (!spec.command.trim())
      fail({ kind: "invalid", message: `The "${name}" server has no command.` });
    const url = spec.url.trim();
    if (url !== "" && !/^https?:\/\/./.test(url))
      fail({
        kind: "invalid",
        message: `The "${name}" server's URL must be an http:// or https:// address.`,
      });
  }
  const used = new Set<string>();
  view.servers = specs.map((spec) => {
    const name = spec.name.trim();
    const match =
      view.servers.find((server) => server.id === spec.id && !used.has(server.id)) ??
      view.servers.find((server) => server.name === name && !used.has(server.id));
    const id = match?.id ?? crypto.randomUUID();
    used.add(id);
    return {
      id,
      name,
      command: spec.command.trim(),
      teardownCommand: spec.teardownCommand.trim(),
      url: spec.url.trim() || (match?.url ?? ""),
    };
  });
  if (view.servers.length > 0) view.repository.previewUnavailable = "";
}

/** Where each agent is; a setup terminal "installs" one. */
const mockAgents: AgentTools = {
  codex: null,
  claude: "/Users/demo/.local/bin/claude",
  pi: null,
  agy: "/Users/demo/.local/bin/agy",
};
const mockAgentAuth: Record<keyof AgentTools, ToolAuthStatus | null> = {
  codex: null,
  claude: "signed_in",
  pi: null,
  agy: "signed_out",
};
let mockGit: string | null = "/Library/Developer/CommandLineTools/usr/bin/git";
let mockGhPath: string | null = "/opt/homebrew/bin/gh";
let mockGhAuth: ToolAuthStatus | null = "signed_out";

const encode = (text: string) => btoa(String.fromCharCode(...new TextEncoder().encode(text)));

function terminalOutput(terminal: MockTerminal, text: string) {
  terminal.output += text;
  terminal.viewer?.({ type: "output", data: encode(text) });
}

/** The website demo's terminal: a message, typed out a key at a time, then the prompt. */
function wakeUpNeo(terminal: MockTerminal, prompt: string) {
  const lines = ["Wake up, Neo...", "The Matrix has you...", "Follow the white rabbit."];
  let at = 600;
  const type = (text: string, pause: number) => {
    for (const char of text) {
      at += 70 + Math.random() * 90;
      const when = at;
      setTimeout(() => {
        terminalOutput(terminal, char);
      }, when);
    }
    at += pause;
  };
  for (const line of lines) {
    // Each line takes the screen to itself, as it does in the film.
    setTimeout(() => {
      terminalOutput(terminal, "\u001b[2J\u001b[H\u001b[32m");
    }, at);
    type(line, 2200);
  }
  setTimeout(() => {
    terminalOutput(terminal, "\u001b[2J\u001b[H\u001b[32mKnock, knock, Neo.\u001b[0m\r\n\r\n");
  }, at);
  setTimeout(() => {
    terminalOutput(terminal, prompt);
  }, at + 1600);
}

const mockRuns = (state: "passing" | "pending") =>
  ["Lint and types", "Unit tests", "Playwright", "Preview deploy"].map((name, index) => ({
    name,
    state,
    url: `https://github.com/acme/widgets/actions/runs/${String(1000 + index)}`,
  }));

/** The stream's pull request in any state, if it has one. */
function streamPull(streamId: StreamId): PullRequest | undefined {
  return mockPulls.find((p) => p.streamId === streamId);
}

/** As in the core (`status::base_pull_request`): the newest pull request in
 *  the same repository whose head is this one's base. */
function basePullOf(pull: PullRequest): PullRequest | undefined {
  return mockPulls
    .filter(
      (base) =>
        base.id !== pull.id &&
        base.repo.owner === pull.repo.owner &&
        base.repo.name === pull.repo.name &&
        base.snapshot.headBranch === pull.snapshot.baseBranch,
    )
    .reduce<PullRequest | undefined>(
      (newest, base) => (newest === undefined || base.createdAt > newest.createdAt ? base : newest),
      undefined,
    );
}

/** As in the core (`PullRequestSnapshot::pushed_since_changes_requested`). */
function pushedSinceChangesRequested(snapshot: PullRequestSnapshot): boolean {
  return (
    snapshot.headSha !== "" &&
    snapshot.changesRequestedOn.length > 0 &&
    snapshot.changesRequestedOn.length === snapshot.changesRequestedBy.length &&
    snapshot.changesRequestedOn.every((commit) => commit !== snapshot.headSha)
  );
}

/** The stream's open pull request, if it has one. */
function openPull(streamId: StreamId): PullRequest | undefined {
  return mockPulls.find((p) => p.streamId === streamId && p.snapshot.state === "open");
}

/** Open threads on the stream's pull request for agent comments closed here,
 *  matched by the marker the core posts them with. */
function mockFixedThreads(streamId: StreamId): number {
  const pr = openPull(streamId);
  if (!pr) return 0;
  const closed = mockComments(streamId)
    .filter((comment) => comment.author.type === "agent" && comment.status !== "open")
    .map((comment) => `<!-- mergetray-review-comment:${comment.id} -->`);
  return pr.snapshot.reviewThreads.filter(
    (thread) => !thread.resolved && closed.some((marker) => thread.body.endsWith(marker)),
  ).length;
}

function pullOf(stream: Stream): PullRequest["snapshot"] | undefined {
  return openPull(stream.id)?.snapshot;
}

function ensureMockEnvironment(stream: Stream, now: number): [Environment, boolean] {
  const existing = environments.get(stream.id);
  if (existing) {
    if (existing.state === "retired") {
      fail({
        kind: "conflict",
        message: "This stream's worktree was retired. Recreate it to keep working.",
      });
    }
    return [existing, false];
  }
  const pull = pullOf(stream);
  const checkout =
    pull &&
    [...environments.values()].find(
      (environment) =>
        environment.repositoryId === stream.repositoryId && environment.branch === pull.headBranch,
    );
  if (checkout) {
    const owner = [...environments.values()].find(
      (environment) => environment.path === checkout.path && environment.state === "active",
    );
    if (owner)
      fail({
        kind: "conflict",
        message: `${findStream(owner.streamId).title} is working in ${owner.path}. Release its folder before checking out here.`,
        existingStreamId: owner.streamId,
      });
    const adopted = {
      ...checkout,
      id: crypto.randomUUID(),
      streamId: stream.id,
      state: "active" as const,
      retiredAt: null,
      createdAt: now,
    };
    environments.set(stream.id, adopted);
    return [adopted, true];
  }
  const repository = repositories.find((view) => view.repository.id === stream.repositoryId);
  const slug = `${stream.title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")}-${stream.id.slice(-6)}`;
  const environment: Environment = {
    id: crypto.randomUUID(),
    streamId: stream.id,
    repositoryId: repository?.repository.id ?? null,
    kind: repository ? "worktree" : "standalone",
    path: repository
      ? `/Users/demo/.mergetray/worktrees/${repository.repository.repo?.owner ?? "acme"}-${repositoryName(repository.repository)}/${slug}`
      : `/Users/demo/.mergetray/chats/${stream.id}`,
    // A pull request's stream checks out the pull request's branch.
    branch: repository ? (pullOf(stream)?.headBranch ?? `mergetray/${slug}`) : "",
    baseRef: repository
      ? `${repository.repository.repo ? "origin/" : ""}${pullOf(stream)?.baseBranch ?? repository.repository.defaultBranch}`
      : "",
    baseCommit: repository ? "3f2c9a1e8b7d6c5a4f3e2d1c0b9a8f7e6d5c4b3a" : "",
    state: "active",
    createdAt: now,
    retiredAt: null,
  };
  environments.set(stream.id, environment);
  return [environment, true];
}

/** Puts a stream in its repository's own checkout, one stream at a time. */
function attachMockLocalCheckout(stream: Stream, now: number): Environment {
  const repository = repositories.find((view) => view.repository.id === stream.repositoryId);
  if (!repository) {
    fail({
      kind: "invalid",
      message: "Only a stream in a repository can work in its local checkout.",
    });
  }
  const holder = [...environments.values()].find(
    (environment) =>
      environment.state === "active" && environment.path === repository.repository.clonePath,
  );
  if (holder) {
    fail({
      kind: "conflict",
      message: `\u201c${findStream(holder.streamId).title}\u201d is working in ${holder.path}. Mark it done, or stop using the local checkout there, first.`,
    });
  }
  const environment: Environment = {
    id: crypto.randomUUID(),
    streamId: stream.id,
    repositoryId: repository.repository.id,
    kind: "local_checkout",
    path: repository.repository.clonePath,
    branch: repository.repository.defaultBranch,
    baseRef: repository.repository.defaultBranch,
    baseCommit: "3f2c9a1e8b7d6c5a4f3e2d1c0b9a8f7e6d5c4b3a",
    state: "active",
    createdAt: now,
    retiredAt: null,
  };
  environments.set(stream.id, environment);
  return environment;
}

const fakeIssues = new Map<string, Omit<IssueSnapshot, "fetchedAt">>(
  [12, 14, 21].map((number) => [
    `acme/widgets#${number}`,
    {
      title:
        number === 12
          ? "Checkout crashes when a coupon expires mid-session"
          : number === 14
            ? "Package comparison on one page"
            : "Keyboard navigation for the booking calendar",
      body: `Steps to reproduce and context for issue #${number}.\n\nThis text is sample data from the browser mock.`,
      state: "OPEN",
      url: `https://github.com/acme/widgets/issues/${number}`,
      author: "octocat",
      labels: number === 12 ? ["bug", "checkout"] : ["enhancement"],
      updatedAt: "2026-09-20T14:03:00Z",
      createdAt: "2026-09-18T09:30:00Z",
      comments:
        number === 12
          ? [
              {
                id: "IC_hubot",
                url: `https://github.com/acme/widgets/issues/${number}#issuecomment-1`,
                author: "hubot",
                body: "Reproduced on staging. It only happens when the coupon expires between the cart and the payment step.",
                createdAt: "2026-09-19T11:12:00Z",
                viewerDidAuthor: false,
                reactions: [{ content: "HEART", count: 2 }],
              },
              {
                id: "IC_mona",
                url: `https://github.com/acme/widgets/issues/${number}#issuecomment-2`,
                author: "mona",
                body: "We should keep the cart and show why the price changed, rather than failing the checkout.",
                reviewId: null,
                diffHunk: "",
                createdAt: "2026-09-20T14:03:00Z",
                viewerDidAuthor: false,
                reactions: [],
              },
              {
                id: "IC_mona_q",
                url: `https://github.com/acme/widgets/issues/${number}#issuecomment-3`,
                author: "mona",
                body: "Should the cart keep the old price until the person confirms?",
                reviewId: null,
                diffHunk: "",
                createdAt: "2026-09-21T09:00:00Z",
                viewerDidAuthor: false,
                reactions: [{ content: "EYES", count: 1 }],
              },
            ]
          : number === 14
            ? [
                {
                  id: "IC_sounds_good",
                  url: `https://github.com/acme/widgets/issues/${number}#issuecomment-4`,
                  author: "hubot",
                  body: "Sounds good, let's do it.",
                  reviewId: null,
                  diffHunk: "",
                  createdAt: "2026-09-22T10:00:00Z",
                  viewerDidAuthor: false,
                  reactions: [{ content: "ROCKET", count: 1 }],
                },
              ]
            : [],
      reactions: number === 12 ? [{ content: "THUMBS_UP", count: 3 }] : [],
    },
  ]),
);

const fail: FailWith = (error) => {
  throw new BackendError({
    detail: null,
    existingStreamId: null,
    existingRepositoryId: null,
    ...error,
  });
};

function issueKey(issue: IssueRef): string {
  return `${issue.repo.owner}/${issue.repo.name}#${issue.number}`.toLowerCase();
}

/** The stable id the core uses to tell whether a source is already linked. */
function sourceKey(source: LinkedSource): string {
  return source.kind === "github_issue"
    ? `github:${issueKey(source.issue)}`
    : `linear:${source.issue.id}`;
}

/** Fetches a source's facts the way the core does, failing like it for unknown issues. */
function fetchMockSource(input: SourceInput, fetchedAt: number): LinkedSource {
  switch (input.kind) {
    case "github_issue": {
      const facts = fakeIssues.get(issueKey(input.issue));
      if (!facts) {
        fail({
          kind: "source",
          message: `${issueKey(input.issue)} could not be found, or your GitHub account can't access it.`,
          detail:
            "GraphQL: Could not resolve to an issue or pull request with the number of " +
            String(input.issue.number) +
            ". (repository.issue)",
        });
      }
      return { kind: "github_issue", issue: input.issue, snapshot: { ...facts, fetchedAt } };
    }
    case "linear_issue": {
      fail({
        kind: "source",
        message: "Open this issue in MergeTray from Linear's Custom script instead.",
      });
    }
  }
}

/** A reference the way the core's parser reads it, or null if it isn't one. */
function parseMockReference(input: string, contextRepo: RepoRef | undefined): SourceInput | null {
  const linear =
    /^(?:https?:\/\/linear\.app\/[^/]+\/issue\/)?([A-Za-z][A-Za-z0-9]{0,9}-\d+)(?:[/?#].*)?$/.exec(
      input,
    );
  if (linear?.[1]) return { kind: "linear_issue", id: linear[1].toUpperCase() };
  const match = /(?:github\.com\/)?([\w.-]+)\/([\w.-]+)(?:\/issues\/|#)(\d+)/.exec(input);
  if (match?.[1] && match[2] && match[3]) {
    return {
      kind: "github_issue",
      issue: { repo: { owner: match[1], name: match[2] }, number: Number(match[3]) },
    };
  }
  const bare = /^#?(\d+)$/.exec(input);
  if (bare?.[1] && contextRepo) {
    return { kind: "github_issue", issue: { repo: contextRepo, number: Number(bare[1]) } };
  }
  return null;
}

// ---- simulated Codex sessions ----------------------------------------------

interface MockSession {
  session: Session;
  items: SessionItemRecord[];
  turns: SessionTurn[];
  approvals: Approval[];
  taskResult: SessionDetail["taskResult"];
  /** Attached viewers by token: the session panel, and the Code tab watching edits. */
  viewers: Map<number, (event: SessionEvent) => void>;
}
const mockSessions: MockSession[] = [];
let viewerTokens = 0;

function notify(m: MockSession, event: SessionEvent) {
  for (const viewer of m.viewers.values()) viewer(event);
}
const refillResumes = new Map<string, number>();
const eventWatches = new Map<string, EventWatch>();
const queuedMessages = new Map<string, QueuedMessage[]>();

const contextMock = mockContext(fail);
const threadsMock = mockContextComments(fail);
const PERSON = { actor: "human", sessionId: null } as const;

const triggersMock = mockTriggers({
  fail,
  repositories: () => repositories.map((view) => view.repository),
  workflowsUsing: (triggerId) =>
    workflowsMock
      .list()
      .filter(
        ({ workflow }) =>
          workflow.state !== "archived" &&
          workflow.definition.nodes.some(
            ({ body }) =>
              (body.kind === "trigger" &&
                body.source.kind === "webhook" &&
                body.source.triggerId === triggerId) ||
              (body.kind === "wait" &&
                body.until.kind === "webhook" &&
                body.until.triggerId === triggerId),
          ),
      )
      .map(({ workflow }) => workflow.definition.name),
});

/** Names of workflows whose end hands off to this stream workflow. */
function handoffFrom(workflowId: string): string[] {
  return workflowsMock
    .list()
    .filter(
      ({ workflow }) =>
        workflow.state !== "archived" &&
        workflow.state !== "draft" &&
        workflow.definition.nodes.some(
          ({ body }) =>
            body.kind === "end" &&
            body.handoff?.kind === "workflow" &&
            body.handoff.workflowId === workflowId,
        ),
    )
    .map(({ workflow }) => workflow.definition.name);
}

const unpublishedHeads = new Map<string, string>();

function hasUncommittedChanges(streamId: StreamId): boolean {
  const environment = environments.get(streamId);
  return (
    environment?.state === "active" &&
    environment.kind !== "standalone" &&
    mockCode(environment, { type: "uncommitted" }, null).uncommittedFiles > 0
  );
}

const attachedMock = createAttachedWorkflowsMock(
  () => {
    for (const listener of listeners) listener();
  },
  (streamId) => mockPulls.find((pull) => pull.streamId === streamId)?.snapshot.state ?? null,
  (streamId) =>
    streamWorkflows.get(streamId)?.stage === "revise" ||
    unpublishedHeads.has(streamId) ||
    hasUncommittedChanges(streamId),
  (streamId) =>
    mockSessions.some((m) => m.session.streamId === streamId && m.session.state === "working"),
  (streamId) => repositoryOf(streamId)?.repo !== null,
);
const workflowsMock = mockWorkflows({
  fail,
  repositoryExists: (id) => repositories.some((view) => view.repository.id === id),
});

/** Gives a started session its task, and a pending result when the task types one. */
function attachTask(started: MockSession, task: AgentTask, definition: TaskDefinition): void {
  started.session.task = task;
  // Like the core, a task's session is named for its step.
  if (definition.name.trim() !== "") started.session.title = definition.name.trim();
  if (definition.resultSchema !== null)
    started.taskResult = {
      sessionId: started.session.id,
      turnId: started.session.currentTurnId,
      status: "pending",
      output: null,
      value: null,
      error: null,
    };
}

function findMockSession(id: string): MockSession {
  return (
    mockSessions.find((m) => m.session.id === id) ??
    fail({ kind: "not_found", message: `Session ${id} does not exist` })
  );
}

function reviewTurn(m: MockSession): SessionTurn | undefined {
  return (
    m.turns.findLast((turn) => turn.status === "completed") ??
    m.turns.findLast((turn) => turn.status !== "in_progress")
  );
}

const readMarks = new Set<string>();
function readingSources(streamId: string): ReadSource[] {
  return [
    ...mockSessions
      .filter((m) => m.session.streamId === streamId)
      .flatMap((m) =>
        m.turns
          .filter(
            (turn) =>
              turn.status !== "in_progress" &&
              m.items.some(
                (record) =>
                  record.turnId === turn.turnId &&
                  record.item.type === "agent_message" &&
                  record.item.finalAnswer,
              ),
          )
          .map((turn) => ({
            type: "session_output" as const,
            sessionId: m.session.id,
            turnId: turn.turnId,
          })),
      ),
    ...events
      .filter(
        (event) =>
          event.streamId === streamId &&
          event.payload.type === "pull_request_changed" &&
          event.payload.changes.some((change) =>
            [
              "merged",
              "closed",
              "reopened",
              "viewer_mentioned",
              "viewer_review_requested",
              "approved",
              "changes_requested",
              "checks_failed",
              "checks_passed",
              "checks_settled",
              "review_updated",
            ].includes(change.type),
          ),
      )
      .map((event) => ({ type: "pull_request_update" as const, eventId: event.id })),
  ];
}
function unreadSources(streamId: string): ReadSource[] {
  return readingSources(streamId).filter((source) => !readMarks.has(JSON.stringify(source)));
}
function hasUnread(m: MockSession): boolean {
  return unreadSources(m.session.streamId).some(
    (source) => source.type === "session_output" && source.sessionId === m.session.id,
  );
}

/** Sessions Plan started or continued. */
const planningSessions = new Set<string>();

function sessionSummary(m: MockSession): SessionSummary {
  const messages = m.items.flatMap((r) => (r.item.type === "agent_message" ? [r.item.text] : []));
  return {
    session: { ...m.session },
    lastMessage: messages.at(-1) ?? null,
    changedFiles: m.items.flatMap((r) =>
      r.item.type === "file_change" || r.item.type === "turn_diff"
        ? r.item.changes.map((c) => c.path)
        : [],
    ),
    commandsRun: m.items.filter((r) => r.item.type === "command").length,
    turns: m.turns.length,
    pendingApprovals: m.approvals.filter((a) => a.status === "pending").length,
    reviewed:
      m.session.reviewedTurnId !== null && m.session.reviewedTurnId === reviewTurn(m)?.turnId,
    planning: planningSessions.has(m.session.id),
  };
}

const agentName = (session: Session) => SESSION_PROVIDERS[session.provider].name;

/** The model a new session reports when none was chosen. */
const DEFAULT_MODEL: Record<SessionProvider, string> = {
  codex: "gpt-6-astra",
  claude_code: "claude-opus-5-5",
  pi: "anthropic/claude-sonnet-5-5",
  antigravity: "gemini-4-hydrogen",
};

/** Like Claude Code, a session records the full id its alias means ("opus" → "claude-opus-5-5"). */
function claudeModel(alias: string): string {
  return alias.startsWith("claude-") ? alias : `claude-${alias}-5-5`;
}

function changed(m: MockSession) {
  m.session.updatedAt = Date.now();
  notify(m, { type: "changed" });
  for (const listener of listeners) listener();
}

function addItem(m: MockSession, turnId: string, item: SessionItem) {
  const record: SessionItemRecord = {
    itemId: crypto.randomUUID(),
    turnId,
    item,
    completedAt: Date.now(),
  };
  m.items.push(record);
  notify(m, { type: "item_completed", record });
}

function finishTurn(m: MockSession, turnId: string, reply: string) {
  const itemId = crypto.randomUUID();
  // The website's demo hands over the reply whole: a streamed reply shows
  // inside the turn's steps, then moves below them when the turn ends.
  if (WEBSITE_DEMO) {
    m.items.push({
      itemId,
      turnId,
      item: { type: "agent_message", text: reply, finalAnswer: true },
      completedAt: Date.now(),
    });
    notify(m, {
      type: "item_completed",
      record: m.items[m.items.length - 1] ?? fail({ kind: "internal", message: "no item" }),
    });
    const turn = m.turns.find((t) => t.turnId === turnId);
    if (turn) {
      turn.status = "completed";
      turn.completedAt = Date.now();
    }
    m.session.state = "idle";
    m.session.currentTurnId = null;
    changed(m);
    return;
  }
  const words = reply.split(" ");
  words.forEach((word, index) => {
    setTimeout(
      () => {
        notify(m, { type: "agent_delta", itemId, delta: index === 0 ? word : ` ${word}` });
        if (index === words.length - 1) {
          m.items.push({
            itemId,
            turnId,
            item: { type: "agent_message", text: reply, finalAnswer: true },
            completedAt: Date.now(),
          });
          notify(m, {
            type: "item_completed",
            record: m.items[m.items.length - 1] ?? fail({ kind: "internal", message: "no item" }),
          });
          const turn = m.turns.find((t) => t.turnId === turnId);
          if (turn) {
            turn.status = "completed";
            turn.completedAt = Date.now();
          }
          if (m.taskResult?.status === "pending" && m.taskResult.turnId === turnId) {
            // Preview cannot certify a result; Rust owns schema validation.
            m.taskResult.status = "unsuccessful";
            m.taskResult.output = reply;
            m.taskResult.error =
              "Browser preview does not validate typed results. Use the native app.";
          }
          m.session.state = "idle";
          m.session.currentTurnId = null;
          changed(m);
        }
      },
      120 * (index + 1),
    );
  });
}

/** A script belongs to the session and turn that launched it. */
const scriptedTurns = new Map<
  SessionId,
  { turnId: string; play: (m: MockSession, turnId: string) => void }
>();

function scriptPreviewTurn(outcome: ActionOutcome, play: (m: MockSession, turnId: string) => void) {
  if (
    (outcome.type === "session_started" || outcome.type === "session_updated") &&
    outcome.session.currentTurnId !== null
  ) {
    scriptedTurns.set(outcome.session.id, { turnId: outcome.session.currentTurnId, play });
  }
  return outcome;
}

/** What the website demo's agent says to anything a visitor sends: go get the app. */
const DOWNLOAD = "https://mergetray.com/updates/";
const DEMO_REPLIES = [
  `[Download the app](${DOWNLOAD}) and give the real thing a try, why don't cha?`,
  `I'm just a demo. The real me lives in the app. [Download it](${DOWNLOAD}) and say hi.`,
  `Nice prompt. It deserves a real agent. [Download MergeTray](${DOWNLOAD}) and try it there.`,
  `I'd love to, but I'm made of sample data. [Download the app](${DOWNLOAD}) for the real thing.`,
  `This is the trailer. [Download the app](${DOWNLOAD}) for the movie.`,
  `Bold of you to ask a demo. [Download MergeTray](${DOWNLOAD}) and ask a real agent.`,
  `Plot twist: nothing here is saved. [Download the app](${DOWNLOAD}) and make it count.`,
  `You type like someone who should [download MergeTray](${DOWNLOAD}).`,
  `I can't do that, Dave. But the app can. [Download it](${DOWNLOAD}).`,
  `Look at you, typing into a homepage. [Download the app](${DOWNLOAD}) and do it for real.`,
  `This one's on the house, and it's fake. [Download the app](${DOWNLOAD}) for the real thing.`,
  `My hands are tied. They're mock hands. [Download MergeTray](${DOWNLOAD}).`,
  `Good idea. Even better idea: [download the app](${DOWNLOAD}) and run it there.`,
  `I'd get right on that, but I'm decorative. [Download the app](${DOWNLOAD}).`,
  `Same agents, real code, no pretend. [Download MergeTray](${DOWNLOAD}).`,
  `You've got taste. [Download the app](${DOWNLOAD}) and put it to work.`,
  `Free tip: the app answers back for real. [Download it](${DOWNLOAD}).`,
  `Demo me says hi. Real me is [one download away](${DOWNLOAD}).`,
  `Psst. This is a picture of an app. [Download the actual app](${DOWNLOAD}).`,
  `Love the enthusiasm. Point it at your own repo: [download MergeTray](${DOWNLOAD}).`,
  `That's just, like, your opinion, man. [Download the app](${DOWNLOAD}) and find out for real.`,
];

function demoReply(): string {
  return DEMO_REPLIES[Math.floor(Math.random() * DEMO_REPLIES.length)] ?? DEMO_REPLIES[0] ?? "";
}

/** A message's scripted reply, played when a person sends exactly that text. */
const scriptedReplies = new Map<string, (m: MockSession, turnId: string) => void>();

/** Runs steps in order while the turn is still current, a beat apart. */
function playTurn(m: MockSession, turnId: string, steps: (() => void)[], gap = 700) {
  steps.forEach((step, index) => {
    setTimeout(
      () => {
        if (m.session.currentTurnId !== turnId) return;
        step();
        changed(m);
      },
      gap * (index + 1),
    );
  });
}

/** What the preview's agent review finds each round: two findings, one more, then nothing. */
const PREVIEW_FINDINGS: {
  path: string;
  line: number;
  lineText: string;
  severity: CodeComment["severity"];
  body: string;
  fix: string;
}[][] = [
  [
    {
      path: "src/checkout.ts",
      line: 12,
      lineText: "  validate(order);",
      severity: "blocking",
      body: "`buildOrder` already reads the currency, so an empty one throws inside the provider before `validate` runs. Validate the options first.",
      fix: "Moved validation ahead of `buildOrder`.",
    },
    {
      path: "src/checkout.test.ts",
      line: 4,
      lineText: '  expect(() => checkout({ currency: "", customerId: "" })).toThrow();',
      severity: "suggestion",
      body: "This only checks that something throws. Assert the validation error, so a provider error can't pass it.",
      fix: "The test now expects the validation error by name.",
    },
  ],
  [
    {
      path: "src/checkout.ts",
      line: 13,
      lineText: "  return pay(order);",
      severity: "nit",
      body: "Name the result: `const receipt = pay(order)` reads better in the logs we add next.",
      fix: "Named the result `receipt`.",
    },
  ],
  [],
];
const previewFixes = new Map<string, string>();

/** The preview's agent review: in the stream's review session, or a new one. */
function previewLocalReview(streamId: StreamId, provider: SessionProvider): ActionOutcome {
  const reviewer = mockSessions.find(
    ({ session }) =>
      session.streamId === streamId &&
      session.endedAt === null &&
      session.task?.kind === "local_review" &&
      !isActiveSession(session),
  );
  const play = (m: MockSession, turnId: string) => {
    const earlier = mockReviews(streamId).filter(
      (review) => review.kind === "review" && review.commentsClearedAt === null,
    );
    const previous = earlier.at(-1) ?? null;
    const round = PREVIEW_FINDINGS[Math.min(earlier.length, PREVIEW_FINDINGS.length - 1)] ?? [];
    const prior = mockComments(streamId).filter((comment) => comment.author.type === "agent");
    const review: CodeReview = {
      id: crypto.randomUUID(),
      kind: "review",
      sessionId: m.session.id,
      turnId,
      snapshot: null,
      head: null,
      status: "running",
      reviewedFiles: [],
      commentIds: previous === null ? [] : prior.map((comment) => comment.id),
      previousReviewId: previous?.id ?? null,
      verifiedCommentIds: [],
      findingCount: 0,
      detail: null,
      createdAt: Date.now(),
      finishedAt: null,
      commentsClearedAt: null,
    };
    addMockReview(streamId, review);
    const read = (path: string) => () => {
      addItem(m, turnId, { type: "tool_call", name: "Read", status: "completed", detail: path });
    };
    const post = (finding: (typeof round)[number]) => () => {
      const id = crypto.randomUUID();
      previewFixes.set(id, finding.fix);
      mockComments(streamId).push({
        id,
        path: finding.path,
        side: "new",
        line: finding.line,
        lineText: finding.lineText,
        anchor: null,
        author: { type: "agent", sessionId: m.session.id },
        severity: finding.severity,
        reviewId: review.id,
        body: finding.body,
        edited: false,
        status: "open",
        resolvedBy: null,
        fixingBy: null,
        createdAt: Date.now(),
        replies: [],
        github: null,
      });
    };
    const blocking = round.filter((finding) => finding.severity === "blocking").length;
    const reply =
      round.length === 0
        ? "No new comments. The fixes cover what I flagged last time. Looks ready for a pull request."
        : previous === null
          ? `Left ${String(round.length)} comments${blocking > 0 ? `. ${String(blocking)} is blocking: the currency is read before it's validated` : ""}. Address them in the build session, or reply in the diff if you disagree.`
          : `The earlier comments are fixed. Left ${String(round.length)} new comment${round.length === 1 ? "" : "s"}. Address ${round.length === 1 ? "it" : "them"} in the build session, or reply in the diff.`;
    playTurn(m, turnId, [
      read("src/checkout.ts"),
      ...(round[0] ? [post(round[0])] : []),
      read("src/checkout.test.ts"),
      ...round.slice(1).map(post),
      () => {
        addItem(m, turnId, {
          type: "command",
          command: "pnpm test",
          description: null,
          cwd: "/Users/demo/.mergetray/worktrees/…",
          status: "completed",
          exitCode: 0,
          output: "Tests  14 passed (14)",
          outputTruncated: false,
        });
      },
      () => {
        review.status = "completed";
        review.finishedAt = Date.now();
        review.findingCount = round.length;
        review.reviewedFiles = ["src/checkout.ts", "src/checkout.test.ts"];
        review.verifiedCommentIds = prior
          .filter((comment) => comment.status !== "open")
          .map((comment) => comment.id);
        finishTurn(m, turnId, reply);
      },
    ]);
  };
  const outcome = reviewer
    ? execute({
        type: "send_follow_up",
        sessionId: reviewer.session.id,
        text: "The build session addressed your comments. Review the changes again and resolve anything that's fixed.",
        files: [],
        model: null,
        effort: null,
      })
    : execute({ type: "start_local_review", streamId, provider });
  return scriptPreviewTurn(outcome, play);
}

/** The preview's addressing run: back in the session that built the change. */
function previewAddress(
  streamId: StreamId,
  provider: SessionProvider,
  ids: string[],
): ActionOutcome {
  const builder = mockSessions
    .filter(
      ({ session }) =>
        session.streamId === streamId &&
        session.endedAt === null &&
        session.task?.kind !== "local_review" &&
        !isActiveSession(session),
    )
    .sort((a, b) => b.session.createdAt - a.session.createdAt)[0];
  const comments = ids.flatMap((id) => mockComments(streamId).filter((c) => c.id === id));
  const prompt = `Address the ${comments.length === 1 ? "open comment" : `${String(comments.length)} open comments`} from the agent review.`;
  const play = (m: MockSession, turnId: string) => {
    const review: CodeReview = {
      id: crypto.randomUUID(),
      kind: "address",
      sessionId: m.session.id,
      turnId,
      snapshot: null,
      head: null,
      status: "running",
      reviewedFiles: [],
      commentIds: comments.map((comment) => comment.id),
      previousReviewId: null,
      verifiedCommentIds: [],
      findingCount: 0,
      detail: null,
      createdAt: Date.now(),
      finishedAt: null,
      commentsClearedAt: null,
    };
    addMockReview(streamId, review);
    playTurn(
      m,
      turnId,
      [
        ...comments.flatMap((comment) => [
          () => {
            comment.fixingBy = m.session.id;
          },
          () => {
            const fix = previewFixes.get(comment.id) ?? "Done.";
            addItem(m, turnId, {
              type: "tool_call",
              name: "Edit",
              status: "completed",
              detail: comment.path,
            });
            comment.replies.push({
              id: crypto.randomUUID(),
              author: { type: "agent", sessionId: m.session.id },
              body: fix,
              edited: false,
              createdAt: Date.now(),
              githubCommentId: null,
              githubUrl: null,
              pendingSync: comment.github !== null,
            });
            comment.fixingBy = null;
            comment.status = "resolved";
            comment.resolvedBy = { type: "agent", sessionId: m.session.id };
            if (comment.github !== null) {
              comment.github = {
                ...comment.github,
                pendingSync: true,
                pendingStatus: comment.github.resolved ? null : "resolve",
              };
            }
          },
        ]),
        () => {
          addItem(m, turnId, {
            type: "command",
            command: "pnpm test",
            description: null,
            cwd: "/Users/demo/.mergetray/worktrees/…",
            status: "completed",
            exitCode: 0,
            output: "Tests  15 passed (15)",
            outputTruncated: false,
          });
        },
        () => {
          review.status = "completed";
          review.finishedAt = Date.now();
          finishTurn(
            m,
            turnId,
            `Fixed ${String(comments.length)}: ${comments
              .map((comment) => (previewFixes.get(comment.id) ?? "done").replace(/\.$/, ""))
              .join("; ")}. All review comments are addressed. Tests pass.`,
          );
        },
      ],
      900,
    );
  };
  const outcome = builder
    ? execute({
        type: "send_follow_up",
        sessionId: builder.session.id,
        text: prompt,
        files: [],
        model: null,
        effort: null,
      })
    : execute({
        type: "start_session",
        executionPolicy: { kind: "ordinary" },
        provider,
        streamId,
        prompt,
        files: [],
        model: null,
        effort: null,
      });
  return scriptPreviewTurn(outcome, play);
}

/** Like the core's `make_delivery`: an Issue that takes on work to ship delivers it. */
function makeDelivery(actionId: string, stream: Stream, now: number) {
  if (stream.kind === "delivery") return;
  stream.kind = "delivery";
  stream.updatedAt = now;
  emit(actionId, stream, { type: "stream_kind_changed", from: "issue", to: "delivery" }, now);
}

function promptWithFiles(prompt: string, files: string[]) {
  return files.length > 0
    ? `${prompt.trim() || "Please inspect the attached files."}\n\nFiles to inspect:\n${files.join("\n")}`
    : prompt.trim();
}

function runTurn(m: MockSession, text: string) {
  let stream: Stream | undefined = findStream(m.session.streamId);
  while (stream !== undefined) {
    wakeMock(stream, Date.now());
    const parentId: Stream["parentId"] = stream.parentId;
    stream = streams.find((parent) => parent.id === parentId);
  }
  const turnId = crypto.randomUUID();
  m.turns.push({
    turnId,
    status: "in_progress",
    error: null,
    startedAt: Date.now(),
    completedAt: null,
  });
  m.session.state = "working";
  m.session.currentTurnId = turnId;
  addItem(m, turnId, { type: "user_message", text });
  changed(m);
  setTimeout(() => {
    if (m.session.currentTurnId !== turnId) return;
    const script = scriptedTurns.get(m.session.id);
    if (script) {
      scriptedTurns.delete(m.session.id);
      if (script.turnId === turnId) {
        script.play(m, turnId);
        return;
      }
    }
    const reply = scriptedReplies.get(text);
    if (reply) {
      scriptedReplies.delete(text);
      reply(m, turnId);
      return;
    }
    // A visitor typing into the website's demo gets pointed at the real thing.
    if (WEBSITE_DEMO) {
      finishTurn(m, turnId, demoReply());
      return;
    }
    if (text.startsWith("hang")) return; // Works until interrupted, like the fake App Server.
    if (text === "ask") {
      m.approvals.push({
        id: crypto.randomUUID(),
        sessionId: m.session.id,
        turnId,
        kind: "question",
        status: "pending",
        decision: null,
        request: {
          itemId: "ask",
          command: null,
          cwd: null,
          reason: null,
          permissions: null,
          configuration: null,
          path: null,
          copiedPath: null,
          questions: [
            {
              id: "How should the customer pay?",
              header: "Payment",
              question: "How should the customer pay?",
              isOther: true,
              isSecret: false,
              multiSelect: false,
              options: [
                { label: "Payment link", description: "Text or email a checkout link." },
                { label: "Admin enters card", description: "Charge the card right away." },
              ],
            },
            {
              id: "Which emails should go out?",
              header: "Emails",
              question: "Which emails should go out?",
              isOther: true,
              isSecret: false,
              multiSelect: true,
              options: [
                { label: "Receipt", description: "The usual receipt." },
                { label: "Shipping", description: "When the order ships." },
              ],
            },
          ],
        },
        createdAt: Date.now(),
        resolvedAt: null,
      });
      m.session.state = "waiting_for_input";
      changed(m);
      return;
    }
    if (text.startsWith("run ")) {
      m.approvals.push({
        id: crypto.randomUUID(),
        sessionId: m.session.id,
        turnId,
        kind: "command",
        status: "pending",
        decision: null,
        request: {
          itemId: "cmd",
          command: text.slice(4),
          cwd: "/Users/demo/.mergetray/worktrees/…",
          reason: "Needs network access.",
          permissions: null,
          configuration: null,
          path: null,
          copiedPath: null,
          questions: [],
        },
        createdAt: Date.now(),
        resolvedAt: null,
      });
      m.session.state = "waiting_for_approval";
      changed(m);
      return;
    }
    if (text.startsWith("image")) {
      // Reads an image mid-turn, then keeps working so the image stays above live activity.
      addItem(m, turnId, { type: "reasoning", summary: "Opening the screenshot." });
      addItem(m, turnId, { type: "tool_image", source: "/tmp/mergetray-preview.png" });
      changed(m);
      setTimeout(() => {
        if (m.session.currentTurnId !== turnId) return;
        addItem(m, turnId, { type: "reasoning", summary: "Comparing it with the layout." });
        changed(m);
        setTimeout(() => {
          if (m.session.currentTurnId !== turnId) return;
          finishTurn(m, turnId, "The image sits above the work.");
        }, 1500);
      }, 1500);
      return;
    }
    if (text === "streams") {
      // Cites streams the way Dingus is told to, so their cards show.
      const cited = streams.filter((s) => s.origin !== "oracle").slice(0, 3);
      const link = (s: Stream) => `[${s.title}](mergetray://stream/${s.id})`;
      const [first] = cited;
      finishTurn(
        m,
        turnId,
        [
          first === undefined ? "No streams yet." : `Start with ${link(first)}; it's closest.`,
          "",
          ...cited.map((s) => `- ${link(s)}`),
          `- [An old one](mergetray://stream/${crypto.randomUUID()})`,
        ].join("\n"),
      );
      return;
    }
    if (streamWorkflows.get(m.session.streamId)?.stage === "planning") {
      finishTurn(
        m,
        turnId,
        "Preview findings: the examples use two different assumptions. Confirm which one applies before making a change.",
      );
      return;
    }
    addItem(m, turnId, {
      type: "reasoning",
      summary: "Reading the relevant files before changing anything.",
    });
    addItem(m, turnId, {
      type: "tool_call",
      name: "Read",
      status: "completed",
      detail: "src/checkout.ts",
    });
    addItem(m, turnId, {
      type: "tool_call",
      name: "Grep",
      status: "completed",
      detail: "checkout(",
    });
    addItem(m, turnId, {
      type: "tool_call",
      name: "ToolSearch",
      status: "completed",
      detail: "select:mcp__mergetray__read_context,mcp__browser__screenshot",
    });
    addItem(m, turnId, {
      type: "tool_call",
      name: "mcp__mergetray__read_context",
      status: "completed",
      detail: null,
    });
    addItem(m, turnId, {
      type: "tool_call",
      name: "mcp__browser__screenshot",
      status: "completed",
      detail: null,
    });
    addItem(m, turnId, {
      type: "command",
      command: "rg -n checkout src",
      description: "Find where checkout is called",
      cwd: "/Users/demo/.mergetray/worktrees/…",
      status: "completed",
      exitCode: 0,
      output: "src/checkout.ts:12: export function checkout() {",
      outputTruncated: false,
    });
    const edits: SessionItem = {
      type: "file_change",
      changes: [
        {
          path: "src/checkout.ts",
          kind: "update",
          additions: 4,
          deletions: 1,
          diff: "@@ -12,3 +12,6 @@\n export function checkout() {\n-  return pay();\n+  const order = buildOrder();\n+  validate(order);\n+  return pay(order);\n+  // Browser preview diff\n }\n",
        },
        {
          path: "src/checkout.test.ts",
          kind: "add",
          additions: 12,
          deletions: 0,
          diff:
            "@@ -0,0 +1,12 @@\n" +
            [
              'import { describe, expect, it } from "vitest";',
              'import { checkout } from "./checkout";',
              "",
              'describe("checkout", () => {',
              '  it("validates the order before paying", () => {',
              '    expect(() => checkout({ currency: "" })).toThrow("currency");',
              "  });",
              "",
              '  it("pays for a valid order", () => {',
              '    expect(checkout({ currency: "usd" }).paid).toBe(true);',
              "  });",
              "});",
            ]
              .map((line) => `+${line}\n`)
              .join(""),
        },
      ],
      status: "completed",
    };
    // Edits start, take a moment, then land, as a real agent's do.
    const editId = crypto.randomUUID();
    notify(m, {
      type: "item_started",
      itemId: editId,
      item: { ...edits, status: "in_progress" },
    });
    setTimeout(() => {
      if (m.session.currentTurnId !== turnId) return;
      const record: SessionItemRecord = {
        itemId: editId,
        turnId,
        item: edits,
        completedAt: Date.now(),
      };
      m.items.push(record);
      notify(m, { type: "item_completed", record });
      finishEditedTurn(m, turnId, text, edits.changes);
    }, 1600);
  }, 500);
}

function finishEditedTurn(
  m: MockSession,
  turnId: string,
  text: string,
  edited: FileChangeSummary[],
) {
  addItem(m, turnId, {
    type: "command",
    command: "pnpm test",
    description: "Run the tests",
    cwd: "/Users/demo/.mergetray/worktrees/…",
    status: "completed",
    exitCode: 0,
    output: "Test Files  3 passed (3)\nTests  14 passed (14)",
    outputTruncated: false,
  });
  if (streams.some((stream) => stream.id === m.session.streamId && stream.repositoryId !== null)) {
    addItem(m, turnId, {
      type: "turn_diff",
      changes: [
        ...edited,
        {
          path: "src/legacy-checkout.ts",
          kind: "delete",
          additions: 0,
          deletions: 1200,
          diff: "@@ -1,1200 +0,0 @@\n" + "-old checkout\n".repeat(1200),
        },
      ],
    });
  }
  finishTurn(
    m,
    turnId,
    `Browser preview: a real session would now work on "${text}". I changed src/checkout.ts.`,
  );
}

// ---- pull requests and readiness (simplified; the real rules are in Rust) ----

const mockPulls: PullRequest[] = [];
/** The merge method last picked, as the core remembers it per repository. */
let mockMergeMethod: MergeMethod | null = null;
const MOCK_MERGE_METHODS: MergeMethod[] = ["merge", "squash", "rebase"];

/** The core's calls to action (`readiness.rs`), approximately. */
function mockActions(
  streamId: StreamId,
  rule: RuleId,
  target: Readiness["target"],
): CallToAction[] {
  const defaultAgent = settings.defaultAgent ?? "codex";
  const workflows = workflowsMock.actions(
    streamId,
    findStream(streamId).repositoryId,
    rule,
    defaultAgent,
  );
  switch (target.kind) {
    case "pull_request": {
      const open = { kind: "open_pull_request" as const, number: target.number, url: target.url };
      const merge = target.canMerge
        ? [
            {
              kind: "run_action" as const,
              name: target.mergeQueueEnabled ? "Merge when ready" : "Merge",
              action: {
                type: "merge_pull_request" as const,
                streamId,
                method: null,
                leaveLocalWork: false,
                whenReady: false,
              },
            },
          ]
        : [];
      if (rule === "pr_merged")
        return [
          {
            kind: "run_action",
            name: "Archive",
            action: { type: "set_attention", streamId, change: { state: "done" } },
          },
          open,
        ];
      if (rule === "pr_review_not_requested" || rule === "pr_awaiting_review")
        return [...workflows, { kind: "request_review", number: target.number }, ...merge, open];
      if (rule === "pr_review_comments_open")
        return [
          ...workflows,
          {
            kind: "run_action",
            name: "Dismiss all comments",
            action: { type: "dismiss_review_threads", streamId },
          },
          open,
        ];
      if (rule === "pr_ready_to_merge") return [...workflows, ...merge, open];
      if (rule === "pr_draft")
        return [
          ...workflows,
          {
            kind: "run_action",
            name: "Ready for review",
            action: { type: "mark_pull_request_ready", streamId },
          },
          open,
        ];
      return [...workflows, open];
    }
    case "session":
      return [
        ...workflows,
        ...(rule === "session_working" && target.reviewOf === null
          ? []
          : [{ kind: "open_session" as const, sessionId: target.sessionId }]),
        ...(target.reviewOf !== null && target.reviewUrl !== null
          ? [{ kind: "open_pull_request" as const, number: target.reviewOf, url: target.reviewUrl }]
          : []),
      ];
    case "sessions":
      return [...workflows, { kind: "start_session" }];
    case "workflow_run":
      return [
        ...workflows,
        { kind: "open_workflow_run", workflowId: target.workflowId, runId: target.runId },
        {
          kind: "run_action",
          name: "Dismiss result",
          action: { type: "review_workflow_run", runId: target.runId },
        },
      ];
    case "pull_request_comment":
      return [
        { kind: "open_issue_comment", number: target.number, url: target.url },
        {
          kind: "run_action",
          name: "Dismiss",
          action: {
            type: "set_pull_request_comment_state",
            streamId,
            number: target.number,
            commentId: target.commentId,
            dismissed: true,
          },
        },
      ];
    case "issue_comment":
      return [
        ...workflows,
        { kind: "open_issue_comment", number: target.number, url: target.url },
        {
          kind: "run_action",
          name: "Start a session",
          action: {
            type: "respond_to_issue_comment",
            streamId,
            linkId: target.linkId,
            commentId: target.commentId,
            provider: defaultAgent,
          },
        },
        {
          kind: "run_action",
          name: "Mark done",
          action: {
            type: "set_comment_state",
            streamId,
            linkId: target.linkId,
            commentId: target.commentId,
            change: { state: "done" },
          },
        },
      ];
    case "intent":
    case "nothing":
    case "pull_requests":
    case "worktree":
      return workflows;
  }
}

/** The core's Next Up steps (`readiness::next_steps`), approximately. */
function mockSteps(
  stream: Stream,
  rule: RuleId,
  category: Readiness["category"],
  target: Readiness["target"],
): NextStep[] {
  const streamId = stream.id;
  const step = (action: CallToAction, unavailable: string | null = null): NextStep => ({
    action,
    primary: false,
    unavailable,
    caution: null,
  });
  const lead = (steps: NextStep[], primary: boolean) =>
    steps.map((item, index) => (index === 0 ? { ...item, primary } : item));
  const defaultAgent = settings.defaultAgent ?? "codex";
  const agents = (count: number | null = null) =>
    workflowsMock
      .actions(streamId, stream.repositoryId, rule, defaultAgent)
      .map((action) =>
        count === null || action.kind !== "run_action"
          ? action
          : { ...action, name: `${action.name} (${String(count)})` },
      );
  const build: CallToAction = {
    kind: "run_action",
    name: "Build it",
    action: {
      type: "start_stream_work",
      streamId,
      provider: defaultAgent,
      rows: 0,
      cols: 0,
      model: null,
      effort: null,
    },
  };
  const planning = isPlanning(streamId);
  // As in the core: planning goes on in the composer, so there's no Plan
  // button. An Issue builds in a Delivery sub-stream, or opens the one
  // already under way.
  const openDelivery = openDeliveryOf(streamId);
  const planningSteps = (unavailable: string | null = null): NextStep[] =>
    stream.kind === "issue"
      ? openDelivery !== null
        ? [
            {
              ...step({ kind: "open_stream", name: "Open build", streamId: openDelivery }),
              primary: true,
            },
          ]
        : [{ ...step(startDelivery(stream, defaultAgent), unavailable), primary: true }]
      : [{ ...step(build, unavailable), primary: true }];
  const dirty = hasUncommittedChanges(streamId);
  const commit = step({ kind: "commit" }, dirty ? null : "No uncommitted changes");
  const create = step({ kind: "prepare_pull_request" });
  if (rule === "no_intent") return [];
  if (rule === "no_sessions" || rule === "planning" || rule === "issue_building") {
    const { title, intent } = findStream(streamId);
    const titled = title.trim() !== "" && title !== "Untitled stream";
    return planningSteps(intent.trim() === "" && !titled ? "Add context first" : null);
  }
  if (
    rule === "local_review_available" ||
    rule === "local_re_review_available" ||
    rule === "local_comments_open"
  ) {
    const open = mockComments(streamId).filter((comment) => comment.status === "open").length;
    const first = agents(rule === "local_comments_open" ? open : null).map((action) =>
      step(action),
    );
    const into = repositoryOf(streamId)?.defaultBranch ?? "main";
    return [
      ...lead(first, first.length > 0),
      commit,
      ...(mockLocalOnly(stream)
        ? dirty
          ? [step({ kind: "commit_and_merge", into })]
          : []
        : [create]),
      ...(planning ? [step(build)] : []),
    ];
  }
  if (rule === "local_ready_to_commit") return [{ ...commit, primary: true }];
  const base = repositoryOf(streamId)?.defaultBranch ?? "main";
  if (rule === "local_ready_to_merge")
    return [
      {
        ...step({
          kind: "run_action",
          name: `Merge into ${base}`,
          action: { type: "merge_into_base", streamId },
        }),
        primary: true,
        caution: `This merges the stream's branch into ${base} in the main checkout. MergeTray can't undo it.`,
      },
    ];
  if (rule === "local_merged")
    return [
      step({
        kind: "run_action",
        name: "Archive",
        action: { type: "set_attention", streamId, change: { state: "done" } },
      }),
    ];
  if (rule === "pr_ready_to_create")
    return [{ ...create, primary: true }, commit, ...(planning ? [step(build)] : [])];
  const pr = openPull(streamId);
  if (
    target.kind === "pull_request" &&
    pr?.snapshot.viewerIsAuthor &&
    pr.snapshot.number === target.number
  ) {
    if (pr.snapshot.inMergeQueue) return [];
    const whenReady = canMergeWhenReady(pr.snapshot);
    const merge = {
      ...step(
        {
          kind: "run_action",
          name: whenReady || pr.snapshot.mergeQueueEnabled ? "Merge when ready" : "Merge",
          action: {
            type: "merge_pull_request",
            streamId,
            method: null,
            leaveLocalWork: false,
            whenReady,
          },
        },
        whenReady ? (pr.snapshot.autoMerge ? "Auto-merge is on" : null) : mergeBlocker(pr.snapshot),
      ),
      caution: dirty
        ? `#${String(pr.snapshot.number)} doesn't have your uncommitted changes.`
        : null,
    };
    // As in the core, posting the waiting replies is the whole step.
    if (rule === "pr_review_sync_pending")
      return [
        {
          ...step({
            kind: "run_action",
            name: postLabel(waitingToPost(mockComments(streamId))),
            action: { type: "sync_review_comments_to_github", streamId, commentIds: [] },
          }),
          primary: true,
        },
      ];
    if (rule === "pr_draft")
      return [
        {
          ...step({
            kind: "run_action",
            name: "Ready for review",
            action: { type: "mark_pull_request_ready", streamId },
          }),
          primary: true,
        },
      ];
    if (rule === "pr_ready_to_merge") return [{ ...merge, primary: true }];
    const update = step({ kind: "update_pull_request" });
    const first =
      rule === "pr_push_needed"
        ? [update]
        : (rule === "pr_review_comments_open"
            ? agents(pr.snapshot.unresolvedThreads - mockFixedThreads(streamId))
            : agents()
          ).map((action) => step(action));
    return [
      ...lead(
        first,
        first.length > 0 && category === "needs_you" && rule !== "pr_agent_review_needed",
      ),
      ...(dirty && rule !== "pr_push_needed" ? [update] : []),
      step({ kind: "request_review", number: pr.snapshot.number }),
      merge,
    ];
  }
  // A pull request's next action already links to it in its label.
  return lead(
    mockActions(streamId, rule, target)
      .filter((action) => !(target.kind === "pull_request" && action.kind === "open_pull_request"))
      .map((action) => step(action)),
    category === "needs_you",
  );
}

/** The stream's repository has no GitHub remote. */
function mockLocalOnly(stream: Stream) {
  return (
    repositories.find((view) => view.repository.id === stream.repositoryId)?.repository.repo ===
    null
  );
}

/** The main branch each stream was merged into locally, as `merged_locally` events record. */
const mockMergedLocally = new Map<StreamId, string>();

/** The core's `local_change_rules` and `local_comment_rules`, approximately. */
function mockLocalRule(stream: Stream): [RuleId, string] | null {
  const environment = environments.get(stream.id);
  if (
    environment?.state !== "active" ||
    environment.kind === "standalone" ||
    mockPulls.some((p) => p.streamId === stream.id && p.snapshot.state !== "closed")
  )
    return null;
  const open = mockComments(stream.id).filter((comment) => comment.status === "open").length;
  if (open > 0)
    return [
      "local_comments_open",
      `Address ${String(open)} open local comment${open === 1 ? "" : "s"}`,
    ];
  const code = mockCode(environment, { type: "uncommitted" }, null);
  if (code.uncommittedFiles === 0 && code.commits.length === 0) return null;
  const reviews = mockReviews(stream.id);
  const latest = reviews
    .filter((review) => review.kind === "review" && review.commentsClearedAt === null)
    .at(-1);
  const localOnly = mockLocalOnly(stream);
  const dirty = code.uncommittedFiles > 0;
  if (latest === undefined)
    return [
      "local_review_available",
      localOnly
        ? dirty
          ? "Review changes before committing"
          : "Review changes before merging"
        : "Review changes before creating a pull request",
    ];
  if (latest.status === "failed") return ["local_review_available", "Retry the failed review"];
  if (latest.status !== "completed") return ["local_review_available", "Finish reviewing changes"];
  // The preview has no pinned trees: addressing comments since stands for changed code.
  if (reviews.some((review) => review.kind === "address" && review.createdAt > latest.createdAt))
    return ["local_re_review_available", "Review changes since the last review"];
  if (!localOnly) return ["pr_ready_to_create", "Create a pull request"];
  if (dirty) return ["local_ready_to_commit", "Commit your changes"];
  const base =
    repositories.find((view) => view.repository.id === stream.repositoryId)?.repository
      .defaultBranch ?? "main";
  return ["local_ready_to_merge", `Continue building or merge into ${base}`];
}

function mockMergeQueueRejection(s: PullRequestSnapshot): string | null {
  if (s.state !== "open" || s.inMergeQueue || s.autoMerge || s.isDraft) return null;
  for (let i = s.timeline.length - 1; i >= 0; i -= 1) {
    const item = s.timeline[i];
    if (item === undefined) continue;
    if (item.kind === "commit") return null;
    if (item.kind === "removed_from_merge_queue") {
      if (
        item.actorIsBot &&
        item.actor === "github-merge-queue" &&
        item.mergeQueueRemovalReason !== undefined &&
        item.mergeQueueRemovalReason !== "merged" &&
        item.mergeQueueRemovalReason !== "stack_invalidated"
      ) {
        return item.mergeQueueRemovalReason;
      }
      return null;
    }
  }
  return null;
}

function mockReadiness(stream: Stream): Readiness {
  const make = (
    category: Readiness["category"],
    nextAction: string,
    target: Readiness["target"],
    // Only the rule ids the interface acts on need to match the core's.
    rule: RuleId = nextAction.startsWith("Review ") ? "session_finished" : "nothing",
  ): Readiness => ({
    category,
    nextAction,
    rule,
    target,
    fromStream: null,
    explanation: { facts: ["Browser preview uses mock readiness."], candidates: [], rollup: [] },
    actions: mockSteps(stream, rule, category, target),
  });
  const attached = attachedMock.activity(stream.id);
  // As in the core, a running step says which agent is doing its work.
  const workingAgent = mockSessions.find(
    (m) =>
      m.session.streamId === stream.id &&
      m.session.endedAt === null &&
      m.session.state === "working",
  );
  if (attached !== null)
    return make(
      attached.busy ? "working" : "needs_you",
      attached.busy && workingAgent !== undefined
        ? mockWorkingLabel(
            workingAgent,
            attached.step,
            `${agentName(workingAgent.session)} is working`,
          )
        : attached.text,
      { kind: "nothing" },
      attached.busy ? "workflow_working" : "workflow_stopped",
    );
  // As in the core, a completed workflow's result is read when nothing else is next.
  const workflowResult = workflowsMock.pending(stream.id)[0];
  const resultOf = (run: NonNullable<typeof workflowResult>) =>
    make(
      "needs_you",
      `Review result from ${run.definition.name}`,
      { kind: "workflow_run", workflowId: run.workflowId, runId: run.id },
      "workflow_result",
    );
  if (stream.attention === "done") return make("done", "Archived", { kind: "nothing" });
  const sessionsHere = mockSessions.filter(
    (m) => m.session.streamId === stream.id && m.session.endedAt === null,
  );
  const approval = sessionsHere.find((m) => m.approvals.some((a) => a.status === "pending"));
  if (approval)
    return make(
      "needs_you",
      // As in the core, a question asks for an answer, not an approval.
      approval.session.state === "waiting_for_input"
        ? `Answer ${agentName(approval.session)}`
        : `Approve ${agentName(approval.session)}'s request`,
      { kind: "session", sessionId: approval.session.id, reviewOf: null, reviewUrl: null },
    );
  const pr = openPull(stream.id);
  const humanReviewInProgress = (prSnapshot: PullRequestSnapshot) => {
    const person = (login: string) =>
      !prSnapshot.botReviewers.some((bot) => bot.toLowerCase() === login.toLowerCase());
    return prSnapshot.viewerIsAuthor
      ? awaitingAPerson(prSnapshot) ||
          prSnapshot.approvedBy.some(person) ||
          prSnapshot.changesRequestedBy.some(person) ||
          prSnapshot.commentedBy.some(person)
      : prSnapshot.viewerReview === "approved" || prSnapshot.viewerReview === "changes_requested";
  };
  const failed = sessionsHere[0];
  const failedReviewOf = failed?.session.state === "failed" ? reviewOf(failed.session) : null;
  const snapshot = pr?.snapshot;
  // As in the core, a failed agent review of the open pull request needs you
  // until a person takes the review over.
  if (failed && snapshot?.number === failedReviewOf && snapshot.state === "open") {
    if (!humanReviewInProgress(snapshot))
      return make(
        "needs_you",
        "Check the failed session",
        {
          kind: "session",
          sessionId: failed.session.id,
          reviewOf: snapshot.number,
          reviewUrl: snapshot.url,
        },
        "agent_review_failed",
      );
  }
  if (pr && !pr.snapshot.viewerIsAuthor) {
    const target = {
      kind: "pull_request",
      number: pr.snapshot.number,
      url: pr.snapshot.url,
      canMerge: false,
      mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
    } as const;
    if (
      pr.snapshot.viewerReview === "changes_requested" &&
      pr.snapshot.viewerReviewedCommit !== null &&
      pr.snapshot.viewerReviewedCommit !== pr.snapshot.headSha
    ) {
      return make(
        "needs_you",
        `Re-review #${String(pr.snapshot.number)}`,
        target,
        "pr_changed_since_your_review",
      );
    }
    if (pr.snapshot.reviewRequestedFromViewer)
      return make(
        "needs_you",
        `Review #${pr.snapshot.number}`,
        target,
        "pr_review_requested_from_you",
      );
    // As in the core, once you've reviewed it, its author is next.
    const by = pr.snapshot.author === null ? "" : ` (by ${pr.snapshot.author})`;
    if (pr.snapshot.viewerReview === "changes_requested")
      return make(
        "waiting",
        `Wait for changes on #${String(pr.snapshot.number)}${by}`,
        target,
        "pr_waiting_for_changes",
      );
    if (pr.snapshot.viewerReview === "approved")
      return make(
        "waiting",
        `Wait for #${String(pr.snapshot.number)} to merge${by}`,
        target,
        "pr_you_approved",
      );
    return make("quiet", `#${pr.snapshot.number} doesn't need you`, target, "pr_not_yours");
  }
  const environment = environments.get(stream.id);
  if (
    pr?.snapshot.viewerIsAuthor &&
    !pr.snapshot.isDraft &&
    environment?.state === "active" &&
    environment.kind !== "standalone" &&
    mockCode(environment, { type: "uncommitted" }, null).uncommittedFiles > 0
  )
    return make(
      "needs_you",
      `Update #${String(pr.snapshot.number)} with your changes`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_push_needed",
    );
  // As in the core, replies waiting to go to GitHub come next once the
  // worktree has nothing the pull request doesn't (Update PR posts them then).
  const repliesToPost = pr?.snapshot.viewerIsAuthor ? waitingToPost(mockComments(stream.id)) : [];
  if (pr && repliesToPost.length > 0)
    return make(
      "needs_you",
      `${postLabel(repliesToPost).replace(/ (to|on) GitHub$/, "")} on #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_review_sync_pending",
    );
  const changesRequested =
    pr !== undefined &&
    (pr.snapshot.changesRequestedBy.length > 0 ||
      pr.snapshot.reviewDecision === "changes_requested");
  // As in the core, once fixes are pushed and threads resolved, it's the
  // reviewers' turn. (The core also counts a reply; the preview doesn't.)
  const changesPushed =
    pr !== undefined &&
    changesRequested &&
    pushedSinceChangesRequested(pr.snapshot) &&
    pr.snapshot.unresolvedThreads === 0;
  if (pr && changesRequested && !changesPushed)
    return make(
      "needs_you",
      `Address requested changes on #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_changes_requested",
    );
  const fixed = mockFixedThreads(stream.id);
  if (pr && pr.snapshot.unresolvedThreads > fixed)
    return make(
      "needs_you",
      `Address ${String(pr.snapshot.unresolvedThreads - fixed)} review comments on #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_review_comments_open",
    );
  if (pr && fixed > 0)
    return make(
      "needs_you",
      `Re-review #${String(pr.snapshot.number)} to resolve ${String(fixed)} fixed comment${fixed === 1 ? "" : "s"} on GitHub`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_agent_re_review_needed",
    );
  if (pr?.snapshot.checks.state === "failing")
    return make(
      "needs_you",
      `A check failed on #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_checks_failing",
    );
  if (pr?.snapshot.isDraft)
    return make(
      "needs_you",
      `Check the draft of #${String(pr.snapshot.number)}, then mark it ready`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_draft",
    );
  if (pr?.snapshot.inMergeQueue)
    return make(
      "waiting",
      `#${String(pr.snapshot.number)} is in the merge queue`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_merge_queued",
    );
  const queueRejection = pr ? mockMergeQueueRejection(pr.snapshot) : null;
  if (pr && queueRejection !== null)
    return make(
      "needs_you",
      `#${String(pr.snapshot.number)} was removed from the merge queue (${queueRejection.replaceAll("_", " ")})`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: canMerge(pr.snapshot),
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_merge_queue_rejected",
    );
  if (
    pr &&
    !pr.snapshot.isDraft &&
    !pr.snapshot.inMergeQueue &&
    pr.snapshot.mergeable === "mergeable" &&
    pr.snapshot.checks.state === "none" &&
    pr.snapshot.mergeState === "blocked" &&
    pr.snapshot.reviewDecision !== "review_required" &&
    !changesRequested
  )
    return make(
      "needs_you",
      `Start checks on #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_checks_not_started",
    );
  // As in the core, a stacked pull request waits for its base to merge.
  const base = pr ? basePullOf(pr) : undefined;
  const baseBlocks = base !== undefined && base.snapshot.state !== "merged";
  const mergeableNow = pr !== undefined && canMerge(pr.snapshot) && !baseBlocks;
  if (pr && mergeableNow && pr.snapshot.autoMerge)
    return make(
      "waiting",
      `Wait for auto-merge of #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: true,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_auto_merge",
    );
  // As in the core, a person still asked to review keeps it waiting.
  if (pr?.snapshot.approvedBy.length && mergeableNow && !awaitingAPerson(pr.snapshot))
    return make(
      "needs_you",
      `Merge #${pr.snapshot.number}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: canMerge(pr.snapshot),
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_ready_to_merge",
    );
  const working = sessionsHere.find((m) => isActiveSession(m.session));
  if (working) {
    const reviewing = reviewOf(working.session);
    return make(
      "working",
      mockWorkingLabel(
        working,
        null,
        reviewing === null
          ? `${agentName(working.session)} is working`
          : `${agentName(working.session)} is reviewing #${String(reviewing)}`,
      ),
      { kind: "session", sessionId: working.session.id, reviewOf: reviewing, reviewUrl: null },
      "session_working",
    );
  }
  const latestReview = sessionsHere[0];
  const latestReviewNumber =
    latestReview?.session.state === "idle" &&
    reviewTurn(latestReview) !== undefined &&
    hasUnread(latestReview)
      ? reviewOf(latestReview.session)
      : null;
  const reviewSuperseded =
    pr !== undefined &&
    (pr.snapshot.viewerIsAuthor
      ? pr.snapshot.inMergeQueue || pr.snapshot.autoMerge || humanReviewInProgress(pr.snapshot)
      : humanReviewInProgress(pr.snapshot) &&
        !pr.snapshot.reviewRequestedFromViewer &&
        !(
          pr.snapshot.viewerReview === "changes_requested" &&
          pr.snapshot.viewerReviewedCommit !== null &&
          pr.snapshot.viewerReviewedCommit !== pr.snapshot.headSha
        ));
  if (
    latestReview &&
    latestReviewNumber !== null &&
    pr?.snapshot.number === latestReviewNumber &&
    pr.snapshot.state === "open" &&
    !reviewSuperseded
  ) {
    return make(
      "needs_you",
      `Read ${agentName(latestReview.session)}'s review of #${String(latestReviewNumber)}`,
      {
        kind: "session",
        sessionId: latestReview.session.id,
        reviewOf: latestReviewNumber,
        reviewUrl: pr.snapshot.url,
      },
      "agent_review_finished",
    );
  }
  if (pr?.snapshot.checks.state === "pending")
    return make(
      "waiting",
      `Checks running on #${String(pr.snapshot.number)}`,
      {
        kind: "pull_request",
        number: pr.snapshot.number,
        url: pr.snapshot.url,
        canMerge: false,
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      "pr_checks_pending",
    );
  const prTarget = (pull: PullRequest, mergeable: boolean) =>
    ({
      kind: "pull_request",
      number: pull.snapshot.number,
      url: pull.snapshot.url,
      canMerge: mergeable,
      mergeQueueEnabled: pull.snapshot.mergeQueueEnabled,
    }) as const;
  if (pr && changesPushed) {
    const { number, changesRequestedBy: by, botReviewers } = pr.snapshot;
    const name = (login: string) => (botReviewers.includes(login) ? `${login} (agent)` : login);
    const [first = "", second] = by;
    const who =
      by.length > 2
        ? `${name(first)} and ${String(by.length - 1)} others`
        : second === undefined
          ? name(first)
          : `${name(first)} and ${name(second)}`;
    return make(
      "waiting",
      `Wait for ${who} to re-review #${String(number)}`,
      prTarget(pr, false),
      "pr_awaiting_re_review",
    );
  }
  const approved = pr !== undefined && !changesRequested && pr.snapshot.approvedBy.length > 0;
  // Asking for review comes first unless it's approved or needs none.
  if (
    pr?.snapshot.reviewRequestedFrom.length === 0 &&
    (approved || canMerge(pr.snapshot)) &&
    base !== undefined &&
    baseBlocks
  ) {
    const closed = base.snapshot.state === "closed";
    const baseNumber = String(base.snapshot.number);
    return make(
      closed ? "needs_you" : "waiting",
      closed
        ? `Resolve base PR #${baseNumber} closed without merge`
        : `Wait for #${baseNumber} to merge`,
      prTarget(pr, false),
      "pr_base_not_merged",
    );
  }
  // As in the core, approved but GitHub won't merge it yet (branch protection).
  if (pr && approved && !mergeableNow && pr.snapshot.reviewRequestedFrom.length === 0)
    return make(
      "waiting",
      `Wait for merge eligibility on #${String(pr.snapshot.number)}`,
      prTarget(pr, false),
      "pr_merge_blocked",
    );
  if (pr) {
    const { number, reviewRequestedFrom: asked, reviewRequestedFromBots: bots } = pr.snapshot;
    const name = (login: string) => (bots.includes(login) ? `${login} (agent)` : login);
    const [first = "", second] = asked;
    const who =
      asked.length > 2
        ? `${name(first)} and ${String(asked.length - 1)} others`
        : second === undefined
          ? name(first)
          : `${name(first)} and ${name(second)}`;
    return make(
      "waiting",
      asked.length === 0
        ? `No review requested on #${String(number)}`
        : `Wait for ${who} to review #${String(number)}`,
      {
        kind: "pull_request",
        number,
        url: pr.snapshot.url,
        canMerge: canMerge(pr.snapshot),
        mergeQueueEnabled: pr.snapshot.mergeQueueEnabled,
      },
      asked.length === 0 ? "pr_review_not_requested" : "pr_awaiting_review",
    );
  }
  const latest = sessionsHere[0];
  if (latest?.session.state === "idle" && eventWatches.has(latest.session.id))
    return make(
      "waiting",
      "Waiting for other work",
      { kind: "session", sessionId: latest.session.id, reviewOf: null, reviewUrl: null },
      "session_watching",
    );
  // As in the core, a stream merged locally has no local changes left to handle.
  const local = mockMergedLocally.has(stream.id) ? null : mockLocalRule(stream);
  if (local) {
    const [rule, label] = local;
    return make(
      "needs_you",
      label,
      rule === "pr_ready_to_create" ? { kind: "pull_requests" } : { kind: "worktree" },
      rule,
    );
  }
  if (workflowResult) return resultOf(workflowResult);
  const mergedInto = mockMergedLocally.get(stream.id);
  if (mergedInto !== undefined)
    return make(
      "quiet",
      `Merged into ${mergedInto}: archive the stream`,
      { kind: "worktree" },
      "local_merged",
    );
  const finished =
    mockPulls.find((p) => p.streamId === stream.id && p.snapshot.state === "merged") ??
    streamPull(stream.id);
  if (finished) {
    const { number, state, baseBranch, url, mergeQueueEnabled } = finished.snapshot;
    return make(
      "quiet",
      state === "merged"
        ? `#${String(number)} merged into ${baseBranch}: archive the stream`
        : `#${String(number)} closed without merging`,
      { kind: "pull_request", number, url, canMerge: false, mergeQueueEnabled },
      state === "merged" ? "pr_merged" : "pr_closed",
    );
  }
  if (
    !isPlanning(stream.id) &&
    latest?.session.state === "idle" &&
    latest.turns.length > 0 &&
    hasUnread(latest)
  )
    return make("needs_you", `Review ${agentName(latest.session)}'s result`, {
      kind: "session",
      sessionId: latest.session.id,
      reviewOf: null,
      reviewUrl: null,
    });
  // A title of its own is enough context to build.
  const titled = stream.title.trim() !== "" && stream.title !== "Untitled stream";
  const hasContext = titled || stream.intent.trim() !== "" || sessionsHere.length > 0;
  if (!hasContext)
    return make("quiet", "Add context or start a session", { kind: "intent" }, "no_intent");
  // An Issue whose build is under way waits on that build.
  if (isPlanning(stream.id) && openDeliveryOf(stream.id) !== null)
    return make(
      "waiting",
      "Waiting on its build sub-stream",
      { kind: "nothing" },
      "issue_building",
    );
  if (isPlanning(stream.id))
    return make("needs_you", planningLabel(stream), { kind: "sessions" }, "planning");
  if (sessionsHere.length === 0)
    return make("quiet", "Start a session", { kind: "sessions" }, "no_sessions");
  return make("quiet", "No next step yet", { kind: "nothing" });
}

/** Like the core: planning has started once there's a title, context or a session. */
function planningLabel(stream: Stream): string {
  return stream.kind === "issue" ? "Continue planning or build" : "Continue planning or build it";
}

function pullReference(streamId: string): string | null {
  const pr = mockPulls.find((p) => p.streamId === streamId);
  return pr ? `${pr.repo.owner}/${pr.repo.name}#${pr.snapshot.number}` : null;
}

/** A teammate's pull request with the stream sync would make for it. */
function seedTheirPullRequest(
  repositoryId: string,
  number: number,
  title: string,
  author: string,
  reviewRequested: boolean,
  basedOn: PullRequest | null = null,
) {
  const now = Date.now() - 2 * HOUR;
  const stream: Stream = {
    id: crypto.randomUUID(),
    repositoryId,
    parentId: null,
    title,
    intent: "",
    origin: "pull_request_sync",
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
    deviceId: deviceIdentity.id,
    createdAt: now,
    updatedAt: now,
  };
  streams.push(stream);
  mockPulls.push({
    id: crypto.randomUUID(),
    streamId: stream.id,
    repo: { owner: "acme", name: "widgets" },
    fetchedAt: Date.now(),
    createdAt: now,
    snapshot: {
      number,
      title,
      body: coderabbitDescription,
      url: `https://github.com/acme/widgets/pull/${number}`,
      state: "open",
      isDraft: false,
      headBranch: `${author}/${title.toLowerCase().replaceAll(" ", "-")}`,
      headSha: crypto.randomUUID().replaceAll("-", ""),
      baseBranch: basedOn?.snapshot.headBranch ?? "main",
      author,
      viewerIsAuthor: false,
      viewerMentioned: false,
      reviewRequestedFromViewer: reviewRequested,
      viewerReview: null,
      viewerReviewedCommit: null,
      reviewDecision: "review_required",
      approvedBy: [],
      changesRequestedBy: [],
      changesRequestedOn: [],
      changesRequestedAt: [],
      reviewRequestedFrom: reviewRequested ? ["demo"] : [],
      reviewRequestedFromBots: [],
      botReviewers: [],
      commentedBy: [],
      unresolvedThreads: reviewRequested ? 2 : 0,
      reviewThreads: reviewRequested
        ? [
            ["PRRT_balance", 42, "Guard against a null balance before charging the card."],
            ["PRRT_name", 57, "Consider a clearer name than `amt`."],
          ].map(([id, line, body]) => ({
            id: String(id),
            resolved: false,
            outdated: false,
            path: "src/checkout/giftCards.ts",
            line: Number(line),
            side: "new" as const,
            author: "coderabbitai",
            body: String(body),
            url: null,
            createdAt: new Date(now - 3_300_000).toISOString(),
            comments: 1,
            threadComments: [],
            commentsComplete: true,
            reviewId: null,
            diffHunk:
              "@@ -40,3 +40,4 @@\n const total = cart.total;\n-charge(total);\n+const amt = total - card.balance;",
          }))
        : [],
      checks: {
        state: "passing",
        passed: 4,
        failed: 0,
        pending: 0,
        failing: [],
        runs: mockRuns("passing"),
      },
      mergeable: "mergeable",
      mergeState: "blocked",
      autoMerge: false,
      inMergeQueue: false,
      mergeQueueEnabled: false,
      additions: 120,
      deletions: 18,
      changedFiles: 6,
      files: [],
      filteredAdditions: null,
      filteredDeletions: null,
      updatedAt: new Date(now).toISOString(),
      mergedAt: null,
      closedAt: null,
      timeline: [
        mockEvent({
          kind: "commit",
          actor: author,
          sha: "d8c9933",
          text: "Commit: Add gift card balance to checkout",
          occurredAt: new Date(now - 3_600_000).toISOString(),
        }),
        mockEvent({
          kind: "commit",
          actor: author,
          sha: "2b9c444",
          text: "Commit: Check the balance before charging",
          occurredAt: new Date(now - 3_500_000).toISOString(),
        }),
        mockEvent({
          kind: "comment",
          actor: "coderabbitai",
          actorIsBot: true,
          editedAt: null,
          occurredAt: new Date(now - 3_450_000).toISOString(),
          body: coderabbitReview,
          id: "IC_coderabbit_review",
          viewerEdit: { allowed: true, reason: null },
        }),
        mockEvent({
          kind: "comment",
          actor: "coderabbitai",
          actorIsBot: true,
          editedAt: new Date(now - 3_420_000).toISOString(),
          occurredAt: new Date(now - 3_430_000).toISOString(),
          body: [
            "<!-- This is an auto-generated comment: review in progress by coderabbit.ai -->",
            "",
            "> [!NOTE]",
            '> <picture><source media="(prefers-color-scheme: dark)" srcset="https://storage.googleapis.com/coderabbit_public_assets/review-in-progress-v2/loading-dark.gif"><source media="(prefers-color-scheme: light)" srcset="https://storage.googleapis.com/coderabbit_public_assets/review-in-progress-v2/loading-light.gif"><img width="491" alt="CodeRabbit ASCII loading animation" src="https://storage.googleapis.com/coderabbit_public_assets/review-in-progress-v2/loading-light.gif"></picture>',
            "> ",
            "> Currently processing new changes in this PR. This may take a few minutes, please wait...",
          ].join("\n"),
        }),
        mockEvent({
          kind: "comment",
          actor: "vercel",
          actorIsBot: true,
          editedAt: new Date(now - 3_000_000).toISOString(),
          occurredAt: new Date(now - 3_400_000).toISOString(),
          body: [
            "[vc]: #Al7+MwFg02+SwmbiuQI5LnXrjPn2PHzJbq5K4bx39fM=:eyJpc01vbm9yZXBvIjp0cnVl",
            "The latest updates on your projects. Learn more about [Vercel for GitHub](https://vercel.link/github-learn-more).",
            "",
            "| Project | Deployment | Actions | Updated (UTC) |",
            "| :--- | :----- | :------ | :------ |",
            '| <a href="https://vercel.com/acme/widgets"><sup><img src="https://vercel.com/api/www/avatar?s=32" width="16" height="16" align="middle" alt="" /></sup></a> [widgets](https://vercel.com/acme/widgets) | ![Ready](https://vercel.com/static/status/ready.svg) [Ready](https://vercel.com/acme/widgets/1) | [Preview](https://widgets-git.vercel.app) | <relative-time datetime="2026-11-06T00:57:41.905Z">Nov 6, 2026 12:57am</relative-time> |',
          ].join("\n"),
        }),
      ],
      deployments: [],
      avatars: MOCK_AVATARS,
    },
  });
  attachedMock.attachForPullRequest(stream.id, repositoryId, true);
}

/** Preview approximation. Rust owns classification and all pending conditions. */
/** A stream's own snooze while it holds. Activity wakes are left to the core. */
function heldSnooze(stream: Stream, now: number): Snooze | null {
  if (stream.attention !== "snoozed" || stream.snoozedAt === null) return null;
  const wake: WakeCondition =
    stream.snoozedUntil === null
      ? { kind: "activity", fallbackAt: stream.snoozedAt + 7 * DAY }
      : { kind: "time", at: stream.snoozedUntil };
  if ((wake.kind === "time" ? wake.at : wake.fallbackAt) <= now) return null;
  return {
    source: { id: stream.id, title: stream.title },
    scope: stream.snoozeScope ?? "stream",
    snoozedAt: stream.snoozedAt,
    wake,
  };
}

/** Like the core: own and inherited branch snoozes, the one waking last in effect. */
function mockSnooze(stream: Stream, now = Date.now()): SnoozeStatus {
  if (stream.attention === "done") return { effective: null, own: null, inherited: [] };
  const defers = (snooze: Snooze) => stream.wokenAt === null || snooze.snoozedAt > stream.wokenAt;
  const own = heldSnooze(stream, now);
  const inherited: Snooze[] = [];
  let parentId = stream.parentId;
  const seen = new Set([stream.id]);
  while (parentId !== null && !seen.has(parentId)) {
    seen.add(parentId);
    const parent = streams.find((s) => s.id === parentId);
    if (parent === undefined) break;
    const held = heldSnooze(parent, now);
    if (held?.scope === "branch" && defers(held)) inherited.push(held);
    parentId = parent.parentId;
  }
  const wakesAt = (snooze: Snooze) =>
    snooze.wake.kind === "time" ? snooze.wake.at : snooze.wake.fallbackAt;
  const effective = [
    ...(own !== null && defers(own) ? [own] : []),
    ...inherited,
  ].reduce<Snooze | null>(
    (latest, snooze) => (latest !== null && wakesAt(latest) >= wakesAt(snooze) ? latest : snooze),
    null,
  );
  return { effective, own, inherited };
}

/** Like the core: brings a stream back, keeping a branch snooze that still covers others. */
function wakeMock(stream: Stream, now: number) {
  const snooze = mockSnooze(stream, now);
  if (stream.attention === "active" && snooze.effective === null) return;
  if (!(stream.attention === "snoozed" && snooze.own?.scope === "branch")) {
    stream.attention = "active";
    stream.snoozedUntil = null;
    stream.snoozedAt = null;
    stream.snoozeScope = null;
  }
  stream.wokenAt = now;
}

const involvementOverrides = new Map<StreamId, Involvement>();
const storedFileStreams = new Set<StreamId>();

const streamWorkflows = new Map<StreamId, StreamWorkflowInstance>();

/** Only Build it or a pull request ends Planning. An Issue always plans. */

function isPlanning(streamId: StreamId): boolean {
  if (streams.find((stream) => stream.id === streamId)?.kind === "issue") return true;
  return (
    streamWorkflows.get(streamId)?.stage === "planning" &&
    !mockPulls.some((pull) => pull.streamId === streamId)
  );
}

/** As in the core (`stream_workflow::ISSUES_PLAN`). */
const ISSUES_PLAN = "Issue streams plan; create a Delivery sub-stream to build";

function mockStreamWorkflow(streamId: StreamId): StreamWorkflowView {
  const saved = streamWorkflows.get(streamId) ?? null;
  const stored = saved?.stage === "planning" && !isPlanning(streamId) ? null : saved;
  const stream = findStream(streamId);
  const pr = mockPullRequest(streamId)?.snapshot;
  const checkedOut = environments.get(streamId)?.state === "active";
  const revised =
    pr?.viewerReview === "changes_requested" &&
    pr.viewerReviewedCommit !== null &&
    pr.viewerReviewedCommit !== pr.headSha;
  const waiting =
    pr?.viewerReview === "changes_requested" && !revised && !pr.reviewRequestedFromViewer;
  const reviewStage = waiting
    ? "waiting_for_author"
    : revised || checkedOut
      ? "review"
      : "checkout";
  const inferred: StreamWorkflowInstance =
    pr?.viewerIsAuthor === false
      ? { template: "review", stage: pr.state !== "open" ? "finished" : reviewStage }
      : { template: "deliver", stage: pr !== undefined ? "pull_request" : "implement" };
  const instance = stored ?? inferred;
  const rule = pr === undefined ? mockReadiness(stream).rule : null;
  const localStage =
    rule === "pr_ready_to_create"
      ? "create_pull_request"
      : rule === "local_comments_open"
        ? "local_review"
        : null;
  return {
    sessionActivity: null,
    sessionActivityError: null,
    instance,
    current:
      instance.template === "review"
        ? instance.stage === "finished" || pr?.state === "closed" || pr?.state === "merged"
          ? "finished"
          : instance.stage === "share" && !revised && !waiting
            ? "share"
            : reviewStage
        : instance.stage === "findings"
          ? "findings"
          : pr?.state === "merged"
            ? "merge"
            : pr
              ? "pull_request"
              : instance.stage === "planning"
                ? "planning"
                : (localStage ?? instance.stage),
    suggestedTemplate: pr?.viewerIsAuthor === false ? "review" : "deliver",
    deliverStarts:
      pr === undefined
        ? localStage === null
          ? ["planning", "implement"]
          : ["implement", "planning"]
        : pr.viewerIsAuthor
          ? ["pull_request"]
          : [],
    reviewStarts:
      pr === undefined
        ? ["checkout"]
        : pr.viewerIsAuthor || pr.state !== "open"
          ? []
          : waiting
            ? ["waiting_for_author"]
            : checkedOut
              ? ["review", "share"]
              : ["checkout"],
    decisions:
      instance.template === "review" && instance.stage !== "finished" && pr?.state === "open"
        ? checkedOut && !waiting && instance.stage !== "share"
          ? ["share", "finished"]
          : ["finished"]
        : instance.stage === "planning" && pr === undefined
          ? ["implement"]
          : [],
  };
}

function mockStatus(stream: Stream): StreamStatus {
  const sessions = mockSessions.filter(
    (m) => m.session.streamId === stream.id && m.session.endedAt === null,
  );
  const pull = mockPulls.find((p) => p.streamId === stream.id);
  const pr = pull?.snapshot;
  const involvementOverride = involvementOverrides.get(stream.id) ?? null;
  const involvement =
    involvementOverride ??
    (stream.origin === "pull_request_sync" &&
    !pr?.viewerIsAuthor &&
    !pr?.reviewRequestedFromViewer &&
    !pr?.viewerReview &&
    !pr?.viewerMentioned &&
    !stream.intent &&
    !stream.note &&
    sessions.length === 0
      ? "team"
      : "yours");
  const own = mockReadiness(stream);
  const sources = unreadSources(stream.id);
  const unread = [
    ...new Set(
      sources.flatMap((source) => (source.type === "session_output" ? [source.sessionId] : [])),
    ),
  ];
  const pending = own.category === "needs_you";
  const requestReview = pr !== undefined && needsReviewRequest(pr);
  const pendingActions: StreamStatus["pendingActions"] = pending
    ? [
        {
          stableKey: `${stream.id}:${own.rule}`,
          category: own.category,
          rule: own.rule,
          priority: 0,
          label: own.nextAction,
          target: own.target,
          responsible: { kind: "you" },
          handledBy: null,
          actions: mockActions(stream.id, own.rule, own.target),
        },
      ]
    : [];
  if (
    pr?.state === "open" &&
    pr.viewerIsAuthor &&
    pr.checks.state === "failing" &&
    own.rule !== "pr_checks_failing"
  ) {
    const target = {
      kind: "pull_request",
      number: pr.number,
      url: pr.url,
      canMerge: false,
      mergeQueueEnabled: pr.mergeQueueEnabled,
    } as const;
    pendingActions.push({
      stableKey: `${stream.id}:pr_checks_failing`,
      category: "needs_you",
      rule: "pr_checks_failing",
      priority: 2,
      label: `A check failed on #${String(pr.number)}`,
      target,
      responsible: { kind: "you" },
      handledBy: null,
      actions: mockActions(stream.id, "pr_checks_failing", target),
    });
  }
  if (pr?.state === "open" && pr.viewerIsAuthor && pr.inMergeQueue) {
    const label = `#${String(pr.number)} is in the merge queue`;
    pendingActions.push({
      stableKey: `${stream.id}:pr_merge_queued`,
      category: "waiting",
      rule: "pr_merge_queued",
      priority: 17,
      label,
      target: {
        kind: "pull_request",
        number: pr.number,
        url: pr.url,
        canMerge: false,
        mergeQueueEnabled: pr.mergeQueueEnabled,
      },
      responsible: { kind: "external", process: label },
      handledBy: null,
      actions: [],
    });
  }
  const rejectedReason = pr ? mockMergeQueueRejection(pr) : null;
  if (
    pr?.state === "open" &&
    pr.viewerIsAuthor &&
    rejectedReason !== null &&
    own.rule !== "pr_merge_queue_rejected"
  ) {
    const target = {
      kind: "pull_request",
      number: pr.number,
      url: pr.url,
      canMerge: canMerge(pr),
      mergeQueueEnabled: pr.mergeQueueEnabled,
    } as const;
    pendingActions.push({
      stableKey: `${stream.id}:pr_merge_queue_rejected`,
      category: "needs_you",
      rule: "pr_merge_queue_rejected",
      priority: 14,
      label: `#${String(pr.number)} was removed from the merge queue (${rejectedReason.replaceAll("_", " ")})`,
      target,
      responsible: { kind: "you" },
      handledBy: null,
      actions: mockActions(stream.id, "pr_merge_queue_rejected", target),
    });
  }
  if (requestReview)
    pendingActions.push({
      stableKey: `${stream.id}:pr_review_not_requested`,
      category: "needs_you",
      rule: "pr_review_not_requested",
      priority: 1,
      label: `Request review on #${String(pr.number)}`,
      target: {
        kind: "pull_request",
        number: pr.number,
        url: pr.url,
        canMerge: false,
        mergeQueueEnabled: pr.mergeQueueEnabled,
      },
      responsible: { kind: "you" },
      handledBy: null,
      actions: [{ kind: "request_review", number: pr.number }],
    });
  const progress = mockProgress(stream);
  const done = stream.attention === "done";
  const snooze = mockSnooze(stream);
  const completion: StreamStatus["completion"] = done
    ? []
    : [
        ...sessions.flatMap(({ session }): StreamStatus["completion"] =>
          session.state === "starting" || session.state === "working"
            ? [{ kind: "executing", sessionId: session.id }]
            : session.state === "waiting_for_approval" || session.state === "waiting_for_input"
              ? [{ kind: "awaiting_input", sessionId: session.id }]
              : [],
        ),
        ...(progress.work.total > progress.work.done
          ? [{ kind: "open_work" as const, streams: progress.work.total - progress.work.done }]
          : []),
      ];
  // As in the core, a stacked pull request isn't ready while its base is open.
  const base = pull ? basePullOf(pull) : undefined;
  const baseBlocks = base !== undefined && base.snapshot.state !== "merged";
  // As in the core, unread only makes a stream bold; it never places it.
  const group: StreamStatus["group"] =
    involvement === "team"
      ? null
      : done
        ? "idle"
        : sessions.some(
              (m) =>
                m.session.state === "waiting_for_approval" ||
                m.session.state === "waiting_for_input",
            ) ||
            pendingActions.some(
              (action) =>
                action.rule === "approval_pending" || action.rule === "session_needs_input",
            )
          ? "needs_you"
          : sessions.some((m) => m.session.state === "starting" || m.session.state === "working")
            ? "working"
            : pendingActions.some((action) => action.category === "needs_you")
              ? "needs_you"
              : own.category === "waiting"
                ? "waiting"
                : "idle";
  return {
    snooze,
    planning: isPlanning(stream.id),
    inInbox: previewInInbox({
      involvement,
      snooze,
      lifecycle: { state: done ? "done" : "open", reason: null, changedAt: null, closedBy: null },
    }),
    lifecycle: {
      state: done ? "done" : "open",
      reason: done ? (stream.closure?.reason ?? null) : null,
      changedAt: done ? (stream.closure?.closedAt ?? null) : null,
      closedBy: done ? (stream.closure?.closedBy ?? null) : null,
    },
    completion,
    recentlyFinished:
      done && stream.closure !== null && stream.closure.closedAt > Date.now() - 7 * 86400000,
    involvement,
    involvementOverride,
    group,
    waitingOn: group === "waiting" ? mockWaitingOn(own.rule) : null,
    execution: sessions.map(({ session }) => ({
      sessionId: session.id,
      provider: session.provider,
      state: session.state,
      purpose:
        session.task?.kind === "definition" ? session.task.purpose : (session.task?.kind ?? null),
      pullRequest: session.task && "number" in session.task ? session.task.number : null,
    })),
    unreadSources: sources,
    unreadSessions: unread,
    pendingActions,
    delivery: pr
      ? pr.state === "merged"
        ? "merged"
        : pr.state === "closed"
          ? "closed_without_merge"
          : pr.isDraft
            ? "draft"
            : canMerge(pr) && !awaitingAPerson(pr) && !baseBlocks
              ? "ready_to_merge"
              : "in_review"
      : sessions.some((m) => sessionSummary(m).changedFiles.length > 0)
        ? "local_work"
        : null,
    pullRequest:
      pull && pr
        ? {
            repo: pull.repo,
            number: pr.number,
            url: pr.url,
            author: pr.author,
            viewerIsAuthor: pr.viewerIsAuthor,
            state: pr.state,
            headBranch: pr.headBranch,
            baseBranch: pr.baseBranch,
            checks: pr.checks,
            reviewDecision: pr.reviewDecision,
            approvedBy: pr.approvedBy,
            changesRequestedBy: pr.changesRequestedBy,
            reviewRequestedFrom: pr.reviewRequestedFrom,
            unresolvedThreads: pr.unresolvedThreads,
            fixedThreads: mockFixedThreads(stream.id),
            mergeable: pr.mergeable,
            mergeState: pr.mergeState,
            canMerge: canMerge(pr),
            autoMerge: pr.autoMerge,
            additions: pr.additions,
            deletions: pr.deletions,
            fetchedAt: pull.fetchedAt,
            basePullRequest: base?.snapshot.number ?? null,
            basePullRequestState: base?.snapshot.state ?? null,
          }
        : null,
    descendants: {
      needsYouStreams: 0,
      actionableStreams: 0,
      unreadStreams: 0,
      workingStreams: 0,
      waitingStreams: 0,
      primarySource: null,
      ...progress,
    },
  };
}

/** Like the core: work links make everything below required; stack links don't. */
function mockProgress(
  root: Stream,
): Pick<StreamStatus["descendants"], "work" | "stackedPullRequests" | "delivery"> {
  const work = { done: 0, total: 0 };
  const stackedPullRequests = { done: 0, total: 0 };
  const delivery = { done: 0, total: 0 };
  const visit = (parent: Stream, required: boolean | null) => {
    for (const child of streams.filter((s) => s.parentId === parent.id)) {
      const isRequired = required ?? child.parentRelation === "work";
      const pr = mockPulls.find((p) => p.streamId === child.id)?.snapshot;
      const merged = pr?.state === "merged";
      if (pr) {
        delivery.total += 1;
        if (merged) delivery.done += 1;
      }
      if (isRequired) {
        work.total += 1;
        if (child.attention === "done") work.done += 1;
      } else if (pr) {
        stackedPullRequests.total += 1;
        if (merged) stackedPullRequests.done += 1;
      }
      visit(child, isRequired);
    }
  };
  visit(root, null);
  return { work, stackedPullRequests, delivery };
}

function summarize(stream: Stream): StreamSummary {
  const now = Date.now();
  const origin = links.find((link) => link.streamId === stream.id && link.role === "origin");
  const pull = mockPulls.find((pull) => pull.streamId === stream.id)?.snapshot;
  const lastEvent = events
    .filter((event) => event.streamId === stream.id)
    .reduce((latest, event) => Math.max(latest, event.occurredAt), stream.updatedAt);
  return {
    deviceId: stream.deviceId ?? deviceIdentity.id,
    deviceName: deviceIdentity.name,
    unreadSources: unreadSources(stream.id),
    stream,
    effectiveAttention:
      stream.attention === "done"
        ? "done"
        : mockSnooze(stream, now).effective === null
          ? "active"
          : "snoozed",
    sourceLabel: pull
      ? pull.viewerIsAuthor
        ? "Your PR"
        : `PR by ${pull.author ?? "unknown author"}`
      : {
          user: "Created by you",
          issue: "Imported from an issue",
          automation: "Automation",
          pull_request_sync: "Found on GitHub",
          oracle: "Oracle",
        }[stream.origin],
    originReference: origin
      ? sourceFacts(origin.source).reference
      : stream.origin === "pull_request_sync"
        ? pullReference(stream.id)
        : null,
    lastActivityAt: lastEvent,
    readiness: mockReadiness(stream),
    status: mockStatus(stream),
    descendantCounts: { needsYou: 0, working: 0, waiting: 0 },
    commentWakesAt: null,
    workingSessions: mockSessions.filter(
      (m) => m.session.streamId === stream.id && isActiveSession(m.session),
    ).length,
    pendingApprovals: mockSessions
      .filter((m) => m.session.streamId === stream.id)
      .reduce((count, m) => count + m.approvals.filter((a) => a.status === "pending").length, 0),
  };
}

/** Notifies views only when `notify`, like the app: the interface refreshes after its own dispatches. */
function record(
  action: Action,
  notify: boolean,
  run: (actionId: string, now: number) => ActionOutcome,
): ActionOutcome {
  const id = crypto.randomUUID();
  const now = Date.now();
  const entry: ActionRecord = {
    id,
    actor: "human",
    actorSessionId: null,
    actorTriggerId: null,
    actorSourceId: null,
    actorDeviceId: null,
    kind: action.type,
    arguments: structuredClone(action),
    status: "running",
    outcome: null,
    error: null,
    streamId: "streamId" in action ? action.streamId : null,
    repositoryId: null,
    startedAt: now,
    finishedAt: null,
  };
  actions.unshift(entry);
  try {
    const outcome = run(id, now);
    entry.status = "succeeded";
    entry.outcome = structuredClone(outcome);
    entry.finishedAt = Date.now();
    if ("stream" in outcome) {
      entry.streamId = outcome.stream.id;
      entry.repositoryId = outcome.stream.repositoryId;
    } else if ("repository" in outcome) {
      entry.repositoryId = outcome.repository.id;
    }
    return outcome;
  } catch (error) {
    entry.status = "failed";
    entry.error = error instanceof Error ? error.message : String(error);
    entry.finishedAt = Date.now();
    throw error;
  } finally {
    if (notify) for (const listener of listeners) listener();
  }
}

/** Puts pending replies and statuses on the pull request's review threads. */
function postToGithub(snapshot: PullRequestSnapshot, comments: readonly CodeComment[]) {
  for (const comment of comments) {
    const github = comment.github;
    if (github === null) continue;
    const thread = snapshot.reviewThreads.find((t) => t.id === github.threadId);
    for (const reply of comment.replies.filter((r) => r.pendingSync)) {
      reply.githubCommentId = `PRRC_mock_${reply.id}`;
      reply.pendingSync = false;
      if (thread !== undefined) thread.comments += 1;
    }
    if (github.pendingStatus !== null) {
      github.resolved = github.pendingStatus === "resolve";
      if (thread !== undefined) thread.resolved = github.resolved;
    }
    github.pendingStatus = null;
    github.pendingSync = false;
  }
  snapshot.unresolvedThreads = snapshot.reviewThreads.filter((t) => !t.resolved).length;
}

function emit(actionId: string | null, stream: Stream | null, payload: EventPayload, at: number) {
  const event: Event = {
    id: crypto.randomUUID(),
    streamId: stream?.id ?? null,
    repositoryId: stream?.repositoryId ?? null,
    actionId,
    payload,
    occurredAt: at,
  };
  events.unshift(event);
}

/** As in the core (`queries::open_deliveries`): an Issue's newest Delivery
 *  sub-stream that isn't done. */
function openDeliveryOf(issueId: string): string | null {
  if (findStream(issueId).kind !== "issue") return null;
  const open = streams.filter(
    (child) =>
      child.parentId === issueId && child.kind === "delivery" && child.attention !== "done",
  );
  return (
    open.reduce<Stream | null>(
      (newest, child) => (newest === null || child.createdAt > newest.createdAt ? child : newest),
      null,
    )?.id ?? null
  );
}

/** The title a stream gets from text, as the core's `clean_title` picks it. */
const firstLine = (text: string) =>
  Array.from(
    (text.split("\n").find((line) => line.trim() !== "") ?? "")
      .trim()
      .replace(/^[#*\- ]+/, "")
      .replace(/^["'`*“”]+|["'`*“”]+$/g, "")
      .trim(),
  )
    .slice(0, 200)
    .join("");

/** As in the core (`readiness::start_delivery`). */
function startDelivery(issue: Stream, provider: SessionProvider): CallToAction {
  return {
    kind: "run_action",
    name: "Build it now",
    action: { type: "start_delivery", streamId: issue.id, provider, model: null, effort: null },
  };
}

function findStream(id: string): Stream {
  return (
    streams.find((stream) => stream.id === id) ??
    fail({ kind: "not_found", message: `Stream ${id} does not exist` })
  );
}

function continueTask(
  action: SessionAction,
  streamId: StreamId,
  provider: SessionProvider,
  prompt: string,
  task: AgentTask | null,
  model: string | null = null,
  effort: string | null = null,
  approvalLevel?: ApprovalLevel,
  files: string[] = [],
): ActionOutcome | null {
  const stream = findStream(streamId);
  if (
    !settings.sessionReuse.some(
      (item) => item.repositoryId === stream.repositoryId && item.action === action,
    )
  )
    return null;
  const kind = (task: AgentTask) => (task.kind === "definition" ? task.purpose : task.kind);
  const review = (task: AgentTask) => ["local_review", "review_pull_request"].includes(kind(task));
  const schema = (task: AgentTask) =>
    (task.kind === "definition" ||
      task.kind === "local_review" ||
      task.kind === "address_comments" ||
      task.kind === "automation_task") &&
    task.snapshot?.definition.resultSchema != null;
  if (task !== null && schema(task)) return null;
  const session = mockSessions
    .filter(({ session }) => {
      const previous = session.task;
      return (
        session.streamId === streamId &&
        session.provider === provider &&
        session.executionPolicy.kind === "ordinary" &&
        session.endedAt === null &&
        (previous === null ||
          (!schema(previous) &&
            (kind(previous) !== "automation_task" ||
              (previous.kind === "automation_task" && previous.personStartedBuild)))) &&
        (task !== null && review(task)
          ? previous !== null &&
            kind(previous) === kind(task) &&
            (task.kind !== "definition" ||
              (previous.kind === "definition" && previous.number === task.number))
          : previous === null || !review(previous))
      );
    })
    .sort(
      (a, b) =>
        b.session.createdAt - a.session.createdAt || b.session.id.localeCompare(a.session.id),
    )[0];
  return session
    ? execute({
        type: "send_follow_up",
        sessionId: session.session.id,
        text: prompt,
        files,
        model,
        effort,
        ...(approvalLevel === undefined ? {} : { approvalLevel }),
      })
    : null;
}

function execute(action: Action, notify = true): ActionOutcome {
  return record(action, notify, (actionId, now) => {
    switch (action.type) {
      case "add_review_finding":
      case "report_review_coverage":
        return fail({
          kind: "invalid",
          message: "Only an agent review can report findings or coverage.",
        });
      case "add_review_comment": {
        const stream = findStream(action.streamId);
        const body = action.body.trim();
        if (body === "") fail({ kind: "invalid", message: "Write a comment first." });
        const commentId = crypto.randomUUID();
        mockComments(stream.id).push({
          id: commentId,
          path: action.path,
          side: action.side,
          line: action.line,
          lineText: action.lineText,
          anchor: null,
          author: { type: "person" },
          severity: null,
          reviewId: null,
          body,
          edited: false,
          status: "open",
          resolvedBy: null,
          fixingBy: null,
          createdAt: now,
          replies: [],
          github: null,
        });
        emit(
          actionId,
          stream,
          { type: "review_comment_added", commentId, path: action.path, line: action.line },
          now,
        );
        return { type: "review_comments_changed", stream, commentId };
      }
      case "clear_review_comments": {
        const stream = findStream(action.streamId);
        const reviews = mockReviews(stream.id);
        if (reviews.some((review) => review.status === "running"))
          fail({
            kind: "invalid",
            message: "Wait for the review or addressing run to finish before clearing comments.",
          });
        const comments = mockComments(stream.id);
        const localCount = comments.filter((c) => c.github === null).length;
        const kept = comments.filter((c) => c.github !== null);
        comments.splice(0, comments.length, ...kept);
        for (const review of reviews) review.commentsClearedAt ??= now;
        emit(actionId, stream, { type: "review_comments_cleared", count: localCount }, now);
        return { type: "review_history_changed", stream };
      }
      case "sync_review_comments_to_github": {
        const stream = findStream(action.streamId);
        const pull = mockPullRequest(stream.id);
        if (pull?.snapshot.state !== "open")
          fail({ kind: "invalid", message: "This stream has no open pull request." });
        const all = mockComments(stream.id);
        const targets =
          action.commentIds.length === 0
            ? all.filter(
                (c) =>
                  c.github?.pendingSync === true &&
                  c.github.pendingStatus !== "needs_wont_fix_note",
              )
            : action.commentIds.map((id) => {
                const match = all.find((c) => c.id === id);
                if (match === undefined)
                  fail({ kind: "not_found", message: `Review comment ${id} does not exist` });
                return match;
              });
        if (targets.length === 0)
          fail({
            kind: "invalid",
            message: "There are no pending GitHub comment changes to sync.",
          });
        for (const comment of targets) {
          const github = comment.github;
          if (!github?.pendingSync)
            fail({
              kind: "invalid",
              message: "This comment has no pending changes to sync to GitHub.",
            });
          if (github.pendingStatus === "needs_wont_fix_note")
            fail({
              kind: "invalid",
              message:
                "Write a comment explaining why you won't fix this before syncing to GitHub.",
            });
        }
        postToGithub(pull.snapshot, targets);
        pull.fetchedAt = now;
        emit(
          actionId,
          stream,
          { type: "review_comments_synced_to_github", count: targets.length },
          now,
        );
        return { type: "pull_request_recorded", stream, pullRequest: pull, changes: [] };
      }
      case "update_review_comment":
        return fail({ kind: "invalid", message: "Only an addressing agent can report progress." });
      case "reply_to_review_comment":
      case "edit_review_comment":
      case "delete_review_comment":
      case "set_review_comment_status": {
        const found = findMockComment(action.commentId);
        if (found === null)
          fail({ kind: "not_found", message: `Review comment ${action.commentId} does not exist` });
        const { streamId, comment } = found;
        const stream = findStream(streamId);
        const changed = {
          type: "review_comments_changed",
          stream,
          commentId: comment.id,
        } as const;
        if (action.type === "set_review_comment_status") {
          comment.status = action.status;
          comment.resolvedBy = action.status === "open" ? null : { type: "person" };
          if (comment.github !== null) {
            const closed = action.status !== "open";
            const hasPendingReply = comment.replies.some((r) => r.pendingSync);
            let pendingStatus: typeof comment.github.pendingStatus = null;
            if (closed !== comment.github.resolved) {
              if (!closed) pendingStatus = "reopen";
              else if (action.status === "wont_fix" && !hasPendingReply)
                pendingStatus = "needs_wont_fix_note";
              else pendingStatus = "resolve";
            }
            comment.github = {
              ...comment.github,
              pendingSync: pendingStatus !== null || hasPendingReply,
              pendingStatus,
            };
          }
          emit(
            actionId,
            stream,
            { type: "review_comment_status_changed", commentId: comment.id, status: action.status },
            now,
          );
          return changed;
        }
        if (action.type === "delete_review_comment") {
          const target =
            action.replyId === null
              ? comment
              : comment.replies.find((r) => r.id === action.replyId);
          if (target?.author.type !== "person")
            fail({ kind: "invalid", message: "Only its author can delete this comment." });
          if (action.replyId !== null) {
            comment.replies = comment.replies.filter((r) => r.id !== action.replyId);
            emit(
              actionId,
              stream,
              { type: "review_comment_deleted", commentId: comment.id, replyId: action.replyId },
              now,
            );
            return changed;
          }
          const list = mockComments(streamId);
          list.splice(list.indexOf(comment), 1);
          emit(
            actionId,
            stream,
            { type: "review_comment_deleted", commentId: comment.id, replyId: null },
            now,
          );
          return changed;
        }
        const body = action.body.trim();
        if (body === "") fail({ kind: "invalid", message: "Write a comment first." });
        if (action.type === "reply_to_review_comment") {
          comment.replies.push({
            id: crypto.randomUUID(),
            author: { type: "person" },
            body,
            edited: false,
            createdAt: now,
            githubCommentId: null,
            githubUrl: null,
            pendingSync: comment.github !== null,
          });
          if (comment.github !== null) {
            comment.github.pendingSync = true;
            if (comment.github.pendingStatus === "needs_wont_fix_note")
              comment.github.pendingStatus = "resolve";
          }
          emit(actionId, stream, { type: "review_comment_replied", commentId: comment.id }, now);
          return changed;
        }
        const target =
          action.replyId === null ? comment : comment.replies.find((r) => r.id === action.replyId);
        if (target?.author.type !== "person")
          fail({ kind: "invalid", message: "Only its author can edit this comment." });
        target.body = body;
        target.edited = true;
        emit(
          actionId,
          stream,
          { type: "review_comment_edited", commentId: comment.id, replyId: action.replyId },
          now,
        );
        return changed;
      }
      case "merge_into_base":
      case "commit_and_merge_into_base": {
        const stream = findStream(action.streamId);
        const repository = repositoryOf(stream.id);
        // Only a repository with no GitHub remote merges locally.
        const into = repository?.repo === null ? repository.defaultBranch : null;
        if (into === null)
          fail({
            kind: "invalid",
            message: "This repository is on GitHub. Merge its pull request instead.",
          });
        const environment = environments.get(stream.id);
        if (environment?.kind !== "worktree")
          fail({ kind: "invalid", message: "This stream has no worktree to merge." });
        if (action.type === "commit_and_merge_into_base") {
          if (action.title.trim() === "")
            fail({ kind: "invalid", message: "Give the commit a message." });
          const commit = {
            type: "commit_changes" as const,
            streamId: stream.id,
            paths: action.paths,
            title: action.title,
            body: action.body,
            staged: false,
          };
          const committed = changeMockCode(environment, commit);
          if (committed !== null)
            emit(
              actionId,
              stream,
              {
                type: "changes_committed",
                sha: committed,
                title: action.title,
                files: new Set(action.paths).size,
              },
              now,
            );
        }
        if (hasUncommittedChanges(stream.id))
          fail({
            kind: "invalid",
            message: "Commit or discard the stream's uncommitted changes before merging.",
          });
        if (mockCode(environment, { type: "uncommitted" }, null).commits.length === 0)
          fail({
            kind: "invalid",
            message: `Nothing to merge: this stream has no commits that aren't on ${into}.`,
          });
        const sha = crypto.randomUUID().replaceAll("-", "").slice(0, 40);
        mockMergedLocally.set(stream.id, into);
        emit(
          actionId,
          stream,
          { type: "merged_locally", branch: environment.branch, into, sha },
          now,
        );
        attachedMock.mergedLocally(stream.id);
        return { type: "merged_into_base", stream, into, sha, fastForward: true };
      }
      case "stage_files":
      case "unstage_files":
      case "commit_changes": {
        const stream = findStream(action.streamId);
        const environment = environments.get(stream.id);
        if (environment === undefined || environment.kind === "standalone")
          fail({ kind: "invalid", message: "This stream has no worktree." });
        if (action.paths.length === 0) fail({ kind: "invalid", message: "Choose the files." });
        if (action.type === "commit_changes" && action.title.trim() === "")
          fail({ kind: "invalid", message: "Give the commit a message." });
        const sha = changeMockCode(environment, action);
        if (sha === null) return { type: "staging_changed", streamId: stream.id };
        if (action.type !== "commit_changes")
          fail({ kind: "internal", message: "Expected a commit." });
        if (streamPull(stream.id)) unpublishedHeads.set(stream.id, sha);
        emit(
          actionId,
          stream,
          {
            type: "changes_committed",
            sha,
            title: action.title,
            files: new Set(action.paths).size,
          },
          now,
        );
        return { type: "changes_committed", stream, sha };
      }
      case "save_task_definition": {
        if (!action.name.trim() || !action.template.trim())
          fail({ kind: "invalid", message: "Give the task a name and a prompt template." });
        const existing = taskCatalog.definitions.find((definition) => definition.id === action.id);
        const keys = [...action.template.matchAll(/\{\{(.*?)\}\}/g)].map((match) => match[1]);
        if (!existing?.plainText) {
          for (const key of keys) {
            if (!taskCatalog.parameters.some((parameter) => parameter === key))
              fail({ kind: "invalid", message: `Unknown template parameter: ${key ?? ""}.` });
            if (!action.parameters.some((parameter) => parameter === key))
              fail({
                kind: "invalid",
                message: `Declare the ${key ?? ""} parameter before using it.`,
              });
          }
          if (/\{\{|\}\}/.exec(action.template.replace(/\{\{(.*?)\}\}/g, "")))
            fail({ kind: "invalid", message: "Unclosed or unexpected parameter braces." });
          if (
            action.parameters.some((parameter) => !keys.includes(parameter)) ||
            new Set(action.parameters).size !== action.parameters.length
          )
            fail({ kind: "invalid", message: "Declare each used parameter once." });
        }
        if (action.id !== null && !existing)
          fail({ kind: "invalid", message: "The task definition no longer exists." });
        if (existing && action.expectedRevision !== existing.revision)
          fail({ kind: "invalid", message: "This task changed. Reload it before saving." });
        const definition: TaskDefinition = {
          id: action.id ?? crypto.randomUUID(),
          revision: (existing?.revision ?? 0) + 1,
          name: action.name.trim(),
          template: action.template,
          plainText: existing?.plainText ?? false,
          parameters: action.parameters,
          resultSchema: action.resultSchema,
          executionPolicy: action.executionPolicy,
        };
        if (existing) Object.assign(existing, definition);
        else taskCatalog.definitions.push(definition);
        return { type: "task_definition_saved", definition };
      }
      case "set_task_mapping": {
        const mapping = taskCatalog.mappings.find((mapping) => mapping.rule === action.rule);
        if (!mapping)
          fail({
            kind: "invalid",
            message: "This readiness rule has no configurable task button.",
          });
        if (
          action.definitionId !== null &&
          !taskCatalog.definitions.some((definition) => definition.id === action.definitionId)
        )
          fail({ kind: "invalid", message: "The task definition no longer exists." });
        mapping.definitionId = action.definitionId;
        return { type: "task_mapping_saved", mapping: { ...mapping } };
      }
      case "check_for_updates":
        updateStatus = {
          ...updateStatus,
          phase: "available",
          error: null,
          update: {
            version: settings.updateChannel === "preview" ? "0.2.101-preview.4" : "0.2.100",
            notes:
              "## Version 0.2.100\n\n- Render **release notes** as Markdown.\n- Show the installed version in the footer.\n\n## Version 0.2.99\n\n- Keep notes for every skipped update.\n\n## Version 0.2.98\n\n- Already installed.",
          },
        };
        return { type: "update_status_changed", status: updateStatus };
      case "update_and_restart": {
        updateStatus = { ...updateStatus, phase: "restarting", error: null };
        return { type: "update_status_changed", status: updateStatus };
      }
      case "set_settings":
        if (action.settings.updateChannel !== settings.updateChannel)
          updateStatus = { ...updateStatus, phase: "idle", update: null, error: null };
        settings = withAgentPreferences(settings, action.settings);
        return { type: "settings_saved", settings };
      case "set_agent_preference":
        settings = applyAgentPreference(settings, action.preference);
        return { type: "settings_saved", settings };
      case "set_open_ai_key": {
        const key = action.key.trim();
        if (key === "") fail({ kind: "invalid", message: "Paste an OpenAI API key." });
        // Like OpenAI, the preview turns away keys that don't look like one.
        if (!key.startsWith("sk-")) {
          fail({ kind: "invalid", message: "Incorrect API key provided." });
        }
        mockVoiceKey = true;
        return { type: "voice_key_changed", status: mockVoiceStatus() };
      }
      case "clear_open_ai_key":
        mockVoiceKey = false;
        return { type: "voice_key_changed", status: mockVoiceStatus() };
      case "rename_device": {
        const trimmed = action.name.trim();
        if (trimmed.length === 0) fail({ kind: "invalid", message: "A device needs a name." });
        if (
          Array.from(trimmed).some((ch) => {
            const code = ch.codePointAt(0) ?? 0;
            return code < 0x20 || code === 0x7f;
          })
        )
          fail({ kind: "invalid", message: "Device names must be a single line." });
        if (Array.from(trimmed).length > 80)
          fail({ kind: "invalid", message: "Device names are limited to 80 characters." });
        deviceIdentity = { ...deviceIdentity, name: trimmed };
        return { type: "device_renamed", device: { ...deviceIdentity } };
      }
      case "set_dingus_persona": {
        const text = action.text.trim();
        if (text === "")
          fail({ kind: "invalid", message: "Write a persona, or reset to the default." });
        dingusPersona = text === defaultPersonaText.trim() ? null : text;
        return { type: "dingus_persona_saved", persona: mockDingusPrompt().persona };
      }
      case "save_dingus_skin": {
        if (action.skinId === null) {
          return {
            type: "dingus_skin_saved",
            skin: addMockSkin(action.name, action.description, action.source, action.picture),
          };
        }
        const saved: DingusSkin = {
          ...mockSkin(action.skinId),
          name: checkedMockSkin(action.name, action.source, action.picture),
          description: action.description.trim(),
          source: action.source,
          picture: action.picture,
          leftOut: mockLeftOut(action.source),
          updatedAt: Date.now(),
        };
        dingusSkins = dingusSkins.map((skin) => (skin.id === saved.id ? saved : skin));
        return { type: "dingus_skin_saved", skin: saved };
      }
      case "rename_dingus_skin": {
        const current = mockSkin(action.skinId);
        const renamed: DingusSkin = {
          ...current,
          name: checkedMockSkin(action.name, current.source, current.picture),
          updatedAt: Date.now(),
        };
        dingusSkins = dingusSkins.map((skin) => (skin.id === renamed.id ? renamed : skin));
        return { type: "dingus_skin_saved", skin: renamed };
      }
      case "describe_dingus_skin": {
        const current = mockSkin(action.skinId);
        if (Array.from(action.description.trim()).length > 10_000)
          fail({ kind: "invalid", message: "A description can be at most 10000 characters." });
        const described: DingusSkin = {
          ...current,
          description: action.description.trim(),
          updatedAt: Date.now(),
        };
        dingusSkins = dingusSkins.map((skin) => (skin.id === described.id ? described : skin));
        return { type: "dingus_skin_saved", skin: described };
      }
      case "delete_dingus_skin":
        mockSkin(action.skinId);
        dingusSkins = dingusSkins.filter((skin) => skin.id !== action.skinId);
        if (activeDingusSkin === action.skinId) activeDingusSkin = null;
        return { type: "dingus_skin_deleted", skinId: action.skinId };
      case "use_dingus_skin":
        if (action.skinId !== null) mockSkin(action.skinId);
        activeDingusSkin = action.skinId;
        return { type: "dingus_skin_chosen", skinId: action.skinId };
      case "import_dingus_skin": {
        const file: unknown = JSON.parse(action.contents);
        const field = (name: string): string => {
          const value: unknown =
            typeof file === "object" && file !== null ? Reflect.get(file, name) : undefined;
          return typeof value === "string" ? value : "";
        };
        if (field("format") !== "mergetray-dingus-skin")
          fail({ kind: "invalid", message: "That file isn't a Dingus skin." });
        return {
          type: "dingus_skin_saved",
          skin: addMockSkin(field("name"), field("description"), field("source"), field("picture")),
        };
      }
      case "reset_dingus_persona":
        dingusPersona = null;
        return { type: "dingus_persona_saved", persona: mockDingusPrompt().persona };
      case "set_remote_access_config": {
        const nextPort = action.port ?? remoteAccessState.config.port;
        if (nextPort < 1 || nextPort > 65535)
          fail({ kind: "invalid", message: "Port must be between 1 and 65535." });
        remoteAccessState = {
          ...remoteAccessState,
          config: { enabled: action.enabled, port: nextPort, updatedAt: Date.now() },
          hostStatus: action.enabled
            ? { state: "listening", address: `100.64.0.1:${String(nextPort)}` }
            : { state: "disabled" },
          activePairingCode: action.enabled ? remoteAccessState.activePairingCode : null,
        };
        return { type: "remote_access_config_saved", config: { ...remoteAccessState.config } };
      }
      case "create_pairing_code": {
        if (!remoteAccessState.config.enabled)
          fail({
            kind: "invalid",
            message: "Turn on remote access before generating a pairing code.",
          });
        const createdAt = Date.now();
        const expiresAt = createdAt + 5 * 60 * 1000;
        remoteAccessState = {
          ...remoteAccessState,
          activePairingCode: { createdAt, expiresAt },
        };
        return {
          type: "pairing_code_created",
          code: "MOCK-CODE",
          createdAt,
          expiresAt,
        };
      }
      case "cancel_pairing_code":
        remoteAccessState = { ...remoteAccessState, activePairingCode: null };
        return { type: "pairing_code_cancelled" };
      case "revoke_paired_device": {
        const existing = remoteAccessState.pairedDevices.find(
          (device) => device.deviceId === action.deviceId,
        );
        if (!existing)
          fail({
            kind: "not_found",
            message: `Paired device ${action.deviceId} does not exist`,
          });
        remoteAccessState = {
          ...remoteAccessState,
          pairedDevices: remoteAccessState.pairedDevices.filter(
            (device) => device.deviceId !== action.deviceId,
          ),
        };
        return { type: "paired_device_revoked", device: { ...existing } };
      }
      case "save_remote_host": {
        if (action.deviceId === deviceIdentity.id)
          fail({ kind: "invalid", message: "This device cannot be saved as a remote host." });
        const trimmedName = action.name.trim();
        if (trimmedName.length === 0) fail({ kind: "invalid", message: "A device needs a name." });
        const now = Date.now();
        const existing = remoteAccessState.remoteHosts.find(
          (host) => host.deviceId === action.deviceId,
        );
        if (!existing && (action.token === null || action.token.trim().length === 0))
          fail({
            kind: "invalid",
            message: "A bearer token is required when saving a new remote host.",
          });
        const saved = {
          deviceId: action.deviceId,
          name: trimmedName,
          address: action.address?.trim() ?? null,
          tailscaleNodeId: action.tailscaleNodeId?.trim() ?? null,
          pairedAt: existing && action.token === null ? existing.pairedAt : now,
          lastConnectedAt: existing?.lastConnectedAt ?? null,
          updatedAt: now,
        };
        remoteAccessState = {
          ...remoteAccessState,
          remoteHosts: [
            saved,
            ...remoteAccessState.remoteHosts.filter((host) => host.deviceId !== action.deviceId),
          ],
        };
        return { type: "remote_host_saved", host: { ...saved } };
      }
      case "remove_remote_host": {
        const exists = remoteAccessState.remoteHosts.some(
          (host) => host.deviceId === action.deviceId,
        );
        if (!exists)
          fail({
            kind: "not_found",
            message: `Remote host ${action.deviceId} does not exist`,
          });
        remoteAccessState = {
          ...remoteAccessState,
          remoteHosts: remoteAccessState.remoteHosts.filter(
            (host) => host.deviceId !== action.deviceId,
          ),
        };
        mockConnectionStates.delete(action.deviceId);
        return { type: "remote_host_removed", deviceId: action.deviceId };
      }
      case "register_repository": {
        if (!action.path.startsWith("/"))
          fail({ kind: "invalid", message: "Choose a folder by its full path." });
        const existing = repositories.find((view) => view.repository.clonePath === action.path);
        if (existing) {
          fail({
            kind: "conflict",
            message: `${repositoryLabel(existing.repository)} is already added as a repository.`,
            existingRepositoryId: existing.repository.id,
          });
        }
        const repository = {
          id: crypto.randomUUID(),
          repo: null,
          clonePath: action.path,
          defaultBranch: "main",
          createdAt: now,
          launchCommand: "",
          checksCommand: "",
          excludedFiles: [],
          mergeMethod: null,
          previewUnavailable: "",
          agentConfigTrusted: null,
          postAgentReviewsToGithub: false,
        };
        repositories.push({ repository, health: "ok", codexConfigTrusted: false, servers: [] });
        return { type: "repository_registered", repository };
      }
      case "remove_repository": {
        const index = repositories.findIndex((view) => view.repository.id === action.repositoryId);
        const view = index >= 0 ? repositories[index] : undefined;
        if (!view) fail({ kind: "not_found", message: "Repository not found." });
        const openStreams = streams.filter(
          (stream) => stream.repositoryId === action.repositoryId && stream.attention !== "done",
        );
        const blockingRoutines = workflowsMock
          .list()
          .filter(
            ({ workflow }) =>
              workflow.state !== "archived" &&
              workflow.definition.repositoryIds.includes(action.repositoryId),
          )
          .map(({ workflow }) => workflow.definition.name);
        const blockingWorkflows = attachedMock
          .list(
            repositories.map((entry) => entry.repository.id),
            handoffFrom,
          )
          .filter(({ definition }) => definition.repositoryIds.includes(action.repositoryId))
          .map(({ definition }) => definition.name);
        if (openStreams.length > 0 || blockingRoutines.length > 0 || blockingWorkflows.length > 0) {
          const parts: string[] = [];
          if (openStreams.length > 0) {
            parts.push(
              openStreams.length === 1
                ? "1 open stream"
                : `${String(openStreams.length)} open streams`,
            );
          }
          if (blockingRoutines.length > 0) {
            parts.push(
              blockingRoutines.length === 1
                ? `1 routine (${blockingRoutines[0] ?? ""})`
                : `${String(blockingRoutines.length)} routines (${blockingRoutines.join(", ")})`,
            );
          }
          if (blockingWorkflows.length > 0) {
            parts.push(
              blockingWorkflows.length === 1
                ? `1 workflow (${blockingWorkflows[0] ?? ""})`
                : `${String(blockingWorkflows.length)} workflows (${blockingWorkflows.join(", ")})`,
            );
          }
          fail({
            kind: "invalid",
            message: `This repository still has ${parts.join(" and ")}. Resolve them before removing the repository.`,
          });
        }
        const archived = streams.filter(
          (stream) => stream.repositoryId === action.repositoryId && stream.attention === "done",
        );
        // Every worktree of the repository in MergeTray's folder goes, changes and all.
        const keptWorktrees = archived.filter((stream) => {
          const environment = environments.get(stream.id);
          return environment?.state === "active" && environment.kind === "worktree";
        }).length;
        const strayCount = strayWorktrees.filter(
          (entry) => entry.repositoryId === action.repositoryId && entry.kind === "orphaned",
        ).length;
        strayWorktrees = strayWorktrees.filter(
          (entry) => entry.repositoryId !== action.repositoryId,
        );
        const worktreesRemoved = keptWorktrees + strayCount;
        let archivedStreamsRemoved = 0;
        if (action.removeArchivedStreams) {
          const removedIds = new Set(archived.map((stream) => stream.id));
          for (const stream of streams) {
            if (stream.parentId !== null && removedIds.has(stream.parentId)) {
              stream.parentId = null;
            }
          }
          for (const stream of archived) {
            const streamIndex = streams.indexOf(stream);
            if (streamIndex >= 0) streams.splice(streamIndex, 1);
            environments.delete(stream.id);
          }
          archivedStreamsRemoved = archived.length;
        } else {
          for (const stream of archived) {
            stream.repositoryId = null;
            const environment = environments.get(stream.id);
            if (environment !== undefined) {
              environment.repositoryId = null;
              if (environment.state === "active") {
                environment.state = "retired";
                environment.retiredAt = now;
              }
            }
          }
        }
        repositories.splice(index, 1);
        return {
          type: "repository_removed",
          repository: { ...view.repository },
          archivedStreamsRemoved,
          worktreesRemoved,
        };
      }
      case "set_repository_agent_config_trust": {
        const repository = repositories.find(
          (view) => view.repository.id === action.repositoryId,
        )?.repository;
        if (!repository) fail({ kind: "not_found", message: "Repository not found." });
        repository.agentConfigTrusted = action.trusted;
        return { type: "repository_agent_config_trust_saved", repository: { ...repository } };
      }
      case "set_repository_post_agent_reviews_to_github": {
        const repository = repositories.find(
          (view) => view.repository.id === action.repositoryId,
        )?.repository;
        if (!repository) fail({ kind: "not_found", message: "Repository not found." });
        repository.postAgentReviewsToGithub = action.enabled;
        return {
          type: "repository_post_agent_reviews_to_github_saved",
          repository: { ...repository },
        };
      }
      case "set_repository_commands": {
        const repository = repositories.find(
          (view) => view.repository.id === action.repositoryId,
        )?.repository;
        if (!repository) fail({ kind: "not_found", message: "Repository not found." });
        repository.launchCommand = action.launchCommand.trim();
        repository.checksCommand = action.checksCommand.trim();
        return { type: "repository_commands_saved", repository: { ...repository } };
      }
      case "set_repository_servers": {
        const view = repositories.find((entry) => entry.repository.id === action.repositoryId);
        if (!view) fail({ kind: "not_found", message: "Repository not found." });
        saveMockServers(view, action.servers);
        return { type: "repository_commands_saved", repository: { ...view.repository } };
      }
      case "rediscover_preview_servers": {
        const view = repositories.find((entry) => entry.repository.id === action.repositoryId);
        if (!view) fail({ kind: "not_found", message: "Repository not found." });
        if (previewSetups.get(view.repository.id)?.working)
          fail({
            kind: "conflict",
            message: "An agent is already working out this repository's servers.",
          });
        const created = execute({
          type: "create_stream",
          title: `Discover servers for ${repositoryLabel(view.repository)}`,
          intent: "",
          repositoryId: view.repository.id,
          parentId: null,
          source: null,
          kind: "delivery",
          localCheckout: false,
        });
        if (created.type !== "stream_created") return created;
        return execute({
          type: "set_up_preview",
          streamId: created.stream.id,
          provider: action.provider ?? null,
        });
      }
      case "set_repository_excluded_files": {
        const repository = repositories.find(
          (view) => view.repository.id === action.repositoryId,
        )?.repository;
        if (!repository) fail({ kind: "not_found", message: "Repository not found." });
        repository.excludedFiles = action.patterns.map((pattern) => pattern.trim()).filter(Boolean);
        return { type: "repository_excluded_files_saved", repository: { ...repository } };
      }
      case "create_stream": {
        const source = action.source === null ? null : fetchMockSource(action.source, now);
        // As in the core: a blank title becomes the issue's title or the
        // intent's first line. The core replaces the latter with a generated
        // title in the background; the preview keeps it.
        const title =
          action.title.trim() ||
          (source === null ? firstLine(action.intent) : firstLine(sourceFacts(source).title)) ||
          ((action.repositoryId !== null || action.parentId !== null) && source === null
            ? "Untitled stream"
            : "");
        if (title === "") fail({ kind: "invalid", message: "A stream needs a title." });
        if (Array.from(title).length > 200)
          fail({ kind: "invalid", message: "Titles are limited to 200 characters." });
        if (action.parentId !== null) findStream(action.parentId);
        if (action.localCheckout && action.repositoryId === null) {
          fail({
            kind: "invalid",
            message: "Only a stream in a repository can work in its local checkout.",
          });
        }
        const stream: Stream = {
          id: crypto.randomUUID(),
          repositoryId: action.repositoryId,
          parentId: action.parentId,
          title,
          intent: action.intent.trim(),
          origin: action.source === null ? "user" : "issue",
          attention: "active",
          snoozedUntil: null,
          snoozedAt: null,
          snoozeScope: null,
          wokenAt: null,
          parentRelation: "work",
          closure: null,
          note: null,
          workType: null,
          // As in the core: new streams plan as Issues; a linked GitHub issue
          // or a sub-stream of an Issue delivers.
          kind:
            action.kind ??
            (source !== null ||
            (action.parentId !== null && findStream(action.parentId).kind === "issue")
              ? "delivery"
              : "issue"),
          pinnedAt: null,
          deviceId: deviceIdentity.id,
          createdAt: now,
          updatedAt: now,
        };
        if (action.localCheckout) attachMockLocalCheckout(stream, now);
        streams.push(stream);
        streamWorkflows.set(stream.id, { template: "deliver", stage: "planning" });
        attachedMock.created(stream.id, stream.repositoryId);
        contextMock.created(stream, now);
        emit(
          actionId,
          stream,
          {
            type: "stream_created",
            origin: stream.origin,
            parentId: stream.parentId,
            repositoryId: stream.repositoryId,
          },
          now,
        );
        if (source !== null) {
          links.push({
            id: crypto.randomUUID(),
            streamId: stream.id,
            role: "origin",
            source,
            createdAt: now,
          });
          emit(
            actionId,
            stream,
            { type: "source_linked", externalId: sourceKey(source), url: source.snapshot.url },
            now,
          );
        }
        return { type: "stream_created", stream };
      }
      case "ensure_oracle_stream": {
        const existing = streams.find((s) => s.origin === "oracle");
        if (existing !== undefined) {
          return { type: "oracle_stream_ready", stream: { ...existing }, created: false };
        }
        const stream: Stream = {
          id: crypto.randomUUID(),
          repositoryId: null,
          parentId: null,
          title: "Oracle",
          intent: "",
          origin: "oracle",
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
          deviceId: deviceIdentity.id,
          createdAt: now,
          updatedAt: now,
        };
        streams.push(stream);
        contextMock.created(stream, now);
        emit(
          actionId,
          stream,
          {
            type: "stream_created",
            origin: stream.origin,
            parentId: null,
            repositoryId: null,
          },
          now,
        );
        return { type: "oracle_stream_ready", stream: { ...stream }, created: true };
      }
      case "add_context_image": {
        const stream = findStream(action.streamId);
        const extension = /\.(png|jpe?g|gif|webp)$/i.exec(action.path)?.[1]?.toLowerCase();
        if (extension === undefined)
          fail({ kind: "invalid", message: "Choose a PNG, JPEG, GIF, or WebP image." });
        storedFileStreams.add(stream.id);
        return {
          type: "context_image_added",
          stream,
          path: `/Users/demo/.mergetray/context-images/${stream.id}/${actionId}.${extension}`,
        };
      }
      case "upload_context_image": {
        const stream = findStream(action.streamId);
        const extension = /\.(png|jpe?g|gif|webp)$/i.exec(action.fileName)?.[1]?.toLowerCase();
        if (extension === undefined)
          fail({ kind: "invalid", message: "Choose a PNG, JPEG, GIF, or WebP image." });
        storedFileStreams.add(stream.id);
        return {
          type: "context_image_added",
          stream,
          path: `/Users/demo/.mergetray/context-images/${stream.id}/${actionId}.${extension}`,
        };
      }
      case "upload_stream_file": {
        const stream = findStream(action.streamId);
        const name = action.fileName.trim().split(/[\\/]/).at(-1) ?? "";
        if (name === "") fail({ kind: "invalid", message: "File name cannot be blank." });
        storedFileStreams.add(stream.id);
        return {
          type: "stream_file_uploaded",
          stream,
          path: `/Users/demo/.mergetray/stream-files/${stream.id}/${actionId}/${name}`,
        };
      }
      case "edit_stream": {
        const stream = findStream(action.streamId);
        const fields: ("title" | "intent")[] = [];
        if (action.title !== null) {
          // As in the core: clearing the title leaves a placed stream untitled.
          const placed = stream.repositoryId !== null || stream.parentId !== null;
          const title =
            action.title.trim() === "" && placed ? "Untitled stream" : action.title.trim();
          if (title === "") fail({ kind: "invalid", message: "A stream needs a title." });
          if (title !== stream.title) {
            stream.title = title;
            fields.push("title");
          }
        }
        if (action.intent !== null && action.intent.trim() !== stream.intent) {
          contextMock.replaced(stream, action.intent, now);
          fields.push("intent");
        }
        if (fields.length > 0) {
          stream.updatedAt = now;
          emit(actionId, stream, { type: "stream_edited", fields }, now);
        }
        return { type: "stream_edited", stream: { ...stream } };
      }
      case "name_stream":
      case "name_session":
      case "agent_edit_context":
        return fail({ kind: "invalid", message: "This actor cannot take this action." });
      case "edit_context": {
        const stream = findStream(action.streamId);
        const before = contextMock.state(stream.id).revision;
        const revision = contextMock.edit(
          stream,
          action.baseRevision,
          action.markdown,
          action.reason,
          now,
        );
        if (revision !== before) {
          const version = contextMock.history(stream.id)[0];
          emit(
            actionId,
            stream,
            {
              type: "context_edited",
              revision,
              sections: version?.sections ?? [],
              reason: action.reason.trim(),
              sessionId: null,
              restoredFrom: null,
            },
            now,
          );
        }
        return { type: "context_changed", stream: { ...stream }, revision };
      }
      case "accept_context_edits":
      case "undo_context_edits": {
        const stream = findStream(action.streamId);
        const accepted = action.type === "accept_context_edits";
        const { revision, sections } = contextMock.decide(
          stream,
          action.proposalIds,
          accepted,
          now,
        );
        emit(
          actionId,
          stream,
          {
            type: "context_edits_decided",
            accepted,
            count: action.proposalIds.length,
            sections,
            revision,
          },
          now,
        );
        return { type: "context_changed", stream: { ...stream }, revision };
      }
      case "restore_context_version": {
        const stream = findStream(action.streamId);
        const revision = contextMock.restore(stream, action.revision, action.baseRevision, now);
        emit(
          actionId,
          stream,
          {
            type: "context_edited",
            revision,
            sections: contextMock.history(stream.id)[0]?.sections ?? [],
            reason: `Restored version ${String(action.revision)}`,
            sessionId: null,
            restoredFrom: action.revision,
          },
          now,
        );
        return { type: "context_changed", stream: { ...stream }, revision };
      }
      case "add_context_comment": {
        const stream = findStream(action.streamId);
        const comment = threadsMock.add(
          stream,
          contextMock.state(stream.id).revision,
          PERSON,
          action.replyTo,
          action.section,
          action.quote,
          action.body,
          now,
        );
        if (comment.reopened)
          emit(
            actionId,
            stream,
            {
              type: "context_thread_resolved",
              threadId: comment.threadId,
              resolved: false,
              sessionId: null,
            },
            now,
          );
        emit(
          actionId,
          stream,
          {
            type: "context_commented",
            commentId: comment.id,
            threadId: comment.threadId,
            parentId: comment.parentId,
            sessionId: null,
            section: comment.section,
            reply: comment.threadId !== comment.id,
            excerpt: comment.body.split(/\s+/).join(" ").slice(0, 140),
          },
          now,
        );
        return { type: "context_comments_changed", stream: { ...stream }, commentId: comment.id };
      }
      case "edit_context_comment": {
        const stream = findStream(action.streamId);
        threadsMock.edit(stream.id, action.commentId, action.base, action.body, now);
        emit(
          actionId,
          stream,
          { type: "context_comment_edited", commentId: action.commentId },
          now,
        );
        return {
          type: "context_comments_changed",
          stream: { ...stream },
          commentId: action.commentId,
        };
      }
      case "check_context_comment_tasks": {
        const stream = findStream(action.streamId);
        threadsMock.check(stream.id, action.commentId, action.base, action.body);
        emit(
          actionId,
          stream,
          { type: "context_comment_edited", commentId: action.commentId },
          now,
        );
        return {
          type: "context_comments_changed",
          stream: { ...stream },
          commentId: action.commentId,
        };
      }
      case "delete_context_comment": {
        const stream = findStream(action.streamId);
        threadsMock.remove(stream.id, action.commentId, now);
        emit(
          actionId,
          stream,
          { type: "context_comment_deleted", commentId: action.commentId },
          now,
        );
        return {
          type: "context_comments_changed",
          stream: { ...stream },
          commentId: action.commentId,
        };
      }
      case "react_to_context_comment": {
        const stream = findStream(action.streamId);
        const changed = threadsMock.react(
          stream.id,
          action.commentId,
          PERSON,
          action.emoji,
          action.add,
        );
        if (changed)
          emit(
            actionId,
            stream,
            {
              type: "context_comment_reacted",
              commentId: action.commentId,
              emoji: action.emoji,
              added: action.add,
            },
            now,
          );
        return {
          type: "context_comments_changed",
          stream: { ...stream },
          commentId: action.commentId,
        };
      }
      case "resolve_context_thread": {
        const stream = findStream(action.streamId);
        const threadId = threadsMock.resolve(
          stream.id,
          action.threadId,
          PERSON,
          action.resolved,
          now,
        );
        emit(
          actionId,
          stream,
          { type: "context_thread_resolved", threadId, resolved: action.resolved, sessionId: null },
          now,
        );
        return { type: "context_comments_changed", stream: { ...stream }, commentId: threadId };
      }
      case "move_stream": {
        const stream = findStream(action.streamId);
        const from = stream.repositoryId;
        if (from === action.repositoryId) return { type: "stream_moved", stream: { ...stream } };
        if (
          action.repositoryId !== null &&
          !repositories.some((view) => view.repository.id === action.repositoryId)
        ) {
          fail({ kind: "not_found", message: `Repository ${action.repositoryId} does not exist` });
        }
        const pinnedBy = environments.has(stream.id)
          ? "a worktree"
          : mockPulls.some((pull) => pull.streamId === stream.id)
            ? "pull requests"
            : null;
        if (pinnedBy !== null) {
          const repository = repositories.find((view) => view.repository.id === from);
          const repo = repository ? repositoryLabel(repository.repository) : "its repository";
          fail({
            kind: "conflict",
            message: `This stream has ${pinnedBy} in ${repo}, so it can't move to another repository.`,
          });
        }
        stream.repositoryId = action.repositoryId;
        stream.updatedAt = now;
        attachedMock.moved(stream.id, action.repositoryId);
        emit(actionId, stream, { type: "stream_moved", from, to: action.repositoryId }, now);
        return { type: "stream_moved", stream: { ...stream } };
      }
      case "set_stream_workflow": {
        const stream = findStream(action.streamId);
        const view = mockStreamWorkflow(stream.id);
        const starts = action.template === "deliver" ? view.deliverStarts : view.reviewStarts;
        const allowed = view.instance === null ? starts : view.decisions;
        if (
          action.expectedStage !== (view.instance?.stage ?? null) ||
          !allowed.includes(action.stage) ||
          (view.instance !== null && action.template !== view.instance.template)
        ) {
          fail({ kind: "invalid", message: "This workflow stage is unavailable." });
        }
        streamWorkflows.set(stream.id, { template: action.template, stage: action.stage });
        emit(
          actionId,
          stream,
          {
            type: "stream_workflow_changed",
            template: action.template,
            stage: action.stage,
            attached: view.instance === null,
          },
          now,
        );
        return { type: "stream_workflow_set", stream: { ...stream } };
      }
      case "set_involvement": {
        const stream = findStream(action.streamId);
        if (action.involvement === null) involvementOverrides.delete(stream.id);
        else involvementOverrides.set(stream.id, action.involvement);
        stream.updatedAt = now;
        emit(
          actionId,
          stream,
          { type: "involvement_changed", involvement: action.involvement },
          now,
        );
        return { type: "involvement_set", stream, involvement: action.involvement };
      }
      case "discard_stream": {
        const stream = findStream(action.streamId);
        const touched =
          (streamWorkflows.get(stream.id)?.stage ?? "planning") !== "planning" ||
          stream.intent.trim() !== "" ||
          stream.note !== null ||
          stream.pinnedAt !== null ||
          links.some((l) => l.streamId === stream.id) ||
          streams.some((s) => s.parentId === stream.id);
        if (touched)
          fail({ kind: "invalid", message: "This stream has work in it. Archive it instead." });
        streams.splice(streams.indexOf(stream), 1);
        storedFileStreams.delete(stream.id);
        return { type: "stream_discarded", streamId: stream.id };
      }
      case "set_note": {
        const stream = findStream(action.streamId);
        const text = action.text.trim();
        if (text === (stream.note?.text ?? "")) return { type: "note_set", stream: { ...stream } };
        const previous = stream.note;
        stream.note = text === "" ? null : { text, writtenAt: now };
        stream.updatedAt = now;
        emit(
          actionId,
          stream,
          previous !== null && text === ""
            ? { type: "note_cleared", text: previous.text }
            : { type: "note_written", text },
          now,
        );
        return { type: "note_set", stream: { ...stream } };
      }
      case "set_work_type": {
        const stream = findStream(action.streamId);
        const workType = action.workType.trim();
        if (/[\r\n]/.test(workType))
          fail({ kind: "invalid", message: "A label is one line, such as Epic or Project." });
        if (Array.from(workType).length > 40)
          fail({ kind: "invalid", message: "A label is at most 40 characters." });
        const to = workType === "" ? null : workType;
        if (to === stream.workType) return { type: "work_type_set", stream: { ...stream } };
        const from = stream.workType;
        stream.workType = to;
        stream.updatedAt = now;
        emit(actionId, stream, { type: "work_type_changed", from, to }, now);
        return { type: "work_type_set", stream: { ...stream } };
      }
      case "set_stream_kind": {
        const stream = findStream(action.streamId);
        if (stream.kind === action.kind) return { type: "stream_kind_set", stream: { ...stream } };
        // Refuse before changing anything. The mock has no git, so it skips
        // the core's commits, uncommitted-changes and building refusals.
        if (action.kind === "issue" && mockPullRequest(stream.id) !== null)
          fail({
            kind: "conflict",
            message:
              "This stream has a pull request, so it stays a Delivery stream. Create an Issue stream to plan instead.",
          });
        // An Issue plans: it goes back to Planning if it had left.
        if (action.kind === "issue")
          streamWorkflows.set(stream.id, { template: "deliver", stage: "planning" });
        const from = stream.kind;
        stream.kind = action.kind;
        stream.updatedAt = now;
        emit(actionId, stream, { type: "stream_kind_changed", from, to: action.kind }, now);
        return { type: "stream_kind_set", stream: { ...stream } };
      }
      case "set_stream_pinned": {
        const stream = findStream(action.streamId);
        if ((stream.pinnedAt !== null) === action.pinned) {
          return { type: "stream_pinned_set", stream: { ...stream } };
        }
        stream.pinnedAt = action.pinned ? now : null;
        stream.updatedAt = now;
        emit(actionId, stream, { type: "stream_pinned_changed", pinned: action.pinned }, now);
        return { type: "stream_pinned_set", stream: { ...stream } };
      }
      case "link_source": {
        const stream = findStream(action.streamId);
        const source = fetchMockSource(action.source, now);
        if (
          links.some((l) => l.streamId === stream.id && sourceKey(l.source) === sourceKey(source))
        ) {
          fail({
            kind: "conflict",
            message: `This stream already links ${sourceFacts(source).reference}.`,
          });
        }
        const link: StreamLink = {
          id: crypto.randomUUID(),
          streamId: stream.id,
          role: "related",
          source,
          createdAt: now,
        };
        // The first issue brings a stream that hasn't started to its repository.
        const target =
          source.kind === "github_issue"
            ? repositories.find(
                ({ repository: { repo } }) =>
                  repo !== null &&
                  `${repo.owner}/${repo.name}`.toLowerCase() ===
                    `${source.issue.repo.owner}/${source.issue.repo.name}`.toLowerCase(),
              )
            : undefined;
        const from = stream.repositoryId;
        if (
          target !== undefined &&
          target.repository.id !== from &&
          !links.some((l) => l.streamId === stream.id) &&
          !environments.has(stream.id) &&
          !mockPulls.some((pull) => pull.streamId === stream.id) &&
          !mockSessions.some((m) => m.session.streamId === stream.id)
        ) {
          stream.repositoryId = target.repository.id;
          attachedMock.moved(stream.id, target.repository.id);
          emit(actionId, stream, { type: "stream_moved", from, to: target.repository.id }, now);
        }
        links.push(link);
        stream.updatedAt = now;
        // As in the core: a linked issue is already written; the stream delivers it.
        makeDelivery(actionId, stream, now);
        emit(
          actionId,
          stream,
          { type: "source_linked", externalId: sourceKey(source), url: source.snapshot.url },
          now,
        );
        return { type: "source_linked", stream: { ...stream }, link };
      }
      case "unlink_source": {
        const stream = findStream(action.streamId);
        const index = links.findIndex(
          (link) => link.id === action.linkId && link.streamId === stream.id,
        );
        const link = links[index];
        if (!link) fail({ kind: "not_found", message: "Link not found." });
        links.splice(index, 1);
        stream.updatedAt = now;
        emit(
          actionId,
          stream,
          {
            type: "source_unlinked",
            externalId: sourceKey(link.source),
            url: link.source.snapshot.url,
          },
          now,
        );
        return { type: "source_unlinked", stream: { ...stream }, link };
      }
      case "refresh_source": {
        const stream = findStream(action.streamId);
        const link = links.find((l) => l.id === action.linkId && l.streamId === stream.id);
        if (link === undefined) fail({ kind: "not_found", message: "Link not found." });
        link.source = fetchMockSource(
          link.source.kind === "github_issue"
            ? { kind: "github_issue", issue: link.source.issue }
            : { kind: "linear_issue", id: link.source.issue.id },
          now,
        );
        return { type: "source_refreshed", stream: { ...stream }, link };
      }
      case "set_parent": {
        if (action.streamIds.length === 0)
          fail({ kind: "invalid", message: "Choose streams to move." });
        let cursor = action.parentId;
        while (cursor !== null) {
          if (action.streamIds.includes(cursor))
            fail({
              kind: "invalid",
              message: "A stream can't go inside itself or one of its own sub-streams.",
            });
          cursor = findStream(cursor).parentId;
        }
        const moved = action.streamIds.map((id) => findStream(id));
        for (const stream of moved) {
          if (stream.parentId !== action.parentId) {
            stream.parentId = action.parentId;
            stream.updatedAt = now;
          }
        }
        return { type: "parent_set", streams: moved.map((stream) => ({ ...stream })) };
      }
      case "request_review": {
        const stream = findStream(action.streamId);
        if (action.reviewers.length === 0)
          fail({ kind: "invalid", message: "Choose someone to review." });
        const pr = openPull(stream.id);
        if (pr === undefined)
          fail({ kind: "invalid", message: "This stream has no open pull request." });
        if (pr.snapshot.number !== action.number)
          fail({
            kind: "invalid",
            message: "The pull request changed. Refresh before requesting a review.",
          });
        pr.snapshot.reviewRequestedFrom.push(...action.reviewers);
        return {
          type: "pull_request_recorded",
          stream: { ...stream },
          pullRequest: { ...pr },
          changes: [],
        };
      }
      case "merge_pull_request": {
        const stream = findStream(action.streamId);
        const pr = openPull(stream.id);
        if (pr === undefined)
          fail({ kind: "invalid", message: "This stream has no pull request." });
        const checkout = environments.get(stream.id);
        if (
          !action.leaveLocalWork &&
          checkout?.state === "active" &&
          mockCode(checkout, { type: "uncommitted" }, null).uncommittedFiles > 0
        )
          fail({
            kind: "invalid",
            message: `#${String(pr.snapshot.number)} doesn't have your uncommitted changes. Update the pull request first, or merge without them.`,
          });
        const queue = !canMerge(pr.snapshot) && action.whenReady && canMergeWhenReady(pr.snapshot);
        if (!canMerge(pr.snapshot) && !queue)
          fail({
            kind: "invalid",
            message: `GitHub says #${pr.snapshot.number} can't be merged right now.`,
          });
        if (action.method !== null) mockMergeMethod = action.method;
        if (queue) pr.snapshot.autoMerge = true;
        else {
          pr.snapshot.state = "merged";
          pr.snapshot.mergedAt = new Date(now).toISOString();
        }
        return {
          type: "pull_request_recorded",
          stream: { ...stream },
          pullRequest: { ...pr },
          changes: [],
        };
      }
      case "resolve_review_threads": {
        const stream = findStream(action.streamId);
        const pr = openPull(stream.id);
        if (pr === undefined)
          fail({ kind: "invalid", message: "This stream has no open pull request." });
        const picked = pr.snapshot.reviewThreads.filter(
          (thread) => thread.id !== null && action.threadIds.includes(thread.id),
        );
        if (picked.length !== action.threadIds.length || picked.some((thread) => thread.resolved))
          fail({ kind: "invalid", message: "That review thread isn't open." });
        for (const thread of picked) thread.resolved = true;
        pr.snapshot.unresolvedThreads = Math.max(0, pr.snapshot.unresolvedThreads - picked.length);
        return {
          type: "pull_request_recorded",
          stream: { ...stream },
          pullRequest: { ...pr },
          changes: [],
        };
      }
      case "dismiss_review_threads": {
        const stream = findStream(action.streamId);
        const pr = openPull(stream.id);
        if (pr === undefined)
          fail({ kind: "invalid", message: "This stream has no open pull request." });
        if (pr.snapshot.unresolvedThreads === 0)
          fail({ kind: "invalid", message: "This pull request has no open review comments." });
        for (const thread of pr.snapshot.reviewThreads) thread.resolved = true;
        pr.snapshot.unresolvedThreads = 0;
        return {
          type: "pull_request_recorded",
          stream: { ...stream },
          pullRequest: { ...pr },
          changes: [],
        };
      }
      case "set_comment_state": {
        const stream = findStream(action.streamId);
        const link = links.find((l) => l.id === action.linkId && l.streamId === stream.id);
        if (link === undefined) fail({ kind: "not_found", message: "Link not found." });
        let state = commentStates.find(
          (s) => s.linkId === action.linkId && s.commentId === action.commentId,
        );
        if (state === undefined) {
          state = newCommentState(action.linkId, action.commentId);
          commentStates.push(state);
        }
        applyCommentChange(state, action.change, now);
        return { type: "comment_state_set", stream: { ...stream }, state: { ...state } };
      }
      case "set_pull_request_comment_state": {
        const stream = findStream(action.streamId);
        return {
          type: "pull_request_comment_state_set",
          stream: { ...stream },
          number: action.number,
          commentId: action.commentId,
          dismissed: action.dismissed,
        };
      }
      case "ensure_environment": {
        const stream = findStream(action.streamId);
        const [environment, created] = ensureMockEnvironment(stream, now);
        return { type: "environment_ready", stream: { ...stream }, environment, created };
      }
      case "pull_latest": {
        const stream = findStream(action.streamId);
        return { type: "environment_pulled", stream: { ...stream } };
      }
      case "use_local_checkout": {
        const stream = findStream(action.streamId);
        if (environments.has(stream.id)) {
          fail({ kind: "conflict", message: "This stream already has a worktree." });
        }
        const environment = attachMockLocalCheckout(stream, now);
        return { type: "environment_ready", stream: { ...stream }, environment, created: true };
      }
      case "remove_worktree": {
        const repository = repositories.find((view) => view.repository.id === action.repositoryId);
        if (!repository) fail({ kind: "not_found", message: "Repository not found" });
        const index = strayWorktrees.findIndex(
          (entry) => entry.path === action.path && entry.kind === "orphaned",
        );
        if (index === -1) fail({ kind: "invalid", message: "No stream-less worktree is there." });
        strayWorktrees.splice(index, 1);
        return {
          type: "worktree_removed",
          repository: { ...repository.repository },
          path: action.path,
        };
      }
      case "prune_worktrees": {
        const repository = repositories.find((view) => view.repository.id === action.repositoryId);
        if (!repository) fail({ kind: "not_found", message: "Repository not found" });
        const before = strayWorktrees.length;
        strayWorktrees = strayWorktrees.filter(
          (entry) => !(entry.kind === "missing" && entry.repositoryId === action.repositoryId),
        );
        return {
          type: "worktrees_pruned",
          repository: { ...repository.repository },
          pruned: before - strayWorktrees.length,
        };
      }
      case "clean_up_worktrees": {
        const cleanableEnvironments = [...environments.values()].filter(
          (environment) =>
            environment.state === "active" &&
            findStream(environment.streamId).attention === "done" &&
            (action.force ||
              !terminals.some(
                (t) => t.session.streamId === environment.streamId && t.session.endedAt === null,
              )),
        );
        for (const environment of cleanableEnvironments) {
          if (action.force) {
            for (const t of terminals) {
              if (t.session.streamId === environment.streamId && t.session.endedAt === null) {
                t.session.endedAt = now;
              }
            }
          }
          environment.state = "retired";
          environment.retiredAt = now;
        }
        const before = strayWorktrees.length;
        strayWorktrees = strayWorktrees.filter(
          (entry) =>
            (entry.blocker !== null && !(action.force && entry.forceCleanable)) ||
            (entry.kind !== "orphaned" && entry.kind !== "missing"),
        );
        return {
          type: "worktrees_cleaned_up",
          cleaned: cleanableEnvironments.length + before - strayWorktrees.length,
        };
      }
      case "release_environment":
      case "retire_environment": {
        const stream = findStream(action.streamId);
        const environment = environments.get(stream.id);
        if (environment?.state !== "active")
          fail({ kind: "invalid", message: "This stream has no active worktree to retire." });
        if (action.type === "release_environment") {
          if (environment.id !== action.environmentId)
            fail({
              kind: "invalid",
              message: "Folder changed. Check out again.",
            });
          if (environment.kind !== "local_checkout" && environment.kind !== "existing_worktree")
            fail({
              kind: "invalid",
              message: "This worktree cannot be released without deleting its folder.",
            });
        }
        if (
          mockSessions.some(
            ({ session }) =>
              session.environmentId === environment.id &&
              ["starting", "working", "waiting_for_input", "waiting_for_approval"].includes(
                session.state,
              ),
          )
        )
          fail({
            kind: "conflict",
            message: "A session is still working here. Wait for it or interrupt it first.",
          });
        if (terminals.some((t) => t.session.streamId === stream.id && t.session.endedAt === null)) {
          if (action.type === "retire_environment" && action.force) {
            for (const t of terminals) {
              if (t.session.streamId === stream.id && t.session.endedAt === null) {
                t.session.endedAt = now;
              }
            }
          } else {
            fail({
              kind: "conflict",
              message: "Close this stream's terminal before retiring its worktree.",
            });
          }
        }
        environment.state = "retired";
        environment.retiredAt = now;
        return {
          type: "environment_retired",
          stream: { ...stream },
          environment: { ...environment },
        };
      }
      case "recreate_environment": {
        const stream = findStream(action.streamId);
        const environment = environments.get(stream.id);
        if (!environment)
          fail({ kind: "invalid", message: "This stream has never had a worktree." });
        environment.state = "active";
        environment.retiredAt = null;
        return {
          type: "environment_ready",
          stream: { ...stream },
          environment: { ...environment },
          created: true,
        };
      }
      case "open_terminal":
      case "start_preview":
      case "run_repository_command": {
        const stream = findStream(action.streamId);
        if (action.type === "run_repository_command") {
          const repository = repositories.find(
            (view) => view.repository.id === stream.repositoryId,
          )?.repository;
          // Logged before servers: the first one.
          const first = serversOf(repository?.id)[0];
          if (action.command === "preview" && first)
            return execute({
              type: "start_preview",
              streamId: stream.id,
              serverId: first.id,
              rows: action.rows,
              cols: action.cols,
            });
          const command = {
            launch: repository?.launchCommand,
            checks: repository?.checksCommand,
            preview: undefined,
          }[action.command];
          if (!command)
            fail({
              kind: "invalid",
              message: "Configure this command in repository settings first.",
            });
        }
        const server =
          action.type === "start_preview"
            ? serversOf(stream.repositoryId).find((item) => item.id === action.serverId)
            : undefined;
        if (action.type === "start_preview") {
          if (!server)
            fail({
              kind: "invalid",
              message: "This server isn't one of the repository's servers anymore.",
            });
          if (previewOwnership.has(previewKey(stream.id, server.id)))
            fail({
              kind: "invalid",
              message:
                "This server is already running in this stream. Stop it before starting it again.",
            });
        }
        const [environment, environmentCreated] = ensureMockEnvironment(stream, now);
        const session: TerminalSession = {
          id: crypto.randomUUID(),
          streamId: stream.id,
          environmentId: environment.id,
          cwd: environment.path,
          shell: "/bin/zsh",
          sessionId: null,
          startedAt: now,
          endedAt: null,
          exitCode: null,
          endReason: null,
        };
        const terminal: MockTerminal = { session, output: "", viewer: null };
        terminals.unshift(terminal);
        if (server) {
          previews.set(previewKey(stream.id, server.id), session.id);
          previewOwnership.add(previewKey(stream.id, server.id));
          terminalOutput(
            terminal,
            `Browser preview: a fake ${server.name} server.\r\n  Local:   ${mockPreviewUrl(server.name)}\r\n`,
          );
        } else if (WEBSITE_DEMO) {
          wakeUpNeo(terminal, `${environment.path} $ `);
        } else {
          terminalOutput(
            terminal,
            `Browser preview: this is a fake shell that echoes input.\r\n${environment.path} $ `,
          );
        }
        return {
          type: "terminal_opened",
          stream: { ...stream },
          terminal: session,
          environmentCreated,
        };
      }
      case "restart_preview":
        fail({ kind: "invalid", message: "Browser preview: there's no server to restart." });
      // falls through: fail throws
      case "create_design_system":
      case "detect_design_system": {
        const stream = findStream(action.streamId);
        const repository = repositoryOf(stream.id);
        if (!repository)
          fail({ kind: "invalid", message: "Detecting a design system needs a repository." });
        return execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider: action.provider ?? settings.defaultAgent ?? "codex",
          streamId: stream.id,
          prompt: `Detect the design system in ${repositoryLabel(repository)}`,
          files: [],
          model: null,
          effort: null,
        });
      }
      case "add_design_tokens": {
        const stream = findStream(action.streamId);
        const repository = repositoryOf(stream.id);
        if (!repository)
          fail({ kind: "invalid", message: "Adding design tokens needs a repository." });
        if (!action.tokens.length) fail({ kind: "invalid", message: "No tokens to add." });
        return execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider: action.provider ?? settings.defaultAgent ?? "codex",
          streamId: stream.id,
          prompt: `Add design tokens to ${repositoryLabel(repository)}`,
          files: [],
          model: null,
          effort: null,
        });
      }
      case "set_up_preview": {
        const stream = findStream(action.streamId);
        const repository = repositoryOf(stream.id);
        if (!repository)
          fail({ kind: "invalid", message: "Setting up a preview needs a repository." });
        if (previewSetups.get(repository.id)?.working)
          fail({
            kind: "conflict",
            message: "An agent is already working out this repository's servers.",
          });
        const outcome = execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider: action.provider ?? settings.defaultAgent ?? "codex",
          streamId: stream.id,
          prompt: `Set up the Design tab servers for ${repositoryLabel(repository)}`,
          files: [],
          model: null,
          effort: null,
        });
        if (outcome.type !== "session_started") return outcome;
        previewSetups.set(repository.id, { sessionId: outcome.session.id, working: true });
        // Plays the agent: it finds three servers and asks to save them.
        setTimeout(() => {
          const m = mockSessions.find((item) => item.session.id === outcome.session.id);
          if (!m) return;
          const servers = [
            {
              name: "Web app",
              command:
                '([ -d node_modules ] || pnpm install) && PORT=$(python3 -c \'import socket;s=socket.socket();s.bind(("127.0.0.1",0));print(s.getsockname()[1]);s.close()\') && echo "MERGETRAY_PREVIEW_URL=http://localhost:$PORT" && exec pnpm dev:web --port "$PORT"',
              teardownCommand: "",
            },
            { name: "Docs", command: "pnpm dev:docs", teardownCommand: "" },
            {
              name: "iOS app",
              command:
                'xcodebuild -scheme App -destination id="$UDID" -derivedDataPath "$HOME/Library/Developer/Xcode/DerivedData/MergeTray-$MERGETRAY_STREAM_ID" build && xcrun simctl launch "$UDID" com.example.app && echo "MERGETRAY_PREVIEW_SIMULATOR=$UDID"',
              teardownCommand: 'xcrun simctl delete "MergeTray $MERGETRAY_STREAM_ID"',
            },
          ];
          m.approvals.push({
            id: crypto.randomUUID(),
            sessionId: m.session.id,
            turnId: m.session.currentTurnId ?? m.turns.at(-1)?.turnId ?? "turn",
            kind: "workflow_change",
            status: "pending",
            decision: null,
            request: {
              itemId: "preview-setup",
              command: servers.map((server) => `${server.name}:\n${server.command}`).join("\n\n"),
              cwd: null,
              reason: `Save ${String(servers.length)} preview servers for ${repositoryLabel(repository)}?`,
              permissions: null,
              configuration: {
                repository: repositoryLabel(repository),
                servers,
                previousServers: [],
              },
              path: null,
              copiedPath: null,
              questions: [],
            },
            createdAt: Date.now(),
            resolvedAt: null,
          });
          m.session.state = "waiting_for_approval";
          changed(m);
        }, 2500);
        return outcome;
      }
      case "save_preview_setup": {
        const repository = repositoryOf(action.streamId);
        const view = repositories.find((entry) => entry.repository.id === repository?.id);
        if (!view) fail({ kind: "invalid", message: "This stream has no repository." });
        switch (action.setup.kind) {
          case "command": {
            const only = view.servers.length === 1 ? view.servers[0]?.name : undefined;
            saveMockServers(view, [
              {
                name: only ?? "Preview",
                command: action.setup.command,
                teardownCommand: action.setup.teardownCommand,
                url: "",
              },
            ]);
            break;
          }
          case "servers":
            saveMockServers(view, action.setup.servers);
            break;
          case "unavailable":
            view.servers = [];
            view.repository.previewUnavailable = action.setup.reason.trim();
            break;
        }
        return { type: "repository_commands_saved", repository: { ...view.repository } };
      }
      case "edit_page_styles":
      case "create_sketch":
      case "rename_sketch":
      case "reorder_sketches":
      case "delete_sketch":
      case "open_sketch":
      case "edit_draft":
      case "undo_draft":
      case "stamp_draft_ids":
      case "convert_draft":
        return fail({ kind: "invalid", message: "The browser preview can't write files." });
      case "simulator_input": {
        const stream = findStream(action.streamId);
        const server = serversOf(stream.repositoryId).find((entry) => entry.id === action.serverId);
        if (
          !server ||
          !runningPreview(stream.id, server.id) ||
          !isMockSimulatorServer(server.command)
        )
          fail({ kind: "invalid", message: "This server isn't running in a simulator." });
        mockSimulatorInput(mockSimulatorUdid(previewKey(stream.id, server.id)), action.input);
        return { type: "simulator_input_sent", streamId: stream.id };
      }
      case "stop_preview": {
        const stream = findStream(action.streamId);
        for (const server of serversOf(stream.repositoryId)) {
          if (action.serverId !== null && action.serverId !== server.id) continue;
          const running = runningPreview(stream.id, server.id);
          if (running) execute({ type: "close_terminal", terminalId: running.session.id });
          if (previewOwnership.delete(previewKey(stream.id, server.id)))
            emit(actionId, stream, { type: "preview_stopped" }, now);
        }
        return { type: "preview_stopped", stream: { ...stream } };
      }
      case "close_terminal": {
        const terminal = terminals.find((t) => t.session.id === action.terminalId);
        if (terminal?.session.endedAt !== null)
          fail({ kind: "invalid", message: "This terminal has already ended." });
        terminal.session.endedAt = now;
        terminal.session.endReason = "closed";
        terminal.viewer?.({ type: "exited", code: null });
        return {
          type: "terminal_closed",
          stream: { ...findStream(terminal.session.streamId) },
          terminal: terminal.session,
        };
      }
      case "open_setup_terminal": {
        const { target } = action;
        const command =
          target.kind === "install_agent"
            ? {
                codex: "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
                claude_code: "curl -fsSL https://claude.ai/install.sh | bash",
                pi: "curl -fsSL https://pi.dev/install.sh | sh",
                antigravity: "curl -fsSL https://antigravity.google/cli/install.sh | bash",
              }[target.agent]
            : target.kind === "sign_in_agent"
              ? {
                  codex: "codex login",
                  claude_code: "claude auth login",
                  pi: "pi",
                  antigravity: "agy login",
                }[target.agent]
              : target.kind === "install_git"
                ? "xcode-select --install"
                : target.kind === "install_github_cli"
                  ? "brew install gh"
                  : "gh auth login";
        const session: TerminalSession = {
          id: crypto.randomUUID(),
          // A setup terminal belongs to no stream.
          streamId: "",
          environmentId: "",
          cwd: "/Users/demo",
          shell: "/bin/zsh",
          sessionId: null,
          startedAt: now,
          endedAt: null,
          exitCode: null,
          endReason: null,
        };
        const terminal: MockTerminal = {
          session,
          output: "",
          viewer: null,
          setupTarget: target,
        };
        terminals.unshift(terminal);
        terminalOutput(
          terminal,
          `Browser preview: this is a fake shell that echoes input.\r\n~ $ ${command}`,
        );
        return {
          type: "setup_terminal_opened",
          terminalId: session.id,
          target,
          command,
        };
      }
      case "close_setup_terminal": {
        const terminal = terminals.find((t) => t.session.id === action.terminalId);
        if (terminal?.session.endedAt !== null || terminal.session.streamId !== "")
          fail({ kind: "invalid", message: "This isn't a running setup terminal." });
        terminal.session.endedAt = now;
        terminal.session.endReason = "closed";
        terminal.viewer?.({ type: "exited", code: null });
        return { type: "setup_terminal_closed", terminalId: terminal.session.id };
      }
      case "start_session": {
        if (action.executionPolicy.kind !== "ordinary")
          fail({
            kind: "invalid",
            message: "Browser preview cannot enforce observation permissions.",
          });
        const stream = findStream(action.streamId);
        if (
          action.provider === "antigravity" &&
          stream.repositoryId !== null &&
          repositories.find(({ repository }) => repository.id === stream.repositoryId)?.repository
            .agentConfigTrusted !== true
        )
          fail({
            kind: "invalid",
            message:
              "Antigravity requires repository config trust. Change it in Settings → Repositories.",
          });
        if (action.prompt.trim() === "")
          fail({ kind: "invalid", message: "Write what you want Codex to do." });
        const [environment, environmentCreated] = ensureMockEnvironment(stream, now);
        const m: MockSession = {
          session: {
            id: crypto.randomUUID(),
            streamId: stream.id,
            environmentId: environment.id,
            provider: action.provider,
            providerThreadId: crypto.randomUUID(),
            title: action.prompt.trim().split("\n")[0]?.slice(0, 200) ?? "Session",
            brief: `You are working on a MergeTray stream: "${stream.title}".${stream.intent.trim() ? `\n\nIntent:\n${stream.intent.trim()}` : ""}\n\nWorkspace: ${environment.path} ${environment.kind === "standalone" ? "is this stream’s persistent working folder. This stream has no repository." : `is a git worktree on branch ${environment.branch}.`}`,
            state: "starting",
            stateDetail: null,
            currentTurnId: null,
            reviewedTurnId: null,
            endedAt: null,
            executionPolicy: { kind: "ordinary" },
            task: null,
            model:
              action.model === null
                ? DEFAULT_MODEL[action.provider]
                : action.provider === "claude_code"
                  ? claudeModel(action.model)
                  : action.model,
            approvalLevel:
              action.approvalLevel ??
              settings.approvalLevels.find((entry) => entry.provider === action.provider)?.level ??
              null,
            reasoningEffort: action.effort ?? (action.provider === "claude_code" ? null : "medium"),
            createdAt: now,
            updatedAt: now,
          },
          items: [],
          turns: [],
          approvals: [],
          taskResult: null,
          viewers: new Map(),
        };
        mockSessions.unshift(m);
        runTurn(m, promptWithFiles(action.prompt, action.files));
        // Plays MergeTray's naming pass: a short title replaces a long first line.
        // A first line that's already short is kept.
        const firstLine = m.session.title;
        setTimeout(() => {
          const words = firstLine.replace(/[.!?:;,]+$/, "").split(/\s+/);
          if (words.length <= 5) return;
          const shortened = words.slice(0, 5).join(" ");
          const title = shortened.charAt(0).toUpperCase() + shortened.slice(1);
          if (m.session.title !== firstLine) return;
          m.session.title = title;
          emit(null, stream, { type: "session_named", sessionId: m.session.id, title }, Date.now());
          changed(m);
        }, 1200);
        return {
          type: "session_started",
          stream: { ...stream },
          session: { ...m.session },
          environmentCreated,
        };
      }
      case "start_agent_task": {
        if (
          action.task.kind === "automation_task" ||
          action.task.kind === "local_review" ||
          action.task.kind === "address_comments" ||
          action.task.kind === "prepare_pull_request"
        )
          fail({
            kind: "invalid",
            message: "Stored tasks must launch through a workflow run.",
          });
        const number = action.task.number;
        const pull = mockPulls.find(
          (p) => p.streamId === action.streamId && p.snapshot.number === number,
        );
        if (!pull)
          fail({
            kind: "invalid",
            message: `#${String(action.task.number)} isn't one of this stream's pull requests.`,
          });
        const definition = structuredClone(taskDefinition(action.task));
        if (definition.executionPolicy.kind !== "ordinary")
          fail({
            kind: "invalid",
            message: "Browser preview cannot enforce observation permissions.",
          });
        if (definition.resultSchema !== null && action.provider !== "codex")
          fail({
            kind: "invalid",
            message: `Typed task results are supported only by Codex. ${SESSION_PROVIDERS[action.provider].name} structured output is not implemented.`,
          });
        const stream = findStream(action.streamId);
        const context = {
          pr_number: String(pull.snapshot.number),
          pr_url: pull.snapshot.url,
          pr_title: pull.snapshot.title,
          head_branch: pull.snapshot.headBranch,
          base_branch: pull.snapshot.baseBranch,
          stream_title: stream.title,
          stream_intent: stream.intent,
        };
        let prompt = definition.template.replace(
          /\{\{(.*?)\}\}/g,
          (_match: string, key: string) => {
            const parameter = taskCatalog.parameters.find((parameter) => parameter === key);
            if (!parameter)
              fail({ kind: "invalid", message: `Unknown template parameter: ${key}.` });
            return context[parameter];
          },
        );
        const reviews =
          (action.task.kind === "definition" ? action.task.purpose : action.task.kind) ===
          "address_review"
            ? mockSessions
                .filter(
                  (m) =>
                    m.session.streamId === stream.id &&
                    m.session.state === "idle" &&
                    m.session.endedAt === null &&
                    hasUnread(m) &&
                    reviewOf(m.session) === number,
                )
                .flatMap((session) => {
                  const turn = reviewTurn(session);
                  return turn === undefined ? [] : [{ session, turnId: turn.turnId }];
                })
            : [];
        for (const { session, turnId } of reviews) {
          const turns = session.turns
            .slice(
              session.turns.findIndex((turn) => turn.turnId === session.session.reviewedTurnId) + 1,
              session.turns.findIndex((turn) => turn.turnId === turnId) + 1,
            )
            .filter((turn) => turn.status === "completed");
          for (const record of session.items) {
            if (
              turns.some((turn) => turn.turnId === record.turnId) &&
              record.item.type === "agent_message" &&
              record.item.finalAnswer
            )
              prompt += `\n\nLocal review findings from ${session.session.provider} (session ${session.session.id}):\n${record.item.text}`;
          }
        }
        const task: AgentTask = {
          kind: "definition",
          number: action.task.number,
          definitionId: definition.id,
          purpose: action.task.kind === "definition" ? action.task.purpose : action.task.kind,
          snapshot: { definition, prompt },
          commentIds: [],
        };
        const sessionAction =
          task.purpose === "merge_base_branch" || task.purpose === "rebase_branch"
            ? "update_branch"
            : task.purpose;
        if (
          sessionAction === "automation_task" ||
          sessionAction === "local_review" ||
          sessionAction === "address_comments" ||
          sessionAction === "prepare_pull_request"
        )
          fail({ kind: "invalid", message: "This task needs its dedicated launch action." });
        const continued = continueTask(sessionAction, stream.id, action.provider, prompt, task);
        if (continued) {
          for (const { session, turnId } of reviews) session.session.reviewedTurnId = turnId;
          return continued;
        }
        // Unlike the core, the preview logs this start as a second action.
        const outcome = execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider: action.provider,
          streamId: action.streamId,
          prompt,
          files: [],
          model: null,
          effort: null,
        });
        if (outcome.type === "session_started") {
          for (const { session, turnId } of reviews) session.session.reviewedTurnId = turnId;
          const started = findMockSession(outcome.session.id);
          attachTask(started, task, definition);
          outcome.session = { ...started.session };
        }
        return outcome;
      }
      case "start_local_review": {
        const stream = findStream(action.streamId);
        if (stream.repositoryId === null)
          fail({ kind: "invalid", message: "Local review needs a repository." });
        const definition = taskCatalog.definitions.find(
          (task) => task.id === "00000000-0000-7000-8000-000000000005",
        );
        if (!definition) fail({ kind: "invalid", message: "Local review task is missing." });
        const prompt = definition.template
          .replaceAll("{{stream_title}}", stream.title)
          .replaceAll("{{stream_intent}}", stream.intent);
        const continued = continueTask("local_review", stream.id, action.provider, prompt, {
          kind: "local_review",
          previousReviewId: null,
          snapshot: { definition, prompt },
        });
        if (continued) return continued;
        const outcome = execute({
          type: "start_session",
          executionPolicy: definition.executionPolicy,
          provider: action.provider,
          streamId: action.streamId,
          prompt,
          files: [],
          model: null,
          effort: null,
        });
        if (outcome.type === "session_started") {
          const task: AgentTask = {
            kind: "local_review",
            previousReviewId: null,
            snapshot: { definition: structuredClone(definition), prompt },
          };
          const started = findMockSession(outcome.session.id);
          attachTask(started, task, definition);
          outcome.session = { ...started.session };
        }
        return outcome;
      }
      case "start_planning":
      case "start_stream_work":
      case "start_issue_work": {
        const link = links.find(
          (link) =>
            link.streamId === action.streamId &&
            link.role === "origin" &&
            link.source.kind === "github_issue",
        );
        if (action.type === "start_issue_work" && link?.source.kind !== "github_issue")
          fail({
            kind: "invalid",
            message: "This stream needs a linked GitHub issue to start issue work.",
          });
        const stream = findStream(action.streamId);
        if (action.type !== "start_planning" && stream.kind === "issue")
          fail({ kind: "invalid", message: ISSUES_PLAN });
        let prompt = `Work on ${stream.title}\n\n${stream.repositoryId === null ? "Carry out the stream's intent using this stream's working folder." : "Implement the stream's intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review."}`;
        if (action.type === "start_planning") {
          const opening =
            action.prompt.trim() === "" ? `Work on ${stream.title}` : action.prompt.trim();
          prompt = `${opening}\n\nPlan this stream. Research the code, then write a concise approach and verification plan in the context doc with edit_context (naming key files, or recommending against the change if it isn't worth doing). Don't edit repository files or start building.`;
        }
        if (action.type === "start_issue_work" && link?.source.kind === "github_issue") {
          const { issue, snapshot } = link.source;
          const reference = `${issue.repo.owner}/${issue.repo.name}#${String(issue.number)}`;
          prompt = `Implement ${reference} (${snapshot.url}). Follow the repository instructions, run the relevant checks, and leave your changes uncommitted for review.`;
        }
        const files = action.type === "start_planning" ? action.files : [];
        const continued = continueTask(
          action.type === "start_issue_work" ? "issue_work" : "stream_work",
          stream.id,
          action.provider,
          prompt,
          null,
          action.model ?? null,
          action.effort ?? null,
          action.approvalLevel,
          files,
        );
        const settlePlanning = (outcome: ActionOutcome) => {
          if (action.type !== "start_planning") {
            if (isPlanning(stream.id))
              streamWorkflows.set(stream.id, { template: "deliver", stage: "implement" });
          } else if (outcome.type === "session_started" || outcome.type === "session_updated") {
            planningSessions.add(outcome.session.id);
          }
          return outcome;
        };
        if (continued) return settlePlanning(continued);
        if (action.type !== "start_planning") attachedMock.build(stream.id);
        const started = execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider: action.provider,
          streamId: action.streamId,
          prompt,
          files,
          model: action.model ?? null,
          ...(action.approvalLevel === undefined ? {} : { approvalLevel: action.approvalLevel }),
          effort: action.effort ?? null,
        });
        return settlePlanning(started);
      }
      case "start_delivery": {
        // As in the core: a Delivery sub-stream takes the Issue's title (as
        // "BUILD: …"), repository and plan, and builds there.
        const issue = findStream(action.streamId);
        if (issue.kind !== "issue")
          fail({ kind: "invalid", message: "Only an Issue builds in a new Delivery sub-stream." });
        const name = issue.title === "Untitled stream" ? firstLine(issue.intent) : issue.title;
        if (name === "")
          fail({ kind: "invalid", message: "Add a title or context before building." });
        const created = execute({
          type: "create_stream",
          title: Array.from(`BUILD: ${name}`).slice(0, 200).join(""),
          intent: issue.intent,
          repositoryId: issue.repositoryId,
          parentId: issue.id,
          source: null,
          localCheckout: false,
          kind: "delivery",
        });
        if (created.type !== "stream_created")
          fail({ kind: "invalid", message: "Unexpected create stream result." });
        return execute({
          type: "start_stream_work",
          streamId: created.stream.id,
          provider: action.provider,
          rows: 0,
          cols: 0,
          model: action.model,
          effort: action.effort,
          ...(action.approvalLevel === undefined ? {} : { approvalLevel: action.approvalLevel }),
        });
      }
      case "respond_to_issue_comment": {
        const stream = findStream(action.streamId);
        const link = links.find(
          (candidate) => candidate.id === action.linkId && candidate.streamId === stream.id,
        );
        if (link?.source.kind !== "github_issue")
          fail({ kind: "invalid", message: "That issue comment isn't linked to this stream." });
        const comment = link.source.snapshot.comments.find(
          (candidate) => candidate.id === action.commentId,
        );
        if (comment === undefined)
          fail({ kind: "invalid", message: "That issue comment isn't linked to this stream." });
        const author = comment.author ?? "ghost";
        const { issue } = link.source;
        const linkLine = comment.url === null ? "" : `\n\nComment: ${comment.url}`;
        const prompt = `Respond to @${author}'s comment on ${issue.repo.owner}/${issue.repo.name}#${String(issue.number)}.\n\n${comment.body.trim()}${linkLine}`;
        return execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider: action.provider ?? settings.defaultAgent ?? "codex",
          streamId: stream.id,
          prompt,
          files: [],
          model: null,
          effort: null,
          ...(action.approvalLevel === undefined ? {} : { approvalLevel: action.approvalLevel }),
        });
      }
      case "suggest_session_follow_up": {
        const m = findMockSession(action.sessionId);
        return {
          type: "session_suggestion",
          sessionId: action.sessionId,
          turnId: action.turnId,
          // The website's demo suggests nothing: the hint would change the
          // composer's height as the session goes idle and busy.
          text:
            m.session.state === "idle" && !WEBSITE_DEMO
              ? "Compare the approaches before implementing."
              : null,
        };
      }
      case "retry_session":
        return execute({
          ...action,
          type: "send_follow_up",
          text: "Continue where you left off.",
          files: [],
        });
      case "send_follow_up": {
        const m = findMockSession(action.sessionId);
        if (isActiveSession(m.session))
          fail({ kind: "conflict", message: "Codex is still working on this session." });
        m.session.endedAt = null;
        if (action.model !== null)
          m.session.model =
            m.session.provider === "claude_code" ? claudeModel(action.model) : action.model;
        if (action.effort !== null) m.session.reasoningEffort = action.effort;
        if (action.approvalLevel !== undefined) m.session.approvalLevel = action.approvalLevel;
        runTurn(m, promptText(action.text, action.files));
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "re_review_pull_request": {
        const m = findMockSession(action.sessionId);
        const task = m.session.task;
        const pr = mockPulls.find((p) => p.streamId === m.session.streamId);
        if (!pr) fail({ kind: "invalid", message: "This review has no pull request." });
        if (
          task?.kind !== "definition" ||
          task.purpose !== "review_pull_request" ||
          task.number !== pr.snapshot.number
        )
          fail({ kind: "invalid", message: "This session is not a local pull request review." });
        return execute({
          type: "send_follow_up",
          sessionId: action.sessionId,
          text: `Re-review #${String(pr.snapshot.number)}. Check previous findings and look for new issues.`,
          files: [],
          model: null,
          effort: null,
        });
      }
      case "cancel_refill_resume": {
        const m = findMockSession(action.sessionId);
        if (!refillResumes.delete(action.sessionId))
          return fail({ kind: "invalid", message: "No automatic resume is scheduled." });
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "resume_after_refill":
        return fail({
          kind: "invalid",
          message: "Only the automation runner can take this action.",
        });
      case "cancel_event_watch": {
        const m = findMockSession(action.sessionId);
        if (!eventWatches.delete(action.sessionId))
          return fail({ kind: "invalid", message: "This session isn't watching anything." });
        changed(m);
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "watch_events":
        return fail({
          kind: "invalid",
          message: "Only an agent can watch events, for its own session.",
        });
      case "fire_event_watch":
        return fail({
          kind: "invalid",
          message: "Only the automation runner can take this action.",
        });
      case "steer_session": {
        const m = findMockSession(action.sessionId);
        if (!isActiveSession(m.session))
          fail({ kind: "invalid", message: "This session has no active turn to steer." });
        // Like the core, a spoken steer Antigravity can't take waits for his next turn.
        if (m.session.provider === "antigravity" && action.spoken === true) {
          const list = queuedMessages.get(action.sessionId) ?? [];
          const messageId = `queued-${String(Date.now())}-${String(list.length + 1)}`;
          list.push({
            id: messageId,
            text: action.text.trim(),
            files: [...action.files],
            sendError: null,
            createdAt: now,
          });
          queuedMessages.set(action.sessionId, list);
          changed(m);
          return {
            type: "session_message_queued",
            stream: { ...findStream(m.session.streamId) },
            session: { ...m.session },
            messageId,
          };
        }
        if (m.session.provider === "antigravity")
          fail({
            kind: "invalid",
            message:
              "Antigravity doesn't support steering mid-turn. Queue the message for the next turn instead.",
          });
        const turnId = m.session.currentTurnId;
        if (turnId !== null)
          addItem(m, turnId, { type: "user_message", text: promptText(action.text, action.files) });
        // In the website's demo, a visitor steering the agent hears back from it.
        if (WEBSITE_DEMO && turnId !== null) {
          setTimeout(() => {
            addItem(m, turnId, { type: "agent_message", text: demoReply(), finalAnswer: false });
            changed(m);
          }, 900);
        }
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "queue_session_message": {
        const m = findMockSession(action.sessionId);
        if (!isActiveSession(m.session))
          fail({
            kind: "invalid",
            message: "This session has no active turn; send a follow-up instead.",
          });
        const list = queuedMessages.get(action.sessionId) ?? [];
        const messageId = `queued-${String(Date.now())}-${String(list.length + 1)}`;
        list.push({
          id: messageId,
          text: action.text.trim(),
          files: [...action.files],
          sendError: null,
          createdAt: now,
        });
        queuedMessages.set(action.sessionId, list);
        changed(m);
        return {
          type: "session_message_queued",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
          messageId,
        };
      }
      case "cancel_queued_message": {
        const m = findMockSession(action.sessionId);
        const list = queuedMessages.get(action.sessionId) ?? [];
        const next = list.filter((entry) => entry.id !== action.messageId);
        if (next.length === list.length)
          fail({
            kind: "invalid",
            message: "That queued message was already sent or removed.",
          });
        if (next.length === 0) queuedMessages.delete(action.sessionId);
        else queuedMessages.set(action.sessionId, next);
        changed(m);
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "send_queued_message": {
        const m = findMockSession(action.sessionId);
        if (isActiveSession(m.session) || m.session.endedAt !== null)
          fail({ kind: "invalid", message: "This session is not ready for a queued message." });
        const list = queuedMessages.get(action.sessionId) ?? [];
        const sent = list.find((entry) => entry.id === action.messageId);
        if (!sent)
          return fail({
            kind: "invalid",
            message: "That queued message was already sent or removed.",
          });
        queuedMessages.set(
          action.sessionId,
          list.filter((entry) => entry !== sent),
        );
        runTurn(m, promptWithFiles(sent.text, sent.files));
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "interrupt_session": {
        const m = findMockSession(action.sessionId);
        const turn = m.turns.find((t) => t.turnId === m.session.currentTurnId);
        if (turn) {
          if (m.taskResult?.status === "pending") {
            m.taskResult.status = "unsuccessful";
            m.taskResult.error = "The task turn was cancelled.";
          }
          turn.status = "interrupted";
          turn.completedAt = now;
        }
        for (const approval of m.approvals)
          if (approval.status === "pending") approval.status = "expired";
        m.session.state = "interrupted";
        m.session.currentTurnId = null;
        changed(m);
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "resolve_approval": {
        const m = mockSessions.find((candidate) =>
          candidate.approvals.some((a) => a.id === action.approvalId),
        );
        const approval = m?.approvals.find((a) => a.id === action.approvalId);
        if (!m || approval?.status !== "pending")
          fail({ kind: "invalid", message: "This request was already answered or has expired." });
        const accepted = action.decision !== "decline";
        approval.status = accepted ? "accepted" : "declined";
        approval.decision = action.decision;
        approval.resolvedAt = now;
        m.session.state = "working";
        changed(m);
        const proposal = previewSetupProposal(approval.request.configuration);
        if (approval.kind === "workflow_change" && proposal) {
          for (const [id, setup] of previewSetups)
            if (setup.sessionId === m.session.id)
              previewSetups.set(id, { sessionId: m.session.id, working: false });
          if (accepted)
            execute({
              type: "save_preview_setup",
              streamId: m.session.streamId,
              setup:
                proposal.kind === "servers"
                  ? {
                      kind: "servers",
                      servers: proposal.servers.map((server) => ({ ...server, url: "" })),
                    }
                  : { kind: "unavailable", reason: proposal.reason },
            });
          finishTurn(m, approval.turnId, accepted ? "Saved the servers." : "Not saved.");
          return {
            type: "session_updated",
            stream: { ...findStream(m.session.streamId) },
            session: { ...m.session },
          };
        }
        addItem(m, approval.turnId, {
          type: "command",
          command: approval.request.command ?? "",
          description: null,
          cwd: approval.request.cwd ?? "",
          status: accepted ? "completed" : "declined",
          exitCode: accepted ? 0 : null,
          output: accepted ? "Everything up-to-date" : "",
          outputTruncated: false,
        });
        finishTurn(m, approval.turnId, accepted ? "Done." : "Command declined.");
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "answer_session_question": {
        const m = mockSessions.find((candidate) =>
          candidate.approvals.some((a) => a.id === action.approvalId),
        );
        const question = m?.approvals.find((a) => a.id === action.approvalId);
        if (!m || question?.status !== "pending" || question.kind !== "question")
          fail({ kind: "invalid", message: "This question was already answered or has expired." });
        question.status = "accepted";
        question.resolvedAt = now;
        m.session.state = "working";
        changed(m);
        finishTurn(m, question.turnId, Object.values(action.answers).flat().join(", "));
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "set_sources_read": {
        const stream = findStream(action.streamId);
        let updated = 0;
        for (const source of action.sources) {
          const key = JSON.stringify(source);
          if (action.read) {
            if (!readMarks.has(key)) {
              readMarks.add(key);
              updated += 1;
            }
          } else if (readMarks.delete(key)) {
            updated += 1;
          }
        }
        for (const m of mockSessions.filter((m) => m.session.streamId === stream.id)) changed(m);
        return { type: "sources_read_changed", stream: { ...stream }, updated };
      }
      case "mark_session_reviewed": {
        const m = findMockSession(action.sessionId);
        m.session.reviewedTurnId = reviewTurn(m)?.turnId ?? null;
        for (const source of readingSources(m.session.streamId)) {
          if (source.type === "session_output" && source.sessionId === m.session.id)
            readMarks.add(JSON.stringify(source));
        }
        changed(m);
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "end_session": {
        const m = findMockSession(action.sessionId);
        if (isActiveSession(m.session))
          fail({ kind: "invalid", message: "Codex is still working. Interrupt it first." });
        m.session.endedAt = now;
        changed(m);
        return {
          type: "session_updated",
          stream: { ...findStream(m.session.streamId) },
          session: { ...m.session },
        };
      }
      case "prepare_pull_request": {
        const stream = findStream(action.streamId);
        if (stream.repositoryId === null)
          fail({
            kind: "invalid",
            message: "This stream has no repository to prepare a pull request in.",
          });
        const existing = mockPullRequest(stream.id);
        if (existing !== null && existing.snapshot.state !== "closed")
          fail({
            kind: "invalid",
            message: `This stream already has pull request #${String(existing.snapshot.number)}.`,
          });
        const provider: SessionProvider = action.provider ?? settings.defaultAgent ?? "codex";
        const prompt =
          "Draft a pull request for this branch: inspect the changes and the PR template, then return the title and description. Don't run checks or edit files.";
        const outcome = execute({
          type: "start_session",
          executionPolicy: { kind: "ordinary" },
          provider,
          streamId: action.streamId,
          prompt,
          files: [],
          model: action.model ?? null,
          effort: action.effort ?? null,
        });
        if (outcome.type === "session_started") {
          const started = findMockSession(outcome.session.id);
          const definition = {
            id: `prepare-pr-${outcome.session.id}`,
            name: "Prepare PR",
            revision: 1,
            template: prompt,
            plainText: true,
            parameters: [],
            executionPolicy: { kind: "ordinary" as const },
            resultSchema: null,
          };
          const task: AgentTask = {
            kind: "prepare_pull_request",
            snapshot: { definition, prompt },
          };
          attachTask(started, task, definition);
          outcome.session = { ...started.session };
          const sessionId = outcome.session.id;
          pullRequestPreparations.set(stream.id, {
            sessionId,
            provider,
            status: "running",
            draft: null,
            error: null,
          });
          setTimeout(() => {
            const current = pullRequestPreparations.get(stream.id);
            if (current?.sessionId !== sessionId) return;
            const streamLinks = links.filter((link) => link.streamId === stream.id);
            const issue = streamLinks.find((link) => link.source.kind === "github_issue");
            const closes =
              issue?.source.kind === "github_issue"
                ? `\n\nCloses ${issue.source.issue.repo.owner}/${issue.source.issue.repo.name}#${String(issue.source.issue.number)}`
                : "";
            pullRequestPreparations.set(stream.id, {
              sessionId,
              provider,
              status: "ready",
              draft: {
                title: stream.title,
                body: `## Summary\nPrepared following repository instructions and PR template.\n\n## Testing\n- Ran repository checks in the stream worktree.${closes}`,
              },
              error: null,
            });
            changed(started);
          }, 600);
        }
        return outcome;
      }
      case "create_pull_request":
        if (action.title.trim() === "")
          fail({ kind: "invalid", message: "Give the pull request a title." });
        {
          // Like the core: push the branch, open the pull request, attach it.
          const stream = findStream(action.streamId);
          const branch = environments.get(stream.id)?.branch;
          const template = mockPulls[0];
          if (branch === undefined || template === undefined)
            return fail({ kind: "invalid", message: "This stream has no worktree branch." });
          if (openPull(stream.id) !== undefined)
            return fail({ kind: "invalid", message: "This stream already has a pull request." });
          const number = Math.max(...mockPulls.map((p) => p.snapshot.number)) + 1;
          const created: PullRequest = {
            id: crypto.randomUUID(),
            streamId: stream.id,
            repo: template.repo,
            fetchedAt: now,
            createdAt: now,
            snapshot: {
              ...template.snapshot,
              number,
              title: action.title.trim(),
              body: action.body,
              url: `https://github.com/acme/widgets/pull/${String(number)}`,
              state: "open",
              isDraft: action.draft,
              inMergeQueue: false,
              mergeQueueEnabled: false,
              headBranch: branch,
              // Yours and not reviewed yet, whatever the template PR was.
              author: "you",
              viewerIsAuthor: true,
              reviewRequestedFromViewer: false,
              viewerReview: null,
              viewerReviewedCommit: null,
              reviewDecision: "review_required",
              approvedBy: [],
              changesRequestedBy: [],
              changesRequestedOn: [],
              changesRequestedAt: [],
              reviewRequestedFrom: [],
              reviewRequestedFromBots: [],
              commentedBy: [],
              reviewThreads: [],
              unresolvedThreads: 0,
              timeline: [],
            },
          };
          mockPulls.push(created);
          makeDelivery(actionId, stream, now);
          return {
            type: "pull_request_recorded",
            stream: { ...stream },
            pullRequest: created,
            changes: [],
          };
        }
      case "attach_pull_request":
      case "link_pull_request":
      case "track_pull_request":
        fail({ kind: "source", message: "Browser preview can't reach GitHub." });
      // falls through: fail() never returns
      case "refresh_pull_request": {
        const pr = mockPulls.find((p) => p.id === action.pullRequestId);
        if (!pr) fail({ kind: "not_found", message: "Pull request not found" });
        pr.fetchedAt = now;
        return {
          type: "pull_request_recorded",
          stream: { ...findStream(pr.streamId) },
          pullRequest: { ...pr },
          changes: [],
        };
      }
      case "admit_workflow_run":
      case "expire_workflow":
      case "expire_workflow_run":
      case "advance_workflow_run":
      case "advance_stream_run":
        return fail({
          kind: "invalid",
          message: "Only the automation runner can take this action.",
        });
      case "attach_workflow": {
        const stream = findStream(action.streamId);
        return {
          type: "stream_run_updated",
          run: attachedMock.attach(stream.id, action.workflowId),
        };
      }
      case "continue_stream_run": {
        const run = attachedMock.continue(action.runId, action.visit, action.choice);
        const stage =
          run.cursor == null ? undefined : run.definition.attached?.nodes[run.cursor]?.stage;
        if (
          action.choice.kind === "move" &&
          streamWorkflows.get(run.streamId)?.stage === "findings" &&
          (stage === "build" || stage === "local_review")
        ) {
          streamWorkflows.set(run.streamId, { template: "deliver", stage: "implement" });
        } else if (action.choice.kind === "move" && run.cursor === "planning") {
          streamWorkflows.set(run.streamId, { template: "deliver", stage: "planning" });
        } else if (
          (action.choice.kind === "move" || run.steps[0]?.port !== null) &&
          isPlanning(run.streamId) &&
          run.cursor !== "planning"
        ) {
          streamWorkflows.set(run.streamId, { template: "deliver", stage: "implement" });
        }
        return { type: "stream_run_updated", run };
      }
      case "stop_stream_run":
        return { type: "stream_run_updated", run: attachedMock.stop(action.runId) };
      case "set_repository_workflow": {
        const repository = repositories.find(
          (view) => view.repository.id === action.repositoryId,
        )?.repository;
        if (!repository) fail({ kind: "not_found", message: "Repository not found." });
        attachedMock.setDefault(action.repositoryId, action.workflowId, action.kind);
        return { type: "repository_workflow_set", repository: { ...repository } };
      }
      case "approve_workflow":
        return {
          type: "workflow_saved",
          workflow: attachedMock.approve(action.workflowId, action.revision),
        };
      case "copy_workflow":
        return { type: "workflow_saved", workflow: attachedMock.copy(action.workflowId) };
      case "create_attached_workflow":
        return { type: "workflow_saved", workflow: attachedMock.create() };
      case "import_workflow": {
        const text = action.yaml.trim();
        if (text === "")
          return fail({ kind: "invalid", message: "Paste or choose workflow YAML to import." });
        const exported = mockExportedWorkflows.get(text);
        if (exported !== undefined) {
          const definition: WorkflowDefinition = {
            ...structuredClone(exported),
            id: crypto.randomUUID(),
            repositoryIds: [],
          };
          const workflow =
            definition.attached !== undefined
              ? attachedMock.importDraft(definition)
              : workflowsMock.importDraft(definition, now);
          return { type: "workflow_saved", workflow };
        }
        const nameMatch = /^name:\s*(.+)$/m.exec(text);
        const name = nameMatch?.[1]?.trim().replace(/^["']|["']$/g, "") ?? "";
        if (!/^version:\s*1\b/m.test(text) || name === "") {
          return fail({ kind: "invalid", message: "Invalid workflow YAML." });
        }
        const workflow = attachedMock.importDraft({
          id: crypto.randomUUID(),
          name,
          repositoryIds: [],
          target: { kind: "trigger_stream" },
          failurePolicy: "keep_enabled",
          memoryEnabled: false,
          requiresReview: false,
          attached: {
            start: "planning",
            nodes: {
              planning: {
                stage: "planning",
                startsStage: true,
                automatic: false,
                whileChanged: false,
                timeLimitMinutes: null,
              },
            },
            loops: {},
            stateActions: [],
          },
          nodes: [{ id: "planning", label: "Planning", body: { kind: "planning" } }],
          edges: [],
        });
        return { type: "workflow_saved", workflow };
      }
      case "save_shared_node":
        return {
          type: "shared_node_saved",
          node: workflowsMock.saveSharedNode(
            action.nodeId,
            action.expectedRevision,
            action.settings,
            now,
          ),
          updatedWorkflows: [],
        };
      case "archive_shared_node":
        return {
          type: "shared_node_archived",
          node: workflowsMock.archiveSharedNode(action.nodeId, now),
        };
      case "create_trigger":
      case "edit_trigger":
      case "delete_trigger":
      case "save_trigger_source":
      case "enable_trigger_source":
      case "pause_trigger_source":
      case "delete_trigger_source":
        return triggersMock.handle(action, now);
      case "start_workflow_in_stream": {
        const workflow = workflowsMock.get(action.workflowId).workflow;
        const addressing = workflow.definition.nodes.some(
          (node) =>
            node.body.kind === "trigger" &&
            node.body.source.kind === "person_started" &&
            node.body.source.rule === "local_comments_open",
        );
        if (addressing) {
          const comments = mockComments(action.streamId).filter(
            (comment) => comment.status === "open",
          );
          const ids = action.commentIds ?? comments.map((comment) => comment.id);
          if (
            comments.length === 0 ||
            ids.some((id) => !comments.some((comment) => comment.id === id))
          )
            return fail({
              kind: "invalid",
              message: "The selected comments are no longer open in this stream.",
            });
          const outcome = workflowsMock.handle({ ...action, commentIds: ids }, now);
          previewAddress(action.streamId, action.provider, ids);
          return outcome;
        }
        const reviewing = workflow.definition.nodes.some(
          (node) =>
            node.body.kind === "trigger" &&
            node.body.source.kind === "person_started" &&
            (node.body.source.rule === "local_review_available" ||
              node.body.source.rule === "local_re_review_available"),
        );
        if (reviewing) {
          const outcome = workflowsMock.handle(action, now);
          previewLocalReview(action.streamId, action.provider);
          return outcome;
        }
        return workflowsMock.handle(action, now);
      }
      case "edit_workflow":
        if (attachedMock.has(action.definition.id))
          return {
            type: "workflow_saved",
            workflow: attachedMock.edit(action.definition, action.expectedRevision),
          };
        return workflowsMock.handle(action, now);
      case "archive_workflow":
        if (attachedMock.has(action.workflowId))
          return {
            type: "workflow_saved",
            workflow: attachedMock.archive(
              action.workflowId,
              repositories.map((view) => view.repository.id),
              handoffFrom,
            ),
          };
        return workflowsMock.handle(action, now);
      case "create_workflow":
      case "enable_workflow":
      case "pause_workflow":
      case "delete_workflow_memory":
      case "run_workflow_now":
      case "retry_workflow_run":
      case "cancel_workflow_run":
      case "answer_workflow_review":
      case "review_workflow_run":
        return workflowsMock.handle(action, now);
      case "receive_external_event":
        return fail({
          kind: "invalid",
          message: "Only a trigger's source can record an external event.",
        });
      case "delete_task_definition":
      case "comment_on_pull_request":
      case "post_agent_review":
      case "address_pull_request_comments":
        return fail({ kind: "invalid", message: "This action requires the native core." });
      case "set_pull_request_task": {
        // Approximation: any change on "GitHub" since it loaded refuses the tick.
        const stream = findStream(action.streamId);
        const pr = streamPull(stream.id);
        if (pr === undefined)
          return fail({ kind: "invalid", message: "This stream has no pull request." });
        const snapshot = pr.snapshot;
        const item =
          action.commentId === null
            ? undefined
            : snapshot.timeline.find((entry) => entry.id === action.commentId);
        const comment =
          action.commentId === null
            ? undefined
            : snapshot.reviewThreads
                .flatMap((thread) => thread.threadComments)
                .find((entry) => entry.id === action.commentId);
        const target = action.commentId === null ? snapshot : (item ?? comment);
        if (target === undefined)
          return fail({
            kind: "invalid",
            message: "That comment isn't there. Refresh and try again.",
          });
        if (target.viewerEdit?.allowed !== true)
          return fail({
            kind: "invalid",
            message: target.viewerEdit?.reason ?? "GitHub doesn't let you edit it.",
          });
        if (target.body !== action.fromBody)
          return fail({
            kind: "invalid",
            message:
              "That checklist changed on GitHub since it loaded, so the box wasn't changed. Try again on the latest version.",
          });
        target.body = setTask(target.body, action.index, action.checked) ?? target.body;
        for (const thread of snapshot.reviewThreads)
          if (thread.threadComments[0]?.id === action.commentId) thread.body = target.body;
        snapshot.updatedAt = new Date(now).toISOString();
        pr.fetchedAt = now;
        return {
          type: "pull_request_recorded",
          stream: { ...stream },
          pullRequest: { ...pr, snapshot: { ...snapshot } },
          changes: [],
        };
      }
      case "edit_pull_request":
      case "mark_pull_request_ready":
      case "close_pull_request":
      case "reopen_pull_request": {
        const stream = findStream(action.streamId);
        const pr =
          action.type === "close_pull_request" || action.type === "mark_pull_request_ready"
            ? openPull(stream.id)
            : streamPull(stream.id);
        if (pr === undefined)
          return fail({ kind: "invalid", message: "This stream has no pull request." });
        const snapshot = pr.snapshot;
        const number = String(snapshot.number);
        if (action.type === "edit_pull_request") {
          if (action.title.trim() === "")
            fail({ kind: "invalid", message: "Give the pull request a title." });
          if (snapshot.title !== action.fromTitle || snapshot.body !== action.fromBody)
            fail({
              kind: "invalid",
              message:
                "The description changed on GitHub since you started editing, so your edit wasn't saved. Refresh to see GitHub's version, then edit again.",
            });
          snapshot.title = action.title.trim();
          snapshot.body = action.body;
        } else if (action.type === "mark_pull_request_ready") {
          if (!snapshot.isDraft) fail({ kind: "invalid", message: `#${number} isn't a draft.` });
          snapshot.isDraft = false;
        } else if (action.type === "close_pull_request") {
          snapshot.state = "closed";
          snapshot.closedAt = new Date(now).toISOString();
        } else {
          if (snapshot.state !== "closed")
            fail({ kind: "invalid", message: `#${number} isn't closed.` });
          snapshot.state = "open";
          snapshot.closedAt = null;
        }
        snapshot.updatedAt = new Date(now).toISOString();
        pr.fetchedAt = now;
        return {
          type: "pull_request_recorded",
          stream: { ...stream },
          pullRequest: { ...pr, snapshot: { ...snapshot } },
          changes: [],
        };
      }
      case "update_pull_request": {
        // The preview commits what's here; pushing is the native app's.
        const stream = findStream(action.streamId);
        const pr = openPull(stream.id);
        const checkout = environments.get(stream.id);
        if (pr === undefined || checkout === undefined)
          return fail({ kind: "invalid", message: "This stream has no open pull request." });
        const files = mockCode(checkout, { type: "uncommitted" }, null).files;
        let head = unpublishedHeads.get(stream.id);
        if (files.length > 0) {
          if (action.title.trim() === "")
            return fail({ kind: "invalid", message: "Give the commit a message." });
          head =
            changeMockCode(checkout, {
              type: "commit_changes",
              streamId: stream.id,
              paths: files.map((file) => file.path),
              title: action.title,
              body: action.body,
              staged: false,
            }) ?? undefined;
        }
        if (!head)
          return fail({
            kind: "invalid",
            message: `Nothing to push: #${String(pr.snapshot.number)} already has your latest commit.`,
          });
        pr.snapshot.headSha = head;
        unpublishedHeads.delete(stream.id);
        const replies = waitingToPost(mockComments(stream.id)).filter((comment) =>
          action.replyCommentIds.includes(comment.id),
        );
        if (replies.length > 0) {
          postToGithub(pr.snapshot, replies);
          emit(
            actionId,
            stream,
            { type: "review_comments_synced_to_github", count: replies.length },
            now,
          );
        }
        return {
          type: "pull_request_updated",
          stream: { ...stream },
          pullRequest: { ...pr },
          repliesError: null,
        };
      }
      case "push_pull_request":
        return fail({
          kind: "source",
          message: "Browser preview can't push a branch.",
          detail: "Pushing requires the native app.",
        });
      case "save_workflow_memory":
        return fail({ kind: "invalid", message: "Only a workflow session can save memory." });
      case "start_building":
        return fail({
          kind: "invalid",
          message: "Only an agent working in this stream can start building it.",
        });
      case "set_attention": {
        const stream = findStream(action.streamId);
        const from = stream.attention;
        const shown = summarize(stream).effectiveAttention;
        const change = action.change;
        const until = change.state === "snoozed" ? change.until : null;
        if (until !== null && until <= now)
          fail({ kind: "invalid", message: "A snooze must end in the future." });
        const attention = change.state === "cancelled" ? "done" : change.state;
        const closing = attention === "done" && from !== "done";
        // Like the core: required sub-streams keep a stream open.
        const openWork = closing
          ? streams.filter(
              (s) =>
                s.parentId === stream.id && s.parentRelation === "work" && s.attention !== "done",
            ).length
          : 0;
        if (openWork > 0)
          fail({
            kind: "invalid",
            message:
              openWork === 1
                ? "1 sub-stream is still open. Finish or cancel it first."
                : `${String(openWork)} sub-streams are still open. Finish or cancel them first.`,
          });
        if (attention === "done") {
          // Like the core: closing stops everything still running in the stream.
          execute({
            type: "stop_preview",
            streamId: stream.id,
            serverId: null,
            teardownCommand: null,
          });
          for (const m of mockSessions) {
            if (m.session.streamId !== stream.id || m.session.endedAt !== null) continue;
            execute(
              isActiveSession(m.session)
                ? { type: "interrupt_session", sessionId: m.session.id }
                : { type: "end_session", sessionId: m.session.id },
            );
          }
          for (const terminal of terminals) {
            if (terminal.session.streamId === stream.id && terminal.session.endedAt === null)
              execute({ type: "close_terminal", terminalId: terminal.session.id });
          }
        }
        stream.attention = attention;
        if (attention !== "done") stream.closure = null;
        else if (from !== "done" || change.state === "cancelled")
          stream.closure = {
            reason: change.state === "cancelled" ? "cancelled" : "resolved",
            closedAt: now,
            closedBy: "human",
          };
        const scope =
          change.state === "snoozed"
            ? (change.scope ??
              (mockPulls.some((pull) => pull.streamId === stream.id) ? "stream" : "branch"))
            : null;
        stream.snoozedUntil = until;
        stream.snoozedAt = attention === "snoozed" ? now : null;
        stream.snoozeScope = scope;
        if (attention === "active") stream.wokenAt = now;
        stream.updatedAt = now;
        // Like the core: marking done retires a worktree that loses nothing.
        const environment = environments.get(stream.id);
        if (
          attention === "done" &&
          environment?.state === "active" &&
          !terminals.some((t) => t.session.streamId === stream.id && t.session.endedAt === null)
        ) {
          environment.state = "retired";
          environment.retiredAt = now;
        }
        emit(
          actionId,
          stream,
          {
            type: "attention_changed",
            from: from === "active" ? shown : from,
            to: attention,
            snoozedUntil: until,
            scope,
          },
          now,
        );
        if (closing) closeFinishedIssue(stream.parentId);
        return { type: "attention_set", stream: { ...stream } };
      }
    }
  });
}

/** Like the core: closing an Issue's last work archives it, as automation,
 * when a Delivery under it resolved and no session in it is busy. The Issue
 * is the nearest open ancestor, past any already done. */
function closeFinishedIssue(parentId: StreamId | null) {
  const seen = new Set<StreamId>();
  let parent = parentId === null ? undefined : streams.find((s) => s.id === parentId);
  while (parent?.attention === "done" && parent.parentId !== null && !seen.has(parent.id)) {
    seen.add(parent.id);
    const next = parent.parentId;
    parent = streams.find((s) => s.id === next);
  }
  if (parent?.kind !== "issue" || parent.attention === "done") return;
  const below: Stream[] = [];
  const queue = [parent.id];
  for (let id = queue.pop(); id !== undefined; id = queue.pop()) {
    for (const child of streams.filter((s) => s.parentId === id)) {
      below.push(child);
      queue.push(child.id);
    }
  }
  const shipped = below.some(
    (s) => s.kind === "delivery" && s.attention === "done" && s.closure?.reason === "resolved",
  );
  const open = below.some((s) => s.attention !== "done");
  const busy = mockSessions.some(
    (m) =>
      m.session.streamId === parent.id &&
      m.session.endedAt === null &&
      m.session.state !== "idle" &&
      m.session.state !== "interrupted" &&
      m.session.state !== "failed",
  );
  if (!shipped || open || busy) return;
  execute({ type: "set_attention", streamId: parent.id, change: { state: "done" } });
  if (parent.closure !== null) parent.closure = { ...parent.closure, closedBy: "automation" };
}

function seed() {
  if (new URLSearchParams(window.location.search).has("empty")) return;
  // The website's demo is MergeTray working on its own website.
  const repository = execute({
    type: "register_repository",
    path: WEBSITE_DEMO ? "/Users/demo/code/mergetray" : "/Users/demo/code/widgets",
  });
  if (repository.type !== "repository_registered") return;
  repository.repository.repo = WEBSITE_DEMO
    ? { owner: "mergetray", name: "mergetray" }
    : { owner: "acme", name: "widgets" };
  const repositoryId = repository.repository.id;
  const create = (
    title: string,
    intent: string,
    parentId: string | null,
    withRepository = true,
  ) => {
    const outcome = execute({
      type: "create_stream",
      title,
      intent,
      repositoryId: withRepository ? repositoryId : null,
      parentId,
      source: null,
      localCheckout: false,
    });
    return outcome.type === "stream_created" ? outcome.stream.id : "";
  };
  if (WEBSITE_DEMO) {
    // Nothing stands between a visitor and a reply: the repository's agent
    // config is trusted, and every agent is installed.
    execute({ type: "set_repository_agent_config_trust", repositoryId, trusted: true });
    mockAgents.codex = "/Users/demo/.local/bin/codex";
    mockAgents.pi = "/Users/demo/.local/bin/pi";
    // A small, calm world: this stream, and three that need you.
    seedTheirPullRequest(repositoryId, 36, "Faster session restore", "ana", true);
    create("Docs search", "Search across every guide in the docs.", null);
    create("Updates feed", "Publish release notes as an RSS feed.", null);
    workflowsMock.seed(repositoryId, Date.now());
    if (DEMO_SCENE === "plan") seedHomepagePlan(create);
    else if (DEMO_SCENE === "workflow") seedHomepageWorkflow(create);
    else if (DEMO_SCENE === "review") seedHomepageReview(create);
    else if (DEMO_SCENE === "build") seedHomepageBuild(create);
    else if (DEMO_SCENE === "pr") seedHomepagePullRequest(create);
    else seedHomepage(create);
    // Every scene's stream is on Semi-automatic (Streams and Workflows attach
    // it themselves, with their own run).
    if (
      DEMO_SCENE === "plan" ||
      DEMO_SCENE === "build" ||
      DEMO_SCENE === "review" ||
      DEMO_SCENE === "pr"
    ) {
      for (const stream of streams.filter((s) => s.title === "Homepage updates"))
        execute({
          type: "attach_workflow",
          streamId: stream.id,
          workflowId: SEMI_AUTOMATIC_WORKFLOW,
        });
    }
    return;
  }
  const checkout = create(
    "A smoother checkout",
    "Make it easier for new students to choose a package and finish booking.",
    null,
  );
  const compare = create(
    "Compare lesson packages",
    "Show packages side by side with total price.",
    checkout,
  );
  const keyboard = create(
    "Keyboard navigation",
    "Make the comparison usable without a mouse.",
    compare,
  );
  const recovery = create("Recover interrupted payments", "", checkout);
  execute({ type: "set_attention", streamId: recovery, change: { state: "done" } });
  create("Company story", "Figure out how to tell the company story on the site.", null, false);
  seedTheirPullRequest(repositoryId, 87, "Add gift cards", "ana", true);
  seedTheirPullRequest(repositoryId, 91, "Upgrade the date picker", "bo", false);
  const giftCards = mockPulls.find((pr) => pr.snapshot.number === 87);
  if (giftCards) {
    const holder = create("Gift cards working folder", "Try the gift cards branch locally.", null);
    const environment = attachMockLocalCheckout(findStream(holder), Date.now());
    environment.branch = giftCards.snapshot.headBranch;
  }
  // A stack with a quiet base and a follow-up that needs review.
  const base = mockPulls.find((pr) => pr.snapshot.number === 91);
  if (base) seedTheirPullRequest(repositoryId, 92, "Style the new date picker", "bo", true, base);
  seedActivity(checkout, compare, keyboard, recovery, create);
  seedTriggers(repositoryId);
  workflowsMock.seed(repositoryId, Date.now());
  // Seed shared nodes corresponding to shipped PR & review tasks (one-step workflows are retired).
  for (const [taskId, name, purpose] of [
    ["00000000-0000-7000-8000-000000000002", "Resolve merge conflicts", "resolve_merge_conflicts"],
    ["00000000-0000-7000-8000-000000000003", "Address review", "address_review"],
    ["00000000-0000-7000-8000-000000000004", "Fix failing checks", "fix_failing_checks"],
    ["00000000-0000-7000-8000-000000000001", "Review pull request", "review_pull_request"],
    ["00000000-0000-7000-8000-000000000005", "Agent review", "local_review"],
    ["00000000-0000-7000-8000-000000000006", "Merge base branch", "merge_base_branch"],
    ["00000000-0000-7000-8000-000000000007", "Rebase branch", "rebase_branch"],
  ] as const) {
    const task = taskCatalog.definitions.find((t) => t.id === taskId);
    if (task) {
      workflowsMock.saveSharedNode(
        null,
        null,
        {
          name,
          purpose,
          provider: null,
          model: null,
          effort: null,
          instructions: task.template,
          prompt: {
            plainText: task.plainText,
            parameters: task.parameters,
            resultSchema: task.resultSchema,
          },
          taskDefinitionId: null,
          executionPolicy: task.executionPolicy,
          resultSchema: null,
          outputs: [],
        },
        Date.now(),
      );
    }
  }
  const workflowResult = create(
    "Dependency audit result",
    "Review the dependency audit's findings.",
    null,
  );
  workflowsMock.seedResult(workflowResult, Date.now() - HOUR);
  const later = create("Offline trail notes", "", null);
  execute({
    type: "set_attention",
    streamId: later,
    change: { state: "snoozed", until: Date.now() + 3 * DAY, scope: null },
  });
  execute({
    type: "set_note",
    streamId: later,
    text: "Snoozed until the trail maps are licensed. Ask Dana on Monday.",
  });
}

/** A version of the Homepage stream's own context doc. */
const HOMEPAGE_CONTEXT = [
  "## Early guidance",
  "",
  "Replace the content in **How it works** on the home page, with a section for each of these:",
  "",
  "- **Streams:** everything in one place. Customizable, multi-screen layouts.",
  "- **The planning loop:** rich Markdown that people and agents both edit, threaded comments, and context from GitHub or Linear.",
  "- **Build:** an agent builds from the plan, or writes it as it goes, and leaves notes and checklists.",
  "- **The review loop:** another agent reviews the work before it's a pull request, a third addresses the findings, and it repeats until it's clean.",
  "- **The PR loop:** a generated description, a draft or ready pull request, and checks and comments synced back as threads.",
  "- **Workflows:** observe and control every step, or automate everything. Routines start streams from triggers.",
  "- **Bring your own harness:** you already pay for it.",
  "",
  "## Plan",
  "",
  "Keep the scroll spine. Seven beats, each with an eyebrow, a heading, a sentence or two, and a figure. Figures use the app's own labels and icons: **Needs you**, **Agent review**, **Blocking / Nit**, **Create draft PR**, **Manual / Semi-automatic / Teammate PR**.",
  "",
  "Streams shows the app itself: the browser mock, built into `/demo/` and embedded on the page.",
  "",
  "## Verification",
  "",
  "- [x] Walk every beat in dark and light",
  "- [x] Reduced motion shows each figure finished",
  "- [x] `./scripts/check.sh --lane website`",
  "- [ ] Full `./scripts/check.sh` before committing",
  "- [ ] Mobile layout",
].join("\n");

/** Moves a stream's workflow run to Open the pull request, as a person would on the graph. */
function moveRunToPullRequest(streamId: StreamId) {
  const run = attachedMock.view(streamId, repositoryOf(streamId)?.id ?? null).run;
  // The step that waits for you to open the pull request (Create PR).
  const node = run?.definition.nodes.find(
    (candidate) =>
      candidate.body.kind === "your_turn" && candidate.body.task === "open_pull_request",
  )?.id;
  if (run === null || node === undefined) return;
  execute({
    type: "continue_stream_run",
    runId: run.id,
    visit: run.visit,
    choice: { kind: "move", nodeId: node, agent: null, start: false },
  });
}

/**
 * The website's review scene (`?demo=review`): the Homepage stream's Sessions
 * and Code, on the real homepage.js diff. In view, the page posts
 * "mergetray-demo:play": an Agent review session leaves a Blocking and a Nit
 * comment on real lines, one at a time, then an Address comments session
 * fixes the first and answers the second.
 */
function seedHomepageReview(
  create: (title: string, intent: string, parentId: string | null) => string,
) {
  const id = create("Homepage updates", "Rewrite the home page's How it works.", null);
  writeStored("mergetray.view", `stream:${id}`);
  writeStored("mergetray.sidebar", "hidden");
  rememberTab(id, "code");
  const path = "apps/website/homepage.js";
  const files = parseUnifiedDiff(homepageDiff).filter((file) => file.path === path);
  setMockCodeChanges(id, files);
  const lineOf = (text: string) =>
    files
      .flatMap((file) => file.hunks.flatMap((hunk) => hunk.lines))
      .find((line) => line.text === text && line.newLine !== null)?.newLine ?? 1;
  const comments = mockComments(id);
  const start = (prompt: string) =>
    execute({
      type: "start_session",
      executionPolicy: { kind: "ordinary" },
      provider: "claude_code",
      streamId: id,
      prompt,
      files: [],
      model: null,
      effort: null,
    });
  // The build is done when the beat loads: one session, with its edit.
  const built = start("Build it from the plan.");
  scriptPreviewTurn(built, (m, turnId) => {
    addItem(m, turnId, {
      type: "file_change",
      status: "completed",
      changes: files.map((file) => ({
        path: file.path,
        kind: "update",
        additions: file.additions,
        deletions: file.deletions,
        diff: file.diff,
      })),
    });
    finishTurn(
      m,
      turnId,
      "Built it: the hero module is smaller, and the content below is in view.",
    );
  });
  const round = (
    kind: "review" | "address",
    sessionId: SessionId,
    turnId: string,
    commentIds: string[],
    previousReviewId: string | null,
  ): CodeReview => {
    const now = Date.now();
    const record: CodeReview = {
      id: crypto.randomUUID(),
      sessionId,
      turnId,
      snapshot: "a".repeat(40),
      head: "a".repeat(40),
      status: "running",
      reviewedFiles: [path],
      kind,
      commentIds,
      previousReviewId,
      verifiedCommentIds: [],
      findingCount: 0,
      detail: null,
      createdAt: now,
      finishedAt: null,
      commentsClearedAt: null,
    };
    addMockReview(id, record);
    return record;
  };
  const comment = (
    reviewer: SessionId,
    reviewId: string,
    severity: "blocking" | "nit",
    lineText: string,
    body: string,
  ): CodeComment => ({
    id: crypto.randomUUID(),
    path,
    side: "new",
    line: lineOf(lineText),
    lineText,
    anchor: null,
    author: { type: "agent", sessionId: reviewer },
    severity,
    reviewId,
    body,
    edited: false,
    status: "open",
    resolvedBy: null,
    fixingBy: null,
    createdAt: Date.now(),
    replies: [],
    github: null,
  });

  // Then a session addresses them; the panel follows it, as it does any new round.
  const address = (review: CodeReview, blocking: CodeComment, nit: CodeComment) => {
    const fixing = start("Address the review comments.");
    if (fixing.type !== "session_started" || fixing.session.currentTurnId === null) return;
    const fixer = fixing.session.id;
    const addressRound = round(
      "address",
      fixer,
      fixing.session.currentTurnId,
      [blocking.id, nit.id],
      review.id,
    );
    scriptPreviewTurn(fixing, (m, turnId) => {
      playTurn(
        m,
        turnId,
        [
          () => {
            blocking.fixingBy = fixer;
            addItem(m, turnId, {
              type: "tool_call",
              name: "Read",
              status: "completed",
              detail: path,
            });
          },
          () => {
            nit.replies.push({
              id: crypto.randomUUID(),
              author: { type: "agent", sessionId: fixer },
              body: "It scales the room around the module, and the comment above says how. Keeping the name.",
              edited: false,
              createdAt: Date.now(),
              githubCommentId: null,
              githubUrl: null,
              pendingSync: false,
            });
            nit.status = "wont_fix";
            nit.resolvedBy = { type: "agent", sessionId: fixer };
          },
          () => {
            addItem(m, turnId, {
              type: "file_change",
              status: "completed",
              changes: [{ path, kind: "update", additions: 2, deletions: 1, diff: null }],
            });
            blocking.fixingBy = null;
            blocking.status = "resolved";
            blocking.resolvedBy = { type: "agent", sessionId: fixer };
          },
          () => {
            addressRound.status = "completed";
            addressRound.finishedAt = Date.now();
            // The review is done: the workflow moves on to the pull request.
            setTimeout(() => {
              moveRunToPullRequest(id);
            }, 400);
            finishTurn(
              m,
              turnId,
              "Fixed the blocking one: `--closed-scale` is set before the first paint now, so the module no longer jumps. Kept `ROOM_SCALE` and said why in a reply.",
            );
          },
        ],
        1600,
      );
    });
  };

  // An agent review, in its own session: the panel follows it as it starts.
  const play = () => {
    const reviewing = start("Review the changes on this branch.");
    if (reviewing.type !== "session_started" || reviewing.session.currentTurnId === null) return;
    const reviewer = reviewing.session.id;
    const review = round("review", reviewer, reviewing.session.currentTurnId, [], null);
    const blocking = comment(
      reviewer,
      review.id,
      "blocking",
      '  host.style.setProperty("--closed-scale", String(MODULE_SCALE / ROOM_SCALE));',
      "`--closed-scale` is only set in `measure()`, after the first paint, so the module draws at full size for a frame and then jumps. Set it before the first paint.",
    );
    const nit = comment(
      reviewer,
      review.id,
      "nit",
      "const ROOM_SCALE = 0.8;",
      "This is the share of the canvas the module fills, not a scale. `MODULE_SHARE`?",
    );
    scriptPreviewTurn(reviewing, (m, turnId) => {
      playTurn(
        m,
        turnId,
        [
          () => {
            addItem(m, turnId, {
              type: "tool_call",
              name: "Read",
              status: "completed",
              detail: path,
            });
          },
          () => {
            blocking.createdAt = Date.now();
            comments.push(blocking);
            review.commentIds = [blocking.id];
            review.findingCount = 1;
          },
          () => {
            nit.createdAt = Date.now();
            comments.push(nit);
            review.commentIds = [blocking.id, nit.id];
            review.findingCount = 2;
          },
          () => {
            review.status = "completed";
            review.finishedAt = Date.now();
            finishTurn(m, turnId, "Two findings in homepage.js: one blocking, one nit.");
            setTimeout(() => {
              address(review, blocking, nit);
            }, 1500);
          },
        ],
        1600,
      );
    });
  };
  let played = false;
  window.addEventListener("message", (event: MessageEvent) => {
    if (event.data !== "mergetray-demo:play" || played) return;
    played = true;
    play();
  });
}

/** The Verification checklist, ticked off one item at a time by the build scene. */
const VERIFICATION = [
  "Hero module drawn smaller, with the content below in view",
  "Walk every beat in dark and light",
  "Reduced motion shows each figure finished",
  "`./scripts/check.sh --lane website`",
];
const verification = (done: number) =>
  VERIFICATION.map((item, i) => `- [${i < done ? "x" : " "}] ${item}`).join("\n");

/**
 * The website's build scene (`?demo=build`): the Homepage stream's Sessions and
 * Context. In view, the page posts "mergetray-demo:play": Claude Code builds
 * from the plan (the real website diff) and ticks off the Verification
 * checklist in the context doc as it goes. It ends idle, so a visitor can type.
 */
function seedHomepageBuild(
  create: (title: string, intent: string, parentId: string | null) => string,
) {
  const id = create("Homepage updates", "Rewrite the home page's How it works.", null);
  writeStored("mergetray.view", `stream:${id}`);
  writeStored("mergetray.sidebar", "hidden");
  rememberTab(id, "code");
  execute({
    type: "edit_context",
    streamId: id,
    baseRevision: contextMock.state(id).revision,
    markdown: HOMEPAGE_CONTEXT.replace(
      /## Verification[\s\S]*$/,
      `## Verification\n\n${verification(0)}`,
    ),
    reason: "",
  });
  // Some of the work is done already; the agent writes one small file next.
  const files = parseUnifiedDiff(homepageDiff);
  const written = files.filter((file) => /website\/(index\.html|style\.css)$/.test(file.path));
  const next = files.filter((file) => file.path === "apps/website/homepage.js");
  setMockCodeChanges(id, written);
  // Code shows a stream's worktree, so it needs one before the agent starts.
  execute({ type: "ensure_environment", streamId: id });
  let played = false;
  window.addEventListener("message", (event: MessageEvent) => {
    if (event.data !== "mergetray-demo:play" || played) return;
    played = true;
    const started = execute({
      type: "start_session",
      executionPolicy: { kind: "ordinary" },
      provider: "claude_code",
      streamId: id,
      prompt: "Make the hero module smaller, so the content below comes into view.",
      files: [],
      model: null,
      effort: null,
    });
    // About ten seconds: the file types out (Code types a changed file in
    // while an agent works), then a box is checked and a note left.
    const at = (ms: number, step: (m: MockSession, turnId: string) => void) => {
      setTimeout(() => {
        const m = mockSessions.find((candidate) => candidate.session.streamId === id);
        const turnId = m?.session.currentTurnId;
        if (m === undefined || turnId == null) return;
        step(m, turnId);
        changed(m);
      }, ms);
    };
    if (started.type !== "session_started") return;
    scriptPreviewTurn(started, () => {
      // The steps below play on their own clock.
    });
    // After Code's first look at the worktree (as the agent starts), so it
    // counts as new and types in at the next look, about two seconds on.
    at(2600, (m, turnId) => {
      setMockCodeChanges(id, [...next, ...written]);
      addItem(m, turnId, {
        type: "file_change",
        status: "completed",
        changes: next.map((file) => ({
          path: file.path,
          kind: "update",
          additions: file.additions,
          deletions: file.deletions,
          diff: file.diff,
        })),
      });
    });
    at(8600, (m) => {
      scrollContextTo("Verification");
      contextMock.agentEdit(
        findStream(id),
        m.session.id,
        "Verification",
        verification(1),
        `Checked: ${VERIFICATION[0] ?? ""}`,
        Date.now(),
      );
    });
    at(9400, (m) => {
      threadsMock.add(
        findStream(id),
        contextMock.state(id).revision,
        { actor: "agent", sessionId: m.session.id },
        null,
        "Verification",
        null,
        "`MODULE_SCALE` shrinks the drawing; `ROOM_SCALE` only trims the space around it. The fold math didn't need to change.",
        Date.now(),
      );
    });
    at(10000, (m, turnId) => {
      finishTurn(m, turnId, "The hero module is smaller, and the content below is in view.");
    });
  });
}

/** The pull request scene's description, as MergeTray writes it. */
const HOMEPAGE_PR_BODY = [
  "## Summary",
  "",
  "- Rewrites **How it works** as six beats on the scroll spine: Streams, Planning, Build, Reviews, Pull requests and Workflows.",
  "- Streams, Planning, Build, Reviews and Workflows embed the real app, on its browser mock, at `/demo/`.",
  "- Sticky tabs follow the beats, and the exploded module's parts link down to them.",
  "",
  "## Testing",
  "",
  "- `./scripts/check.sh --lane website`",
  "- Walked every beat in dark and light, with and without reduced motion.",
].join("\n");

/** CI's lanes, as the pull request's checks. */
const checksOf = (states: Record<string, "pending" | "passing" | "failing">) => {
  const runs = Object.entries(states).map(([name, state]) => ({
    name,
    state,
    url: `https://github.com/mergetray/mergetray/actions/runs/${name}`,
  }));
  const count = (state: string) => runs.filter((run) => run.state === state).length;
  return {
    state: count("failing") > 0 ? "failing" : count("pending") > 0 ? "pending" : "passing",
    passed: count("passing"),
    failed: count("failing"),
    pending: count("pending"),
    failing: runs.filter((run) => run.state === "failing").map((run) => run.name),
    runs,
  } as const;
};

/**
 * The website's pull request scene (`?demo=pr`): the Homepage updates
 * stream's Sessions and Pull Request, with the draft already open. In view,
 * the page posts "mergetray-demo:play": a check fails and a teammate's
 * comment syncs in, the session fixes both, and the pull request ends green,
 * approved and ready to merge.
 */
function seedHomepagePullRequest(
  create: (title: string, intent: string, parentId: string | null) => string,
) {
  const id = create("Homepage updates", "Rewrite the home page's How it works.", null);
  writeStored("mergetray.view", `stream:${id}`);
  writeStored("mergetray.sidebar", "hidden");
  rememberTab(id, "pull-request");
  const files = parseUnifiedDiff(homepageDiff);
  setMockCodeChanges(id, files);
  execute({ type: "ensure_environment", streamId: id });
  const lanes = ["website", "desktop", "rust", "licenses"] as const;
  const pull = () => mockPulls.find((candidate) => candidate.streamId === id);
  const update = (change: (snapshot: PullRequest["snapshot"]) => void) => {
    const pr = pull();
    if (!pr) return;
    change(pr.snapshot);
    pr.fetchedAt = Date.now();
    for (const listener of listeners) listener();
  };
  // Already open when the beat loads: a draft with its description, and the
  // session that opened it, so both panels are drawn before it scrolls in.
  execute({
    type: "create_pull_request",
    streamId: id,
    title: "Rewrite the home page's How it works",
    body: HOMEPAGE_PR_BODY,
    draft: true,
    commitRemaining: true,
  });
  update((snapshot) => {
    snapshot.url = `https://github.com/mergetray/mergetray/pull/${String(snapshot.number)}`;
    snapshot.additions = files.reduce((sum, file) => sum + file.additions, 0);
    snapshot.deletions = files.reduce((sum, file) => sum + file.deletions, 0);
    snapshot.changedFiles = files.length;
    snapshot.checks = checksOf(Object.fromEntries(lanes.map((lane) => [lane, "pending"])));
    snapshot.mergeable = "mergeable";
    snapshot.mergeState = "blocked";
  });
  const opened = execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "claude_code",
    streamId: id,
    prompt: "Open a draft pull request.",
    files: [],
    model: null,
    effort: null,
  });
  const number = pull()?.snapshot.number ?? 0;
  scriptPreviewTurn(opened, (m, turnId) => {
    finishTurn(m, turnId, `Opened #${String(number)} as a draft. The checks are running.`);
  });
  const agent = opened.type === "session_started" ? opened.session.id : null;

  // The session's fix, as the workflow starts it when a check fails.
  const fix = () => {
    if (agent === null) return;
    const sent = execute({
      type: "send_follow_up",
      sessionId: agent,
      text: "Fix the failing desktop check, and address maya's comment.",
      files: [],
      model: null,
      effort: null,
    });
    scriptPreviewTurn(sent, (m, turnId) => {
      playTurn(
        m,
        turnId,
        [
          () => {
            addItem(m, turnId, {
              type: "tool_call",
              name: "Read",
              status: "completed",
              detail: "apps/website/how-it-works.js",
            });
          },
          () => {
            addItem(m, turnId, {
              type: "file_change",
              status: "completed",
              changes: [
                {
                  path: "apps/website/how-it-works.js",
                  kind: "update",
                  additions: 2,
                  deletions: 1,
                  diff: null,
                },
              ],
            });
          },
          () => {
            addItem(m, turnId, {
              type: "command",
              command: "./scripts/check.sh --lane desktop",
              description: null,
              cwd: "/Users/demo/.mergetray/worktrees/mergetray-mergetray/homepage-updates",
              status: "completed",
              exitCode: 0,
              output: "eslint\nfrontend tests\n\nAll checks passed.",
              outputTruncated: false,
            });
          },
          () => {
            finishTurn(
              m,
              turnId,
              "Pushed the fix: the frames load 1000px ahead now, and the desktop check passes. Replied to maya and resolved her thread.",
            );
          },
        ],
        1100,
      );
    });
  };

  const steps: [number, () => void][] = [
    [
      800,
      () => {
        update((snapshot) => {
          snapshot.checks = checksOf({
            website: "passing",
            desktop: "failing",
            rust: "passing",
            licenses: "passing",
          });
          snapshot.commentedBy = ["maya"];
          snapshot.unresolvedThreads = 1;
          snapshot.reviewThreads = [
            {
              id: "PRRT_demo",
              resolved: false,
              outdated: false,
              path: "apps/website/how-it-works.js",
              line: 132,
              side: "new",
              author: "maya",
              body: "Could the frames load a bit further ahead? I caught one loading on a fast scroll.",
              url: null,
              createdAt: new Date().toISOString(),
              comments: 1,
              threadComments: [],
              commentsComplete: true,
              reviewId: null,
              diffHunk:
                '+    // Well ahead of the screen, so it\'s ready by the time it scrolls in.\n+    { rootMargin: "1000px 0px" },',
            },
          ];
        });
      },
    ],
    [2000, fix],
    [
      6500,
      () => {
        update((snapshot) => {
          snapshot.checks = checksOf(Object.fromEntries(lanes.map((lane) => [lane, "pending"])));
          snapshot.unresolvedThreads = 0;
          snapshot.reviewThreads = snapshot.reviewThreads.map((thread) => ({
            ...thread,
            resolved: true,
            comments: 2,
          }));
        });
      },
    ],
    [
      9000,
      () => {
        update((snapshot) => {
          snapshot.checks = checksOf(Object.fromEntries(lanes.map((lane) => [lane, "passing"])));
          snapshot.isDraft = false;
          snapshot.reviewDecision = "approved";
          snapshot.approvedBy = ["maya"];
          snapshot.mergeState = "clean";
        });
      },
    ],
  ];
  let played = false;
  window.addEventListener("message", (event: MessageEvent) => {
    if (event.data !== "mergetray-demo:play" || played) return;
    played = true;
    for (const [at, step] of steps) setTimeout(step, at);
  });
}

/**
 * The website's workflow scene (`?demo=workflow`): the Homepage stream's
 * Workflow panel. When the beat scrolls into view, Build it starts a
 * Semi-automatic run: Build, Agent review, Address, review again, and a wait
 * at Pull request. Then it starts over.
 */
function seedHomepageWorkflow(
  create: (title: string, intent: string, parentId: string | null) => string,
) {
  const id = create("Homepage updates", "Rewrite the home page's How it works.", null);
  writeStored("mergetray.view", `stream:${id}`);
  writeStored("mergetray.sidebar", "hidden");
  rememberTab(id, "workflow");
  execute({
    type: "edit_context",
    streamId: id,
    baseRevision: contextMock.state(id).revision,
    markdown: HOMEPAGE_CONTEXT,
    reason: "",
  });
  execute({ type: "attach_workflow", streamId: id, workflowId: SEMI_AUTOMATIC_WORKFLOW });
  const round = () => {
    attachedMock.restart(id, SEMI_AUTOMATIC_WORKFLOW);
    setTimeout(() => {
      attachedMock.build(id);
      for (const listener of listeners) listener();
    }, 1500);
  };
  // Slow enough to read each step as it lights up.
  setMockStepMillis(4500);
  let playing = false;
  window.addEventListener("message", (event: MessageEvent) => {
    if (event.data !== "mergetray-demo:play" || playing) return;
    playing = true;
    round();
    // A round takes about 24 seconds and holds at Pull request before the next.
    setInterval(round, 32_000);
  });
}

/** What the planning scene's person types, and the plan the agent writes back. */
const NO_EYEBROWS = "Please, no eyebrows, that's a nasty AI tell.";
const PLAN_WITHOUT_EYEBROWS = [
  "Keep the scroll spine. Seven beats, each with a heading, a sentence or two, and a figure. No eyebrows. Figures use the app's own labels and icons: **Needs you**, **Agent review**, **Blocking / Nit**, **Create draft PR**, **Manual / Semi-automatic / Teammate PR**.",
  "",
  "Streams shows the app itself: the browser mock, built into `/demo/` and embedded on the page.",
].join("\n");

/**
 * The Streams scene's opening: a pointer glides to the stream's row on
 * Overview and clicks it, and the stream slides up into view.
 */
function openFromOverview(title: string) {
  const main = document.querySelector<HTMLElement>(".main");
  const name = [...(main?.querySelectorAll("*") ?? [])].find(
    (element) => element.children.length === 0 && element.textContent.trim() === title,
  );
  const row = name?.closest<HTMLElement>("tr, [role=row], button, a") ?? name;
  if (!(row instanceof HTMLElement) || main === null) return;
  const pointer = document.createElement("div");
  pointer.className = "demo-pointer";
  pointer.innerHTML =
    '<svg width="22" height="28" viewBox="0 0 22 28" aria-hidden="true"><path d="M2 2v20l5.5-5.2 3.6 8.4 3.5-1.5-3.5-8.2H19z" fill="#000" stroke="#fff" stroke-width="1.6" stroke-linejoin="round"/></svg>';
  document.body.append(pointer);
  const target = name?.getBoundingClientRect() ?? row.getBoundingClientRect();
  pointer.style.transform = `translate(${String(window.innerWidth * 0.78)}px, ${String(window.innerHeight * 0.92)}px)`;
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      pointer.classList.add("moving");
      pointer.style.transform = `translate(${String(target.left + 12)}px, ${String(target.top + target.height / 2)}px)`;
    });
  });
  setTimeout(() => {
    pointer.classList.add("pressing");
  }, 1900);
  setTimeout(() => {
    row.click();
    main.classList.add("demo-slide-up");
    pointer.classList.add("leaving");
  }, 2150);
  setTimeout(() => {
    main.classList.remove("demo-slide-up");
    pointer.remove();
  }, 3200);
}

/** Scrolls the Context panel (only it, not the page around it) to a section's heading. */
function scrollContextTo(heading: string) {
  for (const panel of document.querySelectorAll(".stream-tab-scroll")) {
    // The doc editor draws headings as blocks (`.blk.t-h2`), not <h2>s.
    const title = [...panel.querySelectorAll(":is(h1, h2, h3, .t-h1, .t-h2, .t-h3)")].find(
      (candidate) => candidate.textContent.trim() === heading,
    );
    if (title === undefined) continue;
    const offset = title.getBoundingClientRect().top - panel.getBoundingClientRect().top;
    panel.scrollTo({ top: panel.scrollTop + offset - 24, behavior: "smooth" });
  }
}

/** Types into the open session's composer a key at a time, then sends it. */
function typeIntoComposer(text: string): boolean {
  const box = document.querySelector<HTMLTextAreaElement>(
    ".session-conversation .composer textarea",
  );
  if (box === null) return false;
  let typed = 0;
  const key = () => {
    typed += 1;
    // React tracks the field's own value, so set it the way the browser does.
    Reflect.set(HTMLTextAreaElement.prototype, "value", text.slice(0, typed), box);
    box.dispatchEvent(new Event("input", { bubbles: true }));
    if (typed < text.length) setTimeout(key, 18 + Math.random() * 30);
    else
      setTimeout(() => {
        box.closest("form")?.requestSubmit();
      }, 600);
  };
  key();
  return true;
}

/**
 * The website's planning scene (`?demo=plan`): the Homepage stream's context
 * doc, the same one the Streams scene shows, and the session that planned it.
 * When the beat scrolls into view the page posts "mergetray-demo:play": a
 * person types into the session, and the agent edits the plan (an agent edit
 * you can review) and answers. After that it's an ordinary browser preview
 * session, so the visitor can keep going.
 */
function seedHomepagePlan(
  create: (title: string, intent: string, parentId: string | null) => string,
) {
  const id = create("Homepage updates", "Rewrite the home page's How it works.", null);
  writeStored("mergetray.view", `stream:${id}`);
  writeStored("mergetray.sidebar", "hidden");
  execute({
    type: "edit_context",
    streamId: id,
    baseRevision: contextMock.state(id).revision,
    markdown: HOMEPAGE_CONTEXT,
    reason: "",
  });
  const started = execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "claude_code",
    streamId: id,
    prompt:
      "Plan the How it works section. Read the home page, then write the approach into the context doc.",
    files: [],
    model: null,
    effort: null,
  });
  scriptPreviewTurn(started, (m, turnId) => {
    playTurn(
      m,
      turnId,
      [
        ...["apps/website/index.html", "apps/website/how-it-works.js"].map((detail) => () => {
          addItem(m, turnId, { type: "tool_call", name: "Read", status: "completed", detail });
        }),
        () => {
          finishTurn(
            m,
            turnId,
            "The plan is in the context doc: seven beats on the spine, each with a figure built from the app's own labels and icons.",
          );
        },
      ],
      1,
    );
  });
  scriptedReplies.set(NO_EYEBROWS, (m, turnId) => {
    // The agent says what it'll do, then does it: the doc scrolls to the Plan,
    // and a moment later the edit lands.
    const reply =
      "You're absolutely right. I'll take the eyebrows out of the plan: each beat is a heading, a sentence or two, and a figure.";
    finishTurn(m, turnId, reply);
    const spoken = reply.split(" ").length * 120;
    setTimeout(() => {
      scrollContextTo("Plan");
    }, spoken + 400);
    setTimeout(() => {
      contextMock.agentEdit(
        findStream(id),
        m.session.id,
        "Plan",
        PLAN_WITHOUT_EYEBROWS,
        "No eyebrows over the beats' headings.",
        Date.now(),
      );
      changed(m);
    }, spoken + 1800);
  });
  // The person types only once the agent has finished, and the panel has
  // caught up with that (it refreshes about a second later), so nothing
  // overlaps.
  let playing = false;
  let idleSince: number | null = null;
  const play = () => {
    const m = mockSessions.find((candidate) => candidate.session.streamId === id);
    const idle = m !== undefined && !isActiveSession(m.session);
    idleSince = idle ? (idleSince ?? Date.now()) : null;
    const settled = idleSince !== null && Date.now() - idleSince >= 1500;
    if (!settled || !typeIntoComposer(NO_EYEBROWS)) setTimeout(play, 250);
  };
  window.addEventListener("message", (event: MessageEvent) => {
    if (event.data !== "mergetray-demo:play" || playing) return;
    playing = true;
    play();
  });
}

/**
 * The website's demo (`?demo`): the change that built it. Its
 * context is a version of that stream's plan, its session the build, and its
 * code the real diff. To refresh the diff, from the repository root:
 *
 *   { git diff -- . ':(exclude)apps/desktop/src/api/fixtures'
 *     git ls-files --others --exclude-standard | grep -v fixtures/ |
 *       xargs -n1 git diff --no-index -- /dev/null; } > apps/desktop/src/api/fixtures/homepage.diff
 */
function seedHomepage(create: (title: string, intent: string, parentId: string | null) => string) {
  const id = create("Homepage updates", "Rewrite the home page's How it works.", null);
  // The demo starts on Overview without the sidebar (its storage is in memory,
  // lib/storage.ts). In view, a pointer opens this stream from there.
  writeStored("mergetray.view", "home");
  writeStored("mergetray.sidebar", "hidden");
  // Its Workflow tab opens on the graph alone, with the side drawer closed.
  writeDockCollapsed(true);
  let opened = false;
  window.addEventListener("message", (event: MessageEvent) => {
    if (event.data !== "mergetray-demo:play" || opened) return;
    opened = true;
    openFromOverview("Homepage updates");
  });
  const files = parseUnifiedDiff(homepageDiff);
  setMockCodeChanges(id, files);
  execute({
    type: "edit_context",
    streamId: id,
    baseRevision: contextMock.state(id).revision,
    markdown: HOMEPAGE_CONTEXT,
    reason: "",
  });
  // On Semi-automatic and past Planning, as Build it leaves a stream: the build
  // step runs while Claude Code works.
  execute({ type: "attach_workflow", streamId: id, workflowId: SEMI_AUTOMATIC_WORKFLOW });
  streamWorkflows.set(id, { template: "deliver", stage: "implement" });
  attachedMock.build(id);
  // The workflow picker is the scene's one control: a pick shows at once.
  setMockSwitchAtOnce(true);
  const outcome = execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "claude_code",
    streamId: id,
    prompt:
      "Implement the stream's intent from the context doc, following the repository instructions. Run the relevant checks and leave your changes uncommitted for review.",
    files: [],
    model: null,
    effort: null,
  });
  if (outcome.type === "session_started") {
    threadsMock.add(
      findStream(id),
      contextMock.state(id).revision,
      { actor: "agent", sessionId: outcome.session.id },
      null,
      "Plan",
      null,
      "Approach: build each figure in the website from the app's own markup and copy, rather than mounting the desktop components, which need a backend. Streams embeds the real app on its browser mock instead.",
      Date.now() - 12 * 60_000,
    );
  }
  const edits = (paths: (path: string) => boolean): SessionItem => ({
    type: "file_change",
    status: "completed",
    changes: files
      .filter((file) => paths(file.path))
      .map((file) => ({
        path: file.path,
        kind: file.isNew ? "add" : "update",
        additions: file.additions,
        deletions: file.deletions,
        diff: file.diff.slice(0, 4000),
      })),
  });
  const cwd = "/Users/demo/.mergetray/worktrees/homepage";
  scriptPreviewTurn(outcome, (m, turnId) => {
    playTurn(
      m,
      turnId,
      [
        ...[
          "apps/website/index.html",
          "apps/website/how-it-works.js",
          "apps/website/style.css",
        ].map((detail) => () => {
          addItem(m, turnId, { type: "tool_call", name: "Read", status: "completed", detail });
        }),
        () => {
          addItem(m, turnId, {
            type: "agent_message",
            text: "Seven beats on the spine, each with a figure built from the app's own labels and icons. Streams embeds the real app, on its browser mock, at /demo/.",
            finalAnswer: false,
          });
        },
        () => {
          addItem(
            m,
            turnId,
            edits((path) => path.startsWith("apps/website/")),
          );
        },
        () => {
          addItem(m, turnId, {
            type: "command",
            command: "./scripts/check.sh --lane website",
            description: null,
            cwd,
            status: "completed",
            exitCode: 0,
            output: "website build\nscript tests\n\nAll checks passed.",
            outputTruncated: false,
          });
        },
        () => {
          addItem(
            m,
            turnId,
            edits((path) => !path.startsWith("apps/website/")),
          );
        },
        () => {
          notify(m, {
            type: "item_started",
            itemId: crypto.randomUUID(),
            item: {
              type: "command",
              command: "./scripts/check.sh --lane desktop",
              description: null,
              cwd,
              status: "in_progress",
              exitCode: null,
              output: "",
              outputTruncated: false,
            },
          });
        },
      ],
      // Settled by the time the website shows it.
      1,
    );
  });
}

/**
 * Three triggers: Grafana alerts over HTTP, with a few deliveries; issues
 * labeled agent on GitHub, polling; and production deploys on GitHub,
 * failing.
 */
function seedTriggers(repositoryId: string) {
  const create = (definition: TriggerDefinition, source: TriggerSourceInput) => {
    const outcome = execute({ type: "create_trigger", definition, source });
    if (outcome.type !== "trigger_saved")
      fail({ kind: "invalid", message: "Creating a trigger didn't save one." });
    return outcome.trigger.id;
  };
  const github = (watch: GithubWatch): TriggerSourceInput => ({
    definition: { kind: "github", repositoryId, watch },
    secret: null,
    includeExisting: false,
  });
  const grafana = create(
    {
      name: "Grafana alerts",
      matchRule: { path: "status", equals: "firing" },
      bindings: [{ path: "alerts[0].labels.alertname", variable: "alert_name" }],
    },
    {
      // Grafana sends no delivery ID, and groupKey repeats each time an
      // alert fires again; each firing's body differs (startsAt), so hash it.
      definition: { kind: "http", auth: { kind: "bearer" }, deliveryId: { kind: "body_hash" } },
      secret: "a-preview-secret-of-some-length",
      includeExisting: false,
    },
  );
  seedGrafanaDeliveries(grafana);
  create(
    { name: "Agent issues", matchRule: null, bindings: [] },
    github({ kind: "issue_labeled", label: "agent" }),
  );
  const polling = triggersMock.list().at(-1)?.sources[0]?.source.id;
  if (polling !== undefined) triggersMock.simulatePoll(polling, Date.now() - 40_000, 1, null);
  create(
    { name: "Production deploys", matchRule: null, bindings: [] },
    github({ kind: "deployment_status", environment: "production" }),
  );
  const failing = triggersMock.list().at(-1)?.sources[0]?.source.id;
  if (failing !== undefined)
    triggersMock.simulatePoll(
      failing,
      Date.now() - 90_000,
      0,
      "GitHub request failed. `gh api --method GET -H Accept: application/vnd.github+json repos/demo/widgets/deployments?environment=production&per_page=10` failed: HTTP 502: Bad Gateway",
    );
}

function seedGrafanaDeliveries(triggerId: string) {
  const now = Date.now();
  const sourceId = triggersMock.list().find((summary) => summary.trigger.id === triggerId)
    ?.sources[0]?.source.id;
  if (sourceId === undefined) return;
  const payload = (status: string, at: number) => ({
    receiver: "mergetray",
    status,
    groupKey: '{}:{alertname="Latency"}',
    alerts: [
      {
        status,
        labels: { alertname: "Latency", service: "api" },
        startsAt: new Date(at).toISOString(),
      },
    ],
  });
  const delivery = (
    at: number,
    status: TriggerDelivery["status"],
    identity: string | null,
    detail: string | null = null,
  ): TriggerDelivery => ({
    actionId: crypto.randomUUID(),
    receivedAt: at,
    status,
    detail,
    externalId: identity,
    sourceId,
    event:
      identity === null || status === "duplicate"
        ? null
        : {
            id: crypto.randomUUID(),
            streamId: null,
            repositoryId: null,
            actionId: null,
            occurredAt: at,
            payload: {
              type: "external_event_received",
              triggerId,
              sourceId,
              externalId: identity,
              matched: status === "accepted",
              bindings: { alert_name: "Latency" },
              payload: payload(status === "accepted" ? "firing" : "resolved", at),
            },
          },
  });
  triggersMock.seedDeliveries(triggerId, [
    delivery(now - 20 * 60 * 1000, "rejected", null, "The token doesn't match."),
    delivery(now - 50 * 60 * 1000, "unmatched", "sha256:7c1e09d4a2f3b1e8"),
    delivery(now - 2 * 60 * 60 * 1000, "duplicate", "sha256:3b9f0a6c12d4e5f7"),
    delivery(now - 2 * 60 * 60 * 1000 - 5000, "accepted", "sha256:3b9f0a6c12d4e5f7"),
  ]);
}

/** Sessions and pull requests in flight, so "Happening now" has something to show. */
function seedActivity(
  checkout: string,
  compare: string,
  keyboard: string,
  recovery: string,
  create: (title: string, intent: string, parentId: string | null) => string,
) {
  const search = create("Search by instructor", "Let students find lessons by teacher.", null);
  const receipts = create("Email receipts", "Send a receipt after every booking.", null);
  execute({
    type: "set_note",
    streamId: receipts,
    text: "Wait for the new logo before styling the template.",
  });
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    streamId: compare,
    prompt: "hang Build the side-by-side table",
    files: [],
    model: null,
    effort: null,
  });
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    streamId: search,
    provider: "claude_code",
    prompt: "hang Add an instructor filter",
    files: [],
    model: null,
    effort: null,
  });
  const searchStream = findStream(search);
  execute({
    type: "edit_context",
    streamId: search,
    baseRevision: contextMock.state(search).revision,
    markdown:
      "## Problem\n\nStudents can only browse lessons by date. Most of them already know which instructor they want.\n\n## Approach\n\nAdd an instructor filter to the lessons list.",
    reason: "",
  });
  const planner = mockSessions.find((m) => m.session.streamId === search);
  if (planner) {
    contextMock.agentEdit(
      searchStream,
      planner.session.id,
      "Approach",
      "Filter by instructor on the server, so paging stays right.\n\n1. Add an `instructor` query parameter to `GET /lessons`.\n2. Show a searchable instructor picker above the list.\n3. Keep the choice in the URL so a link reopens the same view.",
      "The list pages on the server; filtering in the browser would miss lessons on later pages.",
      Date.now(),
    );
    contextMock.agentEdit(
      searchStream,
      planner.session.id,
      "Acceptance",
      "- [ ] Picking an instructor shows only their lessons, across every page\n- [ ] The filter survives a reload\n- [ ] Clearing it shows every lesson again",
      "Wrote down what done looks like from the issue thread.",
      Date.now(),
    );
    // A conversation under the doc: an agent's update, a person's inline question, and replies.
    const agent = { actor: "agent", sessionId: planner.session.id } as const;
    const revision = contextMock.state(search).revision;
    const minutes = (n: number) => Date.now() - n * 60_000;
    const update = threadsMock.add(
      searchStream,
      revision,
      agent,
      null,
      "Approach",
      null,
      "Planned the filter on the server side. `GET /lessons` already pages there, so filtering in the browser would drop lessons on later pages.\n\n- [x] Read how `GET /lessons` pages\n- [ ] Add the `instructor` parameter\n- [ ] Test paging with a filter",
      minutes(42),
    );
    threadsMock.react(search, update.id, PERSON, "👍", true);
    const question = threadsMock.add(
      searchStream,
      revision,
      PERSON,
      null,
      "Approach",
      "searchable instructor picker",
      "Do we have enough instructors to need search? A plain select might do.",
      minutes(30),
    );
    const answer = threadsMock.add(
      searchStream,
      revision,
      agent,
      question.id,
      null,
      null,
      "There are 140 instructors in the seed data, so a plain select would be a long scroll. I'd keep search.",
      minutes(28),
    );
    const followUp = threadsMock.add(
      searchStream,
      revision,
      PERSON,
      answer.id,
      null,
      null,
      "Fair. Should it search by last name too?",
      minutes(20),
    );
    threadsMock.add(
      searchStream,
      revision,
      agent,
      followUp.id,
      null,
      null,
      "Yes: it matches any part of the name, so last names work.",
      minutes(18),
    );
    threadsMock.add(
      searchStream,
      revision,
      PERSON,
      question.id,
      null,
      null,
      "Also, keep the picker keyboard friendly.",
      minutes(15),
    );
    threadsMock.react(search, question.id, agent, "👀", true);
    const done = threadsMock.add(
      searchStream,
      revision,
      PERSON,
      null,
      null,
      null,
      "Link the issue in the PR description when you open it.",
      minutes(55),
    );
    threadsMock.add(searchStream, revision, agent, done.id, null, null, "Will do.", minutes(54));
    threadsMock.resolve(search, done.id, agent, true, minutes(54));
  }
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    streamId: keyboard,
    prompt: "run git push origin HEAD",
    files: [],
    model: null,
    effort: null,
  });
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    streamId: receipts,
    prompt: "Draft the receipt template",
    files: [],
    model: null,
    effort: null,
  });
  const pull = (streamId: string, number: number, snapshot: Partial<PullRequestSnapshot>) => {
    const environment = environments.get(streamId);
    const now = Date.now();
    mockPulls.push({
      id: crypto.randomUUID(),
      streamId,
      repo: { owner: "acme", name: "widgets" },
      fetchedAt: now,
      createdAt: now,
      snapshot: {
        number,
        title: findStream(streamId).title,
        body: `## Summary\nWhat this pull request changes and why.\n\n## Testing\n- Ran the unit tests\n\n${coderabbitDescription.slice(coderabbitDescription.indexOf("<!-- This is"))}`,
        url: `https://github.com/acme/widgets/pull/${String(number)}`,
        state: "open",
        isDraft: false,
        headBranch: environment?.branch ?? `mergetray/demo-${String(number)}`,
        headSha: crypto.randomUUID().replaceAll("-", ""),
        baseBranch: "main",
        author: "demo",
        viewerIsAuthor: true,
        viewerMentioned: false,
        reviewRequestedFromViewer: false,
        viewerReview: null,
        viewerReviewedCommit: null,
        reviewDecision: "review_required",
        approvedBy: [],
        changesRequestedBy: [],
        changesRequestedOn: [],
        changesRequestedAt: [],
        reviewRequestedFrom: [],
        reviewRequestedFromBots: [],
        botReviewers: [],
        commentedBy: [],
        unresolvedThreads: 0,
        reviewThreads: [],
        checks: { state: "none", passed: 0, failed: 0, pending: 0, failing: [], runs: [] },
        mergeable: "mergeable",
        mergeState: "blocked",
        autoMerge: false,
        inMergeQueue: false,
        mergeQueueEnabled: false,
        additions: 120,
        deletions: 14,
        changedFiles: 6,
        files: [],
        filteredAdditions: null,
        filteredDeletions: null,
        updatedAt: new Date(now).toISOString(),
        mergedAt: null,
        closedAt: null,
        timeline: [],
        deployments: [],
        avatars: MOCK_AVATARS,
        ...snapshot,
      },
    });
  };
  const failedReview = create(
    "Recover a failed agent review",
    "Get a review of the checkout changes.",
    null,
  );
  pull(failedReview, 98, {});
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    streamId: failedReview,
    provider: "claude_code",
    prompt: "Review #98",
    files: [],
    model: null,
    effort: null,
  });
  const failedSession = mockSessions.find((m) => m.session.streamId === failedReview);
  if (failedSession) {
    failedSession.session.task = { kind: "review_pull_request", number: 98 };
    failedSession.session.state = "failed";
    failedSession.session.stateDetail = "Claude Code login expired.";
    failedSession.session.currentTurnId = null;
    const turn = failedSession.turns.at(-1);
    if (turn) {
      turn.status = "failed";
      turn.error = "Claude Code login expired.";
      turn.completedAt = Date.now();
    }
  }
  const refill = create("Resume after credit reset", "Continue when credits refill.", null);
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    streamId: refill,
    provider: "codex",
    prompt: "Continue the implementation",
    files: [],
    model: null,
    effort: null,
  });
  const quotaSession = mockSessions.find((m) => m.session.streamId === refill);
  if (quotaSession) {
    quotaSession.session.state = "failed";
    quotaSession.session.stateDetail = "You've hit your 5-hour limit.";
    refillResumes.set(quotaSession.session.id, Date.now() + 3_600_000);
    const turn = quotaSession.turns.at(-1);
    if (turn) {
      turn.status = "failed";
      turn.error = quotaSession.session.stateDetail;
      turn.completedAt = Date.now();
    }
  }
  const coordinating = create("Coordinate the checkout work", "Hand out the parts.", null);
  execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    streamId: coordinating,
    provider: "codex",
    prompt: "Hand out the checkout work",
    files: [],
    model: null,
    effort: null,
  });
  const coordinator = mockSessions.find((m) => m.session.streamId === coordinating);
  if (coordinator) {
    coordinator.session.state = "idle";
    coordinator.session.currentTurnId = null;
    const turn = coordinator.turns.at(-1);
    if (turn) {
      turn.status = "completed";
      turn.completedAt = Date.now();
    }
    const woken = crypto.randomUUID();
    coordinator.turns.push({
      turnId: woken,
      status: "completed",
      error: null,
      startedAt: Date.now(),
      completedAt: Date.now(),
    });
    addItem(coordinator, woken, {
      type: "user_message",
      text: `MergeTray: something you were watching happened.\n\nEvents:\n- session_failed, stream ${refill}\n\nNow:\n- stream ${refill}: failed, waiting on a person\n\nThis watch is used up. To wait for more, call watch_events with after: 1 and end your turn.`,
    });
    addItem(coordinator, woken, {
      type: "agent_message",
      text: "One session hit its usage limit and will resume by itself. I'm still waiting for both streams.",
      finalAnswer: true,
    });
    eventWatches.set(coordinator.session.id, {
      filter: { sessionIds: [], streamIds: [refill, failedReview], runIds: [], kinds: null },
      cursor: 1,
      status: "armed",
      reason: null,
      wakeups: 1,
    });
  }
  const review = create("Polish checkout wording", "Clarify the booking confirmation.", null);
  // The agent's two comments are fixed here; their threads wait on the re-review.
  const fixedHere = [
    { path: "src/checkout/Confirm.tsx", line: 12, body: "Say which booking was confirmed." },
    { path: "src/checkout/Confirm.tsx", line: 30, body: "Drop the exclamation mark." },
  ].map((finding, index) => {
    const id = crypto.randomUUID();
    const agent = { type: "agent", sessionId: crypto.randomUUID() } as const;
    mockComments(review).push({
      id,
      path: finding.path,
      side: "new",
      line: finding.line,
      lineText: "",
      anchor: null,
      author: agent,
      severity: "suggestion",
      reviewId: null,
      body: finding.body,
      edited: false,
      status: "resolved",
      resolvedBy: agent,
      fixingBy: null,
      createdAt: Date.now(),
      replies: [],
      github: null,
    });
    return {
      id: `PRRT_97_${String(index)}`,
      resolved: false,
      outdated: true,
      path: finding.path,
      line: finding.line,
      side: "new" as const,
      author: "demo",
      body: `**Suggestion:** ${finding.body}\n\n<!-- mergetray-review-comment:${id} -->`,
      url: `https://github.com/acme/widgets/pull/97#discussion_r97${String(index)}`,
      reviewId: "PRR_agent_97",
      diffHunk: "",
      createdAt: "2026-11-10T10:00:00Z",
      comments: 1,
      threadComments: [],
      commentsComplete: true,
    };
  });
  pull(review, 97, {
    mergeState: "clean",
    unresolvedThreads: fixedHere.length,
    reviewThreads: fixedHere,
  });
  // A reviewer's thread answered here, its reply not yet on GitHub. With a
  // clean worktree the Code tab offers Post; with local changes, Update PR.
  const replyWaiting = (title: string, number: number, dirty: boolean) => {
    const id = create(title, "Tidy up the booking emails.", null);
    const commentId = crypto.randomUUID();
    const thread = `PRRT_${String(number)}_0`;
    const path = "src/email/booking.ts";
    pull(id, number, {
      mergeState: "clean",
      unresolvedThreads: 1,
      commentedBy: ["ana"],
      reviewThreads: [
        {
          id: thread,
          resolved: false,
          outdated: false,
          path,
          line: 18,
          side: "new",
          author: "ana",
          body: "The subject line still says “Order” instead of “Booking”.",
          url: `https://github.com/acme/widgets/pull/${String(number)}#discussion_r1`,
          reviewId: `PRR_ana_${String(number)}`,
          diffHunk: "",
          createdAt: "2026-12-20T10:00:00Z",
          comments: 1,
          threadComments: [],
          commentsComplete: true,
        },
      ],
    });
    mockComments(id).push({
      id: commentId,
      path,
      side: "new",
      line: 18,
      lineText: "",
      anchor: null,
      author: { type: "github", login: "ana", isBot: false },
      severity: null,
      reviewId: null,
      body: "The subject line still says “Order” instead of “Booking”.",
      edited: false,
      status: "resolved",
      resolvedBy: { type: "person" },
      fixingBy: null,
      createdAt: Date.now(),
      replies: [
        {
          id: crypto.randomUUID(),
          author: { type: "person" },
          body: "Fixed: the subject now says “Booking confirmed”.",
          edited: false,
          createdAt: Date.now(),
          githubCommentId: null,
          githubUrl: null,
          pendingSync: true,
        },
      ],
      github: {
        threadId: thread,
        url: `https://github.com/acme/widgets/pull/${String(number)}#discussion_r1`,
        resolved: false,
        outdated: false,
        pendingSync: true,
        pendingStatus: "resolve",
      },
    });
    ensureMockEnvironment(findStream(id), Date.now());
    if (!dirty) setMockCodeChanges(id, []);
  };
  replyWaiting("Rename booking emails", 104, false);
  replyWaiting("Reword booking reminders", 105, true);
  const runs = (states: ("passing" | "pending" | "failing")[]) =>
    states.map((state, index) => ({
      name:
        ["Lint", "Unit tests", "Build", "e2e", "Preview deploy"][index] ?? `Check ${String(index)}`,
      state,
      url: `https://github.com/acme/widgets/actions/runs/${String(2000 + index)}`,
    }));
  pull(compare, 93, {
    reviewRequestedFrom: ["Copilot", "ana"],
    reviewRequestedFromBots: ["Copilot"],
    botReviewers: ["Copilot"],
    checks: {
      state: "pending",
      passed: 3,
      failed: 0,
      pending: 2,
      failing: [],
      runs: runs(["passing", "passing", "passing", "pending", "pending"]),
    },
  });
  pull(checkout, 94, {
    reviewRequestedFrom: [],
    botReviewers: ["coderabbitai"],
    reviewDecision: null,
    changesRequestedBy: [],
    changesRequestedOn: [],
    changesRequestedAt: [],
    unresolvedThreads: 3,
    reviewThreads: [
      {
        id: "PRRT_1",
        resolved: false,
        outdated: false,
        path: "src/checkout/coupon.ts",
        line: 42,
        side: "new",
        author: "ana",
        body: "Expired coupons still apply when the cart is restored from a saved session.",
        url: "https://github.com/acme/widgets/pull/94#discussion_r1",
        reviewId: "PRR_ana",
        diffHunk:
          "   const coupon = restore(session);\n-  if (coupon) apply(coupon);\n+  if (coupon && !coupon.expired) apply(coupon);",
        createdAt: "2026-09-21T10:00:00Z",
        comments: 2,
        threadComments: [],
        commentsComplete: true,
      },
      {
        id: "PRRT_2",
        resolved: false,
        outdated: false,
        path: "src/checkout/total.ts",
        line: 88,
        side: "new",
        author: "coderabbitai",
        body: "The total is rounded before the discount, so it can be off by a cent.",
        url: "https://github.com/acme/widgets/pull/94#discussion_r2",
        reviewId: "PRR_rabbit",
        diffHunk:
          "   const subtotal = sum(items);\n-  return round(subtotal) - discount;\n+  return round(subtotal - discount);",
        createdAt: "2026-09-22T10:00:00Z",
        comments: 1,
        threadComments: [],
        commentsComplete: true,
      },
      {
        id: "PRRT_3",
        resolved: true,
        outdated: false,
        path: "src/checkout/Cart.tsx",
        line: 15,
        side: "new",
        author: "ana",
        body: 'Rename this prop; "items" is ambiguous here.',
        url: "https://github.com/acme/widgets/pull/94#discussion_r3",
        reviewId: null,
        diffHunk: "",
        createdAt: "2026-09-23T10:00:00Z",
        comments: 3,
        threadComments: [],
        commentsComplete: true,
      },
      {
        id: "PRRT_4",
        resolved: false,
        outdated: false,
        path: "src/checkout/coupon.test.ts",
        line: 10,
        side: "new",
        author: "ana",
        body: "Add a test for a coupon that expires mid-checkout.",
        url: "https://github.com/acme/widgets/pull/94#discussion_r4",
        reviewId: null,
        diffHunk: "",
        createdAt: "2026-09-24T10:00:00Z",
        comments: 1,
        threadComments: [],
        commentsComplete: true,
      },
    ],
    checks: {
      state: "passing",
      passed: 5,
      failed: 0,
      pending: 0,
      failing: [],
      runs: runs(["passing", "passing", "passing", "passing", "passing"]),
    },
    timeline: [
      mockEvent({
        kind: "commit",
        text: "Commit: Restore saved carts with their coupons",
        actor: "demo",
        sha: "a1b2c3d",
        occurredAt: "2026-09-20T10:00:00Z",
      }),
      mockEvent({
        kind: "deployed",
        text: "vercel deployed to Preview",
        actor: "vercel",
        environment: "Preview",
        url: "https://widgets-git-checkout.vercel.app",
        occurredAt: "2026-09-20T10:05:00Z",
      }),
      mockEvent({
        kind: "comment",
        text: "vercel commented",
        actor: "vercel",
        actorIsBot: true,
        body: "**The latest updates on your projects.**\n\n| Name | Status | Preview |\n| --- | --- | --- |\n| widgets | Ready | [Visit Preview](https://widgets-git-checkout.vercel.app) |",
        editedAt: "2026-09-20T10:05:00Z",
        url: "https://github.com/acme/widgets/pull/94#issuecomment-1",
        occurredAt: "2026-09-20T10:01:00Z",
      }),
      mockEvent({
        kind: "review",
        id: "PRR_ana",
        isReview: true,
        text: "ana requested changes",
        actor: "ana",
        reviewState: "changes_requested",
        body: "Close, but restored carts can still apply expired coupons.",
        url: "https://github.com/acme/widgets/pull/94#pullrequestreview-1",
        occurredAt: "2026-09-21T10:00:00Z",
      }),
      mockEvent({
        kind: "review",
        id: "PRR_rabbit",
        isReview: true,
        text: "coderabbitai reviewed",
        actor: "coderabbitai",
        actorIsBot: true,
        reviewState: "commented",
        body: "**Actionable comments posted: 1**",
        url: "https://github.com/acme/widgets/pull/94#pullrequestreview-2",
        occurredAt: "2026-09-22T10:00:00Z",
      }),
    ],
    deployments: [
      {
        environment: "Preview",
        state: "active",
        url: "https://widgets-git-checkout.vercel.app",
        sha: "a1b2c3d4e5f6",
        creator: "vercel",
        updatedAt: "2026-09-20T10:05:00Z",
      },
    ],
  });
  // An agent working on the review, as "Address review" starts it (but one that keeps working).
  const addressing = execute({
    type: "start_session",
    executionPolicy: { kind: "ordinary" },
    provider: "codex",
    streamId: checkout,
    prompt: "hang Address the review on #94",
    files: [],
    model: null,
    effort: null,
  });
  if (addressing.type === "session_started") {
    seedMockReview(checkout, addressing.session.id);
    const preview = findMockSession(addressing.session.id);
    for (const review of mockReviews(checkout)) {
      if (review.turnId === null) continue;
      preview.turns.push({
        turnId: review.turnId,
        status: "completed",
        error: null,
        startedAt: review.createdAt,
        completedAt: review.finishedAt,
      });
      addItem(preview, review.turnId, {
        type: "user_message",
        text:
          review.kind === "address"
            ? "Address the selected local finding."
            : "Review the local changes.",
      });
    }
    findMockSession(addressing.session.id).session.task = {
      kind: "address_review",
      number: 94,
      commentIds: [],
    };
    emit(
      null,
      findStream(checkout),
      { type: "session_turn_started", sessionId: addressing.session.id, turnId: "preview-turn" },
      Date.now(),
    );
  }
  const checkoutPull = mockPullRequest(checkout);
  if (checkoutPull !== null)
    emit(
      null,
      findStream(checkout),
      {
        type: "pull_request_changed",
        pullRequestId: checkoutPull.id,
        number: 94,
        changes: [{ type: "changes_requested", by: "ana" }],
      },
      Date.now() - HOUR,
    );
  pull(keyboard, 96, { isDraft: true, reviewDecision: null });
  pull(recovery, 90, {
    state: "merged",
    reviewDecision: "approved",
    approvedBy: ["ana"],
    mergedAt: new Date(Date.now() - DAY).toISOString(),
  });
  const ready = create("Ship receipt formatting", "", null);
  pull(ready, 99, { reviewDecision: "approved", approvedBy: ["ana"], mergeState: "clean" });
  const queued = create("Update the receipt footer", "", null);
  pull(queued, 103, {
    reviewDecision: "approved",
    approvedBy: ["ana"],
    mergeState: "clean",
    inMergeQueue: true,
  });
  const monitoring = create("Watch checkout rollout", "Monitor the merged change.", null);
  pull(monitoring, 100, { state: "merged", mergedAt: new Date().toISOString() });
  const cancelled = create("Replace the old booking form", "", null);
  pull(cancelled, 101, { state: "closed", closedAt: new Date().toISOString() });
  execute({ type: "set_attention", streamId: cancelled, change: { state: "cancelled" } });
  const deferred = create("Wait for receipt translations", "", null);
  pull(deferred, 102, { isDraft: true });
  execute({
    type: "set_attention",
    streamId: deferred,
    change: { state: "snoozed", until: Date.now() + DAY, scope: null },
  });
  pull(search, 95, {
    timeline: [
      mockEvent({
        kind: "removed_from_merge_queue",
        actor: "github-merge-queue",
        actorIsBot: true,
        text: "Removed from the merge queue (failed checks)",
        mergeQueueRemovalReason: "failed_checks",
      }),
    ],
    checks: {
      state: "failing",
      passed: 3,
      failed: 1,
      pending: 1,
      failing: ["e2e"],
      runs: runs(["passing", "passing", "pending", "failing", "passing"]),
    },
  });
  seedWaiting(pull, runs, create, findStream(checkout).repositoryId);
}

/**
 * At least one stream for every Waiting folder in the Inbox, each placed by
 * the readiness rule that real state like it produces.
 */
function seedWaiting(
  pull: (streamId: string, number: number, snapshot: Partial<PullRequestSnapshot>) => void,
  runs: (states: ("passing" | "pending" | "failing")[]) => PullRequestSnapshot["checks"]["runs"],
  create: (title: string, intent: string, parentId: string | null) => string,
  repositoryId: string | null,
) {
  const passing = (): PullRequestSnapshot["checks"] => ({
    state: "passing",
    passed: 5,
    failed: 0,
    pending: 0,
    failing: [],
    runs: runs(["passing", "passing", "passing", "passing", "passing"]),
  });
  const approved = (): Partial<PullRequestSnapshot> => ({
    reviewDecision: "approved",
    approvedBy: ["ana"],
    mergeState: "clean",
    checks: passing(),
  });
  const twoHoursAgo = new Date(Date.now() - 2 * HOUR).toISOString();

  // Waiting for review: a first review, and a re-review of pushed fixes.
  pull(
    create("Show instructor ratings", "Show each instructor's rating on their profile.", null),
    104,
    {
      reviewRequestedFrom: ["ana"],
      checks: passing(),
    },
  );
  pull(
    create("Fix double-booked lesson slots", "Stop two students booking the same slot.", null),
    105,
    {
      reviewDecision: "changes_requested",
      changesRequestedBy: ["bo"],
      // Requested on an earlier head; the fixes are pushed since.
      changesRequestedOn: ["4f1c2e9"],
      changesRequestedAt: [twoHoursAgo],
      checks: passing(),
    },
  );

  // CI running: two pull requests with checks still going.
  pull(create("Cache lesson search results", "Make repeat searches instant.", null), 106, {
    checks: {
      state: "pending",
      passed: 2,
      failed: 0,
      pending: 3,
      failing: [],
      runs: runs(["passing", "passing", "pending", "pending", "pending"]),
    },
  });
  pull(
    create("Send booking reminders by SMS", "Text students the day before a lesson.", null),
    107,
    {
      reviewRequestedFrom: ["bo"],
      checks: {
        state: "pending",
        passed: 4,
        failed: 0,
        pending: 1,
        failing: [],
        runs: runs(["passing", "passing", "passing", "passing", "pending"]),
      },
    },
  );

  // Merging: "Update the receipt footer" (#103) is in the merge queue; this
  // one merges on its own.
  pull(create("Tidy the booking confirmation email", "", null), 108, {
    ...approved(),
    autoMerge: true,
  });

  // Waiting on the PR below: a stacked pull request whose base is still in review.
  const api = create("Add a lesson calendar API", "Serve open slots for a calendar view.", null);
  pull(api, 109, {
    headBranch: "mergetray/lesson-calendar-api",
    reviewRequestedFrom: ["ana"],
    checks: passing(),
  });
  pull(create("Show the lesson calendar", "Pick a lesson from a month view.", null), 110, {
    ...approved(),
    baseBranch: "mergetray/lesson-calendar-api",
  });

  // Being built: an Issue whose BUILD stream is open.
  const issue = execute({
    type: "create_stream",
    title: "Instructor payouts",
    intent: "Pay instructors weekly for the lessons they taught, minus refunds.",
    repositoryId,
    parentId: null,
    source: null,
    localCheckout: false,
    kind: "issue",
  });
  if (issue.type === "stream_created")
    execute({
      type: "start_delivery",
      streamId: issue.stream.id,
      provider: "codex",
      model: null,
      effort: null,
    });
  seedWorkingProgress(repositoryId);

  // Waiting on the author: teammates' pull requests you've reviewed.
  if (repositoryId !== null) {
    seedTheirPullRequest(repositoryId, 111, "Add waitlists to full lessons", "bo", false);
    seedTheirPullRequest(repositoryId, 112, "Translate checkout into Spanish", "ana", false);
  }
  for (const pr of mockPulls) {
    const { snapshot } = pr;
    if (snapshot.number === 111) {
      snapshot.viewerReview = "changes_requested";
      snapshot.viewerReviewedCommit = snapshot.headSha;
      snapshot.reviewDecision = "changes_requested";
      snapshot.changesRequestedBy = ["demo"];
      snapshot.changesRequestedOn = [snapshot.headSha];
      snapshot.changesRequestedAt = [twoHoursAgo];
    } else if (snapshot.number === 112) {
      snapshot.viewerReview = "approved";
      snapshot.viewerReviewedCommit = snapshot.headSha;
      snapshot.reviewDecision = "approved";
      snapshot.approvedBy = ["demo"];
      snapshot.checks = passing();
      snapshot.mergeState = "blocked";
    }
  }

  // Blocked on GitHub: approved and green, but branch protection still blocks it.
  pull(create("Require a phone number at signup", "", null), 113, {
    ...approved(),
    mergeState: "blocked",
  });
}

/**
 * Working streams at different steps, each with what its agent is doing now,
 * so the sidebar's Working group says more than "Codex is working".
 */
function seedWorkingProgress(repositoryId: string | null) {
  const working = (
    title: string,
    intent: string,
    provider: SessionProvider,
    move: (run: StreamRun) => void,
    item: SessionItem,
  ) => {
    const created = execute({
      type: "create_stream",
      title,
      intent,
      repositoryId,
      parentId: null,
      source: null,
      localCheckout: false,
      kind: "delivery",
    });
    if (created.type !== "stream_created") return;
    const streamId = created.stream.id;
    const started = execute({
      type: "start_session",
      executionPolicy: { kind: "ordinary" },
      provider,
      streamId,
      prompt: `hang ${intent}`,
      files: [],
      model: null,
      effort: null,
    });
    move(attachedMock.attach(streamId, SEMI_AUTOMATIC_WORKFLOW));
    const m = started.type === "session_started" ? findMockSession(started.session.id) : undefined;
    const turnId = m?.session.currentTurnId;
    if (m && turnId) addItem(m, turnId, item);
  };
  const moveTo = (nodeId: string) => (run: StreamRun) => {
    attachedMock.continue(run.id, run.visit, { kind: "move", nodeId, agent: null, start: true });
  };
  working(
    "Gift cards",
    "Sell gift cards for lesson packages.",
    "codex",
    (run) => {
      attachedMock.build(run.streamId);
    },
    { type: "tool_call", name: "Read", status: "completed", detail: "src/payments/charge.ts" },
  );
  working(
    "Lesson reminders",
    "Text students an hour before each lesson.",
    "claude_code",
    moveTo("review"),
    { type: "tool_call", name: "Read", status: "completed", detail: "src/reminders/schedule.ts" },
  );
  working(
    "Refund a cancelled lesson",
    "Refund the lesson's price when a student cancels a day ahead.",
    "claude_code",
    moveTo("fix"),
    {
      type: "command",
      command: "pnpm vitest run src/refunds",
      description: "Running the refund tests",
      cwd: "/work",
      status: "in_progress",
      exitCode: null,
      output: "",
      outputTruncated: false,
    },
  );
}

/** A timeline item, with only what the caller says filled in. */
function mockEvent(item: Partial<PullRequestTimelineItem>): PullRequestTimelineItem {
  return {
    kind: "other",
    id: null,
    isReview: false,
    text: "",
    occurredAt: new Date().toISOString(),
    url: null,
    actor: null,
    actorIsBot: false,
    body: "",
    editedAt: null,
    reviewState: null,
    sha: null,
    environment: null,
    ...item,
  };
}

function mockPullRequest(streamId: string): PullRequest | null {
  const pr = mockPulls.find((p) => p.streamId === streamId);
  return pr ? { ...pr } : null;
}

/** Every stream under `root`, depth first in creation order, as the core lists them. */
function mockDescendants(root: string, depth = 1): DescendantStream[] {
  return streams
    .filter((stream) => stream.parentId === root)
    .flatMap((stream) => [
      { summary: summarize(stream), depth, pullRequest: mockPullRequest(stream.id) },
      ...mockDescendants(stream.id, depth + 1),
    ]);
}

const mockExportedWorkflows = new Map<string, WorkflowDefinition>();

function toMockYaml(value: unknown, indent = 0): string {
  const pad = "  ".repeat(indent);
  if (value === null || value === undefined) return "null";
  if (typeof value === "boolean" || typeof value === "number") return String(value);
  if (typeof value === "string") {
    if (value.includes("\n")) {
      const lines = value
        .split("\n")
        .map((line) => `${pad}  ${line}`)
        .join("\n");
      return `|\n${lines}`;
    }
    return JSON.stringify(value);
  }
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    return value
      .map((item) => {
        const rendered = toMockYaml(item, indent + 1);
        if (typeof item === "object" && item !== null && !Array.isArray(item)) {
          return `${pad}- ${rendered.trimStart()}`;
        }
        return `${pad}- ${rendered}`;
      })
      .join("\n");
  }
  if (typeof value === "object") {
    const entries: [string, unknown][] = [];
    for (const key of Object.keys(value)) {
      const entry: unknown = Reflect.get(value, key);
      if (entry !== undefined) entries.push([key, entry]);
    }
    if (entries.length === 0) return "{}";
    return entries
      .map(([key, entry]) => {
        if (
          typeof entry === "object" &&
          entry !== null &&
          (Array.isArray(entry) ? entry.length > 0 : Object.keys(entry).length > 0)
        ) {
          return `${pad}${key}:\n${toMockYaml(entry, indent + 1)}`;
        }
        return `${pad}${key}: ${toMockYaml(entry, indent)}`;
      })
      .join("\n");
  }
  return "null";
}

function exportMockWorkflow(workflowId: string): string {
  const view = attachedMock.has(workflowId)
    ? attachedMock.get(workflowId)
    : workflowsMock.get(workflowId);
  const definition = structuredClone(view.workflow.definition);
  definition.repositoryIds = [];
  if (definition.target.kind === "stream") {
    definition.target = { kind: "new_stream" };
  }
  for (const node of definition.nodes) {
    delete node.shared;
  }
  if (definition.attached !== undefined) {
    for (const rule of definition.attached.stateActions) {
      delete rule.node.shared;
    }
  }
  const portable: Record<string, unknown> = { version: 1, ...definition };
  delete portable["id"];
  delete portable["repositoryIds"];
  const yaml = `${toMockYaml(portable)}\n`;
  mockExportedWorkflows.set(yaml.trim(), definition);
  return yaml;
}

const delay = <T>(value: () => T): Promise<T> =>
  new Promise((resolve, reject) => {
    setTimeout(() => {
      try {
        resolve(value());
      } catch (error) {
        reject(error instanceof Error ? error : new Error(String(error)));
      }
    }, 120);
  });

export const mockBackend: Backend = {
  kind: "mock",
  dispatch: (action) => delay(() => execute(action, false)),
  settings: () => delay(() => settings),
  deviceIdentity: () => delay(() => ({ ...deviceIdentity })),
  remoteAccessState: () => delay(() => structuredClone(remoteAccessState)),
  remoteConnections: () =>
    delay(() => remoteAccessState.remoteHosts.map((host) => mockConnectionStatusOf(host))),
  tailscaleDiscovery: () => delay(() => structuredClone(mockTailscaleDiscovery)),
  pairRemoteHost: (target: RemotePairTarget, code: string) =>
    delay(() => {
      if (code.trim().length === 0) {
        fail({ kind: "invalid", message: "Enter the pairing code shown on the host computer." });
      }
      const now = Date.now();
      let name: string;
      let address: string | null = null;
      let tailscaleNodeId: string | null = null;
      let connectedAddress: string;
      if (target.kind === "tailscale_peer") {
        const peer = mockTailscaleDiscovery.peers.find(
          (candidate) => candidate.nodeId === target.nodeId,
        );
        if (!peer) {
          fail({
            kind: "invalid",
            message: `Tailscale peer ${target.nodeId} was not found on your tailnet.`,
          });
        }
        if (!peer.online) {
          fail({ kind: "invalid", message: `${peer.name} is offline on Tailscale.` });
        }
        const port = target.port ?? 47323;
        name = peer.hostName || peer.name;
        tailscaleNodeId = peer.nodeId;
        connectedAddress = `${peer.ip ?? "100.64.0.2"}:${String(port)}`;
        address = target.port !== null && target.port !== 47323 ? connectedAddress : null;
      } else {
        const trimmed = target.address.trim();
        if (!trimmed.includes(":")) {
          fail({
            kind: "invalid",
            message: "Enter the address as host:port (for example, 100.64.0.1:47323).",
          });
        }
        name = trimmed.split(":")[0] ?? trimmed;
        address = trimmed;
        connectedAddress = trimmed;
      }
      const existing = remoteAccessState.remoteHosts.find(
        (host) =>
          (tailscaleNodeId !== null && host.tailscaleNodeId === tailscaleNodeId) ||
          (address !== null && host.address === address),
      );
      const id = existing?.deviceId ?? `mock-remote-${String(now)}`;
      const saved = {
        deviceId: id,
        name: existing?.name ?? name,
        address,
        tailscaleNodeId,
        pairedAt: now,
        lastConnectedAt: now,
        updatedAt: now,
      };
      remoteAccessState = {
        ...remoteAccessState,
        remoteHosts: [
          saved,
          ...remoteAccessState.remoteHosts.filter((host) => host.deviceId !== id),
        ],
      };
      const connected: RemoteConnectionState = { state: "connected", address: connectedAddress };
      mockConnectionStates.set(id, connected);
      notifyRemoteConnectionChanged(id, connected);
      return mockConnectionStatusOf(saved);
    }),
  connectRemoteHost: (deviceId: DeviceId) =>
    delay(() => {
      const host = remoteAccessState.remoteHosts.find((entry) => entry.deviceId === deviceId);
      if (!host) {
        fail({ kind: "not_found", message: `Remote host ${deviceId} does not exist` });
      }
      const now = Date.now();
      const updated = { ...host, lastConnectedAt: now, updatedAt: now };
      remoteAccessState = {
        ...remoteAccessState,
        remoteHosts: remoteAccessState.remoteHosts.map((entry) =>
          entry.deviceId === deviceId ? updated : entry,
        ),
      };
      const statusBefore = mockConnectionStatusOf(updated);
      const addr =
        statusBefore.state.state === "connected"
          ? statusBefore.state.address
          : (updated.address ?? "100.64.0.2:47323");
      const connected: RemoteConnectionState = { state: "connected", address: addr };
      mockConnectionStates.set(deviceId, connected);
      notifyRemoteConnectionChanged(deviceId, connected);
      return mockConnectionStatusOf(updated);
    }),
  disconnectRemoteHost: (deviceId: DeviceId) =>
    delay(() => {
      const host = remoteAccessState.remoteHosts.find((entry) => entry.deviceId === deviceId);
      if (!host) {
        fail({ kind: "not_found", message: `Remote host ${deviceId} does not exist` });
      }
      const disconnected: RemoteConnectionState = { state: "disconnected" };
      mockConnectionStates.set(deviceId, disconnected);
      notifyRemoteConnectionChanged(deviceId, disconnected);
      return mockConnectionStatusOf(host);
    }),
  launchTelemetryStatus: () =>
    delay(() => ({
      state: { type: "local_build" as const },
      samplePayload: {
        installId:
          settings.launchTelemetry === "enabled"
            ? "550e8400-e29b-41d4-a716-446655440000"
            : "<random-install-id>",
        version: updateStatus.currentVersion,
      },
    })),
  updateStatus: () => delay(() => structuredClone(updateStatus)),
  listRepositories: (deviceId) =>
    delay(() => (isMockRemote(deviceId) ? [] : repositories.map((view) => ({ ...view })))),
  listMergeMethods: () =>
    delay(() => ({
      allowed: MOCK_MERGE_METHODS,
      preferred: mockMergeMethod ?? "merge",
      autoMerge: true,
    })),
  draftPullRequest: (streamId) =>
    new Promise((resolve) => {
      setTimeout(() => {
        const stream = findStream(streamId);
        resolve({
          title: stream.title,
          body: `## Summary\n${stream.intent.trim() || "What this changes and why."}\n\n## Changes\n- Drafted by an agent in the browser preview\n\n## Testing\n- Ran the unit tests`,
        });
      }, 1500);
    }),
  listReviewers: () => delay(() => ["hubot", "mona", "octocat"]),
  listPullRequests: (deviceId) =>
    delay(() => (isMockRemote(deviceId) ? [] : mockPulls.map((pr) => ({ ...pr })))),
  listStreams: (deviceId) =>
    delay(() =>
      isMockRemote(deviceId) ? [] : streams.filter((s) => s.origin !== "oracle").map(summarize),
    ),
  dingusPrompt: () => delay(mockDingusPrompt),
  dingusSkins: () => delay(() => ({ skins: dingusSkins, active: activeDingusSkin })),
  // No agent here: the preview writes a demo orb, after a moment's "thought".
  generateDingusSkin: async (description, previous, feedback) => {
    if (description.trim() === "" && previous === null)
      fail({ kind: "invalid", message: "Describe the skin you want." });
    await new Promise((resolve) => setTimeout(resolve, 1200));
    const source = mockSkinSource(description, feedback);
    return { source, problems: sourceProblems(source), leftOut: mockLeftOut(source) };
  },
  saveDingusSkinFile: (skinId) => {
    const skin = mockSkin(skinId);
    const contents = JSON.stringify(
      {
        format: "mergetray-dingus-skin",
        version: 1,
        name: skin.name,
        description: skin.description,
        source: skin.source,
        picture: skin.picture,
      },
      null,
      2,
    );
    const url = URL.createObjectURL(new Blob([contents], { type: "application/json" }));
    const link = document.createElement("a");
    link.href = url;
    link.download = `${skin.name}.dingus-skin.json`;
    link.click();
    URL.revokeObjectURL(url);
    return Promise.resolve(true);
  },
  pickDingusSkinFile: () =>
    new Promise((resolve) => {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = ".json,application/json";
      input.onchange = () => {
        const file = input.files?.[0];
        if (!file) {
          resolve(null);
          return;
        }
        void file.text().then(resolve, () => {
          resolve(null);
        });
      };
      input.oncancel = () => {
        resolve(null);
      };
      input.click();
    }),
  oracleStream: () => {
    const oracle = streams.find((s) => s.origin === "oracle");
    return oracle === undefined ? delay(() => null) : mockBackend.streamDetail(oracle.id);
  },
  oracleChats: (query, limit, offset) =>
    delay(() => {
      const oracle = streams.find((s) => s.origin === "oracle");
      if (oracle === undefined) return { items: [], total: 0, hasMore: false };
      const oracleSessions = mockSessions
        .filter((entry) => entry.session.streamId === oracle.id)
        .sort(
          (a, b) =>
            b.session.updatedAt - a.session.updatedAt ||
            b.session.createdAt - a.session.createdAt ||
            b.session.id.localeCompare(a.session.id),
        );
      const trimmed = query?.trim().toLowerCase() ?? "";
      const terms = trimmed.split(/\s+/).filter((term) => term !== "");
      const matched =
        terms.length === 0
          ? oracleSessions.map((entry) => ({
              session: { ...entry.session },
              snippet: null,
              matchedAt: null,
            }))
          : oracleSessions.flatMap((entry) => {
              const titleLower = entry.session.title.toLowerCase();
              const titleMatches = terms.every((term) => titleLower.includes(term));
              const matchingItem = [...entry.items].reverse().find((record) => {
                const text =
                  record.item.type === "user_message" ||
                  record.item.type === "agent_message" ||
                  record.item.type === "plan"
                    ? record.item.text
                    : "";
                const lower = text.toLowerCase();
                return terms.every((term) => lower.includes(term));
              });
              if (!titleMatches && matchingItem === undefined) return [];
              const snippetText =
                matchingItem !== undefined &&
                (matchingItem.item.type === "user_message" ||
                  matchingItem.item.type === "agent_message" ||
                  matchingItem.item.type === "plan")
                  ? matchingItem.item.text.replace(/\s+/g, " ").slice(0, 140)
                  : entry.session.title;
              return [
                {
                  session: { ...entry.session },
                  snippet: snippetText,
                  matchedAt: matchingItem?.completedAt ?? entry.session.updatedAt,
                },
              ];
            });
      const safeLimit = Math.min(Math.max(1, limit), 100);
      const safeOffset = Math.max(0, offset);
      const slice = matched.slice(safeOffset, safeOffset + safeLimit);
      return {
        items: slice,
        total: matched.length,
        hasMore: safeOffset + slice.length < matched.length,
      };
    }),
  runningTerminals: () =>
    delay(() =>
      terminals
        .filter((entry) => entry.session.endedAt === null && entry.session.sessionId === null)
        .flatMap((entry) =>
          streams
            .filter((stream) => stream.id === entry.session.streamId)
            .map((stream) => ({ terminal: entry.session, streamTitle: stream.title })),
        ),
    ),
  metrics: (query) => delay(() => mockMetrics(query)),
  listTriggers: () => delay(() => triggersMock.list()),
  // The preview doesn't check workflows attached to streams. The core does.
  validateWorkflow: (definition) => delay(() => validate(definition)),
  exportWorkflow: (workflowId) => delay(() => exportMockWorkflow(workflowId)),
  saveWorkflowYaml: async (workflowId) => {
    const view = attachedMock.has(workflowId)
      ? attachedMock.get(workflowId)
      : workflowsMock.get(workflowId);
    const yaml = exportMockWorkflow(workflowId);
    const slug =
      view.workflow.definition.name
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-")
        .replace(/^-|-$/g, "") || "workflow";
    const blob = new Blob([yaml], { type: "application/x-yaml" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = `${slug}.yaml`;
    link.click();
    URL.revokeObjectURL(url);
    return Promise.resolve(true);
  },
  pickWorkflowYaml: () =>
    new Promise((resolve) => {
      const input = document.createElement("input");
      input.type = "file";
      input.accept = ".yaml,.yml,text/yaml,application/x-yaml";
      input.onchange = () => {
        const file = input.files?.[0];
        if (!file) {
          resolve(null);
          return;
        }
        void file.text().then(resolve, () => {
          resolve(null);
        });
      };
      input.oncancel = () => {
        resolve(null);
      };
      input.click();
    }),
  attachedWorkflows: () =>
    delay(() =>
      attachedMock.list(
        repositories.map((view) => view.repository.id),
        handoffFrom,
      ),
    ),
  sharedNodes: () => delay(() => workflowsMock.sharedNodes()),
  listWorkflows: () => delay(() => workflowsMock.list()),
  streamWorkflowRuns: (streamId) => delay(() => workflowsMock.history(streamId)),
  workflow: (workflowId) =>
    delay(() =>
      attachedMock.has(workflowId) ? attachedMock.get(workflowId) : workflowsMock.get(workflowId),
    ),
  triggerDeliveries: (triggerId, limit) => delay(() => triggersMock.deliveries(triggerId, limit)),
  streamCode: (streamId, scope) =>
    delay(() => {
      const environment = environments.get(findStream(streamId).id);
      if (environment === undefined || environment.kind === "standalone") return null;
      const code = mockCode(
        environment,
        scope,
        mockSessions.find((m) => m.session.streamId === streamId)?.session ?? null,
      );
      const merged = mockPulls.find(
        (p) => p.streamId === streamId && p.snapshot.state === "merged",
      )?.snapshot;
      return merged === undefined
        ? code
        : {
            ...code,
            merged: {
              into: merged.baseBranch,
              commit: merged.timeline.findLast((item) => item.kind === "merged")?.sha ?? null,
            },
          };
    }),
  contextHistory: (streamId) => delay(() => contextMock.history(findStream(streamId).id)),
  streamDetail: (streamId) =>
    delay(() => {
      const stream = findStream(streamId);
      const ancestors: StreamSummary[] = [];
      let cursor = stream.parentId;
      while (cursor !== null) {
        const parent = findStream(cursor);
        ancestors.unshift(summarize(parent));
        cursor = parent.parentId;
      }
      const summary = summarize(stream);
      const pr = openPull(stream.id);
      const activeRules: RuleId[] = [];
      for (const item of summary.status.pendingActions) {
        if (!activeRules.includes(item.rule)) activeRules.push(item.rule);
      }
      if (pr !== undefined) {
        if (pr.snapshot.mergeable === "conflicting" && !activeRules.includes("pr_conflicts")) {
          activeRules.push("pr_conflicts");
        }
        if (pr.snapshot.checks.state === "failing" && !activeRules.includes("pr_checks_failing")) {
          activeRules.push("pr_checks_failing");
        }
        if (
          pr.snapshot.viewerIsAuthor &&
          pr.snapshot.mergeable !== "conflicting" &&
          !activeRules.includes("pr_branch_update_available")
        ) {
          activeRules.push("pr_branch_update_available");
        }
        if (
          !pr.snapshot.viewerIsAuthor &&
          !activeRules.includes("pr_review_requested_from_you") &&
          !activeRules.includes("pr_changed_since_your_review")
        ) {
          activeRules.push("pr_review_available");
        }
      }
      if (mockComments(stream.id).some((comment) => comment.status === "open")) {
        activeRules.push("local_comments_open");
      }
      const interruptActions: StreamWorkflowAction[] = [];
      const streamSessions = mockSessions.filter(
        (m) => m.session.streamId === stream.id && m.session.endedAt === null,
      );
      for (const m of streamSessions) {
        if (m.session.state === "waiting_for_approval") {
          interruptActions.push({
            id: `interrupt:approval:${m.session.id}`,
            label: "Review approval",
            source: { kind: "interrupt" },
            action: { kind: "open_session", sessionId: m.session.id },
            primary: false,
            unavailable: null,
            provider: m.session.provider,
            caution: null,
          });
        } else if (m.session.state === "waiting_for_input") {
          interruptActions.push({
            id: `interrupt:input:${m.session.id}`,
            label: "Answer agent",
            source: { kind: "interrupt" },
            action: { kind: "open_session", sessionId: m.session.id },
            primary: false,
            unavailable: null,
            provider: m.session.provider,
            caution: null,
          });
        }
      }
      const titled = stream.title.trim() !== "" && stream.title !== "Untitled stream";
      const hasContext = titled || stream.intent.trim() !== "" || streamSessions.length > 0;
      return {
        readSources: readingSources(streamId),
        streamWorkflow: mockStreamWorkflow(streamId),
        attachedWorkflow: demoView(
          attachedMock.view(
            streamId,
            stream.repositoryId,
            settings.defaultAgent ?? "codex",
            activeRules,
            interruptActions,
            hasContext,
            stream.kind === "issue",
            openDeliveryOf(stream.id),
          ),
          summary.readiness,
        ),
        context: contextMock.state(stream.id),
        contextThreads: threadsMock.threads(stream.id),
        hasStoredFiles: storedFileStreams.has(stream.id),
        summary,
        commentStates: commentStates.filter((state) =>
          links.some((link) => link.id === state.linkId && link.streamId === stream.id),
        ),
        branchUpdateActions:
          pr && pr.snapshot.viewerIsAuthor && pr.snapshot.mergeable !== "conflicting"
            ? attachedMock.actionsForRule(stream.id, "pr_branch_update_available")
            : [],
        localCommentActions: mockComments(stream.id).some((comment) => comment.status === "open")
          ? attachedMock.actionsForRule(stream.id, "local_comments_open")
          : [],
        fixedReviewThreads: mockFixedThreads(stream.id),
        localReviewActions: pr
          ? []
          : attachedMock.actionsForRule(stream.id, "local_review_available"),
        reviewActions:
          pr &&
          !summary.status.pendingActions.some(
            (item) =>
              item.rule === "pr_review_requested_from_you" ||
              item.rule === "pr_changed_since_your_review",
          )
            ? attachedMock.actionsForRule(stream.id, "pr_review_available")
            : [],
        repository: repositories.find((view) => view.repository.id === stream.repositoryId) ?? null,
        ancestors,
        descendants: mockDescendants(stream.id),
        links: links.filter((link) => link.streamId === stream.id),
        actions: actions.filter((entry) => entry.streamId === stream.id),
        events: events.filter((event) => event.streamId === stream.id),
        environment: (() => {
          const environment = environments.get(stream.id);
          if (!environment) return null;
          return {
            environment: { ...environment },
            health:
              environment.state === "retired"
                ? { state: "retired" as const }
                : { state: "ready" as const },
          };
        })(),
        sessions: mockSessions.filter((m) => m.session.streamId === stream.id).map(sessionSummary),
        pullRequest: mockPullRequest(stream.id),
        pullRequestPreparation: pullRequestPreparations.get(stream.id) ?? null,
        pullRequestNeedsYou: (() => {
          const readiness = mockReadiness(stream);
          return readiness.target.kind === "pull_request" && readiness.category === "needs_you";
        })(),
        terminals: terminals
          .filter((t) => t.session.streamId === stream.id && t.session.sessionId === null)
          .slice(0, 5)
          .map((t) => ({
            session: { ...t.session },
            running: t.session.endedAt === null,
            tail: t.output
              .split(/\r?\n/)
              .filter((line) => line.trim() !== "")
              .slice(-12),
          })),
      };
    }),
  actionLog: (limit) => delay(() => actions.slice(0, limit)),
  inspectRepository: (path) =>
    delay(() => {
      if (!path.startsWith("/"))
        fail({ kind: "invalid", message: "Choose a folder by its full path." });
      const existing = repositories.find((view) => view.repository.clonePath === path);
      const repo = existing?.repository.repo ?? null;
      return {
        path,
        repo,
        hasOriginRemote: repo !== null,
        defaultBranch: "main",
        defaultBranchSource: repo ? ("origin_head" as const) : ("local_head" as const),
        existingRepositoryId: existing?.repository.id ?? null,
      };
    }),
  resolveSource: (text, repositoryId) =>
    delay(() => {
      const trimmed = text.trim();
      const contextRepo = repositories.find((view) => view.repository.id === repositoryId)
        ?.repository.repo;
      const reference = parseMockReference(trimmed, contextRepo ?? undefined);
      if (reference === null && /^#?\d+$/.test(trimmed)) {
        // As in the core: shorthand needs the stream's own GitHub repository.
        fail({
          kind: "source",
          message:
            contextRepo === null
              ? "This repository has no GitHub remote, so name the issue's repository, like owner/repo#123, or paste its URL."
              : "Include the repository, like owner/repo#123, or choose a repository first.",
        });
      }
      if (reference === null) {
        fail({
          kind: "source",
          message: `That doesn't look like a GitHub issue link or reference: "${trimmed}".`,
        });
      }
      const source = fetchMockSource(reference, Date.now());
      return {
        input: reference,
        source,
        linkedStreams: links
          .filter((link) => sourceKey(link.source) === sourceKey(source))
          .map((link) => summarize(findStream(link.streamId))),
        matchedRepositoryId:
          source.kind === "github_issue"
            ? (repositories.find(
                (view) =>
                  view.repository.repo?.owner === source.issue.repo.owner &&
                  view.repository.repo.name === source.issue.repo.name,
              )?.repository.id ?? null)
            : null,
      };
    }),
  streamPreviews: (streamId) => delay(() => mockPreviews(streamId)),
  simulatorDevice: (streamId, serverId) =>
    delay(() => {
      if (!runningPreview(streamId, serverId))
        fail({ kind: "invalid", message: "This server isn't running in a simulator." });
      return mockSimulatorDevice(mockSimulatorUdid(previewKey(streamId, serverId)), true);
    }),
  attachSimulator: (streamId, serverId, onFeed) =>
    delay(() => attachMockSimulator(mockSimulatorUdid(previewKey(streamId, serverId)), onFeed)),
  detachSimulator: async (token) => {
    detachMockSimulator(token);
    await Promise.resolve();
  },
  inspectEnvironment: (streamId) =>
    delay(() => {
      const environment = environments.get(streamId);
      if (!environment) return null;
      const active = environment.state === "active";
      return {
        environment: { ...environment },
        health: active ? { state: "ready" as const } : { state: "retired" as const },
        unexpectedBranch: null,
        changedPaths:
          active && environment.kind !== "standalone"
            ? mockCode(environment, { type: "uncommitted" }, null).uncommittedFiles
            : null,
        commitsAheadOfBase: 0,
        unpushedCommits: 0,
        runningTerminals: terminals.filter(
          (t) => t.session.streamId === streamId && t.session.endedAt === null,
        ).length,
      };
    }),
  attachTerminal: (terminalId, onEvent) =>
    delay(() => {
      const terminal = terminals.find((t) => t.session.id === terminalId);
      if (!terminal) fail({ kind: "not_found", message: "Terminal not found" });
      onEvent({ type: "output", data: encode(terminal.output) });
      if (terminal.session.endedAt !== null) {
        onEvent({ type: "exited", code: terminal.session.exitCode });
        return null;
      }
      terminal.viewer?.({
        type: "taken_over",
        deviceId: deviceIdentity.id,
        deviceName: deviceIdentity.name,
      });
      terminal.viewer = onEvent;
      viewerTokens += 1;
      terminal.viewerToken = viewerTokens;
      return viewerTokens;
    }),
  detachTerminal: async (terminalId, token) => {
    await Promise.resolve();
    const terminal = terminals.find((t) => t.session.id === terminalId);
    if (terminal?.viewerToken === token) terminal.viewer = null;
  },
  writeTerminal: async (terminalId, data) => {
    const terminal = terminals.find((t) => t.session.id === terminalId);
    if (
      terminal?.session.endedAt === null &&
      terminal.setupTarget !== undefined &&
      data.includes("\r")
    ) {
      const target = terminal.setupTarget;
      if (target.kind === "install_agent") {
        const command = SESSION_PROVIDERS[target.agent].command;
        const bin = `/Users/demo/.local/bin/${command}`;
        mockAgents[command] = bin;
        mockAgentAuth[command] = "signed_out";
        terminalOutput(terminal, `\r\nInstalled ${bin}`);
      } else if (target.kind === "sign_in_agent") {
        const command = SESSION_PROVIDERS[target.agent].command;
        mockAgents[command] ??= `/Users/demo/.local/bin/${command}`;
        mockAgentAuth[command] = "signed_in";
        terminalOutput(terminal, `\r\nSigned in to ${SESSION_PROVIDERS[target.agent].name}`);
      } else if (target.kind === "install_git") {
        mockGit = "/Library/Developer/CommandLineTools/usr/bin/git";
        terminalOutput(terminal, "\r\nInstalled Command Line Tools");
      } else if (target.kind === "install_github_cli") {
        mockGhPath = "/opt/homebrew/bin/gh";
        mockGhAuth = "signed_out";
        terminalOutput(terminal, "\r\nInstalled /opt/homebrew/bin/gh");
      } else {
        mockGhPath ??= "/opt/homebrew/bin/gh";
        mockGhAuth = "signed_in";
        terminalOutput(terminal, "\r\nLogged in to github.com");
      }
    }
    if (terminal?.session.endedAt === null) {
      terminalOutput(terminal, data.replace(/\r/g, `\r\n${terminal.session.cwd} $ `));
    }
    await Promise.resolve();
  },
  resizeTerminal: async () => {
    await Promise.resolve();
  },
  contextImage: (_streamId, path) =>
    delay(() => {
      if (!path.startsWith("/Users/demo/.mergetray/context-images/"))
        fail({ kind: "invalid", message: "That image isn't in this stream's context." });
      return `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="600" height="300"><rect width="600" height="300" fill="#d8dee9"/><text x="300" y="158" font-family="sans-serif" font-size="22" text-anchor="middle" fill="#4c566a">Uploaded image</text></svg>')}`;
    }),
  pullRequestAvatar: (url) =>
    delay(() => {
      // A colored square per address, standing in for GitHub's picture.
      let hue = 7;
      for (let i = 0; i < url.length; i += 1) hue = (hue * 31 + url.charCodeAt(i)) % 360;
      return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><rect width="64" height="64" fill="hsl(${String(hue)} 55% 55%)"/><circle cx="32" cy="26" r="11" fill="#fff" opacity=".85"/><rect x="14" y="42" width="36" height="22" rx="11" fill="#fff" opacity=".85"/></svg>`)}`;
    }),
  commentImage: (url) =>
    delay(() => {
      // The core loads public https images; the mock draws a labeled placeholder.
      if (!url.startsWith("https://"))
        fail({
          kind: "invalid",
          message: `${url} isn't an https image address MergeTray can load`,
        });
      const name = url.split("/").pop() ?? url;
      return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="491" height="120"><rect width="491" height="120" rx="8" fill="#2e3440"/><text x="245" y="66" font-family="monospace" font-size="16" text-anchor="middle" fill="#d8dee9">${name.replace(/[<>&"]/g, "")}</text></svg>`)}`;
    }),
  attachedImage: (path) =>
    delay(() => {
      const name = path.split("/").pop() ?? path;
      return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="750"><rect width="1200" height="750" fill="#d8dee9"/><circle cx="600" cy="300" r="150" fill="#5e81ac"/><text x="600" y="560" font-family="sans-serif" font-size="48" text-anchor="middle" fill="#4c566a">${name.replace(/[<>&"]/g, "")}</text></svg>`)}`;
    }),
  uploadStreamFile: (streamId, path, deviceId) =>
    delay(() => {
      if (deviceId === undefined) return path;
      const name = path.split(/[\\/]/).at(-1) ?? "attachment";
      return `/Users/demo/.mergetray/stream-files/${streamId}/${crypto.randomUUID()}/${name}`;
    }),
  sessionImage: () =>
    Promise.resolve(
      "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aZYkAAAAASUVORK5CYII=",
    ),
  sessionFilePath: (sessionId, path) =>
    delay(() => {
      const m = findMockSession(sessionId);
      const root = environments.get(m.session.streamId)?.path;
      if (!root) fail({ kind: "invalid", message: "Session has no working folder" });
      if (path.includes(".."))
        fail({ kind: "invalid", message: "File is outside the working folder" });
      if (path.startsWith("/")) {
        if (!path.startsWith(`${root}/`))
          fail({ kind: "invalid", message: "File is outside the working folder" });
        return path;
      }
      return `${root}/${path.replace(/^\.\//, "")}`;
    }),
  sessionDetail: (sessionId) =>
    delay(() => {
      const m = findMockSession(sessionId);
      const terminal = terminals.find((t) => t.session.sessionId === m.session.id);
      return {
        terminal: terminal
          ? {
              session: { ...terminal.session },
              running: terminal.session.endedAt === null,
              tail: terminal.output.split("\n").slice(-5),
            }
          : null,
        readSources: readingSources(m.session.streamId).filter(
          (source) => source.type === "session_output" && source.sessionId === sessionId,
        ),
        unreadSources: unreadSources(m.session.streamId).filter(
          (source) => source.type === "session_output" && source.sessionId === sessionId,
        ),
        refillResumeAt: refillResumes.get(sessionId) ?? null,
        eventWatch: eventWatches.get(sessionId) ?? null,
        summary: sessionSummary(m),
        // As on a Mac, where every session but an observation can run commands.
        commands:
          m.session.executionPolicy.kind === "observation"
            ? {
                kind: "unavailable" as const,
                reason:
                  "Observation sessions are read-only: they check, and never run commands or edit files.",
              }
            : { kind: "available" as const },
        items: [...m.items],
        taskResult: m.taskResult,
        // None in the website's demo: the hint changes the composer's height.
        suggestion:
          !WEBSITE_DEMO &&
          m.session.provider === "claude_code" &&
          m.session.state === "idle" &&
          m.session.endedAt === null &&
          m.turns.at(-1)?.status === "completed"
            ? {
                turnId: m.turns.at(-1)?.turnId ?? "",
                text: "Compare the approaches before implementing.",
              }
            : null,
        turns: m.turns.map((t) => ({ ...t })),
        approvals: m.approvals.map((a) => ({ ...a })),
        queuedMessages: (queuedMessages.get(sessionId) ?? []).map((q) => ({
          ...q,
          files: [...q.files],
        })),
      };
    }),
  attachSession: (sessionId, onEvent) =>
    delay(() => {
      const m = findMockSession(sessionId);
      onEvent({ type: "snapshot", streaming: [] });
      viewerTokens += 1;
      m.viewers.set(viewerTokens, onEvent);
      return viewerTokens;
    }),
  detachSession: async (sessionId, token) => {
    await Promise.resolve();
    mockSessions.find((m) => m.session.id === sessionId)?.viewers.delete(token);
  },
  voiceStatus: () => delay(() => mockVoiceStatus()),
  // The browser preview has no speech service: it hears a fixed question and says nothing.
  voiceListen: (onEvent) =>
    delay(() => {
      if (!mockVoiceKey) fail({ kind: "invalid", message: MOCK_NO_VOICE_KEY });
      viewerTokens += 1;
      mockHearings.set(viewerTokens, onEvent);
      return viewerTokens;
    }),
  voiceHear: (token) =>
    delay(() => {
      mockHearings.get(token)?.({ type: "words", text: "What needs" });
    }),
  voiceEndListening: (token, commit) =>
    delay(() => {
      const onEvent = mockHearings.get(token);
      mockHearings.delete(token);
      if (commit) onEvent?.({ type: "heard", text: "What needs me?" });
    }),
  attachVoice: () =>
    delay(() => {
      if (!mockVoiceKey) fail({ kind: "invalid", message: MOCK_NO_VOICE_KEY });
      viewerTokens += 1;
      return viewerTokens;
    }),
  detachVoice: () => Promise.resolve(),
  cancelVoice: () => Promise.resolve(),
  voiceSample: (_voice, onEvent) =>
    delay(() => {
      onEvent({ type: "line_done", seq: 0 });
    }),
  openMicrophoneSettings: () => Promise.resolve(),
  notificationStatus: () => delay(() => mockNotificationStatus()),
  requestNotificationPermission: () => delay(() => mockNotificationStatus()),
  sendTestNotification: () => delay(() => undefined),
  openNotificationSettings: () => Promise.resolve(),
  focusStream: () => Promise.resolve(),
  onLinearHandoff: () => Promise.resolve(() => undefined),
  observationTools: () =>
    Promise.reject(
      new Error("Browser preview cannot discover or enforce Codex observation tools."),
    ),
  promptCommands: (_streamId, provider) =>
    delay(() => [
      {
        name: "review",
        description: "Review the current changes",
        invocation: provider === "codex" ? "$review" : "/review",
      },
      {
        name: "test-audit",
        description: "Audit meaningful test coverage",
        invocation: provider === "codex" ? "$test-audit" : "/test-audit",
      },
    ]),
  searchPromptFiles: (_streamId, _provider, query) =>
    delay(() =>
      ["src/main.rs", "src/App.tsx", "docs/STATE-AND-EVENTS.md", "README.md"]
        .filter((path) => path.toLowerCase().includes(query.toLowerCase()))
        .map((relativePath) => ({ relativePath, path: `/Users/demo/project/${relativePath}` })),
    ),
  listModels: (provider) =>
    delay(() =>
      provider === "antigravity"
        ? [
            {
              id: "gemini-4-hydrogen",
              displayName: "Gemini 4 Hydrogen",
              resolvedId: null,
              isDefault: true,
              efforts: ["low", "medium", "high", "xhigh"],
              defaultEffort: "high",
            },
          ]
        : provider === "pi"
          ? [
              {
                id: "anthropic/claude-sonnet-5-5",
                displayName: "Claude Sonnet 5.5 (anthropic)",
                resolvedId: null,
                isDefault: true,
                efforts: ["off", "minimal", "low", "medium", "high"],
                defaultEffort: "medium",
              },
              {
                id: "openrouter/~openai/gpt-luna-latest",
                displayName: "GPT Luna (openrouter)",
                resolvedId: null,
                isDefault: false,
                efforts: ["off", "low", "medium", "high", "xhigh"],
                defaultEffort: null,
              },
              {
                id: "ollama/qwen3.8-coder",
                displayName: "qwen3.8-coder (ollama)",
                resolvedId: null,
                isDefault: false,
                efforts: [],
                defaultEffort: null,
              },
            ]
          : provider === "claude_code"
            ? ["Fable", "Opus", "Sonnet", "Haiku"].map((name) => ({
                id: name.toLowerCase(),
                displayName: `${name} 5.5`,
                resolvedId: claudeModel(name.toLowerCase()),
                isDefault: name === "Opus",
                efforts: ["low", "medium", "high", "xhigh", "max"],
                defaultEffort: null,
              }))
            : [
                {
                  id: "gpt-6-astra",
                  displayName: "GPT-6-Astra",
                  resolvedId: null,
                  isDefault: true,
                  efforts: ["low", "medium", "high", "xhigh"],
                  defaultEffort: "medium",
                },
                {
                  id: "gpt-6-luna",
                  displayName: "GPT-6-Luna",
                  resolvedId: null,
                  isDefault: false,
                  efforts: ["low", "medium", "high"],
                  defaultEffort: "medium",
                },
              ],
    ),
  worktrees: () =>
    delay(() => {
      const root = "/Users/demo/.mergetray/worktrees";
      const repository = repositories[0]?.repository;
      if (repository && strayWorktrees.length === 0 && !seededStrays) {
        seededStrays = true;
        strayWorktrees = [
          {
            path: `${root}/acme-widgets/old-experiment-1a2b3c`,
            kind: "orphaned",
            repositoryId: repository.id,
            repository: "acme/widgets",
            branch: "mergetray/old-experiment-1a2b3c",
            stream: null,
            changedPaths: 0,
            blocker: null,
            forceCleanable: false,
          },
          {
            path: `${root}/acme-widgets/deleted-by-hand-4d5e6f`,
            kind: "missing",
            repositoryId: repository.id,
            repository: "acme/widgets",
            branch: "mergetray/deleted-by-hand-4d5e6f",
            stream: null,
            changedPaths: null,
            blocker: null,
            forceCleanable: false,
          },
        ];
      }
      const fromStreams: WorktreeEntry[] = [...environments.values()]
        .filter(
          (environment) => environment.state === "active" && environment.kind !== "standalone",
        )
        .map((environment) => {
          const stream = findStream(environment.streamId);
          const hasTerminal = terminals.some(
            (t) => t.session.streamId === stream.id && t.session.endedAt === null,
          );
          const kind = stream.attention === "done" ? ("finished" as const) : ("in_use" as const);
          return {
            path: environment.path,
            kind,
            repositoryId: environment.repositoryId,
            repository: "acme/widgets",
            branch: environment.branch,
            stream: { id: stream.id, title: stream.title, attention: stream.attention },
            changedPaths: 0,
            blocker: hasTerminal ? "a terminal or agent is running in it" : null,
            forceCleanable: kind === "finished" && hasTerminal,
          };
        });
      return { root, entries: [...fromStreams, ...strayWorktrees], problems: [] };
    }),
  diagnostics: () =>
    delay(() => ({
      tools: {
        git: "/usr/bin/git",
        gh: "/opt/homebrew/bin/gh",
        codex: null,
        claude: "/Users/demo/.local/bin/claude",
        pi: "/Users/demo/.nvm/versions/node/v24.22.1/bin/pi",
        agy: "/Users/demo/.local/bin/agy",
        tailscale: "/usr/local/bin/tailscale",
        xcrun: "/usr/bin/xcrun",
        axe: null,
        sandboxExec: "/usr/bin/sandbox-exec",
        pathEnv: "/opt/homebrew/bin:/usr/bin:/bin",
        pathSource: "fallback" as const,
        pathNote: "Browser preview: no real tools are used.",
      },
      databasePath: null,
      build: { kind: "dev", commit: null },
      toolActivity: [],
      openFileLimit: 10240,
      openFiles: 42,
      codex: null,
    })),
  agentTools: () => delay(() => ({ ...mockAgents })),
  setupStatus: () =>
    delay((): SetupStatus => ({
      codex: { path: mockAgents.codex, auth: mockAgentAuth.codex },
      claude: { path: mockAgents.claude, auth: mockAgentAuth.claude },
      pi: { path: mockAgents.pi, auth: mockAgentAuth.pi },
      agy: { path: mockAgents.agy, auth: mockAgentAuth.agy },
      git: mockGit,
      gh: { path: mockGhPath, auth: mockGhAuth },
      canInstallGh: true,
    })),
  runningSetupTerminals: () =>
    delay(() =>
      terminals
        .filter((t) => t.session.streamId === "" && t.session.endedAt === null)
        .map((t) => t.session.id),
    ),
  pickFolder: () => delay(() => "/Users/demo/code/gadgets"),
  pickFiles: () => delay(() => ["/Users/demo/Desktop/screenshot.png"]),
  pickImages: () =>
    delay(() => ["/Users/demo/Desktop/mockup.png", "/Users/demo/Desktop/mockup-detail.png"]),
  revealPath: async () => {
    await Promise.resolve();
  },
  openUrl: async (url) => {
    window.open(url, "_blank", "noopener");
    await Promise.resolve();
  },
  clipboardFilePaths: () => delay(() => []),
  // A browser has no native views; the preview falls back to an iframe.
  previewView: null,
  // The browser preview has one window; a drag let go outside it has no target.
  windowUnderPointer: () => Promise.resolve({ window: "main", x: -1, y: -1 }),
  // The browser preview's windows close with \`window.close()\`.
  closePanelWindow: () => Promise.resolve(),
  // The browser's own \`screenX\` and \`screenY\` are right here.
  panelWindowPlace: () => Promise.resolve(null),
  onPanelWindowMoved: () =>
    Promise.resolve(() => {
      // The browser mock's windows only know their own place.
    }),
  onFileDrag: async (listener) => {
    // A browser gives dropped files' names, not their paths, so the mock
    // pretends they came from the desktop.
    const controller = new AbortController();
    const options = { signal: controller.signal };
    document.addEventListener(
      "dragover",
      (event) => {
        event.preventDefault();
        listener({ type: "over", x: event.clientX, y: event.clientY });
      },
      options,
    );
    document.addEventListener(
      "dragleave",
      (event) => {
        if (event.relatedTarget === null) listener({ type: "leave" });
      },
      options,
    );
    document.addEventListener(
      "drop",
      (event) => {
        event.preventDefault();
        const files = Array.from(event.dataTransfer?.files ?? []);
        const paths = files.map((file) => `/Users/demo/Desktop/${file.name}`);
        listener({ type: "drop", paths, x: event.clientX, y: event.clientY });
      },
      options,
    );
    await Promise.resolve();
    return () => {
      controller.abort();
    };
  },
  onStateChanged: async (listener) => {
    listeners.add(listener);
    await Promise.resolve();
    return () => listeners.delete(listener);
  },
  onStreamGitChanged: () => Promise.resolve(() => undefined),
  onStreamFilesChanged: () => Promise.resolve(() => undefined),
  onRemoteConnectionChanged: async (listener) => {
    remoteConnectionListeners.add(listener);
    await Promise.resolve();
    return () => {
      remoteConnectionListeners.delete(listener);
    };
  },
  // The browser preview has no URL scheme, command line, notifications, or app menu.
  onLink: () => Promise.resolve(() => undefined),

  setToolsMenu: (entries) => {
    toolsMenuEntries = entries;
    return Promise.resolve();
  },
  onToolMenu: async (listener) => {
    toolMenuListeners.add(listener);
    await Promise.resolve();
    return () => {
      toolMenuListeners.delete(listener);
    };
  },
  // The browser zooms the page itself.
  interfaceZoom: () => Promise.resolve(1),
  onZoom: () => Promise.resolve(() => undefined),
  zoom: () => Promise.resolve(),
};

let toolsMenuEntries: ToolMenuEntry[] = [];
const toolMenuListeners = new Set<(id: string) => void>();

/** The current View menu entries registered by the open stream, for tests. */
export function currentToolsMenu(): ToolMenuEntry[] {
  return toolsMenuEntries;
}

/** Triggers a View menu item by id, for tests. */
export function selectToolMenuItem(id: string): void {
  for (const listener of toolMenuListeners) listener(id);
}

seed();
playLiveWorkspace();

/**
 * The browser preview's workspace keeps moving, slowly, so Happening now has
 * something to show: a session asks for input and resumes, a second session
 * splits off and ends, and a pull request's checks run, pass, run and fail.
 * Off in tests, in the website's demo, with `?empty`, and with `?still`.
 */
function playLiveWorkspace() {
  const params = new URLSearchParams(window.location.search);
  if (WEBSITE_DEMO || import.meta.env.MODE === "test" || params.has("still") || params.has("empty"))
    return;
  const byTitle = (title: string) => streams.find((stream) => stream.title === title)?.id;
  const search = byTitle("Search by instructor");
  if (search !== undefined)
    execute({
      type: "start_session",
      executionPolicy: { kind: "ordinary" },
      streamId: search,
      provider: "codex",
      prompt: "hang Write tests for the instructor picker",
      files: [],
      model: null,
      effort: null,
    });
  const sessionsOf = (id: string | undefined) =>
    mockSessions.filter((m) => m.session.streamId === id);
  const pull = mockPulls.find((pr) => pr.snapshot.state === "open");
  const lanes = ["build", "lint", "test", "e2e"];
  const checks = (done: number, last: "passing" | "failing") =>
    checksOf(
      Object.fromEntries(
        lanes.map((lane, i) => [
          lane,
          i < done ? "passing" : i === lanes.length - 1 && done >= lanes.length ? last : "pending",
        ]),
      ),
    );
  const setState = (m: MockSession | undefined, state: Session["state"]) => {
    if (m) m.session.state = state;
  };
  const steps: (() => void)[] = [
    () => {
      setState(sessionsOf(byTitle("Compare lesson packages"))[0], "waiting_for_input");
    },
    () => {
      if (pull) pull.snapshot.checks = checks(1, "passing");
    },
    () => {
      setState(sessionsOf(search)[1], "idle");
    },
    () => {
      if (pull) pull.snapshot.checks = checks(4, "passing");
    },
    () => {
      setState(sessionsOf(byTitle("Compare lesson packages"))[0], "working");
    },
    () => {
      setState(sessionsOf(search)[1], "working");
      if (pull) pull.snapshot.checks = checks(2, "failing");
    },
    () => {
      if (pull) pull.snapshot.checks = checks(4, "failing");
    },
    () => {
      if (pull) pull.snapshot.checks = checks(0, "passing");
    },
  ];
  let next = 0;
  setInterval(() => {
    steps[next % steps.length]?.();
    next += 1;
    if (pull) pull.fetchedAt = Date.now();
    for (const listener of listeners) listener();
  }, 4500);
}

// The website's color-blind switch: the page tells each embedded app which
// color vision to use, and the app follows it like its own setting.
if (WEBSITE_DEMO)
  window.addEventListener("message", (event: MessageEvent) => {
    const data: unknown = event.data;
    if (
      typeof data !== "object" ||
      data === null ||
      !("type" in data) ||
      data.type !== "mergetray-demo:vision" ||
      !("value" in data)
    )
      return;
    const colorVision = data.value === "red_green" ? "red_green" : "standard";
    if (settings.colorVision === colorVision) return;
    settings = { ...settings, colorVision };
    for (const listener of listeners) listener();
  });

// The mock seeds fresh ids each time it runs, so a hot update would leave the
// app showing streams that are gone. Reload the page instead.
import.meta.hot?.accept(() => {
  window.location.reload();
});

/** As in the core: the step or task, then what the agent is doing in its current turn. */
function mockWorkingLabel(m: MockSession, step: string | null, fallback: string): string {
  const doing = latestDoing(
    m.items.filter((record) => record.turnId === m.session.currentTurnId).map(({ item }) => item),
  );
  const task = m.session.task;
  const reviewing = reviewOf(m.session);
  const purpose = task === null ? null : task.kind === "definition" ? task.purpose : task.kind;
  const work =
    reviewing !== null
      ? `Review #${String(reviewing)}`
      : purpose === null || purpose === "automation_task"
        ? null
        : TASK_NAMES[purpose];
  return workingLabel(step, work, doing, fallback);
}

/** The pull request a session reviews, when started for a pull-request review task. */
function reviewOf(session: Session): number | null {
  const task = session.task;
  if (task === null) return null;
  if (task.kind === "review_pull_request") return task.number;
  if (task.kind === "definition" && task.purpose === "review_pull_request") return task.number;
  return null;
}

function isActiveSession(session: Session): boolean {
  const state = session.state;
  return (
    state === "starting" ||
    state === "working" ||
    state === "waiting_for_approval" ||
    state === "waiting_for_input"
  );
}

/** The core's `RuleId::waiting_on`, approximated for the preview. */
const MOCK_WAITING_ON: Partial<Record<RuleId, WaitingOn>> = {
  pr_awaiting_review: "review",
  pr_awaiting_re_review: "review",
  pr_checks_pending: "checks",
  pr_merge_queued: "merge",
  pr_auto_merge: "merge",
  pr_base_not_merged: "base_pull_request",
  issue_building: "sub_streams",
  session_watching: "events",
  pr_waiting_for_changes: "author",
  pr_you_approved: "author",
  pr_merge_blocked: "github",
};

function mockWaitingOn(rule: RuleId): WaitingOn | null {
  return MOCK_WAITING_ON[rule] ?? null;
}
