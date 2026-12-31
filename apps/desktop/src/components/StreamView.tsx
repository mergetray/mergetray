import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { openDialog } from "../lib/keyboardTargets";
import { cancelCodeFile, requestCodeFile } from "../lib/codeFocus";
import { StreamWorkflow } from "./StreamWorkflow";
import { useVisiblePullRequestUpdates } from "../lib/useVisiblePullRequestUpdates";
import type { ReadinessTarget } from "../bindings/ReadinessTarget";
import { useRepositoryAgentConfigPrompt } from "./RepositoryAgentConfigDialog";
import { StreamSection } from "./StreamSection";
import { ContextDoc } from "./ContextDoc";
import { isNew, isUntouched, takeTitleFocus } from "../lib/newStream";
import { restore, sweepAway } from "../lib/poof";
import { DescriptionList } from "./DescriptionList";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { Notice } from "./Notice";
import {
  lazy,
  Suspense,
  Fragment,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useReducer,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";

import { apiErrorOf, backend } from "../api";
import {
  restoreChangeOf,
  StreamDeviceProvider,
  useArchiveStreams,
  useDeviceIdentity,
  useRemoteConnections,
  useStreamDevice,
  useWorkflow,
  useDispatch,
  useEnvironmentInspection,
  useSettings,
  useStreamDetail,
} from "../api/queries";
import { offlineDeviceName, streamDeviceLabel } from "../lib/devices";
import type { Action } from "../bindings/Action";
import { activityEvents, eventLabel, mergeByTime, streamActivity } from "../lib/activity";
import type { Event } from "../bindings/Event";
import type { ActionRecord } from "../bindings/ActionRecord";
import type { Readiness } from "../bindings/Readiness";
import type { RepositoryCommand } from "../bindings/RepositoryCommand";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { SessionId } from "../bindings/SessionId";
import type { StreamId } from "../bindings/StreamId";
import type { StreamTab } from "../bindings/StreamTab";
import type { StreamPlace } from "../bindings/StreamPlace";
import type { StreamLink } from "../bindings/StreamLink";
import { absoluteDate, actionRecordLabel, relativeTime } from "../lib/format";
import type { ReadSource } from "../bindings/ReadSource";
import { rememberedTab, rememberTab } from "../lib/streamTabs";
import { DEMO_SCENE, WEBSITE_DEMO } from "../lib/websiteDemo";
import { readStored } from "../lib/storage";
import { AttentionMenu } from "./AttentionMenu";
import { ErrorNotice } from "./ErrorNotice";
import { EnvironmentCard } from "./EnvironmentCard";
import { Spinner } from "./Spinner";
import { CommentEntry, commentEntries, type IssueCommentEntry } from "./CommentEntry";
import { ReviewThreadsEntry } from "./ReviewThreadsEntry";
import type { ReviewThread } from "../bindings/ReviewThread";
import { ArchiveStreamDialog } from "./ArchiveStreamDialog";
import { CreatePullRequestDialog } from "./CreatePullRequestDialog";
import { CommitDialog } from "./CommitDialog";
import { UpdatePullRequestDialog } from "./UpdatePullRequestDialog";
import { StreamGitMenu } from "./StreamGitMenu";
import { headerHasPrimaryAction, StreamHeaderActions } from "./StreamHeaderActions";
import { StreamFooter } from "./StreamFooter";
import { Expandable } from "./Expandable";
import { PullRequestsSection } from "./PullRequestsSection";
import {
  SessionsPanel,
  holdTerminal,
  openTerminal as openTerminalIn,
  type DockedTerminal,
  type SessionSelection,
} from "./SessionsPanel";
import { ChevronIcon, CloseIcon, NoteIcon, PinIcon, PlayIcon, BeakerIcon } from "./Icons";
import type { DockviewApi } from "dockview-react";
import {
  StreamToolDock,
  ToolMenu,
  applyBuiltInToolLayout,
  findPanel,
  onWindowLayoutChange,
  revealTool,
  resetToolLayout,
  restoreToolLayout,
  saveDefaultToolLayout,
  saveResetToolLayout,
  saveToolLayout,
} from "./StreamToolDock";
import { type TabsItem } from "./Tabs";
import type { WorkflowId } from "../bindings/WorkflowId";
import type { WorkflowRunId } from "../bindings/WorkflowRunId";
import { IconButton } from "./IconButton";
import { StreamNote } from "./StreamNote";
import { StreamFind } from "./StreamFind";
import { BuildPreviewTab } from "./BuildPreviewTab";
import { useLiveEdits } from "./useLiveEdits";
import { WorkflowPicker } from "./WorkflowPicker";
import { TextInput } from "./TextInput";

export interface StreamOpening {
  streamId: StreamId;
  tab: StreamTab | null;
  sessionId: SessionId | null;
  /** A file to show in Code, from the repository's root. */
  file: string | null;
  seq: number;
}

interface StreamViewProps {
  /** The app's navigation controls, drawn at the left of the toolbar while the sidebar is hidden. */
  chrome: ReactNode;
  onOpenWorkflow: (id: WorkflowId) => void;
  onOpenWorkflowRun: (id: WorkflowId, runId: WorkflowRunId) => void;
  streamId: StreamId;
  destination?: ReadSource | ReadinessTarget | undefined;
  /** A tool or session to show, asked for by a link or the Oracle; each `seq` applies once. */
  opening?: StreamOpening | undefined;
  /** The opening has been shown. */
  onOpened?: () => void;
  onSelectStream: (id: StreamId) => void;
  /** Leaves immediately when attention hides the selection; returns a failure handler. */
  onLeaving: (
    action: Extract<Action, { type: "set_attention" }>,
    alongside?: Extract<Action, { type: "set_attention" }>[],
  ) => (error: unknown) => void;
  /** Design is showing, so the app hides its sidebar; false puts it back. */
  onMaximizePreview: (maximized: boolean) => void;
  /** Closes the stream without changing it. */
  onDismiss: () => void;
}

const StreamCodeTab = lazy(() =>
  import("./StreamCodeTab").then((module) => ({ default: module.StreamCodeTab })),
);

const TABS = [
  "sessions",
  "context",
  "design",
  "code",
  "pull-request",
  "workflow",
  "workflows",
  "activity",
] as const;
const SESSIONS_TOOL = { value: "sessions", label: "Sessions" } as const;
/** Tool names for opening one by request, before the stream's tools are drawn. */
const TOOL_LABELS: Record<StreamTab, string> = {
  sessions: "Sessions",
  context: "Context",
  design: "Design",
  code: "Code",
  "pull-request": "Pull Request",
  workflow: "Workflow",
  activity: "Activity",
};
const SOURCE_REFRESH_AFTER_MS = 60_000;
const sessionSelections = new Map<StreamId, SessionSelection>();
const terminalSelections = new Map<StreamId, DockedTerminal>();
const terminalListeners = new Set<() => void>();
const subscribeTerminals = (listener: () => void) => {
  terminalListeners.add(listener);
  return () => {
    terminalListeners.delete(listener);
  };
};
const sessionTargets = new Set<StreamId>();
const activityTargets = new Map<StreamId, string>();
type Tab = Exclude<(typeof TABS)[number], "workflows">;

export function StreamView(props: StreamViewProps) {
  const deviceId = useStreamDevice(props.streamId);
  return (
    <StreamDeviceProvider deviceId={deviceId}>
      <StreamViewContent {...props} />
    </StreamDeviceProvider>
  );
}

function StreamViewContent({
  chrome,
  destination,
  opening,
  onOpened,
  streamId,
  onSelectStream,
  onLeaving,
  onOpenWorkflow,
  onOpenWorkflowRun,
  onMaximizePreview,
  onDismiss,
}: StreamViewProps) {
  const deviceId = useStreamDevice(streamId);
  const localDeviceId = useDeviceIdentity().data?.id;
  const remoteConnections = useRemoteConnections().data ?? [];
  const detail = useStreamDetail(streamId);
  const inspection = useEnvironmentInspection(
    streamId,
    detail.isSuccess && detail.data.environment !== null,
  ).data;
  const dispatch = useDispatch();
  const { archive: archiveStreams } = useArchiveStreams();
  const read = useDispatch(undefined, { quiet: true });
  const acknowledgedSources = useRef(new Set<string>());
  useEffect(() => {
    if (!detail.data) return;
    const sources = detail.data.summary.unreadSources.filter((source) => {
      const key = JSON.stringify([streamId, source]);
      if (acknowledgedSources.current.has(key)) return false;
      acknowledgedSources.current.add(key);
      return true;
    });
    if (sources.length > 0)
      read.mutate({ type: "set_sources_read", streamId, sources, read: true });
  }, [detail.data, read, streamId]);

  const trust = useRepositoryAgentConfigPrompt();
  const [focusComment, setFocusComment] = useState<{ id: string } | null>(null);
  const [creatingPr, setCreatingPr] = useState(false);
  const [committing, setCommitting] = useState(false);
  // The main branch Commit and merge merges into, while its dialog is open.
  const [mergingInto, setMergingInto] = useState<string | null>(null);
  const [updatingPr, setUpdatingPr] = useState(false);
  const sessionDestination =
    destination &&
    ("type" in destination
      ? destination.type === "session_output"
      : destination.kind === "session" || destination.kind === "sessions");
  const [tab, setTabState] = useState<Tab>(() => {
    if (destination && "type" in destination && destination.type === "pull_request_update")
      return "activity";
    const remembered = rememberedTab(streamId, TABS, "context");
    return remembered === "workflows" ? "workflow" : remembered;
  });
  const settings = useSettings().data;
  const dockElement = useRef<HTMLElement>(null);
  const [dock, setDock] = useState<DockviewApi>();
  // A split layout can show Design while another tool has focus.
  // Only the main window's dock expands it; an undocked window is its own size.
  const maximized =
    dock?.getPanel("design")?.api.isVisible === true &&
    settings?.alphaFeatures.includes("expand_build_preview") === true;
  const [previewToolbar, setPreviewToolbar] = useState<HTMLDivElement | null>(null);
  const maximize = useRef(onMaximizePreview);
  useEffect(() => {
    maximize.current = onMaximizePreview;
  });
  // Before paint, so the sidebar starts hiding in the same frame the tab opens.
  useLayoutEffect(() => {
    if (!maximized) return;
    maximize.current(true);
    return () => {
      maximize.current(false);
    };
  }, [maximized]);
  const [roomyTabs, setRoomyTabs] = useState(false);
  useLayoutEffect(() => {
    const element = dockElement.current;
    if (!maximized || !element) return;
    const measure = () => {
      setRoomyTabs(element.clientWidth >= 960);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [maximized]);
  const toolbarInRow = maximized && roomyTabs && dock.groups.length === 1;
  const [selectedSession, setSelectedSessionState] = useState<SessionSelection>(() =>
    destination && "type" in destination && destination.type === "session_output"
      ? { kind: "session", id: destination.sessionId, turnId: destination.turnId }
      : destination && "kind" in destination && destination.kind === "session"
        ? { kind: "session", id: destination.sessionId }
        : (sessionSelections.get(streamId) ?? { kind: "latest" }),
  );
  const [pendingRun, setPendingRun] = useState<{
    workflowId: WorkflowId;
    runId: WorkflowRunId;
  } | null>(null);
  const startedWorkflow = useWorkflow(pendingRun?.workflowId, deviceId);
  const setSelectedSession = (selection: SessionSelection) => {
    setPendingRun(null);
    setSelectedSessionState(selection);
    if (selection.kind !== "opening-terminal") {
      sessionSelections.set(
        streamId,
        selection.kind === "session" ? { kind: "session", id: selection.id } : selection,
      );
    }
  };
  const runSession = startedWorkflow.data?.runs
    .find((run) => run.id === pendingRun?.runId)
    ?.steps.find((step) => step.sessionId !== null)?.sessionId;
  const [runToReveal, setRunToReveal] = useState<typeof pendingRun>(null);
  if (pendingRun !== null && runSession) {
    setSelectedSession({ kind: "session", id: runSession });
    setRunToReveal(pendingRun);
  }
  const [targetEvent, setTargetEvent] = useState<{ id: string } | null>(() => {
    const id =
      destination && "type" in destination && destination.type === "pull_request_update"
        ? `event-${destination.eventId}`
        : activityTargets.get(streamId);
    return id === undefined ? null : { id };
  });
  const layoutWatch = useRef<{ dispose: () => void } | null>(null);
  const initialTool = useRef<Tab | null>(
    sessionDestination || sessionTargets.has(streamId)
      ? "sessions"
      : targetEvent
        ? "activity"
        : null,
  );
  const scrolledTarget = useRef<typeof targetEvent>(null);
  useEffect(() => {
    if (tab !== "activity" || targetEvent === null || scrolledTarget.current === targetEvent)
      return;
    const source = document.getElementById(targetEvent.id);
    if (source === null) return;
    source.scrollIntoView({ block: "center" });
    scrolledTarget.current = targetEvent;
  }, [tab, targetEvent, detail.data, streamId, dock]);
  const [editingNote, setEditingNote] = useState(false);
  const [confirmingArchive, setConfirmingArchive] = useState<Extract<
    Action,
    { type: "set_attention" }
  > | null>(null);
  const docked = useSyncExternalStore(
    subscribeTerminals,
    () => terminalSelections.get(streamId) ?? null,
  );
  const setDocked = (selection: DockedTerminal) => {
    terminalSelections.set(streamId, selection);
    for (const listener of terminalListeners) listener();
  };
  // The worktree's details open from the footer's branch, in a popover above it.
  const [worktreeOpen, setWorktreeOpen] = useState(false);
  const worktreePopover = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!worktreeOpen) return;
    const close = (event: MouseEvent) => {
      // Worktree actions open portalled modals; keep their owner mounted.
      if (event.defaultPrevented || openDialog()) return;
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (worktreePopover.current?.contains(target)) return;
      if (target instanceof Element && target.closest(".stream-footer-branch")) return;
      setWorktreeOpen(false);
    };
    document.addEventListener("mousedown", close);
    return () => {
      document.removeEventListener("mousedown", close);
    };
  }, [worktreeOpen]);
  useGlobalKeydown(
    (event) => {
      if (event.key === "Escape" && !event.defaultPrevented && !openDialog())
        setWorktreeOpen(false);
    },
    { target: "document", enabled: worktreeOpen },
  );
  // Add note pushes the columns down to reveal the note; a note already there just shows.
  const noteRow = useRef<HTMLDivElement>(null);
  const revealNote = useRef(false);
  useLayoutEffect(() => {
    const row = noteRow.current;
    if (!revealNote.current || !row) return;
    revealNote.current = false;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const height = row.getBoundingClientRect().height;
    row.style.overflow = "hidden";
    // An open terminal keeps its size while the columns are pushed down.
    const dock = row.parentElement?.querySelector<HTMLElement>(".terminal-dock:not([hidden])");
    const release = dock ? holdTerminal(dock) : () => undefined;
    const open = row.animate([{ height: "0px" }, { height: `${String(height)}px` }], {
      duration: 260,
      easing: "cubic-bezier(.2,.8,.2,1)",
    });
    row.firstElementChild?.animate(
      [
        { opacity: 0, transform: "translateY(-6px)" },
        { opacity: 1, transform: "translateY(0)" },
      ],
      { duration: 260, delay: 60, easing: "ease-out", fill: "backwards" },
    );
    const done = () => {
      row.style.overflow = "";
      release();
    };
    open.finished.then(done, done);
  }, [editingNote]);
  // Without a GitHub remote there's no pull request to show or jump to.
  const githubRemote = detail.data?.repository?.repository.repo !== null;
  // Tools this stream can't show, which saving keeps for the streams that can.
  const hiddenTools = useRef<readonly Tab[]>([]);
  useLayoutEffect(() => {
    hiddenTools.current = githubRemote ? [] : ["pull-request"];
  }, [githubRemote]);
  const [, refreshTools] = useReducer((count: number) => count + 1, 0);
  // Dockview only reports changes made after subscribing.
  const watchLayout = (api: DockviewApi) => {
    layoutWatch.current?.dispose();
    const selectedTabs = () =>
      new Map(api.groups.map((group) => [group.id, group.activePanel?.id]));
    let previousTabs = selectedTabs();
    const dockWatch = api.onDidLayoutChange(({ reasons }) => {
      const structureChanged = reasons.has("structure");
      const activePanelChanged = reasons.has("activePanel");
      const tabs = selectedTabs();
      // Focus can move between groups while each group keeps the same selected tab.
      const selectionChanged = api.groups.some(
        (group) => tabs.get(group.id) !== previousTabs.get(group.id),
      );
      previousTabs = tabs;
      if (structureChanged || activePanelChanged) refreshTools();
      if (structureChanged || selectionChanged || reasons.has("geometry"))
        saveToolLayout(api, "workflow", hiddenTools.current);
    });
    // Undocked windows are saved with the layout too; tab changes there can
    // show or hide panels like Code without changing the main window's tab.
    const stopWindowWatch = onWindowLayoutChange(api, () => {
      refreshTools();
      saveToolLayout(api, "workflow", hiddenTools.current);
    });
    layoutWatch.current = {
      dispose: () => {
        dockWatch.dispose();
        stopWindowWatch();
      },
    };
  };
  const revealToolTemporarily = (api: DockviewApi, item: TabsItem<string>) => {
    layoutWatch.current?.dispose();
    revealTool(api, item);
    refreshTools();
    watchLayout(api);
  };
  const showSessions = () => {
    if (dock && findPanel(dock, "sessions")?.api.isVisible !== true) {
      revealToolTemporarily(dock, SESSIONS_TOOL);
    }
  };
  const revealRunSession = useEffectEvent(showSessions);
  useEffect(() => {
    if (runToReveal) revealRunSession();
  }, [runToReveal]);
  const selectTab = (next: Tab) => {
    setTabState(next);
    rememberTab(streamId, next);
  };
  const setTab = (next: Tab) => {
    const item = tabItems.find((tool) => tool.value === next);
    if (dock && item) revealTool(dock, item);
    selectTab(next);
  };
  const showCode = () => {
    if (dock) revealToolTemporarily(dock, { value: "code", label: "Code" });
    selectTab("code");
  };
  // A link or the Oracle asked for a tool or session: show it once the dock is ready.
  const openRequested = useEffectEvent((request: StreamOpening) => {
    if (request.file !== null) {
      // A file shows in Code, its card open (as from a session's files).
      showCode();
      requestCodeFile(streamId, request.file);
    } else if (request.sessionId !== null) {
      showSessions();
      setSelectedSession({ kind: "session", id: request.sessionId });
    } else if (request.tab === "sessions") showSessions();
    else if (request.tab === "code") showCode();
    else if (request.tab !== null && !hiddenTools.current.includes(request.tab)) {
      if (dock) revealTool(dock, { value: request.tab, label: TOOL_LABELS[request.tab] });
      selectTab(request.tab);
    }
  });
  const openedSeq = useRef<number | null>(null);
  useEffect(() => {
    if (!dock || !opening || openedSeq.current === opening.seq) return;
    openedSeq.current = opening.seq;
    openRequested(opening);
    onOpened?.();
  }, [dock, opening, onOpened]);
  // The first edit while agents work brings up the Code tab to watch the code
  // being written, once: leaving it stays your choice until they've stopped
  // and their edits are shown. A stream opened at a destination keeps it
  // while the agents already at work carry on.
  const [codeShown, setCodeShown] = useState(destination !== undefined);
  const [codeShownTimes, setCodeShownTimes] = useState(0);
  const sessionsPanel = dock && findPanel(dock, "sessions");
  const codePanel = dock && findPanel(dock, "code");
  const codeGroup = codePanel?.group ?? dock?.activeGroup ?? dock?.groups[0];
  const codeVisible = dock ? codePanel?.api.isVisible === true : tab === "code";
  const canRevealCode =
    !codeShown &&
    tab !== "workflow" &&
    !(sessionsPanel?.api.isVisible && sessionsPanel.group === codeGroup);
  const live = useLiveEdits(streamId, detail.data?.sessions, codeVisible || canRevealCode);
  const writing = live.edits.length > 0;
  if (codeShown && detail.data !== undefined && !live.active && !writing) setCodeShown(false);
  if (writing && !codeShown) {
    setCodeShown(true);
    if (canRevealCode) {
      setTabState("code");
      setCodeShownTimes((times) => times + 1);
    }
  }
  const revealLiveCode = useEffectEvent((api: DockviewApi) => {
    revealToolTemporarily(api, { value: "code", label: "Code" });
  });
  useEffect(() => {
    if (codeShownTimes === 0) return;
    if (dock) revealLiveCode(dock);
    rememberTab(streamId, "code");
  }, [codeShownTimes, streamId, dock]);
  // A file this stream asked Code to show isn't another stream's to open.
  useEffect(
    () => () => {
      cancelCodeFile(streamId);
    },
    [streamId],
  );
  useEffect(() => {
    activityTargets.delete(streamId);
    sessionTargets.delete(streamId);
    void (
      deviceId === undefined
        ? backend.focusStream(streamId)
        : backend.focusStream(streamId, deviceId)
    ).catch(() => undefined);
    return () => {
      void (
        deviceId === undefined ? backend.focusStream(null) : backend.focusStream(null, deviceId)
      ).catch(() => undefined);
    };
  }, [streamId, deviceId]);
  // Viewing a stream, or switching its tabs, quietly fetches its linked issues
  // again when they're over a minute old, so the intent's source, title, and
  // comments stay current. Failures are ignored: the stored facts still show.
  const backgroundRefresh = useDispatch(undefined, { quiet: true });
  const links = detail.data?.links;
  const refreshing = useRef(new Set<string>());
  useEffect(() => {
    for (const link of links ?? []) {
      const stale = Date.now() - link.source.snapshot.fetchedAt > SOURCE_REFRESH_AFTER_MS;
      if (!stale || refreshing.current.has(link.id)) continue;
      refreshing.current.add(link.id);
      backgroundRefresh
        .mutateAsync({ type: "refresh_source", streamId, linkId: link.id })
        .catch(() => undefined)
        .finally(() => refreshing.current.delete(link.id));
    }
    // `dispatch` changes every render; refreshing depends only on what's shown.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [streamId, tab, links]);

  if (detail.isPending)
    return (
      <StreamFrame chrome={chrome}>
        <div className="flex items-center justify-center gap-2 p-20 text-[var(--text-muted)]">
          <Spinner label="Loading stream" />
          Loading…
        </div>
      </StreamFrame>
    );
  if (detail.isError) {
    return (
      <StreamFrame chrome={chrome}>
        <div className="main-content">
          <ErrorNotice error={apiErrorOf(detail.error)} />
        </div>
      </StreamFrame>
    );
  }

  const data = detail.data;
  const { stream } = data.summary;
  const deviceLabel = streamDeviceLabel(data.summary, localDeviceId, remoteConnections);
  const offlineHost = offlineDeviceName(data.summary, localDeviceId, remoteConnections);
  const activity = streamActivity(data.actions, data.events);
  const comments = commentEntries(data.links, data.commentStates);
  const uncommittedFiles = inspection?.changedPaths ?? 0;
  const allTabItems: TabsItem<Tab>[] = [
    SESSIONS_TOOL,
    { value: "context", label: "Context" },
    // The website's demo has nothing to preview.
    ...(WEBSITE_DEMO ? [] : [{ value: "design" as const, label: "Design" }]),
    {
      value: "code",
      label: "Code",
      ...(uncommittedFiles > 0
        ? {
            badge: (
              <span className="head-count" title="Uncommitted files">
                {uncommittedFiles}
              </span>
            ),
          }
        : {}),
    },
    ...(githubRemote
      ? [
          {
            value: "pull-request" as const,
            label: "Pull Request",
            ...(data.pullRequest === null
              ? {}
              : {
                  badge: <span className="head-count">#{data.pullRequest.snapshot.number}</span>,
                }),
          },
        ]
      : []),
    { value: "workflow", label: "Workflow" },
    {
      value: "activity",
      label: "Activity",
      badge: (
        <span className="head-count">
          {activity.actions.length +
            activity.events.length +
            comments.length +
            (data.pullRequest?.snapshot.reviewThreads.length ? 1 : 0)}
        </span>
      ),
    },
  ];
  // The website's planning scene shows only Sessions and Context; its
  // workflow scene, only Workflow.
  const sceneTabs: Partial<Record<typeof DEMO_SCENE, readonly string[]>> = {
    plan: ["sessions", "context"],
    build: ["code", "context"],
    review: ["sessions", "code"],
    pr: ["sessions", "pull-request"],
    workflow: ["workflow"],
  };
  const shown = WEBSITE_DEMO ? sceneTabs[DEMO_SCENE] : undefined;
  const tabItems =
    shown === undefined
      ? allTabItems
      : shown.flatMap((value) => allTabItems.filter((item) => item.value === value));
  const showSection = (id: string, on: Tab) => {
    setTab(on);
    requestAnimationFrame(() => {
      document.getElementById(id)?.scrollIntoView({ behavior: "smooth", block: "center" });
    });
  };
  // Go to the running shell, or start one (creating the worktree if needed).
  // Takes you to where the next action happens.
  const go = (readiness: Readiness) => {
    const target = readiness.target;
    if (target.kind === "workflow_run") {
      onOpenWorkflowRun(target.workflowId, target.runId);
      return;
    }
    if (readiness.fromStream !== null) {
      if (target.kind === "session" || target.kind === "sessions") {
        const id = readiness.fromStream.id;
        sessionTargets.add(id);
        sessionSelections.set(
          id,
          target.kind === "session"
            ? { kind: "session", id: target.sessionId }
            : { kind: "latest" },
        );
      }
      if (target.kind === "issue_comment") {
        activityTargets.set(
          readiness.fromStream.id,
          `comment-${target.linkId}-${target.commentId}`,
        );
      }
      onSelectStream(readiness.fromStream.id);
      return;
    }
    switch (target.kind) {
      case "session":
        openSession(target.sessionId);
        break;
      case "sessions":
        showSessions();
        setSelectedSession({ kind: "latest" });
        break;
      case "pull_request":
      case "pull_request_comment":
        if (githubRemote) showSection(`pr-${target.number}`, "pull-request");
        break;
      case "pull_requests":
        // Without a GitHub remote, the work to commit or merge is in Code.
        if (githubRemote) showSection("section-pull-requests", "pull-request");
        else showCode();
        break;
      case "worktree":
        setWorktreeOpen(true);
        break;
      case "intent":
        showSection("section-intent", "context");
        break;
      case "issue_comment":
        setTab("activity");
        setTargetEvent({ id: `comment-${target.linkId}-${target.commentId}` });
        break;
      case "nothing":
        break;
    }
  };
  const openPlace = (place: StreamPlace) => {
    switch (place) {
      case "code":
        showCode();
        break;
      case "workflow":
      case "activity":
        setTab(place);
        break;
      case "worktree":
        setWorktreeOpen(true);
        break;
    }
  };
  // Archiving a stream archives its open sub-streams too, deepest first, so
  // no archived stream sits over open work. Their sidebar rows sweep off first;
  // the branch is archived, and left, once they're gone. Leaving first would
  // redraw the sidebar and drop the rows mid-sweep.
  const openDescendants = data.descendants.filter(
    ({ summary }) => summary.effectiveAttention !== "done",
  );
  const openBelow = openDescendants.slice().sort((a, b) => b.depth - a.depth);
  const rowOf = (id: StreamId) => {
    const row = document.querySelector(`.sidebar [data-stream-id="${id}"]`);
    return row instanceof HTMLElement ? row : null;
  };
  const performLeaveWithAttention = (action: Extract<Action, { type: "set_attention" }>) => {
    const archiving = action.change.state === "done";
    const branch: Extract<Action, { type: "set_attention" }>[] =
      archiving && action.streamId === stream.id
        ? openBelow.map(({ summary }) => ({
            type: "set_attention",
            streamId: summary.stream.id,
            change: { state: "done" },
          }))
        : [];
    const restoreTargets = archiving
      ? [
          ...(action.streamId === stream.id
            ? openBelow.map(({ summary }) => ({
                streamId: summary.stream.id,
                restore: restoreChangeOf(summary.stream),
              }))
            : []),
          {
            streamId: action.streamId,
            restore:
              action.streamId === stream.id
                ? restoreChangeOf(stream)
                : restoreChangeOf(
                    data.descendants.find((item) => item.summary.stream.id === action.streamId)
                      ?.summary.stream ?? stream,
                  ),
          },
        ]
      : [];
    const rows = archiving
      ? [action.streamId, ...branch.map((item) => item.streamId)]
          .map(rowOf)
          .filter((row) => row !== null)
      : [];
    const swept = Promise.all(rows.map((row) => sweepAway(row)));
    const putBack = () => {
      for (const row of rows) restore(row);
    };
    if (action.streamId !== stream.id) {
      void swept.then(async () => {
        try {
          if (archiving) await archiveStreams(restoreTargets);
          else await dispatch.mutateAsync(action);
        } catch {
          // Errors surface through the feedback toast or inline notice.
        } finally {
          putBack();
        }
      });
      return;
    }
    void swept.then(async () => {
      const left = onLeaving(action, branch);
      try {
        if (archiving) {
          await archiveStreams(restoreTargets);
        } else {
          for (const item of branch) await dispatch.mutateAsync(item);
          await dispatch.mutateAsync(action);
        }
      } catch (error: unknown) {
        dispatch.reset();
        left(error);
      } finally {
        putBack();
      }
    });
  };
  const leaveWithAttention = (action: Extract<Action, { type: "set_attention" }>) => {
    if (action.change.state === "done" && action.streamId === stream.id && openBelow.length > 0) {
      setConfirmingArchive(action);
      return;
    }
    performLeaveWithAttention(action);
  };
  // Terminals open docked under the sessions, a third of the panel high.
  const dockTerminal = (selection: SessionSelection) => {
    if (selection.kind === "opening-terminal") {
      showSessions();
      setDocked({ kind: "opening" });
    } else if (selection.kind === "terminal") setDocked({ kind: "terminal", id: selection.id });
    else setDocked(null);
  };
  const openTerminal = () => {
    openTerminalIn(dispatch, dockTerminal, { type: "open_terminal", streamId: stream.id });
  };
  const runRepositoryCommand = (command: RepositoryCommand) => {
    openTerminalIn(dispatch, dockTerminal, { type: "run_repository_command", streamId, command });
  };
  const pendingRepositoryCommand =
    dispatch.isPending && dispatch.variables.type === "run_repository_command"
      ? dispatch.variables.command
      : null;
  const showTerminal = () => {
    const terminal = data.terminals.find((item) => item.running);
    if (terminal) {
      showSessions();
      setDocked({ kind: "terminal", id: terminal.session.id });
    } else openTerminal();
  };
  const openSession = (id: string, turnId?: string) => {
    showSessions();
    setSelectedSession({ kind: "session", id, ...(turnId === undefined ? {} : { turnId }) });
  };

  const nextMoveNavigation = {
    streamId,
    dispatch,
    onMarkDone: leaveWithAttention,
    onGo: go,
    onStart: go,
    onSelectStream,
    onSessionStarted: openSession,
    onWorkflowStarted: (workflowId: WorkflowId, runId: WorkflowRunId) => {
      setPendingRun({ workflowId, runId });
    },
    onCommit: () => {
      setCommitting(true);
    },
    onCommitAndMerge: (into: string) => {
      setMergingInto(into);
    },
    onCreatePullRequest: () => {
      setCreatingPr(true);
    },
    onUpdatePullRequest: () => {
      setUpdatingPr(true);
    },
  };
  // Builds the built-in arrangement where no saved layout applied, and docks
  // Sessions where older layouts and settings expect it.
  const arrangeTools = (api: DockviewApi, restored: "current" | "legacy" | null, active: Tab) => {
    if (restored === "current") return;
    const sessionsOnRight = readStored("mergetray.streamColumns") === "tabs-first";
    const share = Number(readStored("mergetray.streamTabsShare"));
    if (restored === null) {
      applyBuiltInToolLayout(api, tabItems, active, sessionsOnRight, share);
    } else {
      // Keep the previous tool groups together and give Sessions its own group.
      revealTool(api, SESSIONS_TOOL, {
        position: { direction: sessionsOnRight ? "right" : "left" },
        inactive: true,
        ...(share > 0 && share < 1 && api.width > 0
          ? { initialWidth: Math.round(api.width * (1 - share)) }
          : {}),
      });
    }
  };
  const resetLayout = () => {
    if (!dock) return;
    layoutWatch.current?.dispose();
    const restored = resetToolLayout(dock, "workflow", tabItems);
    arrangeTools(dock, restored, "context");
    // Every stream opens in what the reset shows.
    saveResetToolLayout(dock, "workflow", restored, hiddenTools.current);
    refreshTools();
    watchLayout(dock);
  };

  const latestSessionId =
    (data.sessions.find(({ session }) => session.endedAt === null) ?? data.sessions[0])?.session
      .id ?? null;
  const openSessionId =
    selectedSession.kind === "session"
      ? selectedSession.id
      : selectedSession.kind === "new"
        ? null
        : latestSessionId;
  const sessionsVisible = dock === undefined || findPanel(dock, "sessions")?.api.isVisible === true;
  const visibleApprovalSessionId =
    sessionsVisible &&
    openSessionId !== null &&
    data.sessions.some(
      ({ session, pendingApprovals }) => session.id === openSessionId && pendingApprovals > 0,
    )
      ? openSessionId
      : null;
  const headerHasPrimary = headerHasPrimaryAction(
    data.summary.readiness,
    data.attachedWorkflow.actions,
    visibleApprovalSessionId,
  );
  const demotePanelPrimary = headerHasPrimary || visibleApprovalSessionId !== null;

  const toolDock = (
    <section ref={dockElement} className="stream-body" aria-label="Stream">
      <ToolMenu
        api={dock}
        items={tabItems}
        onSaveDefault={() => {
          if (dock) saveDefaultToolLayout(dock, "workflow", hiddenTools.current);
        }}
        onReset={resetLayout}
      />
      <StreamToolDock
        items={tabItems}
        endActions={toolbarInRow && <div ref={setPreviewToolbar} className="stream-tabs-tools" />}
        onReady={(api) => {
          arrangeTools(api, restoreToolLayout(api, "workflow", tabItems), tab);
          const requested = tabItems.find((item) => item.value === initialTool.current);
          initialTool.current = null;
          if (requested) revealTool(api, requested);
          selectTab(
            tabItems.find((item) => item.value === api.activePanel?.id)?.value ?? "context",
          );
          setDock(api);
          api.onDidActivePanelChange(({ panel }) => {
            const next = tabItems.find((item) => item.value === panel?.id)?.value;
            if (next) selectTab(next);
            else selectTab("context");
          });
          watchLayout(api);
        }}
        panels={
          {
            sessions: (
              <SessionsPanel
                detail={data}
                selected={selectedSession}
                onSelect={setSelectedSession}
                onFollow={setSelectedSessionState}
                onShowComment={(id) => {
                  setFocusComment({ id });
                  showCode();
                }}
                docked={docked}
                onCloseDocked={() => {
                  setDocked(null);
                }}
                onNewTerminal={openTerminal}
                onShowTerminal={(id) => {
                  setDocked({ kind: "terminal", id });
                }}
                onShowInCode={(path) => {
                  showCode();
                  if (path !== undefined) requestCodeFile(streamId, path);
                }}
              />
            ),
            context: (
              <ContextTab
                detail={data}
                onSelectStream={onSelectStream}
                onOpenSession={openSession}
              />
            ),
            workflow: (
              <StreamWorkflow
                detail={data}
                navigation={nextMoveNavigation}
                demotePrimary={demotePanelPrimary}
                onNewSession={() => {
                  showSessions();
                  setSelectedSession({ kind: "new" });
                }}
                onShowCode={showCode}
                onRunChecks={() => {
                  runRepositoryCommand("checks");
                }}
              />
            ),
            design: (
              <BuildPreviewTab
                detail={data}
                toolbar={toolbarInRow ? previewToolbar : undefined}
                onShowOutput={(id) => {
                  showSessions();
                  setDocked({ kind: "terminal", id });
                }}
                onOpenSession={openSession}
              />
            ),
            code: (
              <Suspense fallback={<Spinner label="Loading changes" />}>
                <StreamCodeTab
                  detail={data}
                  onOpenSession={openSession}
                  focusComment={focusComment}
                  live={live}
                  demotePrimary={demotePanelPrimary}
                />
              </Suspense>
            ),
            "pull-request": (
              <div className="details stream-tab-column">
                <PullRequestsSection
                  detail={data}
                  demotePrimary={demotePanelPrimary}
                  onCreatePullRequest={() => {
                    setCreatingPr(true);
                  }}
                  onUpdatePullRequest={() => {
                    setUpdatingPr(true);
                  }}
                  onOpenWorkflow={onOpenWorkflow}
                  onOpenWorkflowRun={(workflowId, runId) => {
                    setPendingRun({ workflowId, runId });
                  }}
                  onShowComment={(id) => {
                    setFocusComment({ id });
                    showCode();
                  }}
                />
              </div>
            ),
            activity: (
              <>
                <ActionList
                  readDetail={data}
                  actions={data.actions}
                  events={data.events}
                  pullRequest={data.pullRequest}
                  onOpenSession={openSession}
                  intent={data.summary.stream.intent}
                  origin={data.links.find((link) => link.role === "origin")}
                  timeline
                  comments={comments}
                  review={
                    data.pullRequest !== null && data.pullRequest.snapshot.reviewThreads.length > 0
                      ? {
                          number: data.pullRequest.snapshot.number,
                          threads: data.pullRequest.snapshot.reviewThreads,
                        }
                      : undefined
                  }
                  empty="Nothing has happened on this stream yet."
                />
              </>
            ),
          } satisfies Record<Tab, ReactNode>
        }
      />
    </section>
  );

  return (
    <div className="stream-layout">
      {trust.dialog}
      {confirmingArchive !== null && (
        <ArchiveStreamDialog
          open
          streamTitle={stream.title}
          subStreams={openDescendants.map(({ summary }) => ({
            id: summary.stream.id,
            title: summary.stream.title,
          }))}
          onCancel={() => {
            setConfirmingArchive(null);
          }}
          onConfirm={() => {
            const action = confirmingArchive;
            setConfirmingArchive(null);
            performLeaveWithAttention(action);
          }}
        />
      )}
      {committing && (
        <CommitDialog
          key={`commit:${streamId}`}
          detail={data}
          staged={false}
          onClose={() => {
            setCommitting(false);
          }}
        />
      )}
      {mergingInto !== null && (
        <CommitDialog
          key={`commit-and-merge:${streamId}`}
          detail={data}
          staged={false}
          mergeInto={mergingInto}
          onClose={() => {
            setMergingInto(null);
          }}
        />
      )}
      {updatingPr && (
        <UpdatePullRequestDialog
          key={`update-pr:${streamId}`}
          detail={data}
          onClose={() => {
            setUpdatingPr(false);
          }}
        />
      )}
      {creatingPr && (
        <CreatePullRequestDialog
          // Its own key: sharing StreamFind's left the closed dialog's DOM behind.
          key={`create-pr:${streamId}`}
          detail={data}
          onClose={() => {
            setCreatingPr(false);
          }}
          onOpenSession={(sessionId) => {
            setCreatingPr(false);
            openSession(sessionId);
          }}
          onCreated={() => {
            if (dock) revealToolTemporarily(dock, { value: "pull-request", label: "Pull Request" });
            selectTab("pull-request");
          }}
        />
      )}
      <StreamFind key={streamId} />
      {/* "deep": the whole header, not just its gaps, drags the window and zooms it on double-click. */}
      <header className="main-toolbar stream-toolbar" data-tauri-drag-region="deep">
        {chrome}
        <div className="stream-heading">
          <div className="stream-heading-row">
            <StreamTitle streamId={stream.id} title={stream.title} />
            {deviceLabel !== null && (
              <Badge
                tone={offlineHost !== null ? "muted" : "neutral"}
                className="stream-device-badge"
                title={offlineHost !== null ? `${offlineHost} is offline` : `On ${deviceLabel}`}
              >
                {deviceLabel}
              </Badge>
            )}
            <WorkflowPicker detail={data} dispatch={dispatch} />
            <StreamHeaderActions
              {...nextMoveNavigation}
              readiness={data.summary.readiness}
              counts={data.summary.descendantCounts}
              actions={data.attachedWorkflow.actions}
              visibleSessionId={visibleApprovalSessionId}
              onOpenPlace={openPlace}
            />
          </div>
        </div>
        <div className="stream-actions">
          <div className="flex gap-1" role="group" aria-label="Repository actions">
            {data.repository?.health === "ok" &&
              (data.environment === null || data.environment.health.state === "ready") && (
                <>
                  {data.repository.repository.launchCommand !== "" && (
                    <IconButton
                      loading={pendingRepositoryCommand === "launch"}
                      variant="outline"
                      size="standard"
                      label="Launch app"
                      disabled={dispatch.isPending}
                      onClick={() => {
                        runRepositoryCommand("launch");
                      }}
                    >
                      <PlayIcon />
                    </IconButton>
                  )}
                  {data.repository.repository.checksCommand !== "" && (
                    <IconButton
                      loading={pendingRepositoryCommand === "checks"}
                      variant="outline"
                      size="standard"
                      label="Run checks"
                      disabled={dispatch.isPending}
                      onClick={() => {
                        runRepositoryCommand("checks");
                      }}
                    >
                      <BeakerIcon />
                    </IconButton>
                  )}
                </>
              )}
            <StreamGitMenu
              detail={data}
              inspection={inspection}
              dispatch={dispatch}
              onCommit={nextMoveNavigation.onCommit}
              onCreatePullRequest={nextMoveNavigation.onCreatePullRequest}
              onUpdatePullRequest={nextMoveNavigation.onUpdatePullRequest}
            />
          </div>
          <div className="stream-utility-actions">
            <IconButton
              size="standard"
              pressed={stream.pinnedAt !== null}
              label={stream.pinnedAt !== null ? "Unpin stream" : "Pin stream"}
              title={stream.pinnedAt !== null ? "Unpin stream" : "Pin stream"}
              disabled={dispatch.isPending}
              onClick={() => {
                dispatch.mutate({
                  type: "set_stream_pinned",
                  streamId: stream.id,
                  pinned: stream.pinnedAt === null,
                });
              }}
            >
              <PinIcon />
            </IconButton>
            {stream.note === null && !editingNote && (
              <IconButton
                size="standard"
                label="Add note"
                title="Add note"
                onClick={() => {
                  revealNote.current = true;
                  setEditingNote(true);
                }}
              >
                <NoteIcon />
              </IconButton>
            )}
            <AttentionMenu
              summary={data.summary}
              onArchive={() => {
                leaveWithAttention({
                  type: "set_attention",
                  streamId: stream.id,
                  change: { state: "done" },
                });
              }}
              archivable={!(isNew(stream.id) && isUntouched(data))}
              disabled={dispatch.isPending}
              branchLabel={
                openBelow.length === 0
                  ? null
                  : openBelow.some(
                        (d) => d.depth === 1 && d.summary.stream.parentRelation === "stack",
                      )
                    ? "Snooze stack"
                    : "Snooze with sub-streams"
              }
              onWakeSource={(sourceId) => {
                dispatch.mutate({
                  type: "set_attention",
                  streamId: sourceId,
                  change: { state: "active" },
                });
              }}
              note={{
                text: stream.note?.text ?? "",
                onSnooze: (note, change) => {
                  const action = { type: "set_attention" as const, streamId: stream.id, change };
                  void dispatch
                    .mutateAsync({ type: "set_note", streamId: stream.id, text: note })
                    .then(() => {
                      leaveWithAttention(action);
                    })
                    .catch(() => undefined);
                },
              }}
              onChange={(change) => {
                const action = { type: "set_attention" as const, streamId: stream.id, change };
                if (change.state === "active") {
                  dispatch.mutate(action);
                  return;
                }
                leaveWithAttention(action);
              }}
            />
            <IconButton
              className="stream-dismiss"
              variant="outline"
              size="standard"
              label="Close stream"
              title="Close stream"
              onClick={onDismiss}
            >
              <CloseIcon />
            </IconButton>
          </div>
        </div>
      </header>
      {(stream.note !== null || editingNote) && (
        <div className="stream-note-row" ref={noteRow}>
          <StreamNote stream={stream} editing={editingNote} onEditingChange={setEditingNote} />
        </div>
      )}
      {offlineHost !== null && (
        <div className="stream-error">
          <Notice tone="warning">{offlineHost} is offline.</Notice>
        </div>
      )}
      {(dispatch.isError || startedWorkflow.isError) && (
        <div className="stream-error">
          {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
          {startedWorkflow.isError && <ErrorNotice error={apiErrorOf(startedWorkflow.error)} />}
        </div>
      )}
      {toolDock}
      <div className="stream-bottom">
        {worktreeOpen && (
          <div
            className="worktree-popover"
            ref={worktreePopover}
            role="region"
            aria-label="Worktree"
          >
            <EnvironmentCard detail={data} onOpenTerminal={openTerminal} />
          </div>
        )}
        <StreamFooter
          detail={data}
          worktreeOpen={worktreeOpen}
          onShowWorktree={() => {
            setWorktreeOpen(!worktreeOpen);
          }}
          onShowTerminal={showTerminal}
          terminalOpen={
            docked !== null && (dock && findPanel(dock, "sessions"))?.api.isVisible === true
          }
        />
      </div>
    </div>
  );
}

/** The core's name for a stream nobody has named; shown as the header input's placeholder. */
const UNTITLED = "Untitled stream";

/** Inline-editable stream title in the workspace header. */
function StreamTitle({ streamId, title }: { streamId: StreamId; title: string }) {
  const dispatch = useDispatch(undefined, { errorNotice: "global" });
  const shown = title === UNTITLED ? "" : title;
  const [draft, setDraft] = useState(shown);
  const editing = useRef(false);
  const discarding = useRef(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!editing.current) setDraft(shown);
  }, [shown]);

  useEffect(() => {
    if (takeTitleFocus(streamId)) input.current?.focus({ preventScroll: true });
  }, [streamId]);

  const save = () => {
    editing.current = false;
    if (discarding.current) {
      discarding.current = false;
      setDraft(shown);
      return;
    }
    const next = draft.trim();
    if (next === "" || next === title) {
      setDraft(shown);
      return;
    }
    dispatch.mutate({ type: "edit_stream", streamId, title: next, intent: null });
  };

  return (
    <h1 className="stream-title stream-title-editable" title={title || UNTITLED}>
      <span className="stream-title-size" data-name={draft || UNTITLED}>
        <TextInput
          ref={input}
          className="stream-title-input"
          variant="ghost"
          size="standard"
          htmlSize={1}
          fill={false}
          label="Stream title"
          placeholder={UNTITLED}
          autoComplete="off"
          value={draft}
          onFocus={() => {
            editing.current = true;
          }}
          onChange={(value) => {
            setDraft(value.replace(/\s*\n\s*/g, " "));
          }}
          onBlur={save}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Enter") {
              event.preventDefault();
              event.currentTarget.blur();
            }
            if (event.key === "Escape") {
              discarding.current = true;
              event.currentTarget.blur();
            }
          }}
        />
      </span>
    </h1>
  );
}

