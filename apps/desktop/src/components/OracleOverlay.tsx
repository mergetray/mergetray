import {
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type CSSProperties,
  type DOMAttributes,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
  type UIEvent,
} from "react";

import { apiErrorOf } from "../api";
import {
  useAssistantName,
  useDispatch,
  useInterfaceZoom,
  useLoadSession,
  useOracleChats,
  useOracleStream,
  useSettings,
} from "../api/queries";
import type { Session } from "../bindings/Session";
import type { SessionId } from "../bindings/SessionId";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import type { StreamDetail } from "../bindings/StreamDetail";
import { defaultApproval } from "../lib/approvalPreference";
import { onAskDingus } from "../lib/askDingus";
import { isContentEditableTarget, openDialog } from "../lib/keyboardTargets";
import { bubbleLanding, createChatMotion, handOff, type ChatMotion } from "../lib/chatMotion";
import { promptText } from "../lib/pendingMessages";
import { cancelPoof, glideFrom, poofIn, poofOut, settleIn } from "../lib/poof";
import { windowOf } from "../lib/realms";
import {
  DEFAULT_DOCK_WIDTH,
  MIN_DOCK_WIDTH,
  loadDock,
  maxDockWidth,
  maxSidebarWidth,
  saveDockOpen,
  saveDockSide,
  saveDockWidth,
  type DockSide,
} from "../lib/oracleDock";
import {
  FAB_SIZE,
  MIN_FLYOUT_SIZE,
  clampFabPosition,
  controlsGeometry,
  defaultFabPosition,
  defaultFlyoutSize,
  dockedGeometry,
  expandedGeometry,
  flyoutGeometry,
  moveFlyout,
  resizeFlyout,
  type FlyoutBox,
  type Point,
  type ResizeHandle,
  type Size,
} from "../lib/oraclePosition";
import { MAX_SIDEBAR_WIDTH } from "../lib/sidebarWidth";
import { withStreamMention, type StreamMention } from "../lib/streamMention";
import { forgetStored, readStored, writeStored } from "../lib/storage";
import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { useSetupTools } from "../lib/useSetupTools";
import { sessionTitle } from "../lib/contextAuthor";
import { lineDiff } from "../lib/contextMerge";
import { absoluteDate, relativeTime } from "../lib/format";
import { titleBarHeight } from "../lib/zoom";
import { Button } from "./Button";
import { ChatReply } from "./ChatReply";
import { ContextHistory } from "./ContextHistory";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import {
  CloseIcon,
  CollapseIcon,
  ExpandIcon,
  HistoryIcon,
  LayersIcon,
  PanelLeftIcon,
  PanelRightIcon,
  PlusIcon,
  SearchIcon,
} from "./Icons";
import { Menu } from "./Menu";
import { awaitingOracleAgent, defaultOracleConfig } from "./OracleSettings";
import {
  OracleFabDingus,
  OracleFabVoice,
  OracleVoiceBar,
  OracleVoiceProvider,
  useOracleVoice,
} from "./OracleVoice";
import { Prose } from "./Prose";
import { SessionComposer } from "./SessionComposer";
import { LiveWords, SessionView } from "./SessionView";
import { SidebarResizer } from "./SidebarResizer";
import { Spinner } from "./Spinner";
import { TextArea } from "./TextArea";
import { TextInput } from "./TextInput";
import { updateSessionDraft, useSessionDraft, type SessionChoice } from "./useSessionDraft";
import { useTopLayerPopover } from "./useTopLayerPopover";

const FAB_POS_KEY = "mergetray.oracleFabPos";
const FLYOUT_SIZE_KEY = "mergetray.oracleFlyoutSize";
const HIDDEN_KEY = "mergetray.oracleHidden";
const DRAG_THRESHOLD_PX = 5;
/** How tall the transcript's top fade grows as it scrolls. */
const MAX_FADE_PX = 96;
/** The most of the transcript's height the top fade takes, as in its mask in styles.css. */
const MAX_FADE_SHARE = 0.35;
/** The app itself, which full screen covers. */
const APP_BEHIND = ".app-chrome, .sidebar-slot, .main";
const ORACLE_NEW_CHAT_DRAFT_KEY = "oracle:new";

interface OracleMemoryDraft {
  text: string;
  baseRevision: number;
}

// Stored outside the flyout so unsaved Memory edits survive tab switches and close/reopen.
let oracleMemoryDraft: OracleMemoryDraft | null = null;
const memoryDraftListeners = new Set<() => void>();
const subscribeMemoryDraft = (listener: () => void) => {
  memoryDraftListeners.add(listener);
  return () => {
    memoryDraftListeners.delete(listener);
  };
};
function setOracleMemoryDraft(next: OracleMemoryDraft | null) {
  oracleMemoryDraft = next;
  for (const listener of memoryDraftListeners) listener();
}
function useOracleMemoryDraft() {
  const draft = useSyncExternalStore(subscribeMemoryDraft, () => oracleMemoryDraft);
  return [draft, setOracleMemoryDraft] as const;
}

/** What someone has resized. The rest follows `defaultFlyoutSize`. */
type ChosenSize = Partial<Size>;

function loadFlyoutSize(): ChosenSize {
  const raw = readStored(FLYOUT_SIZE_KEY);
  if (raw === null) return {};
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return {};
    const chosen: ChosenSize = {};
    if ("width" in parsed && typeof parsed.width === "number" && Number.isFinite(parsed.width))
      chosen.width = Math.max(MIN_FLYOUT_SIZE.width, Math.round(parsed.width));
    if ("height" in parsed && typeof parsed.height === "number" && Number.isFinite(parsed.height))
      chosen.height = Math.max(MIN_FLYOUT_SIZE.height, Math.round(parsed.height));
    return chosen;
  } catch {
    // Ignore invalid saved dimensions and fall back to the default size.
    return {};
  }
}

function saveFlyoutSize(size: ChosenSize) {
  writeStored(FLYOUT_SIZE_KEY, JSON.stringify(size));
}

function viewportSize(): Size {
  return {
    width: typeof window === "undefined" ? 1280 : window.innerWidth,
    height: typeof window === "undefined" ? 800 : window.innerHeight,
  };
}

function loadFabPosition(viewport: Size): Point {
  const raw = readStored(FAB_POS_KEY);
  if (raw !== null) {
    try {
      const parsed: unknown = JSON.parse(raw);
      if (
        typeof parsed === "object" &&
        parsed !== null &&
        "x" in parsed &&
        "y" in parsed &&
        typeof parsed.x === "number" &&
        typeof parsed.y === "number" &&
        Number.isFinite(parsed.x) &&
        Number.isFinite(parsed.y)
      ) {
        return clampFabPosition({ x: parsed.x, y: parsed.y }, viewport);
      }
    } catch {
      // Ignore invalid saved coordinates and fall back to bottom-left.
    }
  }
  return defaultFabPosition(viewport);
}

function saveFabPosition(pos: Point) {
  writeStored(FAB_POS_KEY, JSON.stringify(pos));
}

/** Focus where the user was before opening the flyout, or the FAB if that's gone. */
function focusReturnTarget(previous: HTMLElement | null, fab: HTMLElement | null) {
  const target = previous?.isConnected === true ? previous : fab;
  target?.focus();
}

/** Focus the flyout's first text field, or the flyout itself, unless focus is already inside. */
function focusFlyout(flyout: HTMLElement) {
  if (flyout.contains(document.activeElement)) return;
  const focusable =
    flyout.querySelector<HTMLElement>("textarea:not([disabled]), input:not([disabled])") ?? flyout;
  focusable.focus();
}

/**
 * Fade the transcript's top edge by as much as it has scrolled, so the first message
 * is never faded once it's fully in view. Read by `.session-scroll`'s mask in styles.css.
 * The chat's shade starts where that fade ends (`--oracle-shade-top`, capped like the mask),
 * so it feathers over faded bubbles rather than sitting on them as a dark slab.
 */
function fadeScrolledTop({ target }: UIEvent<HTMLElement>) {
  // Code blocks and tables inside a bubble scroll too.
  if (!(target instanceof HTMLElement) || !target.classList.contains("session-scroll")) return;
  const fade = `${String(scrolledFade(target))}px`;
  placeShadeTop(target);
  watchShadeTop(target);
  if (target.style.getPropertyValue("--oracle-fade") === fade) return;
  target.style.setProperty("--oracle-fade", fade);
}

function scrolledFade(scroller: HTMLElement): number {
  return Math.min(MAX_FADE_PX, Math.max(0, Math.round(scroller.scrollTop)));
}

