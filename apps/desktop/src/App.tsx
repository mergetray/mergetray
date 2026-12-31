import { useGlobalKeydown } from "./lib/useGlobalKeydown";
import { listenForZoomKeys } from "./lib/zoom";
import { isContentEditableTarget } from "./lib/keyboardTargets";
import { ActionFeedback } from "./components/ActionFeedback";
import { OpenEntity, type EntityOpeners } from "./components/EntityCard";
import { AppUpdates } from "./components/AppUpdates";
import { overviewOrder, takeInbox, type InboxWalk } from "./lib/overview";
import type { ReadSource } from "./bindings/ReadSource";
import type { ReadinessTarget } from "./bindings/ReadinessTarget";
import { useDefaultAgentSync } from "./lib/useDefaultAgentSync";
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

import { useQueryClient } from "@tanstack/react-query";
import { apiErrorOf, backend } from "./api";
import {
  resolveStreamDevice,
  useAppUpdateStatus,
  useDeviceIdentity,
  useDiagnostics,
  useDispatch,
  useInterfaceZoom,
  useRemoteConnections,
  useWorkflows,
  useSettings,
  useRepositories,
  useSnoozeWakeups,
  useStateChangeSubscription,
  useStreams,
  useWovenRepositories,
} from "./api/queries";
import { optimisticStreams } from "./api/optimistic";
import type { Action } from "./bindings/Action";
import type { ApiError } from "./bindings/ApiError";
import type { RepositoryId } from "./bindings/RepositoryId";
import type { LinearHandoff } from "./bindings/LinearHandoff";
import type { Stream } from "./bindings/Stream";
import type { StreamId } from "./bindings/StreamId";
import type { StreamSummary } from "./bindings/StreamSummary";
import { AutomateHome } from "./components/AutomateView";
import { ErrorNotice } from "./components/ErrorNotice";
import { Notice } from "./components/Notice";
import { Home, DEFAULT_OVERVIEW, type Mode as OverviewMode } from "./components/Home";
import { MainChrome } from "./components/MainChrome";
import { MetricsView } from "./components/MetricsView";
import { NewStreamDialog, type NewStreamDefaults } from "./components/NewStreamDialog";
import { OracleOverlay } from "./components/OracleOverlay";
import { QuickStreamDialog } from "./components/QuickStreamDialog";
import { RegisterRepositoryDialog } from "./components/RegisterRepositoryDialog";
import { SettingsView, type SettingsTab } from "./components/SettingsView";
import { Sidebar, type Grouping } from "./components/Sidebar";
import { SidebarResizer } from "./components/SidebarResizer";
import { StreamView } from "./components/StreamView";
import { VimiumMode } from "./components/VimiumMode";
import {
  MAX_SIDEBAR_WIDTH,
  MIN_SIDEBAR_WIDTH,
  loadSidebarOpen,
  loadSidebarWidth,
  saveSidebarOpen,
  saveSidebarWidth,
} from "./lib/sidebarWidth";
import { restore, vaporize } from "./lib/poof";
import type { WorkflowId } from "./bindings/WorkflowId";
import { Spinner } from "./components/Spinner";
import { MainSheet } from "./components/MainSheet";
import {
  defaultNewStreamRepository,
  focusTitleWhenOpened,
  isNew,
  isUntouched,
  markNew,
  madeStreams,
  subscribeNew,
  takeNew,
} from "./lib/newStream";
import {
  canGoBack,
  canGoForward,
  currentEntry,
  goBack,
  goForward,
  pushEntry,
  startHistory,
} from "./lib/history";
import { WEBSITE_DEMO } from "./lib/websiteDemo";
import { readStored, writeStored } from "./lib/storage";
import { archivedElsewhere } from "./lib/archivedElsewhere";
import { handleSubmitShortcut } from "./lib/submitShortcut";
import { requestSettingsFocus } from "./lib/settingsFocus";
import { openedView } from "./lib/openTarget";
import type { StreamOpening } from "./components/StreamView";
import type { AutomateTab } from "./lib/workflow/automate";
import {
  activeAttentionGroups,
  buildForest,
  buildAttentionGroups,
  buildSidebarAttentionGroups,
  neighborsOf,
  sidebarOrder,
  nextMove,
  nextStreamAfterLeaving,
} from "./lib/tree";

const WorkflowSheet = lazy(() =>
  import("./components/workflow/WorkflowEditor").then((module) => ({
    default: module.WorkflowSheet,
  })),
);