/** The stream's toolbar over a body, for states with nothing to show in the toolbar yet. */
function StreamFrame({ chrome, children }: { chrome: ReactNode; children: ReactNode }) {
  return (
    <div className="stream-layout">
      {/* "deep", like the loaded stream's header, so double-clicking it behaves the same. */}
      <header className="main-toolbar" data-tauri-drag-region="deep">
        {chrome}
      </header>
      <div className="main-body">{children}</div>
    </div>
  );
}

/** Who started the stream: the pull request's author for one found on GitHub. */
function streamAuthor(detail: StreamDetail): string {
  const { stream } = detail.summary;
  const pr = detail.pullRequest?.snapshot;
  if (stream.origin === "pull_request_sync" && pr !== undefined) {
    return pr.viewerIsAuthor ? "You" : (pr.author ?? "Unknown");
  }
  return stream.origin === "automation" ? "Automation" : "You";
}

const ORIGIN_LABEL: Record<StreamDetail["summary"]["stream"]["origin"], string> = {
  issue: "Imported from an issue",
  user: "Created by you",
  automation: "Started by an automation run",
  pull_request_sync: "Found on GitHub: a pull request with no stream",
  oracle: "Oracle",
};

/** What the stream is for and where it sits: its context, issues, family, and facts. */
function ContextTab({
  detail,
  onSelectStream,
  onOpenSession,
}: {
  detail: StreamDetail;
  onSelectStream: (id: StreamId) => void;
  onOpenSession: (id: string) => void;
}) {
  const { stream } = detail.summary;
  return (
    <div className="details ctx-details stream-tab-column">
      <ContextDoc detail={detail} onSelectStream={onSelectStream} onOpenSession={onOpenSession} />
      <StreamSection title="About">
        <DescriptionList layout="adaptive">
          <dt>Started by</dt>
          <dd>{streamAuthor(detail)}</dd>
          <dt>Origin</dt>
          <dd>{ORIGIN_LABEL[stream.origin]}</dd>
          <dt>Created</dt>
          <dd>{absoluteDate(stream.createdAt)}</dd>
          <dt>Last activity</dt>
          <dd>{absoluteDate(detail.summary.lastActivityAt)}</dd>
        </DescriptionList>
      </StreamSection>
    </div>
  );
}