function placeShadeTop(scroller: HTMLElement) {
  const shadeTop = Math.min(
    scrolledFade(scroller),
    Math.round(scroller.clientHeight * MAX_FADE_SHARE),
  );
  const content = scroller.closest<HTMLElement>(".oracle-flyout-content");
  content?.style.setProperty("--oracle-shade-top", `${String(shadeTop)}px`);
}

/** Transcripts whose size the shade's top follows, once they've scrolled. */
const shadeWatched = new WeakSet<HTMLElement>();

/**
 * The mask's 35% follows the transcript's height, which shrinks without a scroll when the
 * composer grows or the chat is resized, so the shade's top follows it too.
 */
function watchShadeTop(scroller: HTMLElement) {
  const view = windowOf(scroller);
  if (shadeWatched.has(scroller) || typeof view.ResizeObserver === "undefined") return;
  shadeWatched.add(scroller);
  const observer = new view.ResizeObserver(() => {
    // The transcript went with its conversation, or with the chat.
    if (!scroller.isConnected) {
      observer.disconnect();
      shadeWatched.delete(scroller);
      return;
    }
    const content = scroller.closest<HTMLElement>(".oracle-flyout-content");
    // Cleared since: this transcript isn't the one showing, or hasn't scrolled again.
    if (content?.style.getPropertyValue("--oracle-shade-top") === "") return;
    placeShadeTop(scroller);
  });
  observer.observe(scroller);
}

/** `--oracle-height` lets styles.css fit the footer to the room the chat has. */
type FlyoutStyle = CSSProperties & { "--oracle-height": string };

/** What does its own thing when pressed, so the chat can't be dragged by it. */
const PRESSABLE =
  "a, button, input, textarea, select, summary, label, [role='option'], [role='menu'], .oracle-resize-handle";

/** Whether pressing here in the chat can start dragging it, rather than use what's there. */
function startsChatDrag({ target, currentTarget, nativeEvent }: MouseEvent<HTMLElement>): boolean {
  // React also passes on events from dialogs the chat opened, which are elsewhere on the page.
  if (!(target instanceof Node) || !currentTarget.contains(target)) return false;
  if (!(target instanceof HTMLElement))
    return target instanceof Element && !target.closest(PRESSABLE);
  if (target.closest(PRESSABLE) !== null) return false;
  // On the scrollbar of a code block or the like, past its content.
  const { clientWidth, clientHeight } = target;
  return !(
    (clientHeight > 0 && nativeEvent.offsetY > clientHeight && target.scrollWidth > clientWidth) ||
    (clientWidth > 0 && nativeEvent.offsetX > clientWidth && target.scrollHeight > clientHeight)
  );
}

type FlyoutTab = "chat" | "memory";
/** A stream someone asked Dingus about, numbered so asking again about the same one counts. */
interface AskedAbout {
  stream: StreamMention;
  count: number;
}
type OracleFabStatus = "idle" | "working" | "waiting" | "unread";

function oracleFabStatus(detail: StreamDetail | null): OracleFabStatus {
  if (detail === null) return "idle";
  if (
    detail.sessions.some(
      ({ session }) =>
        session.state === "waiting_for_approval" || session.state === "waiting_for_input",
    )
  ) {
    return "waiting";
  }
  if (
    detail.sessions.some(
      ({ session }) => session.state === "starting" || session.state === "working",
    )
  ) {
    return "working";
  }
  if (detail.summary.unreadSources.length > 0) {
    return "unread";
  }
  return "idle";
}

/**
 * Floating Oracle button (draggable, starts bottom-left) and anchored flyout overlay.
 * The app stays usable behind it, and the chat stays open until it's closed. Expanded to full
 * screen, it blurs and covers the app instead. Docked, it's a column of the app's own at the
 * window's edge.
 */
