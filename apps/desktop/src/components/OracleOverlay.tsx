import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type DOMAttributes,
  type PointerEvent,
  type RefObject,
} from "react";

import { apiErrorOf } from "../api";
import { useDispatch, useOracleStream, useSettings } from "../api/queries";
import type { SessionId } from "../bindings/SessionId";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { Settings } from "../bindings/Settings";
import type { StreamDetail } from "../bindings/StreamDetail";
import { defaultApproval } from "../lib/approvalPreference";
import { isContentEditableTarget, openDialog } from "../lib/keyboardTargets";
import { cancelPoof, poofIn, poofOut } from "../lib/poof";
import {
  DEFAULT_FLYOUT_SIZE,
  FAB_SIZE,
  MIN_FLYOUT_SIZE,
  clampFabPosition,
  defaultFabPosition,
  flyoutGeometry,
  moveFlyout,
  resizeFlyout,
  type FlyoutBox,
  type Point,
  type ResizeHandle,
  type Size,
} from "../lib/oraclePosition";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import { forgetStored, readStored, writeStored } from "../lib/storage";
import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { useSetupTools } from "../lib/useSetupTools";
import { Button } from "./Button";
import { Dingus } from "./Dingus";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { ChatIcon, CloseIcon, LayersIcon, MicrophoneIcon, PlusIcon, SettingsIcon } from "./Icons";
import { awaitingOracleAgent, defaultOracleConfig } from "./OracleSettings";
import { Select } from "./Select";
import { SessionComposer } from "./SessionComposer";
import { isActive, SessionView } from "./SessionView";
import { Spinner } from "./Spinner";
import { StatusDot } from "./StatusDot";
import { TextArea } from "./TextArea";
import { useSessionDraft, type SessionChoice } from "./useSessionDraft";

const FAB_POS_KEY = "mergetray.oracleFabPos";
const FLYOUT_SIZE_KEY = "mergetray.oracleFlyoutSize";
const HIDDEN_KEY = "mergetray.oracleHidden";
const DRAG_THRESHOLD_PX = 5;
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

function loadFlyoutSize(): Size {
  const raw = readStored(FLYOUT_SIZE_KEY);
  if (raw !== null) {
    try {
      const parsed: unknown = JSON.parse(raw);
      if (
        typeof parsed === "object" &&
        parsed !== null &&
        "width" in parsed &&
        "height" in parsed &&
        typeof parsed.width === "number" &&
        typeof parsed.height === "number" &&
        Number.isFinite(parsed.width) &&
        Number.isFinite(parsed.height)
      ) {
        return {
          width: Math.max(MIN_FLYOUT_SIZE.width, Math.round(parsed.width)),
          height: Math.max(MIN_FLYOUT_SIZE.height, Math.round(parsed.height)),
        };
      }
    } catch {
      // Ignore invalid saved dimensions and fall back to default size.
    }
  }
  return DEFAULT_FLYOUT_SIZE;
}