export function ActionList({
  actions,
  readDetail,
  empty,
  intent,
  origin,
  timeline = false,
  comments = [],
  events = [],
  pullRequest,
  onOpenSession,
  streamTitles,
  onSelectStream,
  review,
}: {
  actions: ActionRecord[];
  readDetail?: StreamDetail;
  events?: Event[];
  pullRequest?: StreamDetail["pullRequest"];
  onOpenSession?: (id: string) => void;
  /** Optional map of stream IDs to titles for global action log context. */
  streamTitles?: ReadonlyMap<StreamId, string>;
  onSelectStream?: (id: StreamId) => void;
  empty: string;
  /** The stream's intent, shown as its own entry just above the stream's creation. */
  intent?: string;
  /** Where the stream came from, to credit its author and show its comments. */
  origin?: StreamLink | undefined;
  /** Draw the list as a timeline (a stream's own history) rather than a log. */
  timeline?: boolean;
  /** Comments on linked issues, placed in the history by when they were posted. */
  comments?: IssueCommentEntry[];
  /** The pull request's review threads, shown as one entry when there are any. */
  review?: { number: number; threads: ReviewThread[] } | undefined;
}) {
  const history = timeline
    ? streamActivity(actions, events)
    : { actions, events: activityEvents(events, actions) };
  if (
    history.actions.length === 0 &&
    history.events.length === 0 &&
    comments.length === 0 &&
    review === undefined
  )
    return <p className="text-[var(--text-muted)]">{empty}</p>;
  const created = actions.find((entry) => entry.kind === "create_stream");
  const reviewTimes = (review?.threads ?? [])
    .map((thread) => Date.parse(thread.createdAt))
    .filter((at) => Number.isFinite(at));
  const reviewAt = reviewTimes.length > 0 ? Math.max(...reviewTimes) : null;
  const showIntent = intent !== undefined && intent.trim() !== "";
  return (
    <ol className={timeline ? "action-list action-timeline" : "action-list"}>
      {mergeByTime(history.actions, comments, reviewAt, history.events).map((item) =>
        item.kind === "review" && review !== undefined ? (
          <ReviewThreadsEntry
            key="review"
            number={review.number}
            threads={review.threads}
            at={reviewAt ?? 0}
          />
        ) : item.kind === "review" ? null : item.kind === "comment" ? (
          <CommentEntry
            key={`${item.entry.link.id}:${item.entry.comment.id}`}
            entry={item.entry}
            {...(onOpenSession === undefined ? {} : { onOpenSession })}
          />
        ) : item.kind === "event" ? (
          <EventItem
            key={item.entry.id}
            entry={item.entry}
            readDetail={readDetail}
            pullRequest={pullRequest}
            onOpenSession={onOpenSession}
          />
        ) : (
          <Fragment key={item.entry.id}>
            {showIntent && item.entry === created && (
              <IntentItem intent={intent} entry={item.entry} origin={origin} />
            )}
            <ActionItem
              entry={item.entry}
              streamTitle={
                item.entry.streamId !== null ? streamTitles?.get(item.entry.streamId) : undefined
              }
              onSelectStream={onSelectStream}
              changes={events.filter(
                (event) =>
                  event.actionId === item.entry.id &&
                  event.payload.type === "pull_request_changed" &&
                  item.entry.status === "succeeded",
              )}
            />
          </Fragment>
        ),
      )}
      {timeline && (
        <li className="text-[var(--text-muted)] text-xs">
          Recent changes and failed actions. GitHub comments reflect the last fetch.
        </li>
      )}
      {showIntent && created === undefined && (
        <IntentItem intent={intent} entry={null} origin={origin} />
      )}
    </ol>
  );
}