export function OracleOverlay({
  sidebarWidth = 0,
  onSidebarLimit,
  onAddVoiceKey,
}: {
  /** The room the sidebar would like, or 0 while it's hidden. */
  sidebarWidth?: number;
  /** Called with the widest the sidebar can be beside the dock, or at all while there's none. */
  onSidebarLimit?: (max: number) => void;
  /** Opens Settings at the OpenAI key field, for a mic click with no key. */
  onAddVoiceKey: () => void;
}) {
  const settingsQuery = useSettings();
  const settings = settingsQuery.data;

  // ⌘D hides Dingus altogether, across restarts.
  const [hidden, setHidden] = useState(() => readStored(HIDDEN_KEY) === "true");
  /** The last stream someone asked him about, for his chat to put in its composer. */
  const [asked, setAsked] = useState<AskedAbout | null>(null);
  // Hidden with ⌘D: the next time his chat opens, it's a new one.
  const [startNew, setStartNew] = useState(false);
  const [savedDock] = useState(loadDock);
  /** The side he's docked at, or null while he floats. Closing the chat keeps it. */
  const [dockSide, setDockSide] = useState(savedDock.side);
  const [chosenDockWidth, setDockWidth] = useState(savedDock.width);
  const [open, setOpen] = useState(savedDock.open && !hidden);
  /** Docked and open since the app started, so it neither poofs in nor takes focus. */
  const [restored, setRestored] = useState(open);
  // True while the open flyout poofs away; it stays mounted until the puff clears.
  const [closing, setClosing] = useState(false);
  const closeTokenRef = useRef(0);
  const flyoutRef = useRef<HTMLElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const shown = open && !closing;
  // True while a hidden Dingus's button poofs away; it stays mounted until the puff clears.
  const [leaving, setLeaving] = useState(false);
  const leaveTokenRef = useRef(0);
  const poofFabInRef = useRef(false);
  const [viewport, setViewport] = useState<Size>(viewportSize);
  const [fabPos, setFabPos] = useState<Point>(() => loadFabPosition(viewportSize()));
  const [chosenSize, setChosenSize] = useState<ChosenSize>(loadFlyoutSize);
  const flyoutSize: Size = { ...defaultFlyoutSize(viewport), ...chosenSize };
  /** Full screen. It lasts until the chat closes, and leaves the saved place and size alone. */
  const [expanded, setExpanded] = useState(false);
  const [dragging, setDragging] = useState(false);
  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    originX: number;
    originY: number;
    moved: boolean;
  } | null>(null);

  const flyoutDragRef = useRef<{
    pointerId: number;
    element: HTMLElement;
    startX: number;
    startY: number;
    /** The chat as shown, which can be shorter than the flyout's box. */
    startBox: FlyoutBox;
    fillsBox: boolean;
    /** Where the drag has put Dingus, once it passes the threshold. */
    fab: Point | null;
  } | null>(null);

  const oracleQuery = useOracleStream();
  const name = useAssistantName();
  const ensureOracle = useDispatch(undefined, { quiet: true, optimistic: false });
  const ensuredRef = useRef(false);
  const suppressClickRef = useRef(false);
  /** Each click bounces Dingus. */
  const [fabClicks, setFabClicks] = useState(0);
  /** Pointing at Dingus spins him; closing the chat any other way does it for him. */
  const [fabSpins, setFabSpins] = useState(0);
  const fabRef = useRef<HTMLButtonElement | null>(null);
  const returnFocusRef = useRef<HTMLElement | null>(null);
  /** What had focus before Dingus's button took it, for when the button goes away. */
  const beforeFabRef = useRef<HTMLElement | null>(null);
  const restoreFocusOnCloseRef = useRef(true);
  const wasOpenRef = useRef(false);

  const fullScreen = expandedGeometry(viewport);
  const dockLimits = { min: MIN_DOCK_WIDTH, max: maxDockWidth(viewport.width, sidebarWidth) };
  const dockWidth = Math.min(chosenDockWidth, dockLimits.max);
  const docked = dockSide !== null && open;
  const headerHeight = titleBarHeight(useInterfaceZoom());
  const dockedAt = (side: DockSide) => dockedGeometry(viewport, side, dockWidth, headerHeight);
  /** Where he is while his chat is open, unless it's full screen. */
  const restingPlace = (side: DockSide | null) => (side === null ? fabPos : dockedAt(side).fab);
  /** Full screen and the dock have their own place for them, so nothing there can be dragged. */
  const anchored = expanded || docked;
  const fabPlace = expanded ? fullScreen.fab : docked ? dockedAt(dockSide).fab : fabPos;
  const fabCenter = (): Point => ({
    x: fabPlace.x + FAB_SIZE / 2,
    y: fabPlace.y + FAB_SIZE / 2,
  });

  /** Glide Dingus over from where he was to where he's about to be. */
  const glideFabTo = (to: Point) => {
    if (fabRef.current === null || (to.x === fabPlace.x && to.y === fabPlace.y)) return;
    glideFrom(fabRef.current, { x: fabPlace.x - to.x, y: fabPlace.y - to.y });
  };

  const toggleExpanded = () => {
    glideFabTo(expanded ? restingPlace(dockSide) : fullScreen.fab);
    setExpanded(!expanded);
    if (flyoutRef.current !== null) settleIn(flyoutRef.current);
  };

  /** Dock the open chat at a side, or float it again. */
  const changeDock = (side: DockSide | null) => {
    glideFabTo(restingPlace(side));
    setExpanded(false);
    setDockSide(side);
    saveDockSide(side);
    if (flyoutRef.current !== null) settleIn(flyoutRef.current);
  };

  /** The chat is gone: Dingus floats, back where he was. */
  const finishClose = () => {
    glideFabTo(fabPos);
    // Done with: opening the chat again doesn't ask again.
    setAsked(null);
    setOpen(false);
    setExpanded(false);
  };

  const returnFocus = () => {
    focusReturnTarget(returnFocusRef.current, fabRef.current);
  };

  const openFlyout = () => {
    returnFocusRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (closing) {
      // Reopened mid-poof: keep the window instead.
      closeTokenRef.current += 1;
      if (flyoutRef.current !== null) {
        cancelPoof(flyoutRef.current);
        focusFlyout(flyoutRef.current);
      }
      setClosing(false);
      return;
    }
    restoreFocusOnCloseRef.current = true;
    glideFabTo(restingPlace(dockSide));
    setOpen(true);
  };

  const endFlyoutDrag = () => {
    const drag = flyoutDragRef.current;
    if (drag === null) return;
    flyoutDragRef.current = null;
    if (drag.element.hasPointerCapture(drag.pointerId)) {
      drag.element.releasePointerCapture(drag.pointerId);
    }
    if (drag.fab !== null) {
      setDragging(false);
      saveFabPosition(drag.fab);
    }
  };

  const closeFlyout = (restoreFocus = true) => {
    if (!open || closing) return;
    // The window may close under the pointer (Esc), and then never sees it released.
    endFlyoutDrag();
    setRestored(false);
    restoreFocusOnCloseRef.current = restoreFocus;
    const flyout = flyoutRef.current;
    const poof =
      flyout === null ? null : poofOut(flyout, fabCenter(), contentRef.current ?? undefined);
    if (poof === null) {
      finishClose();
      return;
    }
    // The poofing window is inert, so hand focus back now rather than once it unmounts.
    if (restoreFocus) returnFocus();
    restoreFocusOnCloseRef.current = false;
    closeTokenRef.current += 1;
    const token = closeTokenRef.current;
    setClosing(true);
    void poof.then(() => {
      if (token !== closeTokenRef.current) return;
      setClosing(false);
      finishClose();
    });
  };

  /** Close with a little spin and bounce, much as when Dingus himself is clicked. */
  const dismiss = () => {
    setFabSpins((count) => count + 1);
    setFabClicks((count) => count + 1);
    closeFlyout(true);
  };

  // The sidebar's controls move over for a dock on the left (`.app-chrome` in styles.css).
  useLayoutEffect(() => {
    document.documentElement.style.setProperty("--oracle-dock-width", `${String(dockWidth)}px`);
  }, [dockWidth]);

  const sidebarLimit =
    docked && shown ? maxSidebarWidth(viewport.width, dockWidth) : MAX_SIDEBAR_WIDTH;
  useLayoutEffect(() => {
    onSidebarLimit?.(sidebarLimit);
  }, [onSidebarLimit, sidebarLimit]);

  useEffect(() => {
    if (dockSide !== null) saveDockOpen(shown);
  }, [dockSide, shown]);

  const hideDingus = () => {
    const fab = fabRef.current;
    // Take focus out of what's going away, but leave it alone anywhere else.
    const focused = document.activeElement;
    if (focused === fab || flyoutRef.current?.contains(focused) === true) {
      const previous = [returnFocusRef.current, beforeFabRef.current].find(
        (element) => element?.isConnected === true && element !== fab,
      );
      previous?.focus();
      if (document.activeElement === focused && focused instanceof HTMLElement) focused.blur();
    }
    closeFlyout(false);
    if (dragRef.current !== null) {
      if (dragRef.current.moved) saveFabPosition(fabPos);
      dragRef.current = null;
      setDragging(false);
    }
    writeStored(HIDDEN_KEY, "true");
    setHidden(true);
    // Brought back, he starts afresh: no chat left over from before.
    setStartNew(true);
    const poof = fab === null ? null : poofOut(fab, fabCenter());
    if (poof === null) return;
    leaveTokenRef.current += 1;
    const token = leaveTokenRef.current;
    setLeaving(true);
    void poof.then(() => {
      if (token === leaveTokenRef.current) setLeaving(false);
    });
  };

  const showDingus = () => {
    if (leaving) {
      // Called back mid-poof: keep the button instead.
      leaveTokenRef.current += 1;
      if (fabRef.current !== null) cancelPoof(fabRef.current);
      setLeaving(false);
    } else {
      poofFabInRef.current = true;
    }
    forgetStored(HIDDEN_KEY);
    setHidden(false);
    openFlyout();
  };

  // "Ask Dingus" about a stream: bring him back if he's hidden, and open or focus his chat.
  const askAbout = useEffectEvent((stream: StreamMention) => {
    if (hidden) showDingus();
    else if (!shown) openFlyout();
    setAsked((last) => ({ stream, count: (last?.count ?? 0) + 1 }));
  });
  useEffect(
    () =>
      onAskDingus((stream) => {
        askAbout(stream);
      }),
    [],
  );

  // Poof the button in when ⌘D brings it back, but not when the app starts.
  useLayoutEffect(() => {
    if (hidden || !poofFabInRef.current) return;
    poofFabInRef.current = false;
    const fab = fabRef.current;
    if (fab === null) return;
    const { left, top, width, height } = fab.getBoundingClientRect();
    poofIn(fab, { x: left + width / 2, y: top + height / 2 });
  }, [hidden]);

  useEffect(() => {
    if (wasOpenRef.current && !open) {
      if (restoreFocusOnCloseRef.current) {
        focusReturnTarget(returnFocusRef.current, fabRef.current);
      }
      returnFocusRef.current = null;
    }
    wasOpenRef.current = open;
  }, [open]);

  // Tabbing, or the app moving focus itself, can't reach what full screen covers.
  const covering = shown && expanded;
  useEffect(() => {
    if (!covering) return;
    const keepFocus = () => {
      const focused = document.activeElement;
      if (focused?.closest(APP_BEHIND) == null || flyoutRef.current === null) return;
      focusFlyout(flyoutRef.current);
    };
    keepFocus();
    document.addEventListener("focusin", keepFocus);
    return () => {
      document.removeEventListener("focusin", keepFocus);
    };
  }, [covering]);

  // Lazily create the hidden singleton Oracle stream the first time the flyout opens.
  useEffect(() => {
    if (!open) {
      ensuredRef.current = false;
      return;
    }
    if (oracleQuery.isLoading || oracleQuery.data !== null) return;
    if (ensuredRef.current || ensureOracle.isPending) return;
    ensuredRef.current = true;
    ensureOracle.mutate({ type: "ensure_oracle_stream" });
  }, [open, oracleQuery.isLoading, oracleQuery.data, ensureOracle]);

  useEffect(() => {
    const onResize = () => {
      const next = viewportSize();
      setViewport(next);
      setFabPos((current) => clampFabPosition(current, next));
    };
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("resize", onResize);
    };
  }, []);

  // ⌘D hides Dingus or brings him back with his chat open; ⌘⇧D toggles just the chat. Command
  // only: ⌃D is end-of-input in a terminal. Esc leaves full screen, then closes the chat.
  useGlobalKeydown((event) => {
    if (settings === undefined) return;
    if (
      event.metaKey &&
      !event.ctrlKey &&
      !event.altKey &&
      event.key.toLowerCase() === "d" &&
      !event.defaultPrevented
    ) {
      // In editable text, ⌘D duplicates the block.
      if (!event.shiftKey && isContentEditableTarget(event.target)) return;
      event.preventDefault();
      if (event.repeat) return;
      if (!event.shiftKey) {
        if (hidden) showDingus();
        else hideDingus();
      } else if (!hidden) {
        if (shown) dismiss();
        else openFlyout();
      }
      return;
    }
    // A docked chat is part of the window, so Esc is the app's.
    if (
      event.key === "Escape" &&
      !event.defaultPrevented &&
      shown &&
      (expanded || !docked) &&
      !openDialog()
    ) {
      event.preventDefault();
      if (expanded) toggleExpanded();
      else dismiss();
    }
  });

  if (settings === undefined) return null;

  const detail = oracleQuery.data ?? null;
  const fabStatus = oracleFabStatus(detail);
  const working = fabStatus === "working";
  const needsYou = fabStatus === "waiting" || fabStatus === "unread";
  const fabLabelBase = shown ? `Close ${name} the Oracle` : `Open ${name} the Oracle`;
  const fabAriaLabel =
    fabStatus === "working"
      ? `${fabLabelBase} (working)`
      : fabStatus === "waiting"
        ? `${fabLabelBase} (waiting for you)`
        : fabStatus === "unread"
          ? `${fabLabelBase} (new reply)`
          : fabLabelBase;
  const dragHint = anchored ? "" : " · drag to move";
  const fabTitle =
    fabStatus === "working"
      ? `${name} is working (⌘⇧D${dragHint})`
      : fabStatus === "waiting"
        ? `${name} is waiting for you (⌘⇧D${dragHint})`
        : fabStatus === "unread"
          ? `${name} has a reply for you (⌘⇧D${dragHint})`
          : `${name} the Oracle (⌘⇧D${dragHint})`;

  // Dragging Dingus moves his chat with him.
  const startDrag = (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0) return;
    suppressClickRef.current = false;
    if (anchored) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    dragRef.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      originX: fabPos.x,
      originY: fabPos.y,
      moved: false,
    };
  };

  const moveDrag = (event: PointerEvent<HTMLElement>) => {
    const drag = dragRef.current;
    if (drag?.pointerId !== event.pointerId) return;
    const dx = event.clientX - drag.startX;
    const dy = event.clientY - drag.startY;
    if (!drag.moved && Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;
    drag.moved = true;
    setDragging(true);
    setFabPos(clampFabPosition({ x: drag.originX + dx, y: drag.originY + dy }, viewport));
  };

  const finishDrag = (event: PointerEvent<HTMLElement>, cancelled: boolean) => {
    const drag = dragRef.current;
    if (drag?.pointerId !== event.pointerId) return;
    dragRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (drag.moved) {
      // Letting go of Dingus also clicks him.
      if (!cancelled && event.currentTarget === fabRef.current) {
        suppressClickRef.current = true;
      }
      setDragging(false);
      saveFabPosition(fabPos);
    }
  };

  const onFabClick = () => {
    if (suppressClickRef.current) {
      suppressClickRef.current = false;
      return;
    }
    setFabClicks((count) => count + 1);
    if (shown) closeFlyout(true);
    else openFlyout();
  };

  const flyout = expanded
    ? fullScreen.box
    : docked
      ? dockedAt(dockSide).box
      : flyoutGeometry(fabPos, viewport, flyoutSize);

  // Dragging the chat moves it with the pointer, and Dingus to whichever corner of it fits.
  const startFlyoutDrag = (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0 || closing || anchored || !startsChatDrag(event)) return;
    const shownHeight = contentRef.current?.offsetHeight ?? 0;
    const fillsBox = shownHeight === 0 || shownHeight >= flyout.height - 1;
    event.currentTarget.setPointerCapture(event.pointerId);
    flyoutDragRef.current = {
      pointerId: event.pointerId,
      element: event.currentTarget,
      startX: event.clientX,
      startY: event.clientY,
      startBox: fillsBox
        ? flyout
        : {
            ...flyout,
            height: shownHeight,
            top:
              flyout.placement === "above" ? flyout.top + flyout.height - shownHeight : flyout.top,
          },
      fillsBox,
      fab: null,
    };
  };

  const moveFlyoutDrag = (event: PointerEvent<HTMLElement>) => {
    const drag = flyoutDragRef.current;
    if (drag?.pointerId !== event.pointerId) return;
    const delta = { x: event.clientX - drag.startX, y: event.clientY - drag.startY };
    if (drag.fab === null) {
      if (Math.hypot(delta.x, delta.y) < DRAG_THRESHOLD_PX) return;
      setDragging(true);
      // If it was shrunk to fit, move the window at the size it's shown. The saved size stays.
      const { width, height } = drag.startBox;
      if (drag.fillsBox && (width < flyoutSize.width || height < flyoutSize.height))
        setChosenSize({ width, height });
    }
    drag.fab = moveFlyout(drag.startBox, delta, flyout, viewport);
    setFabPos(drag.fab);
  };

  const finishFlyoutDrag = (event: PointerEvent<HTMLElement>) => {
    if (flyoutDragRef.current?.pointerId === event.pointerId) endFlyoutDrag();
  };

  // Both always there, so opening, closing and changing sides can slide the app over.
  const docks = (["left", "right"] as const).map((side) => {
    const showing = docked && shown && dockSide === side;
    return (
      <div
        key={side}
        className={`oracle-dock oracle-dock-${side}`}
        data-open={showing ? "" : undefined}
        data-tauri-drag-region
      >
        {showing && !expanded && (
          <SidebarResizer
            width={dockWidth}
            edge={side === "left" ? "right" : "left"}
            limits={dockLimits}
            defaultWidth={Math.min(DEFAULT_DOCK_WIDTH, dockLimits.max)}
            label={`Resize ${name}'s panel`}
            onWidth={(width, done) => {
              setDockWidth(width);
              if (done) saveDockWidth(width);
            }}
          />
        )}
      </div>
    );
  });

  if (hidden && !leaving && !open) return docks;

  return (
    <OracleVoiceProvider settings={settings} detail={detail} onAddKey={onAddVoiceKey}>
      {docks}
      {open && (
        <div
          className="oracle-scrim"
          data-shown={covering ? "" : undefined}
          {...(covering ? { "data-preview-fade": "" } : {})}
          onClick={(event) => {
            if (event.target !== event.currentTarget) return;
            if (docked) toggleExpanded();
            else dismiss();
          }}
        >
          <div className="oracle-scrim-titlebar" data-tauri-drag-region />
        </div>
      )}
      {open && (
        <OracleFlyout
          elementRef={flyoutRef}
          contentRef={contentRef}
          startNew={startNew}
          asked={asked}
          onStartedNew={() => {
            setStartNew(false);
          }}
          origin={fabCenter()}
          box={flyout}
          controls={controlsGeometry(fabPlace, flyout)}
          chosenSize={chosenSize}
          expanded={expanded}
          onToggleExpanded={toggleExpanded}
          dockSide={dockSide}
          onDock={changeDock}
          restored={restored}
          viewport={viewport}
          settings={settings}
          detail={detail}
          loading={oracleQuery.isLoading || (detail === null && ensureOracle.isPending)}
          error={
            oracleQuery.isError
              ? oracleQuery.error
              : ensureOracle.isError
                ? ensureOracle.error
                : null
          }
          onResize={(next, commit) => {
            setChosenSize(next);
            if (commit) saveFlyoutSize(next);
          }}
          onResetSize={() => {
            setChosenSize({});
            forgetStored(FLYOUT_SIZE_KEY);
          }}
          chatDrag={{
            onPointerDown: startFlyoutDrag,
            onPointerMove: moveFlyoutDrag,
            onPointerUp: finishFlyoutDrag,
            onPointerCancel: finishFlyoutDrag,
            onLostPointerCapture: finishFlyoutDrag,
          }}
          onClose={() => {
            dismiss();
          }}
          dragging={dragging}
        />
      )}
      <button
        ref={fabRef}
        type="button"
        data-preview-fade=""
        className={`oracle-fab${shown ? " oracle-fab-open" : ""}${anchored ? " oracle-fab-anchored" : ""}${dragging ? " oracle-fab-dragging" : ""}${working ? " oracle-fab-working" : ""}${needsYou ? " oracle-fab-needs-you" : ""}`}
        data-status={fabStatus}
        style={{
          left: `${String(fabPlace.x)}px`,
          top: `${String(fabPlace.y)}px`,
          width: `${String(FAB_SIZE)}px`,
          height: `${String(FAB_SIZE)}px`,
        }}
        aria-label={fabAriaLabel}
        aria-expanded={shown}
        title={fabTitle}
        onFocus={(event) => {
          const from = event.relatedTarget;
          if (from instanceof HTMLElement && flyoutRef.current?.contains(from) !== true) {
            beforeFabRef.current = from;
          }
        }}
        onClick={onFabClick}
        onPointerDown={startDrag}
        onPointerMove={moveDrag}
        onPointerUp={(event) => {
          finishDrag(event, false);
        }}
        onPointerCancel={(event) => {
          finishDrag(event, true);
        }}
      >
        {(working || needsYou) && <span className="oracle-fab-aura" aria-hidden="true" />}
        <OracleFabVoice />
        <span className="oracle-fab-icon">
          <OracleFabDingus
            size={FAB_SIZE}
            mood={working ? "thinking" : needsYou ? "calling" : "idle"}
            clicks={fabClicks}
            spins={fabSpins}
          />
        </span>
      </button>
    </OracleVoiceProvider>
  );
}