type View =
  | { kind: "home"; mode?: OverviewMode }
  | { kind: "stream"; id: StreamId; destination?: ReadSource | ReadinessTarget }
  | { kind: "metrics" }
  | { kind: "automations"; tab?: AutomateTab }
  | { kind: "workflow"; id: WorkflowId; runId?: string }
  | { kind: "settings"; tab: SettingsTab };

type Modal =
  | {
      kind: "new-stream";
      defaults: NewStreamDefaults;
      handoff?: LinearHandoff;
      failed?: ApiError;
    }
  | { kind: "quick-stream"; defaultRepositoryId: RepositoryId | null }
  | { kind: "register-repository"; initialPath?: string }
  | null;

const VIEW_KEY = "mergetray.view";

/** Restores the last view. Browser storage is a convenience only; failures are ignored. */
function loadView(): View {
  const raw = readStored(VIEW_KEY);
  if (raw?.startsWith("stream:")) return { kind: "stream", id: raw.slice("stream:".length) };
  if (raw === "prs" || raw === "home:pr") return { kind: "home", mode: "pr" };
  if (raw === "home:team") return { kind: "home", mode: "team" };
  if (raw === "home:snoozed") return { kind: "home", mode: "snoozed" };
  if (raw === "home:done") return { kind: "home", mode: "done" };
  if (raw?.startsWith("workflow:")) return { kind: "workflow", id: raw.slice("workflow:".length) };
  if (raw === "automations:workflows") return { kind: "automations", tab: "workflows" };
  if (raw === "metrics") return { kind: "metrics" };
  if (raw === "automations") return { kind: "automations" };
  if (raw?.startsWith("automation:")) return { kind: "automations" };
  if (raw === "settings") return { kind: "settings", tab: "general" };
  if (raw === "settings:agents") return { kind: "settings", tab: "agents" };
  if (raw === "settings:dingus") return { kind: "settings", tab: "dingus" };
  if (raw === "settings:repositories") return { kind: "settings", tab: "repositories" };
  if (raw === "settings:remote-access") return { kind: "settings", tab: "remote-access" };
  if (raw === "automations:tasks") return { kind: "automations" };
  if (raw === "automations:triggers" || raw === "settings:triggers")
    return { kind: "automations", tab: "nodes" };
  if (raw === "automations:nodes") return { kind: "automations", tab: "nodes" };
  if (raw === "automations:routines") return { kind: "automations", tab: "routines" };
  if (raw === "settings:worktrees") return { kind: "settings", tab: "worktrees" };
  if (raw === "settings:terminals") return { kind: "settings", tab: "terminals" };
  if (raw === "settings:action-log") return { kind: "settings", tab: "action-log" };
  if (raw === "settings:completed") return { kind: "home", mode: "done" };
  return { kind: "home" };
}

function viewKey(view: View): string {
  switch (view.kind) {
    case "stream":
      return `stream:${view.id}`;
    case "workflow":
      return `workflow:${view.id}`;
    case "settings":
      return view.tab === "general" ? "settings" : `settings:${view.tab}`;
    case "automations":
      return view.tab ? `automations:${view.tab}` : "automations";
    case "home":
      return view.mode && view.mode !== "inbox" ? `home:${view.mode}` : "home";
    case "metrics":
      return view.kind;
  }
}

/** Stable navigation identity. */
function historyKey(view: View): string {
  return viewKey(view);
}

function saveView(view: View) {
  writeStored(VIEW_KEY, viewKey(view));
}

const GROUPING_KEY = "mergetray.grouping";

function loadGrouping(): Grouping {
  return readStored(GROUPING_KEY) === "repository" ? "repository" : "attention";
}

function saveGrouping(grouping: Grouping) {
  writeStored(GROUPING_KEY, grouping);
}

function flipSidebar(open: boolean): boolean {
  saveSidebarOpen(!open);
  return !open;
}