function EventItem({
  entry,
  readDetail,
  onOpenSession,
  pullRequest,
}: {
  entry: Event;
  readDetail: StreamDetail | undefined;
  pullRequest: StreamDetail["pullRequest"] | undefined;
  onOpenSession: ((id: string) => void) | undefined;
}) {
  const { card, read } = useVisiblePullRequestUpdates<HTMLLIElement>(readDetail, entry.id);
  const payload = entry.payload;
  const url =
    "url" in payload
      ? payload.url
      : "pullRequestId" in payload && pullRequest?.id === payload.pullRequestId
        ? pullRequest.snapshot.url
        : null;
  return (
    <li ref={card} className="action-item" id={`event-${entry.id}`}>
      {read.isError && <ErrorNotice error={apiErrorOf(read.error)} />}
      <div className="action-summary">
        <span className="actor">{entry.actionId === null ? "observed" : "changed"}</span>
        <span className="action-label">{eventLabel(payload)}</span>
        <span
          className="action-time text-[var(--text-muted)]"
          title={absoluteDate(entry.occurredAt)}
        >
          {relativeTime(entry.occurredAt)}
        </span>
      </div>
      {"sessionId" in payload && payload.sessionId !== null && onOpenSession !== undefined && (
        <button
          type="button"
          className="intent-credit-link"
          onClick={() => {
            if (payload.sessionId !== null) onOpenSession(payload.sessionId);
          }}
        >
          Open session
        </button>
      )}
      {url !== null && (
        <button
          type="button"
          className="intent-credit-link"
          onClick={() => void backend.openUrl(url)}
        >
          Open link
        </button>
      )}
    </li>
  );
}