function saveFlyoutSize(size: Size) {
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

function onButton(target: EventTarget): boolean {
  return target instanceof Element && target.closest("button") !== null;
}

type FlyoutTab = "chat" | "memory";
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
 * Stays non-modal so the user can browse streams and sessions while steering the Oracle.
 */
export function OracleOverlay({ onOpenSettings }: { onOpenSettings: () => void }) {
  const settingsQuery = useSettings();
  const settings = settingsQuery.data;

  const [open, setOpen] = useState(false);
  // True while the open flyout poofs away; it stays mounted until the puff clears.
  const [closing, setClosing] = useState(false);
  const closeTokenRef = useRef(0);
  const flyoutRef = useRef<HTMLElement | null>(null);
  const shown = open && !closing;
  // ⌘D hides Dingus altogether, across restarts.
  const [hidden, setHidden] = useState(() => readStored(HIDDEN_KEY) === "true");
  // True while a hidden Dingus's button poofs away; it stays mounted until the puff clears.
  const [leaving, setLeaving] = useState(false);
  const leaveTokenRef = useRef(0);
  const poofFabInRef = useRef(false);
  const [viewport, setViewport] = useState<Size>(viewportSize);
  const [fabPos, setFabPos] = useState<Point>(() => loadFabPosition(viewportSize()));
  const [flyoutSize, setFlyoutSize] = useState<Size>(loadFlyoutSize);
  const [dragging, setDragging] = useState(false);
  const dragRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    originX: number;
    originY: number;
    moved: boolean;
  } | null>(null);

  const [movingFlyout, setMovingFlyout] = useState(false);
  const flyoutDragRef = useRef<{
    pointerId: number;
    header: HTMLElement;
    startX: number;
    startY: number;
    startBox: FlyoutBox;
    /** Where the drag has put Dingus, once it passes the threshold. */
    fab: Point | null;
  } | null>(null);

  const oracleQuery = useOracleStream();
  const ensureOracle = useDispatch(undefined, { quiet: true, optimistic: false });
  const ensuredRef = useRef(false);
  const suppressClickRef = useRef(false);
  /** Each click bounces Dingus. */
  const [fabClicks, setFabClicks] = useState(0);
  const fabRef = useRef<HTMLButtonElement | null>(null);
  const returnFocusRef = useRef<HTMLElement | null>(null);
  /** What had focus before Dingus's button took it, for when the button goes away. */
  const beforeFabRef = useRef<HTMLElement | null>(null);
  const restoreFocusOnCloseRef = useRef(true);
  const wasOpenRef = useRef(false);

  const fabCenter = (): Point => ({ x: fabPos.x + FAB_SIZE / 2, y: fabPos.y + FAB_SIZE / 2 });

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
    setOpen(true);
  };

  const endFlyoutDrag = () => {
    const drag = flyoutDragRef.current;
    if (drag === null) return;
    flyoutDragRef.current = null;
    if (drag.header.hasPointerCapture(drag.pointerId)) {
      drag.header.releasePointerCapture(drag.pointerId);
    }
    if (drag.fab !== null) {
      setMovingFlyout(false);
      saveFabPosition(drag.fab);
    }
  };

  const closeFlyout = (restoreFocus = true) => {
    if (!open || closing) return;
    // The window may close under the pointer (Esc), and then never sees it released.
    endFlyoutDrag();
    restoreFocusOnCloseRef.current = restoreFocus;
    const flyout = flyoutRef.current;
    const poof = flyout === null ? null : poofOut(flyout, fabCenter());
    if (poof === null) {
      setOpen(false);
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
      setOpen(false);
    });
  };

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

  // ⌘D hides Dingus or brings him back with his chat open; ⌘⇧D toggles just the chat; Esc closes it.
  // Command only: ⌃D is end-of-input in a terminal.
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
        if (shown) closeFlyout(true);
        else openFlyout();
      }
      return;
    }
    if (event.key === "Escape" && shown && !openDialog()) {
      event.preventDefault();
      closeFlyout(true);
    }
  });

  if (settings === undefined) return null;

  const detail = oracleQuery.data ?? null;
  const fabStatus = oracleFabStatus(detail);
  const working = fabStatus === "working";
  const needsYou = fabStatus === "waiting" || fabStatus === "unread";
  const fabLabelBase = shown ? "Close Dingus the Oracle" : "Open Dingus the Oracle";
  const fabAriaLabel =
    fabStatus === "working"
      ? `${fabLabelBase} (working)`
      : fabStatus === "waiting"
        ? `${fabLabelBase} (waiting for you)`
        : fabStatus === "unread"
          ? `${fabLabelBase} (new reply)`
          : fabLabelBase;
  const fabTitle =
    fabStatus === "working"
      ? "Dingus is working (⌘⇧D · drag to move)"
      : fabStatus === "waiting"
        ? "Dingus is waiting for you (⌘⇧D · drag to move)"
        : fabStatus === "unread"
          ? "Dingus has a reply for you (⌘⇧D · drag to move)"
          : "Dingus the Oracle (⌘⇧D · drag to move)";

  const onPointerDown = (event: PointerEvent<HTMLButtonElement>) => {
    if (event.button !== 0) return;
    suppressClickRef.current = false;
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

  const onPointerMove = (event: PointerEvent<HTMLButtonElement>) => {
    const drag = dragRef.current;
    if (drag?.pointerId !== event.pointerId) return;
    const dx = event.clientX - drag.startX;
    const dy = event.clientY - drag.startY;
    if (!drag.moved && Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;
    drag.moved = true;
    setDragging(true);
    setFabPos(clampFabPosition({ x: drag.originX + dx, y: drag.originY + dy }, viewport));
  };

  const finishDrag = (event: PointerEvent<HTMLButtonElement>, cancelled: boolean) => {
    const drag = dragRef.current;
    if (drag?.pointerId !== event.pointerId) return;
    dragRef.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (drag.moved) {
      if (!cancelled) {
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

  const flyout = flyoutGeometry(fabPos, viewport, flyoutSize);

  const startFlyoutDrag = (event: PointerEvent<HTMLElement>) => {
    if (event.button !== 0 || closing || onButton(event.target)) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    flyoutDragRef.current = {
      pointerId: event.pointerId,
      header: event.currentTarget,
      startX: event.clientX,
      startY: event.clientY,
      startBox: flyout,
      fab: null,
    };
  };

  const moveFlyoutDrag = (event: PointerEvent<HTMLElement>) => {
    const drag = flyoutDragRef.current;
    if (drag?.pointerId !== event.pointerId) return;
    const delta = { x: event.clientX - drag.startX, y: event.clientY - drag.startY };
    if (drag.fab === null) {
      if (Math.hypot(delta.x, delta.y) < DRAG_THRESHOLD_PX) return;
      setMovingFlyout(true);
      // Move the window at the size it's shown, which may be shrunk to fit. The saved size stays.
      setFlyoutSize({ width: drag.startBox.width, height: drag.startBox.height });
    }
    drag.fab = moveFlyout(drag.startBox, delta, flyout, viewport);
    setFabPos(drag.fab);
  };

  const finishFlyoutDrag = (event: PointerEvent<HTMLElement>) => {
    if (flyoutDragRef.current?.pointerId === event.pointerId) endFlyoutDrag();
  };

  if (hidden && !leaving && !open) return null;

  return (
    <>
      {open && (
        <OracleFlyout
          elementRef={flyoutRef}
          origin={fabCenter()}
          box={flyout}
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
            setFlyoutSize(next);
            if (commit) saveFlyoutSize(next);
          }}
          moving={movingFlyout}
          headerDrag={{
            onPointerDown: startFlyoutDrag,
            onPointerMove: moveFlyoutDrag,
            onPointerUp: finishFlyoutDrag,
            onPointerCancel: finishFlyoutDrag,
            onLostPointerCapture: finishFlyoutDrag,
          }}
          onClose={() => {
            closeFlyout(true);
          }}
          onOpenSettings={() => {
            closeFlyout(false);
            onOpenSettings();
          }}
        />
      )}
      <button
        ref={fabRef}
        type="button"
        data-preview-fade=""
        className={`oracle-fab${shown ? " oracle-fab-open" : ""}${dragging ? " oracle-fab-dragging" : ""}${working ? " oracle-fab-working" : ""}${needsYou ? " oracle-fab-needs-you" : ""}`}
        data-status={fabStatus}
        style={{
          left: `${String(fabPos.x)}px`,
          top: `${String(fabPos.y)}px`,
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
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={(event) => {
          finishDrag(event, false);
        }}
        onPointerCancel={(event) => {
          finishDrag(event, true);
        }}
      >
        {(working || needsYou) && <span className="oracle-fab-aura" aria-hidden="true" />}
        <span className="oracle-fab-icon">
          <Dingus
            size={FAB_SIZE}
            mood={working ? "thinking" : needsYou ? "calling" : "idle"}
            clicks={fabClicks}
          />
        </span>
      </button>
    </>
  );
}

function OracleFlyout({
  elementRef: flyoutRef,
  origin,
  box,
  viewport,
  settings,
  detail,
  loading,
  error,
  onResize,
  moving,
  headerDrag,
  onClose,
  onOpenSettings,
}: {
  elementRef: RefObject<HTMLElement | null>;
  origin: Point;
  box: FlyoutBox;
  viewport: Size;
  settings: Settings;
  detail: StreamDetail | null;
  loading: boolean;
  error: unknown;
  onResize: (size: Size, commit: boolean) => void;
  moving: boolean;
  headerDrag: Pick<
    DOMAttributes<HTMLElement>,
    "onPointerDown" | "onPointerMove" | "onPointerUp" | "onPointerCancel" | "onLostPointerCapture"
  >;
  onClose: () => void;
  onOpenSettings: () => void;
}) {
  const setup = useSetupTools();
  const config = settings.oracle ?? defaultOracleConfig(settings, setup.tools);
  const awaitingAgent = awaitingOracleAgent(settings, setup);
  const [tab, setTab] = useState<FlyoutTab>("chat");
  const [selection, setSelection] = useState<
    { kind: "latest" } | { kind: "new" } | { kind: "session"; id: SessionId }
  >({ kind: "latest" });

  // Poof in from the button once, when the flyout first mounts.
  const originRef = useRef(origin);
  useLayoutEffect(() => {
    if (flyoutRef.current !== null) poofIn(flyoutRef.current, originRef.current);
  }, [flyoutRef]);

  useEffect(() => {
    if (flyoutRef.current !== null) focusFlyout(flyoutRef.current);
  }, [flyoutRef]);
  const resizeRef = useRef<{
    pointerId: number;
    handle: ResizeHandle;
    startX: number;
    startY: number;
    startSize: Size;
    lastSize: Size;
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

  const startResize = (handle: ResizeHandle, event: PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    const startSize = { width: box.width, height: box.height };
    resizeRef.current = {
      pointerId: event.pointerId,
      handle,
      startX: event.clientX,
      startY: event.clientY,
      startSize,
      lastSize: startSize,
    };
  };

  const moveResize = (event: PointerEvent<HTMLDivElement>) => {
    const active = resizeRef.current;
    if (active?.pointerId !== event.pointerId) return;
    const next = resizeFlyout(
      active.startSize,
      active.handle,
      { x: event.clientX - active.startX, y: event.clientY - active.startY },
      viewport,
    );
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
          latestSession?.session ??
          null);

  const provider = activeSession?.provider ?? (awaitingAgent ? null : config.provider);
  const providerName = provider === null ? null : SESSION_PROVIDERS[provider].name;
  const waiting =
    activeSession?.state === "waiting_for_approval" || activeSession?.state === "waiting_for_input";
  const working = activeSession !== null && isActive(activeSession.state) && !waiting;
  const unread = (detail?.summary.unreadSources.length ?? 0) > 0;

  return (
    <aside
      ref={flyoutRef}
      tabIndex={-1}
      className="oracle-flyout"
      aria-label="Dingus the Oracle"
      data-preview-fade=""
      style={{
        left: `${String(box.left)}px`,
        top: `${String(box.top)}px`,
        width: `${String(box.width)}px`,
        height: `${String(box.height)}px`,
      }}
    >
      <header
        className={`oracle-flyout-header${moving ? " oracle-flyout-header-dragging" : ""}`}
        {...headerDrag}
        onMouseDown={(event) => {
          // Pressing the header to drag shouldn't take focus from the composer.
          if (!onButton(event.target)) event.preventDefault();
        }}
      >
        <div className="flex min-w-0 flex-1 items-center">
          <div className="flex min-w-0 items-center gap-1.5">
            <h2 className="truncate text-sm font-semibold">Dingus the Oracle</h2>
            {(working || waiting || unread) && (
              <StatusDot
                tone={waiting || (!working && unread) ? "warning" : "accent"}
                pulse={working}
              />
            )}
            {providerName !== null && (
              <span className="truncate text-xs text-[var(--text-muted)]" title={providerName}>
                · {providerName}
              </span>
            )}
          </div>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <IconButton
            size="compact"
            label="Oracle chat"
            title="Chat"
            pressed={tab === "chat"}
            onClick={() => {
              setTab("chat");
            }}
          >
            <ChatIcon />
          </IconButton>
          {tab === "chat" && activeSession !== null && (
            <IconButton
              size="compact"
              label="New Oracle conversation"
              title="New conversation"
              onClick={() => {
                setSelection({ kind: "new" });
              }}
            >
              <PlusIcon />
            </IconButton>
          )}
          <IconButton
            size="compact"
            label="Oracle memory"
            title="Memory"
            pressed={tab === "memory"}
            onClick={() => {
              setTab((current) => (current === "memory" ? "chat" : "memory"));
            }}
          >
            <LayersIcon />
          </IconButton>
          <IconButton
            size="compact"
            label="Voice input (coming next)"
            title="Voice (coming next)"
            disabled
          >
            <MicrophoneIcon />
          </IconButton>
          <IconButton
            size="compact"
            label="Oracle settings"
            title="Settings"
            onClick={onOpenSettings}
          >
            <SettingsIcon />
          </IconButton>
          <IconButton size="compact" label="Close Oracle" title="Close (Esc)" onClick={onClose}>
            <CloseIcon />
          </IconButton>
        </div>
      </header>
      {tab === "chat" && sessions.length > 1 && (
        <div className="oracle-conversation-bar">
          <Select
            size="standard"
            fill
            label="Oracle conversation"
            value={activeSession?.id ?? "__new__"}
            options={[
              { value: "__new__", label: "New chat" },
              ...sessions.map(({ session }) => ({
                value: session.id,
                label: session.title || "Conversation",
              })),
            ]}
            onChange={(value) => {
              setSelection(value === "__new__" ? { kind: "new" } : { kind: "session", id: value });
            }}
          />
        </div>
      )}

      <div className="oracle-flyout-body">
        {error !== null && (
          <div className="p-3">
            <ErrorNotice error={apiErrorOf(error)} />
          </div>
        )}
        {loading || (detail === null && error === null) ? (
          <div className="flex flex-1 items-center justify-center gap-2 text-sm text-[var(--text-muted)]">
            <Spinner label="Starting Dingus" />
            <span>Starting Dingus…</span>
          </div>
        ) : detail === null ? null : tab === "memory" ? (
          <OracleMemoryPanel detail={detail} />
        ) : activeSession !== null ? (
          <div className="oracle-session-host">
            <SessionView
              key={activeSession.id}
              sessionId={activeSession.id}
              sessions={sessions.map(({ session }) => session)}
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
              agentLabel="Dingus"
            />
          </div>
        ) : awaitingAgent ? (
          <div className="flex flex-1 items-center justify-center gap-2 text-sm text-[var(--text-muted)]">
            <Spinner label="Starting Dingus" />
            <span>Starting Dingus…</span>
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
            onStarted={(sessionId) => {
              setSelection({ kind: "session", id: sessionId });
            }}
          />
        )}
      </div>
      {[verticalHandle, horizontalHandle, cornerHandle].map((handle) => (
        <div
          key={handle}
          className={`oracle-resize-handle oracle-resize-${handle}${handle === cornerHandle ? " oracle-resize-corner" : ""}`}
          aria-hidden="true"
          onPointerDown={(event) => {
            startResize(handle, event);
          }}
          onPointerMove={moveResize}
          onPointerUp={endResize}
          onPointerCancel={endResize}
        />
      ))}
    </aside>
  );
}

function OracleNewConversation({
  detail,
  provider,
  choice,
  onStarted,
}: {
  detail: StreamDetail;
  provider: SessionProvider;
  choice: SessionChoice;
  onStarted: (sessionId: SessionId) => void;
}) {
  const start = useDispatch();
  const [draftState, updateDraft] = useSessionDraft(ORACLE_NEW_CHAT_DRAFT_KEY);
  const text = draftState.draft;
  const files = draftState.files;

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
    if (prompt === "" && files.length === 0) return;
    start.mutate(
      {
        type: "start_session",
        streamId: detail.summary.stream.id,
        provider,
        prompt,
        files,
        model: choice.model,
        effort: choice.effort,
        ...(choice.approvalLevel !== undefined ? { approvalLevel: choice.approvalLevel } : {}),
        executionPolicy: { kind: "ordinary" },
      },
      {
        onSuccess: (outcome) => {
          updateDraft((current) => ({ ...current, draft: "", files: [] }));
          if (outcome.type === "session_started") {
            onStarted(outcome.session.id);
          }
        },
      },
    );
  };

  return (
    <div className="session-conversation oracle-new-chat">
      <div className="oracle-new-chat-spacer">
        {start.isError && <ErrorNotice error={apiErrorOf(start.error)} />}
      </div>
      <div className="oracle-new-chat-composer">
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
          placeholder="Ask Dingus…"
          label="Ask Dingus"
          action="Send"
          disabled={start.isPending}
          submitting={start.isPending}
          allowDefault
          hideOptions
          hideHint
          autoFocus
        />
      </div>
    </div>
  );
}

function OracleMemoryPanel({ detail }: { detail: StreamDetail }) {
  const save = useDispatch();
  const savedText = detail.summary.stream.intent;
  const revision = detail.context.revision;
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
    <form
      className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto p-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (draft === null) return;
        save.mutate(
          {
            type: "edit_context",
            streamId: detail.summary.stream.id,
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
      <h3 className="text-xs font-semibold uppercase tracking-wide text-[var(--text-muted)]">
        Memory
      </h3>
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
                      streamId: detail.summary.stream.id,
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
            <summary className="cursor-pointer text-[var(--text-muted)]">Latest saved</summary>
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
  );
}