function OracleFlyout({
  elementRef: flyoutRef,
  contentRef,
  origin,
  box,
  controls,
  chosenSize,
  expanded,
  onToggleExpanded,
  dockSide,
  onDock,
  restored,
  viewport,
  settings,
  detail,
  loading,
  error,
  onResize,
  onResetSize,
  dragging,
  chatDrag,
  onClose,
  startNew,
  asked,
  onStartedNew,
}: {
  /** Open on a new chat rather than the latest (he was hidden with ⌘D and brought back). */
  startNew: boolean;
  /** A stream to put in the composer as a chip, once per ask. */
  asked: AskedAbout | null;
  onStartedNew: () => void;
  elementRef: RefObject<HTMLElement | null>;
  /** The chat, which can be shorter than the flyout's box. */
  contentRef: RefObject<HTMLDivElement | null>;
  origin: Point;
  box: FlyoutBox;
  /** Where the controls go beside Dingus, relative to the box. */
  controls: ReturnType<typeof controlsGeometry>;
  chosenSize: ChosenSize;
  /** Full screen: centered over a blurred app, with nothing to resize. */
  expanded: boolean;
  onToggleExpanded: () => void;
  dockSide: DockSide | null;
  onDock: (side: DockSide | null) => void;
  /** Already open when the app started. */
  restored: boolean;
  viewport: Size;
  settings: Settings;
  detail: StreamDetail | null;
  loading: boolean;
  error: unknown;
  onResize: (size: ChosenSize, commit: boolean) => void;
  onResetSize: () => void;
  dragging: boolean;
  chatDrag: Pick<
    DOMAttributes<HTMLElement>,
    "onPointerDown" | "onPointerMove" | "onPointerUp" | "onPointerCancel" | "onLostPointerCapture"
  >;
  onClose: () => void;
}) {
  const name = useAssistantName();
  const setup = useSetupTools();
  const config = settings.oracle ?? defaultOracleConfig(settings, setup.tools);
  const awaitingAgent = awaitingOracleAgent(settings, setup);
  const [tab, setTab] = useState<FlyoutTab>("chat");
  // The controls slide out as the chat opens. Ones that return on a tab change don't.
  const [arriving, setArriving] = useState(!restored);
  const showTab = (next: FlyoutTab) => {
    setArriving(false);
    setTab(next);
  };
  const [selection, setSelection] = useState<Selection>(
    startNew ? { kind: "new" } : { kind: "latest" },
  );
  // Only this opening is fresh; closing and opening again shows the latest, as usual.
  useEffect(() => {
    if (startNew) onStartedNew();
  }, [startNew, onStartedNew]);
  const sent = selection.kind === "latest" ? undefined : selection.sent;

  // Poof in from the button once, when the flyout first mounts.
  const originRef = useRef(origin);
  const restoredRef = useRef(restored);
  useLayoutEffect(() => {
    if (flyoutRef.current !== null && !restoredRef.current) {
      poofIn(flyoutRef.current, originRef.current, contentRef.current ?? undefined);
    }
  }, [flyoutRef, contentRef]);

  useEffect(() => {
    if (flyoutRef.current !== null && !restoredRef.current) focusFlyout(flyoutRef.current);
  }, [flyoutRef]);
  const resizeRef = useRef<{
    pointerId: number;
    handle: ResizeHandle;
    startX: number;
    startY: number;
    startSize: Size;
    lastSize: ChosenSize;
  } | null>(null);

  const verticalHandle: "n" | "s" = box.placement === "above" ? "n" : "s";
  const horizontalHandle: "e" | "w" = box.horizontalAlign === "left" ? "e" : "w";
  const cornerHandle: ResizeHandle =
    verticalHandle === "n"
      ? horizontalHandle === "e"
        ? "ne"
        : "nw"
      : horizontalHandle === "e"
        ? "se"
        : "sw";

  // A chat shorter than its box has no height to drag: the box's edge isn't where the chat ends.
  // Kept for the handles' cursors; a drag measures again as it starts.
  const [fixedHeight, setFixedHeight] = useState(false);
  const shorterThanBox = () =>
    contentRef.current !== null && contentRef.current.offsetHeight < box.height - 1;

  const startResize = (handle: ResizeHandle, event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    const fixed = shorterThanBox();
    setFixedHeight(fixed);
    if (fixed && handle === verticalHandle) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    resizeRef.current = {
      pointerId: event.pointerId,
      handle: fixed ? horizontalHandle : handle,
      startX: event.clientX,
      startY: event.clientY,
      startSize: { width: box.width, height: box.height },
      lastSize: chosenSize,
    };
  };

  const moveResize = (event: PointerEvent<HTMLDivElement>) => {
    const active = resizeRef.current;
    if (active?.pointerId !== event.pointerId) return;
    const resized = resizeFlyout(
      active.startSize,
      active.handle,
      { x: event.clientX - active.startX, y: event.clientY - active.startY },
      viewport,
    );
    // Dragging only the width leaves the height as it was: chosen earlier, or the default.
    const widthOnly = active.handle === horizontalHandle;
    const next = widthOnly ? { ...chosenSize, width: resized.width } : resized;
    active.lastSize = next;
    onResize(next, false);
  };

  const endResize = (event: PointerEvent<HTMLDivElement>) => {
    const active = resizeRef.current;
    if (active?.pointerId !== event.pointerId) return;
    resizeRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    onResize(active.lastSize, true);
  };

  const sessions = useMemo(() => detail?.sessions ?? [], [detail?.sessions]);
  const latestSession = sessions.find(({ session }) => session.endedAt === null) ?? sessions[0];
  const activeSession =
    selection.kind === "new"
      ? null
      : selection.kind === "latest"
        ? (latestSession?.session ?? null)
        : (sessions.find(({ session }) => session.id === selection.id)?.session ??
          selection.session ??
          (sent !== undefined ? null : (latestSession?.session ?? null)));

  // Asked about a stream: back to the chat, with the stream as a chip in the composer showing and
  // the cursor after it.
  const focusComposer = useRef(false);
  const askedCount = asked?.count ?? 0;
  const askedStream = asked?.stream;
  const [shownAsk, setShownAsk] = useState(askedCount);
  if (askedCount !== shownAsk) {
    setShownAsk(askedCount);
    if (askedCount > 0 && tab !== "chat") showTab("chat");
  }
  const putAsked = useEffectEvent((stream: StreamMention) => {
    updateSessionDraft(activeSession?.id ?? ORACLE_NEW_CHAT_DRAFT_KEY, (current) => ({
      ...current,
      draft: withStreamMention(current.draft, stream),
    }));
    focusComposer.current = true;
  });
  useEffect(() => {
    if (askedStream !== undefined) putAsked(askedStream);
  }, [askedCount, askedStream]);
  // Once the composer is there: the chat may still be starting, or coming back from Memory.
  const activeSessionKey = activeSession?.id ?? null;
  useEffect(() => {
    if (!focusComposer.current || tab !== "chat") return;
    const field = flyoutRef.current?.querySelector<HTMLTextAreaElement>(
      ".oracle-flyout-body textarea:not([disabled])",
    );
    if (field == null) return;
    focusComposer.current = false;
    field.focus();
    // The chips come before the text, so its start is just after them.
    field.setSelectionRange(0, 0);
  }, [askedCount, tab, loading, detail, activeSessionKey, flyoutRef]);

  // The transcript the shade's top followed is gone (another conversation, Memory, or loading),
  // and what replaced it hasn't scrolled, so the shade covers the whole chat again.
  const hasDetail = detail !== null;
  useLayoutEffect(() => {
    contentRef.current?.style.removeProperty("--oracle-shade-top");
  }, [contentRef, tab, loading, hasDetail, activeSessionKey]);

  // Voice talks in whichever conversation shows, and shows the one it starts.
  const voice = useOracleVoice();
  const setVoiceSession = voice?.setSession;
  const activeSessionId = activeSession?.id ?? null;
  useEffect(() => {
    setVoiceSession?.(activeSessionId);
  }, [setVoiceSession, activeSessionId]);
  // A chat voice starts takes over, once.
  const voiceStarted = voice?.started ?? null;
  const [shownStarted, setShownStarted] = useState<SessionId | null>(null);
  if (voiceStarted !== null && voiceStarted !== shownStarted) {
    setShownStarted(voiceStarted);
    setSelection({ kind: "session", id: voiceStarted });
  }
  const voiceOn = voice !== null && voice.snapshot.phase !== "off";
  // What they're saying to Dingus, as their bubble in the chat until it's sent.
  const liveWords =
    voiceOn && (voice.snapshot.phase === "hearing" || voice.snapshot.phase === "heard")
      ? voice.snapshot.words
      : null;
  // What they just said, as their message until the chat has it.
  const sendingWords = voiceOn ? voice.snapshot.sending : null;

  const boxStyle: FlyoutStyle = {
    left: `${String(box.left)}px`,
    top: `${String(box.top)}px`,
    width: `${String(box.width)}px`,
    height: `${String(box.height)}px`,
    "--oracle-height": `${String(box.height)}px`,
  };

  const docked = dockSide !== null && !expanded;
  const anchored = docked || expanded;
  const pastChats = sessions.filter(({ session }) => session.id !== activeSession?.id);
  const picker = tab === "chat" && pastChats.length > 0 && (
    <OraclePastChatsPicker
      activeSessionId={activeSession?.id ?? null}
      onSelect={(session) => {
        setSelection({ kind: "session", id: session.id, session });
      }}
    />
  );

  return (
    <aside
      ref={flyoutRef}
      tabIndex={-1}
      className="oracle-flyout"
      aria-label={`${name} the Oracle`}
      data-preview-fade=""
      data-placement={box.placement}
      data-align={box.horizontalAlign}
      data-expanded={expanded ? "" : undefined}
      data-docked={docked ? dockSide : undefined}
      data-anchored={anchored ? "" : undefined}
      data-dragging={dragging ? "" : undefined}
      onScrollCapture={fadeScrolledTop}
      {...chatDrag}
      onMouseDown={(event) => {
        // Pressing the chat to drag shouldn't take focus from the composer.
        if (!anchored && startsChatDrag(event)) event.preventDefault();
      }}
      style={boxStyle}
    >
      {docked && (
        <div className="oracle-dock-header" data-tauri-drag-region>
          {picker}
        </div>
      )}
      <div
        className="oracle-controls"
        role="group"
        aria-label={`${name} controls`}
        data-preview-fade=""
        data-arriving={arriving ? "" : undefined}
        style={{
          left: `${String(controls.left)}px`,
          top: `${String(controls.top)}px`,
          width: `${String(controls.width)}px`,
        }}
      >
        {tab === "chat" && activeSession !== null && (
          <IconButton
            size="large"
            label="New Oracle conversation"
            title="New conversation"
            onClick={() => {
              setSelection({ kind: "new" });
            }}
          >
            <PlusIcon />
          </IconButton>
        )}
        {!docked && picker}
        <IconButton
          size="large"
          label="Oracle memory"
          title={
            (detail?.context.proposals.length ?? 0) > 0 ? "Memory (unreviewed edits)" : "Memory"
          }
          pressed={tab === "memory"}
          onClick={() => {
            showTab(tab === "memory" ? "chat" : "memory");
          }}
        >
          <span className="oracle-memory-icon">
            <LayersIcon />
            {(detail?.context.proposals.length ?? 0) > 0 && (
              <span className="oracle-memory-dot" aria-hidden="true" />
            )}
          </span>
        </IconButton>
        <div className="oracle-dock-menu">
          <Menu
            label={`Dock ${name}`}
            title="Dock"
            icon={dockSide === "left" ? <PanelLeftIcon /> : <PanelRightIcon />}
            align="end"
            variant="ghost"
            size="large"
            items={[
              ...(dockSide === "left"
                ? []
                : [
                    {
                      label: "Dock left",
                      onSelect: () => {
                        onDock("left");
                      },
                    },
                  ]),
              ...(dockSide === "right"
                ? []
                : [
                    {
                      label: "Dock right",
                      onSelect: () => {
                        onDock("right");
                      },
                    },
                  ]),
              ...(dockSide === null
                ? []
                : [
                    {
                      label: "Undock",
                      onSelect: () => {
                        onDock(null);
                      },
                    },
                  ]),
            ]}
          />
        </div>
        <IconButton
          size="large"
          label={expanded ? "Collapse Oracle" : "Expand Oracle"}
          title={expanded ? "Collapse (Esc)" : "Expand"}
          onClick={onToggleExpanded}
        >
          {expanded ? <CollapseIcon /> : <ExpandIcon />}
        </IconButton>
        <IconButton
          size="large"
          label="Close Oracle"
          title={anchored ? "Close" : "Close (Esc)"}
          onClick={onClose}
        >
          <CloseIcon />
        </IconButton>
      </div>

      <div
        ref={contentRef}
        className="oracle-flyout-content"
        data-voice={voiceOn && tab === "chat" ? "" : undefined}
        // Files dropped anywhere on the chat go to its composer, or to the voice bar in its place.
        data-file-drop={voiceOn || tab !== "chat" ? undefined : ""}
      >
        <div className="oracle-flyout-body">
          {error !== null && (
            <div className="oracle-notice">
              <ErrorNotice error={apiErrorOf(error)} />
            </div>
          )}
          {loading || (detail === null && error === null) ? (
            <div className="oracle-loading">
              <Spinner label={`Starting ${name}`} />
              <span>Starting {name}…</span>
            </div>
          ) : detail === null ? null : tab === "memory" ? (
            <OracleMemoryPanel
              detail={detail}
              onOpenSession={(sessionId) => {
                const matched = sessions.find(({ session }) => session.id === sessionId)?.session;
                setSelection(
                  matched !== undefined
                    ? { kind: "session", id: sessionId, session: matched }
                    : { kind: "session", id: sessionId },
                );
                showTab("chat");
              }}
            />
          ) : activeSession !== null ? (
            <div className="oracle-session-host">
              <SessionView
                key={activeSession.id}
                sessionId={activeSession.id}
                sessions={
                  sessions.some(({ session }) => session.id === activeSession.id)
                    ? sessions.map(({ session }) => session)
                    : [activeSession, ...sessions.map(({ session }) => session)]
                }
                reviewCode={null}
                onShowComment={() => undefined}
                hideOptions
                hideHint
                configuredChoice={
                  activeSession.provider === config.provider
                    ? {
                        model: config.model,
                        effort: config.effort,
                        approvalLevel: config.approvalLevel ?? defaultApproval[config.provider],
                      }
                    : undefined
                }
                agentLabel={name}
                chat
                liveWords={liveWords}
                sendingWords={sendingWords}
              />
            </div>
          ) : awaitingAgent ? (
            <div className="oracle-loading">
              <Spinner label={`Starting ${name}`} />
              <span>Starting {name}…</span>
            </div>
          ) : (
            <OracleNewConversation
              detail={detail}
              provider={config.provider}
              choice={{
                model: config.model,
                effort: config.effort,
                approvalLevel: config.approvalLevel ?? defaultApproval[config.provider],
              }}
              sent={sent}
              liveWords={liveWords ?? sendingWords}
              startedId={selection.kind === "session" && sent !== undefined ? selection.id : null}
              // A restored dock leaves focus alone until someone asks for a new chat.
              autoFocus={!restored || selection.kind !== "latest"}
              onSend={(message) => {
                // Stay on this view until the session it starts is ready to show.
                const sending: Selection = { kind: "new", sent: message };
                setSelection(sending);
                return (sessionId) => {
                  // Whatever was picked meanwhile stays.
                  setSelection((current) =>
                    current !== sending
                      ? current
                      : sessionId === null
                        ? { kind: "new" }
                        : { kind: "session", id: sessionId, sent: message },
                  );
                };
              }}
            />
          )}
        </div>
        {tab === "chat" && <OracleVoiceBar />}
        {(anchored ? [] : [verticalHandle, horizontalHandle, cornerHandle]).map((handle) => (
          <div
            key={handle}
            className={`oracle-resize-handle oracle-resize-${handle}${handle === cornerHandle ? " oracle-resize-corner" : ""}`}
            data-fixed-height={fixedHeight ? "" : undefined}
            aria-hidden="true"
            title={handle === cornerHandle ? "Drag to resize, double-click to reset" : undefined}
            onDoubleClick={handle === cornerHandle ? onResetSize : undefined}
            onPointerEnter={() => {
              if (resizeRef.current === null) setFixedHeight(shorterThanBox());
            }}
            onPointerDown={(event) => {
              startResize(handle, event);
            }}
            onPointerMove={moveResize}
            onPointerUp={endResize}
            onPointerCancel={endResize}
          />
        ))}
      </div>
    </aside>
  );
}