function IntentItem({
  intent,
  entry,
  origin,
}: {
  intent: string;
  entry: ActionRecord | null;
  origin: StreamLink | undefined;
}) {
  const source = origin?.source;
  const issue = source?.kind === "github_issue" ? source : null;
  const linear = source?.kind === "linear_issue" ? source : null;
  const author = issue?.snapshot.author ?? linear?.snapshot.creator ?? null;
  const openedAt = issue?.snapshot.createdAt ?? null;
  const reference = issue
    ? `${issue.issue.repo.owner}/${issue.issue.repo.name}#${issue.issue.number}`
    : (linear?.issue.identifier ?? null);
  const url = issue?.snapshot.url ?? linear?.snapshot.url ?? null;
  const comments = issue?.snapshot.comments ?? [];
  const sourceTitle = issue?.snapshot.title ?? linear?.snapshot.title ?? null;
  const [showComments, setShowComments] = useState(false);
  return (
    <li className="action-item">
      <div className="action-summary">
        <span className="actor actor-human">human</span>
        <span className="action-label">Added context</span>
        {entry !== null && (
          <span
            className="text-[var(--text-muted)] action-time"
            title={absoluteDate(entry.startedAt)}
          >
            {relativeTime(entry.startedAt)}
          </span>
        )}
      </div>
      {reference !== null && url !== null && (
        <p className="intent-credit">
          From{" "}
          <button
            type="button"
            className="intent-credit-link"
            onClick={() => void backend.openUrl(url)}
          >
            {reference}
          </button>
          {author !== null && (
            <>
              {" "}
              · written by <strong>@{author}</strong>
            </>
          )}
          {openedAt !== null && <IsoTime prefix=" · opened " iso={openedAt} />}
        </p>
      )}
      <div className="intent-bubble">
        {sourceTitle !== null && <h3 className="intent-title">{sourceTitle}</h3>}
        <Expandable>{intent}</Expandable>
        {comments.length > 0 && (
          <div className="intent-thread">
            <button
              type="button"
              className="intent-thread-toggle"
              aria-expanded={showComments}
              onClick={() => {
                setShowComments(!showComments);
              }}
            >
              <ChevronIcon className={showComments ? "intent-thread-chevron-open" : ""} />
              {showComments
                ? "Hide comments"
                : `${comments.length} ${comments.length === 1 ? "comment" : "comments"}`}
            </button>
            {showComments && (
              <ol className="intent-comments">
                {comments.map((comment, index) => (
                  <li key={index}>
                    <p className="intent-comment-meta">
                      <strong>@{comment.author ?? "ghost"}</strong> commented
                      <IsoTime prefix=" " iso={comment.createdAt} />
                    </p>
                    <Expandable>{comment.body}</Expandable>
                  </li>
                ))}
              </ol>
            )}
          </div>
        )}
      </div>
    </li>
  );
}