export function App() {
  useStateChangeSubscription();
  const queryClient = useQueryClient();
  const repositories = useRepositories();
  const wovenRepositories = useWovenRepositories();
  const streams = useStreams();
  const deviceIdentity = useDeviceIdentity();
  const remoteConnections = useRemoteConnections();
  const workflows = useWorkflows();
  const settings = useSettings();
  const localDeviceId = deviceIdentity.data?.id;
  const allRepositories = wovenRepositories.data ?? repositories.data ?? [];
  useDefaultAgentSync();
  useSnoozeWakeups(streams.data);

  useEffect(() => {
    const system = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      document.documentElement.dataset["theme"] =
        settings.data?.theme === "dark" || (settings.data?.theme !== "light" && system.matches)
          ? "dark"
          : "light";
    };
    apply();
    system.addEventListener("change", apply);
    return () => {
      system.removeEventListener("change", apply);
    };
  }, [settings.data?.theme]);

  useEffect(() => {
    document.documentElement.dataset["vision"] = settings.data?.colorVision ?? "standard";
  }, [settings.data?.colorVision]);

  const [history, setHistory] = useState(() => startHistory(loadView()));
  const storedView: View = currentEntry(history) ?? { kind: "home" };
  useEffect(() => {
    const current = currentEntry(history);
    if (current !== undefined) saveView(current);
  }, [history]);
  const [modal, setModal] = useState<Modal>(null);
  const [grouping, setGrouping] = useState<Grouping>(loadGrouping);

  // The window buttons don't scale with the app's zoom, so the room kept for
  // them (`--app-zoom` in styles.css) has to scale the other way.
  const zoom = useInterfaceZoom();
  useEffect(() => {
    document.documentElement.style.setProperty("--app-zoom", String(zoom));
  }, [zoom]);
  // ⌘+ is Zoom In too; the View menu can only catch ⌘=.
  useEffect(
    () =>
      listenForZoomKeys(window, (step) => {
        void backend.zoom(step);
      }),
    [],
  );

  const [sidebarWidth, setSidebarWidth] = useState(loadSidebarWidth);
  const [sidebarOpen, setSidebarOpen] = useState(loadSidebarOpen);
  // Dingus's dock can leave less room for it. The saved width comes back with the room.
  const [sidebarLimit, setSidebarLimit] = useState(MAX_SIDEBAR_WIDTH);
  const shownSidebarWidth = Math.min(sidebarWidth, sidebarLimit);
  useEffect(() => {
    document.documentElement.style.setProperty("--sidebar-width", `${String(shownSidebarWidth)}px`);
  }, [shownSidebarWidth]);
  const toggleSidebar = () => {
    setSidebarOpen(flipSidebar);
  };
  // Design hides the sidebar without saving that, and leaving it
  // puts back whatever was showing when it opened.
  const sidebarBeforePreview = useRef<boolean | null>(null);
  const maximizePreview = (maximized: boolean) => {
    if (maximized) {
      // An updater, so it sees a restore queued by the stream being left.
      setSidebarOpen((open) => {
        sidebarBeforePreview.current ??= open;
        return false;
      });
      return;
    }
    const before = sidebarBeforePreview.current;
    if (before === null) return;
    sidebarBeforePreview.current = null;
    setSidebarOpen(before);
    saveSidebarOpen(before);
  };

  // ⌘B shows or hides the sidebar.
  useGlobalKeydown((event) => {
    if (!event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    if (event.key.toLowerCase() !== "b") return;
    // In editable text, ⌘B is bold.
    if (isContentEditableTarget(event.target)) return;
    event.preventDefault();
    setSidebarOpen(flipSidebar);
  });

  const workflowLeaveGuardRef = useRef<((go: () => void) => void) | null>(null);
  const leaveWorkflow = useCallback((go: () => void) => {
    if (workflowLeaveGuardRef.current) workflowLeaveGuardRef.current(go);
    else go();
  }, []);
  const navigate = (next: View) => {
    leaveWorkflow(() => {
      setHistory((current) => pushEntry(current, next, historyKey));
    });
  };
  // Cards for `mergetray://` links in chats open what they name, as a click in the sidebar would.
  const entityOpeners = useMemo<EntityOpeners>(
    () => ({
      stream: (id) => {
        leaveWorkflow(() => {
          setHistory((current) => pushEntry(current, { kind: "stream", id }, historyKey));
        });
      },
    }),
    [leaveWorkflow],
  );

  // Handle view shortcuts before a focused pane can consume them.
  // The mouse's side buttons also go back and forward.
  useGlobalKeydown(
    (event) => {
      if (!event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
      if (event.key !== "[" && event.key !== "]") return;
      event.preventDefault();
      event.stopPropagation();
      leaveWorkflow(() => {
        setHistory(event.key === "[" ? goBack : goForward);
      });
    },
    { capture: true },
  );
  useEffect(() => {
    const onMouse = (event: MouseEvent) => {
      if (event.button !== 3 && event.button !== 4) return;
      event.preventDefault();
      leaveWorkflow(() => {
        setHistory(event.button === 3 ? goBack : goForward);
      });
    };
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("mouseup", onMouse);
    };
  }, [leaveWorkflow]);

  // The sidebar's order, so a stream that leaves it (done, snoozed) can hand
  // over to its neighbor.
  // Streams made with New stream lead their group until they're left. That set
  // changes outside React, so subscribe to it to re-sort.
  const made = useSyncExternalStore(subscribeNew, madeStreams);
  const attentionGroups = useMemo(
    () => buildAttentionGroups(streams.data ?? [], (id) => made.has(id)),
    [streams.data, made],
  );
  const sidebarOrderRef = useRef<StreamId[]>([]);
  const onSidebarOrder = useCallback((order: StreamId[]) => {
    sidebarOrderRef.current = order;
  }, []);
  const [attentionError, setAttentionError] = useState<unknown>(null);
  const orderOf = (summaries: readonly StreamSummary[]) => {
    const options = { includeInactive: false };
    return sidebarOrder(
      grouping === "attention"
        ? activeAttentionGroups(
            buildSidebarAttentionGroups(summaries, buildAttentionGroups(summaries, isNew)),
          )
        : buildForest(summaries, allRepositories, options),
    );
  };
  /** Leave immediately; failed attention changes return here unless the user navigated elsewhere. */
  const onLeaving = (
    action: Extract<Action, { type: "set_attention" }>,
    alongside: Extract<Action, { type: "set_attention" }>[] = [],
  ) => {
    setAttentionError(null);
    if (view.kind !== "stream")
      return (error: unknown) => {
        setAttentionError(error);
      };
    const id = view.id;
    const neighbors = neighborsOf(sidebarOrderRef.current, id);
    const summaries = optimisticStreams(streams.data ?? [], [...alongside, action]);
    const remaining = orderOf(summaries);
    // A done parent stays visible while it still contains active work.
    if (remaining.includes(id))
      return (error: unknown) => {
        setAttentionError(error);
      };
    const next = nextStreamAfterLeaving(remaining, neighbors, summaries);
    const destination: View = next === undefined ? { kind: "home" } : { kind: "stream", id: next };
    const previous = history;
    const moved = pushEntry(previous, destination, historyKey);
    setHistory(moved);
    return (error: unknown) => {
      setAttentionError(error);
      setHistory((current) => (current === moved ? previous : current));
    };
  };

  const defaultRepositoryId = defaultNewStreamRepository(
    streams.data ?? [],
    (repositories.data ?? []).map(({ repository }) => repository.id),
  );
  const createStream = useDispatch();
  // A new stream starts blank and opens on its context doc, sliding up over
  // what was showing. If it can't be made, the New stream dialog shows why.
  const openNewStream = (defaults?: Partial<NewStreamDefaults>) => {
    const parentId = defaults?.parentId ?? null;
    const parentSummary =
      parentId === null ? undefined : streams.data?.find((s) => s.stream.id === parentId);
    const repositoryId =
      defaults?.repositoryId ??
      (parentSummary !== undefined ? parentSummary.stream.repositoryId : defaultRepositoryId);
    if (createStream.isPending) return;
    createStream.mutate(
      {
        type: "create_stream",
        // A blank title in a repository becomes "Untitled stream"; outside one it needs a name.
        title: repositoryId === null ? "Untitled stream" : "",
        intent: "",
        repositoryId,
        parentId,
        source: null,
        localCheckout: false,
      },
      {
        onSuccess: (outcome) => {
          if (outcome.type !== "stream_created") return;
          const { id } = outcome.stream;
          focusTitleWhenOpened(id);
          markNew(id);
          navigate({ kind: "stream", id });
        },
        onError: (error) => {
          setModal({
            kind: "new-stream",
            defaults: { parentId, repositoryId },
            failed: apiErrorOf(error),
          });
        },
      },
    );
  };
  useGlobalKeydown((event) => {
    if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "n") {
      event.preventDefault();
      if (event.shiftKey)
        setModal((current) => current ?? { kind: "quick-stream", defaultRepositoryId });
      else if (modal === null) openNewStream();
    }
  });
  useGlobalKeydown(handleSubmitShortcut);

  // Links, `mergetray open`, notifications, the app menu, and the Oracle open
  // a view; a delivery or a bad link reports how it went.
  const [streamOpening, setStreamOpening] = useState<StreamOpening | null>(null);
  const openingSeq = useRef(0);
  const clearStreamOpening = useCallback(() => {
    setStreamOpening(null);
  }, [setStreamOpening]);
  const [linkReport, setLinkReport] = useState<{ ok: boolean; message: string } | null>(null);
  useEffect(() => {
    let unsubscribe: (() => void) | null = null;
    let cancelled = false;
    void backend
      .onLink((event) => {
        if (event.kind === "report") {
          setLinkReport(event);
          return;
        }
        const opened = openedView(event.target);
        leaveWorkflow(() => {
          let entry: View = opened;
          let opening: StreamOpening | null = null;
          if (opened.kind === "stream") {
            entry = { kind: "stream", id: opened.id };
            const { tab, sessionId } = opened;
            const file = opened.file ?? null;
            // A tab, session or file applies once the stream shows, even the one already open.
            if (tab !== null || sessionId !== null || file !== null) {
              openingSeq.current += 1;
              opening = { streamId: opened.id, tab, sessionId, file, seq: openingSeq.current };
            }
          }
          setStreamOpening(opening);
          setHistory((current) => pushEntry(current, entry, historyKey));
        });
      })
      .then((stop) => {
        if (cancelled) stop();
        else unsubscribe = stop;
      });
    return () => {
      cancelled = true;
      unsubscribe?.();
    };
  }, [leaveWorkflow]);

  useEffect(() => {
    let unsubscribe: (() => void) | null = null;
    let cancelled = false;
    void backend
      .onLinearHandoff((handoff) => {
        setModal({
          kind: "new-stream",
          defaults: { parentId: null, repositoryId: null },
          handoff,
        });
      })
      .then((stop) => {
        if (cancelled) stop();
        else unsubscribe = stop;
      });
    return () => {
      cancelled = true;
      unsubscribe?.();
    };
  }, []);

  // A missing remembered stream falls back home once the list has finished refreshing.
  const view: View =
    storedView.kind === "stream" &&
    streams.data !== undefined &&
    !streams.isFetching &&
    !streams.data.some((s) => s.stream.id === storedView.id)
      ? { kind: "home" }
      : storedView;
  if (view !== storedView) {
    setHistory({
      ...history,
      entries: history.entries.map((entry, index) => (index === history.index ? view : entry)),
    });
  }
  // A tab or session a link asked for applies only while its stream shows.
  // Leaving before it applies (the sidebar, ⌘J, back, say while the stream
  // is still loading or failed to) drops it, so a later visit doesn't land there.
  if (streamOpening !== null && (view.kind !== "stream" || view.id !== streamOpening.streamId)) {
    setStreamOpening(null);
  }

  // A stream archived while you're in it (a workflow closing a merged pull
  // request, an agent, sync) leaves for the overview.
  const viewedStream =
    view.kind === "stream"
      ? (streams.data?.find((summary) => summary.stream.id === view.id)?.stream ?? null)
      : null;
  const lastViewedStream = useRef<Stream | null>(null);
  useEffect(() => {
    const before = lastViewedStream.current;
    lastViewedStream.current = viewedStream;
    if (!archivedElsewhere(before, viewedStream)) return;
    leaveWorkflow(() => {
      setHistory((current) => pushEntry(current, { kind: "home" }, historyKey));
    });
  }, [viewedStream, leaveWorkflow]);

  // Leaving a new stream nobody put anything in discards it: its sidebar row
  // goes up in smoke first. A save made just before leaving lands first; the
  // core refuses if anything is in it by then, and the row comes back.
  const discard = useDispatch(undefined, { quiet: true });
  const { mutate: discardStream } = discard;
  const shownStream = view.kind === "stream" ? view.id : null;
  const lastShown = useRef<StreamId | null>(null);
  const pendingDiscards = useRef(new Map<StreamId, symbol>());
  useEffect(() => {
    const pending = pendingDiscards.current;
    if (shownStream !== null) pending.delete(shownStream);
    const left = lastShown.current;
    lastShown.current = shownStream;
    if (left === null || left === shownStream || !isNew(left)) return;
    const attempt = Symbol();
    pending.set(left, attempt);
    const cancelled = () => pending.get(left) !== attempt;
    window.setTimeout(() => {
      if (cancelled()) return;
      const leftDeviceId = resolveStreamDevice(queryClient, left);
      void (
        leftDeviceId === undefined
          ? backend.streamDetail(left)
          : backend.streamDetail(left, leftDeviceId)
      )
        .then(async (detail) => {
          if (cancelled()) return;
          if (!isUntouched(detail)) {
            takeNew(left);
            return;
          }
          const row = document.querySelector(`.sidebar [data-stream-id="${left}"]`);
          if (row instanceof HTMLElement) await vaporize(row);
          if (cancelled()) {
            if (row instanceof HTMLElement) restore(row);
            return;
          }
          takeNew(left);
          discardStream(
            { type: "discard_stream", streamId: left },
            {
              onError: () => {
                if (row instanceof HTMLElement) restore(row);
              },
            },
          );
        })
        .catch(() => undefined)
        .finally(() => {
          if (pending.get(left) === attempt) pending.delete(left);
        });
    }, 250);
  }, [shownStream, discardStream, queryClient]);

  // The sidebar's Settings item returns to the tab you last had open.
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("general");
  if (view.kind === "settings" && view.tab !== settingsTab) setSettingsTab(view.tab);
  const [overviewMode, setOverviewMode] = useState<OverviewMode>("inbox");
  const shownOverviewMode = view.kind === "home" ? (view.mode ?? "inbox") : null;
  if (shownOverviewMode !== null && shownOverviewMode !== overviewMode)
    setOverviewMode(shownOverviewMode);

  // ⌘J opens the next stream that needs you, so you can work through them in
  // turn. With nothing left, it goes to Overview, which says so.
  const [overview, setOverview] = useState(DEFAULT_OVERVIEW);
  const inboxQueue = useRef<InboxWalk<typeof history> | null>(null);
  const openInboxStream = (summary: StreamSummary, unreadOnly = false) => {
    const target = unreadOnly ? summary.status.unreadSources[0] : nextMove(summary)?.target;
    if (target && "kind" in target && target.kind === "workflow_run") {
      navigate({ kind: "workflow", id: target.workflowId, runId: target.runId });
      return;
    }
    if (
      target &&
      "kind" in target &&
      (target.kind === "pull_request" ||
        target.kind === "pull_request_comment" ||
        target.kind === "issue_comment")
    ) {
      void backend.openUrl(target.url);
      return;
    }
    navigate({ kind: "stream", id: summary.stream.id, ...(target ? { destination: target } : {}) });
  };
  useGlobalKeydown((event) => {
    if (!event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    if (event.key.toLowerCase() !== "j") return;
    event.preventDefault();
    const needsYou = attentionGroups
      .flatMap((group) =>
        group.key === "attention-needs_you" ? group.roots.map((node) => node.summary) : [],
      )
      .sort(overviewOrder);
    const current = view.kind === "stream" ? view.id : null;
    const { next, remaining } = takeInbox(
      inboxQueue.current,
      history,
      needsYou.map((s) => s.stream.id),
      current,
    );
    const summary = needsYou.find((s) => s.stream.id === next);
    const target = summary ? nextMove(summary)?.target : undefined;
    const destination: View = summary
      ? { kind: "stream", id: summary.stream.id, ...(target ? { destination: target } : {}) }
      : { kind: "home" };
    const moved = pushEntry(history, destination, historyKey);
    leaveWorkflow(() => {
      inboxQueue.current = summary ? { navigation: moved, remaining } : null;
      setHistory(moved);
    });
  });

  const loadError = repositories.error ?? streams.error;

  const chrome = (
    <MainChrome
      sidebarOpen={sidebarOpen}
      onToggleSidebar={toggleSidebar}
      canGoBack={canGoBack(history)}
      canGoForward={canGoForward(history)}
      onBack={() => {
        leaveWorkflow(() => {
          setHistory(goBack);
        });
      }}
      onForward={() => {
        leaveWorkflow(() => {
          setHistory(goForward);
        });
      }}
    />
  );
  // When the sidebar is hidden, the navigation controls move inline into the active view's header.
  const mainChrome = sidebarOpen ? null : chrome;
  let main;
  if (loadError && view.kind !== "workflow") {
    main = (
      <div className="main-content">
        {mainChrome !== null && <div className="page-chrome-row">{mainChrome}</div>}
        <ErrorNotice error={apiErrorOf(loadError)} />
      </div>
    );
  } else if (view.kind === "stream") {
    main = (
      <StreamView
        key={view.id}
        streamId={view.id}
        destination={view.destination}
        opening={streamOpening?.streamId === view.id ? streamOpening : undefined}
        onOpened={clearStreamOpening}
        chrome={mainChrome}
        onOpenWorkflow={(id) => {
          navigate({ kind: "workflow", id });
        }}
        onOpenWorkflowRun={(id, runId) => {
          navigate({ kind: "workflow", id, runId });
        }}
        onSelectStream={(id) => {
          navigate({ kind: "stream", id });
        }}
        onLeaving={onLeaving}
        onMaximizePreview={maximizePreview}
        onDismiss={() => {
          navigate({ kind: "home", mode: overviewMode });
        }}
      />
    );
  } else if (view.kind === "metrics") {
    main = <MetricsView chrome={mainChrome} />;
  } else if (view.kind === "automations") {
    main = (
      <AutomateHome
        chrome={mainChrome}
        onSelectStream={(id) => {
          navigate({ kind: "stream", id });
        }}
        tab={view.tab ?? "workflows"}
        onTab={(tab) => {
          navigate({ kind: "automations", tab });
        }}
        onOpenWorkflow={(id) => {
          navigate({ kind: "workflow", id });
        }}
      />
    );
  } else if (view.kind === "workflow") {
    main = (
      <Suspense fallback={<Spinner label="Loading workflow" />}>
        <WorkflowSheet
          key={view.id}
          workflowId={view.id}
          selectedRunId={view.runId}
          onSelectStream={(id) => {
            navigate({ kind: "stream", id });
          }}
          chrome={mainChrome}
          leaveGuardRef={workflowLeaveGuardRef}
          onClose={(tab) => {
            navigate({ kind: "automations", tab });
          }}
          onSwitch={(id) => {
            navigate({ kind: "workflow", id });
          }}
        />
      </Suspense>
    );
  } else if (view.kind === "settings") {
    main = (
      <SettingsView
        chrome={mainChrome}
        tab={view.tab}
        onTab={(tab) => {
          navigate({ kind: "settings", tab });
        }}
        onSelectStream={(id) => {
          navigate({ kind: "stream", id });
        }}
        onRegisterRepository={() => {
          setModal({ kind: "register-repository" });
        }}
      />
    );
  } else {
    main = (
      <Home
        chrome={mainChrome}
        creatingStream={createStream.isPending}
        sidebarOpen={sidebarOpen}
        attentionGroups={attentionGroups}
        mode={view.mode ?? "inbox"}
        onModeChange={(mode) => {
          navigate({ kind: "home", mode });
        }}
        state={overview}
        onStateChange={setOverview}
        onOpenSource={openInboxStream}
        repositories={allRepositories}
        localRepositories={repositories.data ?? []}
        {...(localDeviceId === undefined ? {} : { localDeviceId })}
        remoteConnections={remoteConnections.data ?? []}
        streams={streams.data ?? []}
        streamsLoading={streams.isPending}
        onSelectStream={(id) => {
          navigate({ kind: "stream", id });
        }}
        onNewStream={() => {
          openNewStream();
        }}
        onRegisterRepository={(initialPath) => {
          setModal(
            initialPath === undefined
              ? { kind: "register-repository" }
              : { kind: "register-repository", initialPath },
          );
        }}
      />
    );
  }

  let content;
  if (view.kind === "workflow" || (view.kind === "stream" && !loadError)) {
    content = main;
  } else {
    content = <div className="main-body">{main}</div>;
  }

  return (
    <OpenEntity value={entityOpeners}>
      <div
        className={[
          "app",
          backend.kind !== "mock" && "app-overlay",
          !sidebarOpen && "app-sidebar-hidden",
        ]
          .filter(Boolean)
          .join(" ")}
      >
        {sidebarOpen && (
          <div className="app-chrome" data-tauri-drag-region>
            {chrome}
          </div>
        )}
        {
          // With the sidebar hidden, the window buttons get a bar of their own across
          // the top. It stays mounted, collapsed, so showing and hiding it can animate.
          backend.kind !== "mock" && (
            <div className="window-titlebar app-titlebar" data-tauri-drag-region />
          )
        }
        <div className="sidebar-slot" inert={!sidebarOpen}>
          <Sidebar
            creatingStream={createStream.isPending}
            repositories={allRepositories}
            streams={streams.data ?? []}
            {...(localDeviceId === undefined ? {} : { localDeviceId })}
            remoteConnections={remoteConnections.data ?? []}
            attentionGroups={attentionGroups}
            onOrder={onSidebarOrder}
            grouping={grouping}
            onGrouping={(next) => {
              setGrouping(next);
              saveGrouping(next);
            }}
            selectedStreamId={view.kind === "stream" ? view.id : null}
            homeSelected={view.kind === "home"}
            settingsSelected={view.kind === "settings"}
            onSettings={() => {
              navigate({ kind: "settings", tab: settingsTab });
            }}
            metricsSelected={view.kind === "metrics"}
            automationsSelected={view.kind === "automations" || view.kind === "workflow"}
            automationAttention={(workflows.data ?? []).reduce(
              (count, view) => count + view.attentionCount,
              0,
            )}
            onAutomations={() => {
              navigate({ kind: "automations", tab: "workflows" });
            }}
            onSelectStream={(id) => {
              navigate({ kind: "stream", id });
            }}
            onLeaving={onLeaving}
            onHome={() => {
              navigate({ kind: "home", mode: overviewMode });
            }}
            onMetrics={() => {
              navigate({ kind: "metrics" });
            }}
            onNewStream={() => {
              openNewStream();
            }}
            status={
              <div className="flex flex-col gap-2">
                <AppUpdates compact />
                <div className="flex items-center gap-2">
                  <span className="min-w-0 truncate">
                    <BuildStatus />
                  </span>
                </div>
              </div>
            }
            resizer={
              <SidebarResizer
                width={shownSidebarWidth}
                limits={{ min: MIN_SIDEBAR_WIDTH, max: sidebarLimit }}
                onWidth={(width, done) => {
                  setSidebarWidth(width);
                  if (done) saveSidebarWidth(width);
                }}
              />
            }
          />
        </div>
        <MainSheet sheetId={shownStream ?? (view.kind === "workflow" ? view.id : null)}>
          {attentionError !== null && (
            <ErrorNotice
              error={apiErrorOf(attentionError)}
              action={{
                label: "Dismiss",
                onClick: () => {
                  setAttentionError(null);
                },
              }}
            />
          )}
          {content}
        </MainSheet>
        {linkReport !== null && (
          <Notice
            tone={linkReport.ok ? "success" : "danger"}
            className="fixed right-4 bottom-14 z-50 max-w-md shadow-lg"
            onDismiss={() => {
              setLinkReport(null);
            }}
          >
            <p>{linkReport.message}</p>
          </Notice>
        )}

        <ActionFeedback streams={streams.data ?? []} />
        <OracleOverlay
          sidebarWidth={sidebarOpen ? sidebarWidth : 0}
          onSidebarLimit={setSidebarLimit}
          onAddVoiceKey={() => {
            requestSettingsFocus("openai-key");
            navigate({ kind: "settings", tab: "dingus" });
          }}
        />
        <VimiumMode />
        {modal?.kind === "new-stream" && (
          <NewStreamDialog
            key={modal.handoff ? `${modal.handoff.identifier}:${modal.handoff.prompt}` : "manual"}
            defaults={modal.defaults}
            handoff={modal.handoff}
            failed={modal.failed}
            onClose={() => {
              setModal(null);
            }}
            onCreated={(id) => {
              setModal(null);
              navigate({ kind: "stream", id });
            }}
          />
        )}
        {modal?.kind === "quick-stream" && (
          <QuickStreamDialog
            defaultRepositoryId={modal.defaultRepositoryId}
            onClose={() => {
              setModal(null);
            }}
            onCreated={(id) => {
              setModal(null);
              navigate({ kind: "stream", id });
            }}
          />
        )}
        {modal?.kind === "register-repository" && (
          <RegisterRepositoryDialog
            {...(modal.initialPath === undefined ? {} : { initialPath: modal.initialPath })}
            onClose={() => {
              setModal(null);
            }}
            onRegistered={() => {
              setModal(null);
              // Before the first stream, stay on the welcome steps.
              navigate(
                streams.data?.length === 0
                  ? { kind: "home" }
                  : { kind: "settings", tab: "repositories" },
              );
            }}
          />
        )}
      </div>
    </OpenEntity>
  );
}

/** Which app this is: the browser preview, a dev build, or an installed release. */
function BuildStatus() {
  const diagnostics = useDiagnostics();
  const updateStatus = useAppUpdateStatus();
  if (backend.kind === "mock") {
    // The website's embedded demo shows the app as it looks installed.
    if (WEBSITE_DEMO) return null;
    return <span className="status-mock">Browser preview · mock data, nothing is saved</span>;
  }
  const build = diagnostics.data?.build;
  if (!build) return null;
  if (build.kind === "dev") {
    return (
      <span
        className="status-build status-dev"
        title="pnpm dev: restarts on every code change, with its own database and worktrees"
      >
        Dev build
      </span>
    );
  }
  return (
    <span
      className="status-build status-release"
      title={`Installed app${build.commit === null ? "" : `, built from ${build.commit}`}`}
    >
      {updateStatus.data?.currentVersion
        ? `Version ${updateStatus.data.currentVersion}`
        : "Release"}
    </span>
  );
}