/** The conversation the chat shows. */
type Selection =
  | { kind: "latest" }
  /** `sent` is its first message, on its way until its session is ready to show. */
  | { kind: "new"; sent?: string }
  /**
   * Has `sent` when it was started here just now, so the list may not have it yet.
   * Carries `session` when opened from Past chats search/pagination beyond the 20-chat detail window.
   */
  | { kind: "session"; id: SessionId; session?: Session; sent?: string };

/**
 * Searchable, paginated popover for browsing all of Dingus's past conversations,
 * powered by SQLite FTS5 (`oracle_chats`) rather than the 20-chat stream detail cap.
 */
function OraclePastChatsPicker({
  activeSessionId,
  onSelect,
}: {
  activeSessionId: SessionId | null;
  onSelect: (session: Session) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const chats = useOracleChats(query, open);
  const trimmed = query.trim();
  const hits = useMemo(() => {
    const pages = chats.data?.pages ?? [];
    const seen = new Set<SessionId>();
    const all = [];
    for (const page of pages) {
      for (const hit of page.items) {
        if (seen.has(hit.session.id)) continue;
        seen.add(hit.session.id);
        if (trimmed === "" && hit.session.id === activeSessionId) continue;
        all.push(hit);
      }
    }
    return all;
  }, [chats.data?.pages, trimmed, activeSessionId]);
  const total = chats.data?.pages[0]?.total ?? 0;

  useTopLayerPopover(buttonRef, panelRef, open, "start", 280);

  useGlobalKeydown(
    (event) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopPropagation();
      setOpen(false);
      buttonRef.current?.focus();
    },
    { capture: true, enabled: open },
  );

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: globalThis.PointerEvent) => {
      const target = event.target;
      if (!(target instanceof Node)) return;
      if (panelRef.current?.contains(target) === true) return;
      if (buttonRef.current?.contains(target) === true) return;
      setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown, true);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown, true);
    };
  }, [open]);

  const toggle = () => {
    setOpen((current) => {
      if (!current) setQuery("");
      return !current;
    });
  };

  return (
    <>
      <Button
        ref={buttonRef}
        variant="ghost"
        size="large"
        title="Past chats"
        iconLeft={<HistoryIcon />}
        aria-expanded={open}
        aria-haspopup="menu"
        onClick={toggle}
      >
        <span className="sr-only">Past chats</span>
      </Button>
      {open && (
        <div
          ref={panelRef}
          popover="manual"
          className="oracle-past-chats-panel flex flex-col gap-1.5 rounded-[var(--radius)] border border-solid border-[var(--border)] bg-[var(--surface)] p-2 shadow-[var(--shadow)] outline-none"
          style={{
            position: "fixed",
            margin: 0,
            width: "min(340px, calc(100vw - 16px))",
            maxHeight: "min(440px, calc(100vh - 16px))",
          }}
        >
          <TextInput
            type="search"
            size="compact"
            label="Search past chats"
            placeholder="Search past chats…"
            iconLeft={<SearchIcon className="size-3.5 text-[var(--text-muted)]" />}
            value={query}
            onChange={setQuery}
            autoFocus
          />
          {chats.isError ? (
            <ErrorNotice error={apiErrorOf(chats.error)} />
          ) : (
            <div role="menu" aria-label="Past chats" className="oracle-past-chats-list">
              {hits.length === 0 ? (
                <p className="px-2 py-3 text-center text-xs text-[var(--text-muted)]">
                  {chats.isPending
                    ? "Loading chats…"
                    : trimmed !== ""
                      ? "No matching chats."
                      : "No past chats."}
                </p>
              ) : (
                hits.map((hit) => {
                  const timestamp = hit.matchedAt ?? hit.session.updatedAt;
                  const isCurrent = hit.session.id === activeSessionId;
                  return (
                    <button
                      key={hit.session.id}
                      type="button"
                      role="menuitem"
                      className="oracle-past-chat"
                      onClick={() => {
                        onSelect(hit.session);
                        setOpen(false);
                      }}
                    >
                      <span className="oracle-past-chat-head">
                        <span className="oracle-past-chat-title">
                          {hit.session.title || "Conversation"}
                        </span>
                        {isCurrent && <span className="oracle-past-chat-tag">Current</span>}
                        {timestamp > 0 && (
                          <span className="oracle-past-chat-time" title={absoluteDate(timestamp)}>
                            {relativeTime(timestamp)}
                          </span>
                        )}
                      </span>
                      {hit.snippet !== null && (
                        <span className="oracle-past-chat-snippet">{hit.snippet}</span>
                      )}
                    </button>
                  );
                })
              )}
              {chats.hasNextPage && (
                <div className="pt-1">
                  <Button
                    variant="ghost"
                    size="compact"
                    loading={chats.isFetchingNextPage}
                    onClick={() => {
                      void chats.fetchNextPage();
                    }}
                  >
                    {total > 0
                      ? `Load more (${String(hits.length)} of ${String(total)})`
                      : "Load more"}
                  </Button>
                </div>
              )}
            </div>
          )}
        </div>
      )}
    </>
  );
}