/** A relative time for an ISO 8601 string from GitHub, with the full date on hover. */
function IsoTime({ prefix, iso }: { prefix: string; iso: string }) {
  const at = Date.parse(iso);
  if (Number.isNaN(at)) return null;
  return (
    <span title={absoluteDate(at)}>
      {prefix}
      {relativeTime(at)}
    </span>
  );
}

const ACTOR_LABEL: Record<ActionRecord["actor"], string> = {
  human: "Human",
  hook: "Hook",
  sync: "Sync",
  automation: "Automation",
  agent: "Agent",
  external: "External",
  source: "Source",
};

const ACTION_STATUS_LABEL: Record<ActionRecord["status"], string> = {
  running: "Running",
  succeeded: "Succeeded",
  failed: "Failed",
};

function actorLabel(entry: ActionRecord): string {
  if (entry.actorSessionId !== null) return `Agent · ${entry.actorSessionId.slice(-8)}`;
  return ACTOR_LABEL[entry.actor];
}

function ActionItem({
  entry,
  changes,
  streamTitle,
  onSelectStream,
}: {
  entry: ActionRecord;
  changes: Event[];
  streamTitle?: string | undefined;
  onSelectStream?: ((id: StreamId) => void) | undefined;
}) {
  const [open, setOpen] = useState(false);
  const { streamId } = entry;
  return (
    <li className={`action-item action-${entry.status}`}>
      <div className="action-row">
        <button
          type="button"
          className="action-summary"
          onClick={() => {
            setOpen(!open);
          }}
          aria-expanded={open}
        >
          <ChevronIcon className={`action-chevron${open ? " action-chevron-open" : ""}`} />
          <span className={`actor actor-${entry.actor}`} title={entry.actorSessionId ?? undefined}>
            {actorLabel(entry)}
          </span>
          <span className="action-label">
            <span>{actionRecordLabel(entry.kind, entry.arguments)}</span>
            {streamTitle !== undefined && (
              <span className="action-stream" title={streamTitle}>
                {" · "}
                {streamTitle}
              </span>
            )}
          </span>
          {entry.status !== "succeeded" && (
            <Badge tone={entry.status === "failed" ? "danger" : "muted"}>
              {ACTION_STATUS_LABEL[entry.status]}
            </Badge>
          )}
          <span
            className="text-[var(--text-muted)] action-time"
            title={absoluteDate(entry.startedAt)}
          >
            {relativeTime(entry.startedAt)}
          </span>
        </button>
        {onSelectStream !== undefined && (
          <span className="action-open-slot">
            {streamId !== null && streamTitle !== undefined && (
              <Button
                variant="ghost"
                size="compact"
                className="action-open-stream"
                title={`Open stream “${streamTitle}”`}
                onClick={() => {
                  onSelectStream(streamId);
                }}
              >
                Open
              </Button>
            )}
          </span>
        )}
      </div>
      {changes.map((event) => (
        <p key={event.id} id={`event-${event.id}`} className="text-sm">
          {eventLabel(event.payload)}
        </p>
      ))}
      {entry.error !== null && <p className="action-error">{entry.error}</p>}
      {open && (
        <pre className="action-json">
          {JSON.stringify({ arguments: entry.arguments, outcome: entry.outcome }, null, 2)}
        </pre>
      )}
    </li>
  );
}