function OracleNewConversation({
  detail,
  provider,
  choice,
  sent,
  liveWords,
  startedId,
  autoFocus,
  onSend,
}: {
  detail: StreamDetail;
  provider: SessionProvider;
  choice: SessionChoice;
  /** The first message, shown while its session starts just as it will be there. */
  sent: string | undefined;
  /** What the person is saying to Dingus right now, before it's sent. */
  liveWords: string | null;
  /** The session it started, whose view is about to take over. */
  startedId: SessionId | null;
  autoFocus: boolean;
  /** Shows the message as sent. Call what it returns with the session, or null if none started. */
  onSend: (message: string) => (sessionId: SessionId | null) => void;
}) {
  const name = useAssistantName();
  // Closing Dingus or opening Memory unmounts this view, so a failure shows in the app's notice.
  const start = useDispatch(undefined, { errorNotice: "global" });
  const [draftState, updateDraft] = useSessionDraft(ORACLE_NEW_CHAT_DRAFT_KEY);
  const text = draftState.draft;
  const files = draftState.files;
  const loadSession = useLoadSession();
  const chatRef = useRef<HTMLDivElement>(null);
  const motion = useRef<ChatMotion | null>(null);
  useLayoutEffect(() => {
    if (chatRef.current !== null) motion.current = createChatMotion(chatRef.current);
  }, []);
  useLayoutEffect(() => {
    const chat = chatRef.current;
    if (chat === null || startedId === null) return;
    return () => {
      handOff(startedId, chat);
    };
  }, [startedId]);
  useLayoutEffect(() => {
    motion.current?.update();
  }, [sent]);

  const setText = (next: string) => {
    updateDraft((current) => ({ ...current, draft: next }));
  };

  const setFiles = (next: string[] | ((current: string[]) => string[])) => {
    updateDraft((current) => ({
      ...current,
      files: typeof next === "function" ? next(current.files) : next,
    }));
  };

  const submit = () => {
    const prompt = text.trim();
    if (sent !== undefined || (prompt === "" && files.length === 0)) return;
    const settle = onSend(promptText(prompt, files));
    const landed = bubbleLanding();
    updateDraft((current) => ({ ...current, draft: "", files: [] }));
    const started = start.mutateAsync({
      type: "start_session",
      streamId: detail.summary.stream.id,
      provider,
      prompt,
      files,
      model: choice.model,
      effort: choice.effort,
      ...(choice.approvalLevel !== undefined ? { approvalLevel: choice.approvalLevel } : {}),
      executionPolicy: { kind: "ordinary" },
    });
    // Not callbacks for `mutate`, which are dropped if this closes before the session starts.
    void started.then(
      async (outcome) => {
        if (outcome.type !== "session_started") return;
        const { id } = outcome.session;
        // Let the first message land before its session's view takes over.
        await Promise.all([loadSession(id), landed]);
        if (chatRef.current !== null) handOff(id, chatRef.current);
        settle(id);
      },
      () => {
        settle(null);
        // Back to the composer, ahead of anything typed since.
        updateDraft((current) => ({
          ...current,
          draft: [text, current.draft].filter((part) => part.trim() !== "").join("\n\n"),
          files: [...new Set([...files, ...current.files])],
        }));
      },
    );
  };

  return (
    <div className="oracle-session-host oracle-new-chat">
      <div ref={chatRef} className="session session-conversation">
        {sent !== undefined ? (
          <div key="body" className="session-body">
            <div className="session-scroll">
              <ol className="conversation">
                <li>
                  <section className="conversation-turn">
                    <div className="message message-user">
                      <span className="message-author">You</span>
                      <div className="prompt-content">
                        <Prose text={sent} />
                      </div>
                    </div>
                    <ChatReply text={null} live first agent={name} />
                  </section>
                </li>
              </ol>
            </div>
          </div>
        ) : (
          liveWords !== null &&
          liveWords.trim() !== "" && (
            <div key="body" className="session-body">
              <div className="session-scroll">
                <ol className="conversation">
                  <li>
                    <LiveWords words={liveWords} />
                  </li>
                </ol>
              </div>
            </div>
          )
        )}
        <div key="footer" className="session-footer">
          <SessionComposer
            streamId={detail.summary.stream.id}
            provider={provider}
            text={text}
            onTextChange={setText}
            files={files}
            setFiles={setFiles}
            choice={choice}
            onChoiceChange={() => undefined}
            onSubmit={submit}
            placeholder={`Ask ${name}…`}
            label={`Ask ${name}`}
            action="Send"
            disabled={sent !== undefined}
            submitting={sent !== undefined}
            allowDefault
            hideOptions
            hideHint
            autoFocus={autoFocus}
          />
        </div>
      </div>
    </div>
  );
}

function OracleMemoryPanel({
  detail,
  onOpenSession,
}: {
  detail: StreamDetail;
  onOpenSession: (id: SessionId) => void;
}) {
  const save = useDispatch();
  const review = useDispatch();
  const [showHistory, setShowHistory] = useState(false);
  const streamId = detail.summary.stream.id;
  const savedText = detail.summary.stream.intent;
  const revision = detail.context.revision;
  const proposals = detail.context.proposals;
  const newestProposals = useMemo(() => [...proposals].reverse(), [proposals]);
  const [draft, setDraft] = useOracleMemoryDraft();

  const value = draft === null ? savedText : draft.text;
  const dirty = draft !== null;
  const remoteChanged = draft !== null && draft.baseRevision !== revision;

  const onTextChange = (next: string) => {
    if (draft === null) {
      if (next !== savedText) {
        setDraft({ text: next, baseRevision: revision });
      }
      return;
    }
    if (next === savedText && draft.baseRevision === revision) {
      setDraft(null);
      return;
    }
    setDraft({ text: next, baseRevision: draft.baseRevision });
  };

  return (
    <div className="oracle-memory">
      <div className="oracle-memory-head">
        <h3 className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">
          Memory
        </h3>
        {revision > 0 && (
          <Button
            variant="ghost"
            size="compact"
            onClick={() => {
              setShowHistory((current) => !current);
            }}
          >
            {showHistory ? "Back to memory" : `History · v${String(revision)}`}
          </Button>
        )}
      </div>

      {showHistory ? (
        <ContextHistory detail={detail} onOpenSession={onOpenSession} />
      ) : (
        <>
          {newestProposals.length > 0 && (
            <section className="oracle-memory-proposals" aria-label="Unreviewed memory edits">
              <div className="oracle-memory-proposals-head">
                <span className="text-xs font-medium text-[var(--text)]">
                  {newestProposals.length === 1
                    ? "Unreviewed edit"
                    : `Unreviewed edits · ${String(newestProposals.length)}`}
                </span>
                {newestProposals.length > 1 && (
                  <div className="flex items-center gap-1">
                    <Button
                      variant="ghost"
                      size="compact"
                      disabled={review.isPending}
                      onClick={() => {
                        review.mutate({
                          type: "undo_context_edits",
                          streamId,
                          proposalIds: proposals.map((proposal) => proposal.id),
                        });
                      }}
                    >
                      Undo all
                    </Button>
                    <Button
                      variant="outline"
                      size="compact"
                      disabled={review.isPending}
                      onClick={() => {
                        review.mutate({
                          type: "accept_context_edits",
                          streamId,
                          proposalIds: proposals.map((proposal) => proposal.id),
                        });
                      }}
                    >
                      Accept all
                    </Button>
                  </div>
                )}
              </div>
              {review.isError && <ErrorNotice error={apiErrorOf(review.error)} />}
              <ul className="oracle-memory-proposal-list">
                {newestProposals.map((proposal) => {
                  const chatLabel = sessionTitle(detail, proposal.sessionId);
                  return (
                    <li key={proposal.id} className="oracle-memory-proposal">
                      <div className="oracle-memory-proposal-meta">
                        <span className="font-medium text-[var(--text)]">
                          {proposal.section ?? "Memory"}
                        </span>
                        {chatLabel !== null && (
                          <button
                            type="button"
                            className="ctx-link"
                            onClick={() => {
                              onOpenSession(proposal.sessionId);
                            }}
                          >
                            {chatLabel}
                          </button>
                        )}
                        {proposal.createdAt > 0 && (
                          <span
                            className="oracle-memory-proposal-time"
                            title={absoluteDate(proposal.createdAt)}
                          >
                            {relativeTime(proposal.createdAt)}
                          </span>
                        )}
                      </div>
                      {proposal.reason !== "" && (
                        <p className="oracle-memory-proposal-reason">{proposal.reason}</p>
                      )}
                      <pre className="ctx-diff oracle-memory-proposal-diff">
                        {lineDiff(proposal.before ?? "", proposal.after).map((line, index) => (
                          <div key={index} className={`ctx-diff-line ctx-diff-${line.kind}`}>
                            <span className="ctx-diff-mark" aria-hidden="true">
                              {line.kind === "added" ? "+" : line.kind === "removed" ? "−" : " "}
                            </span>
                            {line.text}
                          </div>
                        ))}
                      </pre>
                      <div className="flex items-center justify-end gap-1.5">
                        <Button
                          variant="ghost"
                          size="compact"
                          disabled={review.isPending}
                          onClick={() => {
                            review.mutate({
                              type: "undo_context_edits",
                              streamId,
                              proposalIds: [proposal.id],
                            });
                          }}
                        >
                          Undo
                        </Button>
                        <Button
                          variant="outline"
                          size="compact"
                          disabled={review.isPending}
                          onClick={() => {
                            review.mutate({
                              type: "accept_context_edits",
                              streamId,
                              proposalIds: [proposal.id],
                            });
                          }}
                        >
                          Accept
                        </Button>
                      </div>
                    </li>
                  );
                })}
              </ul>
            </section>
          )}

          <form
            className="flex flex-1 flex-col gap-3"
            onSubmit={(event) => {
              event.preventDefault();
              if (draft === null) return;
              save.mutate(
                {
                  type: "edit_context",
                  streamId,
                  baseRevision: draft.baseRevision,
                  markdown: draft.text,
                  reason: "Update Oracle memory",
                },
                {
                  onSuccess: () => {
                    setDraft(null);
                  },
                },
              );
            }}
          >
            {remoteChanged && (
              <div className="flex flex-col gap-2 rounded-[var(--radius)] border border-[var(--border-strong)] bg-[var(--surface-muted)] p-2.5 text-xs">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span>Memory changed while you were editing.</span>
                  <div className="flex items-center gap-1.5">
                    <Button
                      variant="ghost"
                      size="compact"
                      disabled={save.isPending}
                      onClick={() => {
                        setDraft(null);
                      }}
                    >
                      Load latest
                    </Button>
                    <Button
                      variant="outline"
                      size="compact"
                      disabled={save.isPending}
                      onClick={() => {
                        save.mutate(
                          {
                            type: "edit_context",
                            streamId,
                            baseRevision: revision,
                            markdown: value,
                            reason: "Update Oracle memory",
                          },
                          {
                            onSuccess: () => {
                              setDraft(null);
                            },
                          },
                        );
                      }}
                    >
                      Overwrite
                    </Button>
                  </div>
                </div>
                <details>
                  <summary className="cursor-pointer text-[var(--text-muted)]">
                    Latest saved
                  </summary>
                  <pre className="mt-1.5 max-h-32 overflow-auto whitespace-pre-wrap rounded bg-[var(--surface)] p-2 font-sans text-xs text-[var(--text)]">
                    {savedText || "(empty)"}
                  </pre>
                </details>
              </div>
            )}
            {save.isError && <ErrorNotice error={apiErrorOf(save.error)} />}
            <div className="flex flex-1 flex-col">
              <TextArea
                label="Oracle memory"
                value={value}
                onChange={onTextChange}
                placeholder="Notes and preferences…"
                rows={14}
                disabled={save.isPending}
              />
            </div>
            <div className="flex items-center justify-end gap-2">
              {dirty && (
                <Button
                  variant="ghost"
                  disabled={save.isPending}
                  onClick={() => {
                    setDraft(null);
                  }}
                >
                  Reset
                </Button>
              )}
              <Button
                type="submit"
                variant="solid"
                disabled={!dirty || save.isPending}
                loading={save.isPending}
              >
                Save
              </Button>
            </div>
          </form>
        </>
      )}
    </div>
  );
}
