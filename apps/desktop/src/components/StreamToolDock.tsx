import {
  createContext,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import {
  DockviewReact,
  Orientation,
  themeLight,
  type AddPanelOptions,
  type DockviewApi,
  type DockviewGroupPanel,
  type DockviewTheme,
  type IDockviewPanelProps,
  type IDockviewPanelHeaderProps,
  type PositionResolverArgs,
  type PositionResolverResult,
  type SerializedDockview,
} from "dockview-react";
import "dockview-react/dist/styles/dockview.css";
import { createPortal } from "react-dom";
import {
  defaultToolLayout,
  rememberDefaultToolLayout,
  rememberToolLayout,
  rememberedToolLayout,
  type ToolSet,
} from "../lib/toolLayouts";
import { backend } from "../api";
import type { PanelWindowPlace, PointerSpot, ToolMenuEntry } from "../api/backend";
import {
  columnFirst,
  slotAt,
  spanAt,
  dropZone,
  gapSize,
  zoneBox,
  type Box,
  type DropZone,
  type Edge,
} from "../lib/dockDrop";
import {
  addEdgeStrips,
  clearTabSpaces,
  closeGaps,
  openDockGap,
  openGap,
  removeEdgeStrips,
  syncGaps,
  syncTabSlots,
} from "../lib/dockGap";
import { clippedTabIndices, snapTabScrollLeft } from "../lib/dockTabs";
import { isNode, isPointerEvent, windowOf } from "../lib/realms";
import { listenForZoomKeys } from "../lib/zoom";
import { PanelVisible } from "../lib/panelVisibility";
import { addToolMenuOwner, syncActiveToolMenu, type ToolMenuOwner } from "../lib/toolMenuSync";
import { WEBSITE_DEMO } from "../lib/websiteDemo";
import {
  MAIN_WINDOW,
  newPanelWindowId,
  panelWindowLabel,
  panelWindowSize,
  rememberPanelWindow,
  windowLabelOf,
} from "../lib/panelWindows";
import { MoreIcon } from "./Icons";
import type { TabsItem } from "./Tabs";

/** Moves panels between the main window's dock and undocked windows. */
interface PanelWindowActions {
  /** Opens `panelId` in a window of its own, at `at` on the screen if given. */
  undock(from: DockviewApi, panelId: string, at?: { x: number; y: number }): void;
  /** Puts `panelId` back in the main window's dock. */
  dock(from: DockviewApi, panelId: string): void;
}

const Tools = createContext<{
  items: TabsItem<string>[];
  panels: Record<string, ReactNode>;
  endActions?: ReactNode;
  windows?: PanelWindowActions;
}>({ items: [], panels: {} });

function HeaderEnd() {
  return useContext(Tools).endActions;
}

function ToolPanel({ api }: IDockviewPanelProps) {
  const { panels } = useContext(Tools);
  // Design stays mounted once seen, so `mounted` can outlast `shown`.
  const [shown, setShown] = useState(api.isVisible);
  const [mounted, setMounted] = useState(api.isVisible);
  useLayoutEffect(() => {
    const subscription = api.onDidVisibilityChange((event) => {
      setShown(event.isVisible);
      if (api.id !== "design" || event.isVisible) setMounted(event.isVisible);
    });
    return () => {
      subscription.dispose();
    };
  }, [api]);
  return (
    mounted && (
      <PanelVisible.Provider value={shown}>
        <div className={api.id === "sessions" ? "stream-sessions" : "stream-tab-scroll"}>
          {panels[api.id]}
        </div>
      </PanelVisible.Provider>
    )
  );
}

const POPOUT_URL = "/popout.html";

/**
 * A stream's docks: the main window's, and a full dock in each undocked
 * window. Undocked windows run on the main window's JavaScript, so their docks
 * are drawn from here and their panels keep the stream's live content.
 */
// Keyed by dock id: dockview hands out more than one API object per dock.
const windowDocks = new Map<string, Map<string, DockviewApi>>();
const mainDocks = new Map<string, DockviewApi>();
const dockDocuments = new Map<string, Document>();

function mainDockOf(api: DockviewApi): DockviewApi {
  return mainDocks.get(api.id) ?? api;
}

const sameDock = (a: DockviewApi, b: DockviewApi) => a.id === b.id;

function allDocks(api: DockviewApi): DockviewApi[] {
  const main = mainDockOf(api);
  return [main, ...(windowDocks.get(main.id)?.values() ?? [])];
}

/** A tool's panel, in whichever window it is. */
export function findPanel(api: DockviewApi, id: string) {
  for (const dock of allDocks(api)) {
    const panel = dock.getPanel(id);
    if (panel) return panel;
  }
  return undefined;
}

function dockInWindow(api: DockviewApi, label: string): DockviewApi | undefined {
  const main = mainDockOf(api);
  return label === MAIN_WINDOW ? main : windowDocks.get(main.id)?.get(label);
}

/** Moves a panel to another dock, next to `position`'s group or in the active one. */
function movePanel(
  from: DockviewApi,
  to: DockviewApi,
  panelId: string,
  position?: { referenceGroup: DockviewGroupPanel; direction: Direction },
) {
  const panel = from.getPanel(panelId);
  if (!panel || sameDock(from, to)) return;
  const item = { value: panelId, label: panel.title ?? panelId };
  from.removePanel(panel);
  const { contentComponent, ...options } = toolPanel(item);
  const group = to.activeGroup ?? to.groups[0];
  to.addPanel({
    ...options,
    component: contentComponent,
    ...(position
      ? { position }
      : group && { position: { referenceGroup: group, direction: "within" as const } }),
  });
}

type Direction = "within" | "left" | "right" | "above" | "below";
const DIRECTIONS: Record<DropZone, Direction> = {
  within: "within",
  left: "left",
  right: "right",
  top: "above",
  bottom: "below",
};

const within = (rect: DOMRect, x: number, y: number) =>
  x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;

/**
 * Where a panel let go at `spot` lands: a dock, and a group and side in it.
 * Found by geometry: while a drag runs, docks in other windows ignore the
 * pointer (see `showDropsIn`).
 */
function landing(api: DockviewApi, spot: PointerSpot) {
  if (spot.window === null) return null;
  const dock = dockInWindow(api, spot.window);
  if (!dock) return null;
  const doc = dockDocuments.get(dock.id) ?? document;
  const group = dock.groups.find((candidate) =>
    within(candidate.element.getBoundingClientRect(), spot.x, spot.y),
  );
  if (!group) return { dock, doc, group: undefined, zone: "within" as const, box: undefined };
  const boxIn = (element: HTMLElement) => {
    const rect = element.getBoundingClientRect();
    return { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
  };
  const box = boxIn(group.element);
  const tabs = group.element.querySelector(".dv-tabs-and-actions-container");
  const onTabs = tabs !== null && within(tabs.getBoundingClientRect(), spot.x, spot.y);
  const zone = onTabs ? ("within" as const) : dropZone(box, spot.x, spot.y);
  if (!zone) return null;
  if (zone === "within") return { dock, doc, group, zone, box: zoneBox(box, zone) };
  // Beside a group: the line is one slot, on the group before it (see `slotOf`).
  const slot = slotOf(group.element, zone);
  const reference = slot && dock.groups.find((candidate) => candidate.element === slot.group);
  if (!slot || !reference) return null;
  return {
    dock,
    doc,
    group: reference,
    zone: slot.edge,
    box: zoneBox(boxIn(reference.element), slot.edge),
  };
}

function drawHint(doc: Document, box: Box, title: string) {
  const hint = doc.createElement("div");
  hint.className = "dock-drop-hint";
  const label = doc.createElement("span");
  label.textContent = title;
  hint.append(label);
  Object.assign(hint.style, {
    left: `${String(box.left)}px`,
    top: `${String(box.top)}px`,
    width: `${String(box.width)}px`,
    height: `${String(box.height)}px`,
  });
  doc.body.append(hint);
  return hint;
}

/**
 * Follows a tab dragged out of its window. The browser can't carry a drag
 * between the app's windows, so where it's let go is asked of the app: over
 * another window, the panel moves there; over the desktop, it undocks there.
 * While it's over another window, that window shows where it would land.
 */
function followDragsOut(api: DockviewApi, windows: PanelWindowActions) {
  return api.onWillDragPanel(({ nativeEvent, panel }) => {
    if (!isPointerEvent(nativeEvent)) return;
    const doc = (isNode(nativeEvent.target) ? nativeEvent.target.ownerDocument : null) ?? document;
    const view = doc.defaultView;
    if (!view) return;
    const here = windowLabelOf(doc);
    const outside = (event: PointerEvent) =>
      event.clientX < 0 ||
      event.clientY < 0 ||
      event.clientX >= view.innerWidth ||
      event.clientY >= view.innerHeight;
    // Over another of the app's windows, or the desktop. An undocked window
    // can float over this one, inside its bounds, so ask the app on every
    // move, not only once the pointer leaves.
    let elsewhere = false;
    const setElsewhere = (value: boolean) => {
      elsewhere = value;
      if (value) doc.documentElement.dataset["dragElsewhere"] = "";
      else delete doc.documentElement.dataset["dragElsewhere"];
    };
    let hint: HTMLElement | null = null;
    let gapIn: Document | null = null;
    let asking = false;
    let done = false;
    const clearHint = () => {
      hint?.remove();
      hint = null;
      if (gapIn) closeGaps(gapIn);
      gapIn = null;
    };
    const move = () => {
      if (asking) return;
      asking = true;
      backend.windowUnderPointer().then(
        (spot) => {
          asking = false;
          if (done) return;
          clearHint();
          setElsewhere(spot.window !== here);
          const target = elsewhere ? landing(api, spot) : null;
          if (!target?.box || sameDock(target.dock, api)) return;
          if (target.zone !== "within") {
            openGap(target.group.element, target.zone);
            gapIn = target.doc;
          } else hint = drawHint(target.doc, target.box, panel.title ?? panel.id);
        },
        () => {
          asking = false;
        },
      );
    };
    const finish = (event: PointerEvent) => {
      done = true;
      doc.removeEventListener("pointermove", move, true);
      doc.removeEventListener("pointerup", finish, true);
      doc.removeEventListener("pointercancel", finish, true);
      clearHint();
      const away = elsewhere || outside(event);
      setElsewhere(false);
      if (event.type !== "pointerup" || !away) return;
      if (!outside(event)) {
        // Let go over a window floating over this one: keep this window's
        // dock from dropping the tab under it, and end its drag instead.
        event.stopPropagation();
        view.dispatchEvent(
          new view.PointerEvent("pointercancel", { pointerId: event.pointerId, bubbles: true }),
        );
      }
      void backend.windowUnderPointer().then((spot) => {
        if (spot.window === null) {
          windows.undock(api, panel.id, { x: spot.x, y: spot.y });
          return;
        }
        const target = landing(api, spot);
        if (!target || sameDock(target.dock, api)) return;
        movePanel(
          api,
          target.dock,
          panel.id,
          target.group && { referenceGroup: target.group, direction: DIRECTIONS[target.zone] },
        );
      });
    };
    doc.addEventListener("pointermove", move, true);
    doc.addEventListener("pointerup", finish, true);
    doc.addEventListener("pointercancel", finish, true);
  });
}

/** Gives an undocked window the main window's styles and theme, kept in step. */
function dressPanelWindow(panelWindow: Window, title: string) {
  const doc = panelWindow.document;
  for (const sheet of document.head.querySelectorAll("style, link[rel='stylesheet']"))
    doc.head.append(doc.importNode(sheet, true));
  const mirror = () => {
    for (const name of ["data-theme", "data-vision", "style"]) {
      const value = document.documentElement.getAttribute(name);
      if (value === doc.documentElement.getAttribute(name)) continue;
      if (value === null) doc.documentElement.removeAttribute(name);
      else doc.documentElement.setAttribute(name, value);
    }
  };
  mirror();
  const observer = new MutationObserver(mirror);
  observer.observe(document.documentElement, { attributes: true });
  panelWindow.addEventListener("pagehide", () => {
    observer.disconnect();
  });
  doc.title = title;
}

interface PanelWindow {
  label: string;
  window: Window;
  container: HTMLElement;
  /**
   * What the window shows when a stream's dock takes it: the panel it was
   * undocked with and the dock it came from, or the arrangement it had when
   * the last stream closed.
   */
  fill: { first: string; from: DockviewApi } | { layout: SerializedDockview };
  /** Set while the stream's dock leaves the window. */
  leaving?: boolean;
}

// Undocked windows belong to the app, not to one stream: they stay open
// between streams and show the open stream's panels where they were.
let panelWindowList: PanelWindow[] = [];
const panelWindowListeners = new Set<() => void>();
// The main dock of the stream the windows show, if one is open.
let panelWindowOwner: DockviewApi | null = null;

function setPanelWindowList(next: PanelWindow[]) {
  panelWindowList = next;
  for (const listener of panelWindowListeners) listener();
}

function subscribePanelWindows(listener: () => void) {
  panelWindowListeners.add(listener);
  return () => {
    panelWindowListeners.delete(listener);
  };
}

// Windows closing because the app is: their panels stay where the saved
// layout has them, not brought back to the main window.
const closingWithApp = new Set<string>();

/** Closes every undocked window, as when the app's window goes away. */
export function closePanelWindows() {
  // While the windows are still listed, so their places are in the save.
  flushPanelWindowPlaceSaves();
  const records = panelWindowList;
  for (const record of records) closingWithApp.add(record.label);
  setPanelWindowList([]);
  for (const record of records) record.window.close();
}

// Windows asked for and not yet loaded, so a restore doesn't open them twice.
const openingWindows = new Set<string>();

const windowLayoutListeners = new Map<string, Set<() => void>>();

/**
 * Calls `listener` when the arrangement in one of `api`'s undocked windows
 * changes, or a window moves or changes size, so the layout can be saved.
 */
export function onWindowLayoutChange(api: DockviewApi, listener: () => void) {
  const id = mainDockOf(api).id;
  let listeners = windowLayoutListeners.get(id);
  if (!listeners) {
    listeners = new Set();
    windowLayoutListeners.set(id, listeners);
  }
  listeners.add(listener);
  return () => {
    windowLayoutListeners.get(id)?.delete(listener);
  };
}

function windowLayoutChanged(main: DockviewApi) {
  for (const listener of windowLayoutListeners.get(main.id) ?? []) listener();
}

/** An undocked window as saved with a layout: its arrangement and its place on the screen. */
interface SavedWindow {
  layout: SerializedDockview;
  left: number;
  top: number;
  width: number;
  height: number;
}

function savedWindows(layout: unknown): SavedWindow[] {
  if (typeof layout !== "object" || layout === null || !("windows" in layout)) return [];
  const { windows } = layout;
  if (!Array.isArray(windows)) return [];
  return windows.flatMap((saved: unknown) => {
    if (typeof saved !== "object" || saved === null) return [];
    const record: Record<string, unknown> = { ...saved };
    const { layout: arrangement, left, top, width, height } = record;
    if (
      !hasLayoutShape(arrangement) ||
      typeof left !== "number" ||
      typeof top !== "number" ||
      typeof width !== "number" ||
      typeof height !== "number"
    )
      return [];
    return [{ layout: arrangement, left, top, width, height }];
  });
}

// Each undocked window's place on the screen, as the app last found it.
const panelWindowPlaces = new Map<string, PanelWindowPlace>();
// What to do when an undocked window moves: save its stream's layout again.
const panelWindowMoveListeners = new Map<string, () => void>();
let watchingPanelWindowMoves = false;

/** Finds where `label`'s window is when it opens, before it's moved. */
function notePanelWindowPlace(label: string) {
  backend.panelWindowPlace(label).then(
    (place) => {
      // A move reported since is newer.
      if (place && !panelWindowPlaces.has(label) && isPanelWindowOpen(label))
        panelWindowPlaces.set(label, place);
    },
    (error: unknown) => {
      console.warn("Couldn't find an undocked window's place", error);
    },
  );
}

function isPanelWindowOpen(label: string) {
  return panelWindowList.some((record) => record.label === label);
}

/**
 * Keeps `panelWindowPlaces` current as the app reports undocked windows
 * moving, so a window moved just before quitting is saved where it is.
 */
function watchPanelWindowMoves() {
  if (watchingPanelWindowMoves) return;
  watchingPanelWindowMoves = true;
  backend
    .onPanelWindowMoved((label, place) => {
      if (!isPanelWindowOpen(label)) return;
      panelWindowPlaces.set(label, place);
      savePanelWindowPlaceSoon(label);
    })
    .catch((error: unknown) => {
      watchingPanelWindowMoves = false;
      console.warn("Couldn't follow undocked windows moving", error);
    });
}

// A dragged or resized window reports many places a second; its layout is
// saved once it stops for this long.
const PLACE_SAVE_DELAY_MS = 200;
const pendingPlaceSaves = new Map<string, number>();

function savePanelWindowPlaceSoon(label: string) {
  window.clearTimeout(pendingPlaceSaves.get(label));
  pendingPlaceSaves.set(
    label,
    window.setTimeout(() => {
      pendingPlaceSaves.delete(label);
      panelWindowMoveListeners.get(label)?.();
    }, PLACE_SAVE_DELAY_MS),
  );
}

/** Saves `label`'s place now if a save is waiting, as when its stream closes. */
function flushPanelWindowPlaceSave(label: string) {
  if (!pendingPlaceSaves.has(label)) return;
  window.clearTimeout(pendingPlaceSaves.get(label));
  pendingPlaceSaves.delete(label);
  panelWindowMoveListeners.get(label)?.();
}

/** Saves now any window places still waiting, as when the app quits. */
function flushPanelWindowPlaceSaves() {
  for (const label of [...pendingPlaceSaves.keys()]) flushPanelWindowPlaceSave(label);
}

function forgetPanelWindowPlace(label: string) {
  window.clearTimeout(pendingPlaceSaves.get(label));
  pendingPlaceSaves.delete(label);
  panelWindowPlaces.delete(label);
  panelWindowMoveListeners.delete(label);
}

/** `main`'s undocked windows with panels in them, to save with its layout. */
function windowsToSave(main: DockviewApi): SavedWindow[] {
  return panelWindowList.flatMap((record) => {
    const dock = windowDocks.get(main.id)?.get(record.label);
    if (!dock || dock.panels.length === 0) return [];
    const view = record.window;
    // The page's own position and size only where the app can't say (the
    // browser mock). A window too small to use is saved at the default size,
    // so it doesn't reopen invisible.
    const place = panelWindowPlaces.get(record.label) ?? {
      left: view.screenX,
      top: view.screenY,
      width: view.innerWidth,
      height: view.innerHeight,
    };
    return [
      {
        layout: dock.toJSON(),
        left: place.left,
        top: place.top,
        ...panelWindowSize(place.width, place.height),
      },
    ];
  });
}

/**
 * Opens a layout's saved windows. Open windows keep what they show between
 * streams, so only a saved window showing none of their tools opens: one
 * closed for a stream that had nothing for it, as a window of only Pull
 * Request is for a stream with no GitHub remote. A window with nothing in it
 * for this stream (`items`) stays closed.
 */
function reopenWindows(layout: unknown, items: readonly TabsItem<string>[]) {
  if (openingWindows.size > 0) return;
  const showing = new Set(
    panelWindowList.flatMap((record) =>
      "layout" in record.fill ? toolsIn(record.fill.layout) : [record.fill.first],
    ),
  );
  for (const saved of savedWindows(layout)) {
    const tools = toolsIn(saved.layout);
    if (tools.some((tool) => showing.has(tool))) continue;
    if (!tools.some((tool) => items.some((item) => item.value === tool))) continue;
    openPanelWindow(
      { layout: saved.layout },
      { left: saved.left, top: saved.top, width: saved.width, height: saved.height },
    );
  }
}

let closesWithApp = false;

function closePanelWindow(label: string) {
  const record = panelWindowList.find((candidate) => candidate.label === label);
  if (!record) return;
  setPanelWindowList(panelWindowList.filter((candidate) => candidate !== record));
  forgetPanelWindowPlace(label);
  record.window.close();
  void backend.closePanelWindow(label);
}

function undockPanel(from: DockviewApi, panelId: string, at?: { x: number; y: number }) {
  const panel = from.getPanel(panelId);
  if (!panel) return;
  const box = panel.group.element.getBoundingClientRect();
  // The website's demo has no windows to open: the panel floats over the dock.
  if (WEBSITE_DEMO) {
    const dock = panel.group.element.closest(".dv-dockview")?.getBoundingClientRect() ?? box;
    from.addFloatingGroup(panel, {
      x: Math.max(0, (at?.x ?? box.left + 48) - dock.left),
      y: Math.max(0, (at?.y ?? box.top + 48) - dock.top),
      width: Math.round(box.width * 0.8),
      height: Math.round(box.height * 0.8),
    });
    return;
  }
  // Where the window opens: over the panel, its title bar just above it, or
  // where it was dropped.
  const bar = panelWindowTitleBarHeight();
  openPanelWindow(
    { first: panelId, from },
    {
      sizedInPage: true,
      ...(at
        ? { left: at.x, top: at.y }
        : {
            from: windowLabelOf(panel.group.element.ownerDocument),
            left: box.left,
            top: box.top - bar,
          }),
      width: box.width,
      height: box.height + bar,
    },
  );
}

/**
 * How tall, in the page's pixels, the title bar an undocked window draws is:
 * the main window's (`.window-titlebar`), in the app only. The browser preview
 * has no window buttons, so neither window draws one there.
 */
function panelWindowTitleBarHeight(): number {
  if (backend.kind === "mock") return 0;
  const height = Number.parseFloat(
    getComputedStyle(document.documentElement).getPropertyValue("--titlebar-height"),
  );
  return Number.isFinite(height) ? height : 0;
}

/**
 * Makes `titleBar` move the panel window `label` when dragged, and zoom it
 * when double-clicked, as a native title bar does. Like Tauri's own drag
 * regions on macOS, the second click of a double-click doesn't drag, and the
 * zoom waits for the release in the same spot.
 */
function moveWindowFromTitleBar(titleBar: HTMLElement, label: string) {
  let pressedAt: { x: number; y: number } | null = null;
  titleBar.addEventListener("mousedown", (event) => {
    if (event.button !== 0 || event.target !== titleBar) return;
    pressedAt = null;
    if (event.detail === 2) {
      pressedAt = { x: event.clientX, y: event.clientY };
      return;
    }
    if (event.detail !== 1) return;
    event.preventDefault();
    void backend.startPanelWindowDrag(label);
  });
  titleBar.addEventListener("mouseup", (event) => {
    const pressed = pressedAt;
    pressedAt = null;
    if (
      event.button === 0 &&
      event.detail === 2 &&
      pressed?.x === event.clientX &&
      pressed.y === event.clientY
    )
      void backend.togglePanelWindowZoom(label);
  });
}

const DRAG_REGION = "data-tauri-drag-region";

/**
 * Keeps Tauri's drag regions in an undocked window's page from acting. WebKit
 * sends that page's IPC as the main window's, so a drag region there would
 * move the main window (`panel_window.rs`). Tauri's `drag.js` listens on the
 * document as events bubble, and uses the drag region nearest the pressed
 * element. When a left press or release is under one that isn't `"false"`,
 * this stops it at `body`, so `drag.js` never sees it. The page's own
 * handlers, React's included, run first. The title bar has no drag region,
 * and moves its window with `moveWindowFromTitleBar`.
 */
export function ignoreDragRegions(doc: Document) {
  // The page's own `Element`: its nodes aren't the main window's (`lib/realms.ts`).
  const view = doc.defaultView;
  if (view === null) return;
  const ignore = (event: MouseEvent) => {
    if (event.button !== 0) return;
    const region = event
      .composedPath()
      .find((target) => target instanceof view.Element && target.hasAttribute(DRAG_REGION));
    if (region instanceof view.Element && region.getAttribute(DRAG_REGION) !== "false")
      event.stopPropagation();
  };
  doc.body.addEventListener("mousedown", ignore);
  doc.body.addEventListener("mouseup", ignore);
}

/**
 * Opens an undocked window at `place`: on the screen, or in the window
 * `from`. Its dock shows `fill` once it loads.
 */
function openPanelWindow(
  fill: PanelWindow["fill"],
  place: {
    left: number;
    top: number;
    width: number;
    height: number;
    from?: string;
    /** The size is the panel's in the page, which the app's zoom scales. */
    sizedInPage?: boolean;
  },
) {
  const id = newPanelWindowId();
  // The app converts to points (`panel_window.rs`): a spot in `from` and a
  // size marked `units=page` are in the page's CSS pixels.
  const query = new URLSearchParams({
    window: id,
    ...(place.from === undefined ? {} : { from: place.from }),
    ...(place.sizedInPage === true ? { units: "page" } : {}),
    left: String(Math.round(place.left)),
    top: String(Math.round(place.top)),
  });
  // A panel hidden or collapsed when it was undocked, or a window saved
  // with no size, opens at the default size rather than invisible.
  const { width, height } = panelWindowSize(place.width, place.height);
  const size = `width=${String(Math.round(width))},height=${String(Math.round(height))}`;
  const label = panelWindowLabel(id);
  const panelWindow = window.open(`${POPOUT_URL}?${query.toString()}`, label, size);
  if (!panelWindow) return;
  rememberPanelWindow(panelWindow, id);
  openingWindows.add(label);
  watchPanelWindowMoves();
  if (!closesWithApp) {
    closesWithApp = true;
    window.addEventListener("pagehide", closePanelWindows);
  }
  panelWindow.addEventListener(
    "load",
    () => {
      openingWindows.delete(label);
      dressPanelWindow(panelWindow, "");
      const view = panelWindow.document.defaultView;
      if (view)
        listenForZoomKeys(view, (step) => {
          void backend.zoom(step);
        });
      const doc = panelWindow.document;
      // The main window's title bar, under the window buttons (panel_window.rs).
      if (backend.kind !== "mock") {
        ignoreDragRegions(doc);
        const titleBar = doc.createElement("div");
        titleBar.className = "window-titlebar";
        moveWindowFromTitleBar(titleBar, label);
        doc.body.append(titleBar);
      }
      const container = doc.createElement("div");
      container.className = "stream-tool-window-root";
      const empty = doc.createElement("div");
      empty.className = "stream-tool-window-empty";
      empty.textContent = "No stream open";
      doc.body.append(container, empty);
      setPanelWindowList([...panelWindowList, { label, window: panelWindow, container, fill }]);
      // Closing the window puts its panels back in the open stream's main
      // window; the app closing leaves them where the saved layout has them.
      panelWindow.addEventListener("pagehide", () => {
        openingWindows.delete(label);
        const owner = panelWindowOwner;
        const own = owner && windowDocks.get(owner.id)?.get(label);
        if (owner && own && !closingWithApp.has(label))
          for (const remaining of [...own.panels]) movePanel(own, owner, remaining.id);
        setPanelWindowList(panelWindowList.filter((candidate) => candidate.label !== label));
        forgetPanelWindowPlace(label);
      });
    },
    { once: true },
  );
}

const panelWindowActions: PanelWindowActions = {
  undock: undockPanel,
  dock(from, panelId) {
    const panel = from.getPanel(panelId);
    // A floating panel (the website's demo) goes back into the dock's grid.
    if (panel?.group.api.location.type === "floating") {
      const grid = from.groups.find((group) => group.api.location.type === "grid");
      if (grid) panel.api.moveTo({ group: grid, position: "center" });
      return;
    }
    movePanel(from, mainDockOf(from), panelId);
  },
};

/** Puts a window's saved arrangement in its dock, taking those panels from the main window. */
function restoreWindowLayout(
  main: DockviewApi,
  dock: DockviewApi,
  layout: SerializedDockview,
  items: TabsItem<string>[],
) {
  const fitted = fitToolLayout(layout, items);
  const ids = fitted ? Object.keys(fitted.panels) : [];
  if (!fitted || ids.length === 0) return;
  for (const id of ids) {
    const panel = main.getPanel(id);
    if (panel) main.removePanel(panel);
  }
  try {
    dock.fromJSON(fitted);
  } catch {
    for (const id of ids) {
      const item = items.find((candidate) => candidate.value === id);
      if (!item) continue;
      const { contentComponent, ...options } = toolPanel(item);
      dock.addPanel({ ...options, component: contentComponent });
    }
  }
}

function TabMenu({
  x,
  y,
  host,
  items,
  anchor,
  onClose,
}: {
  x: number;
  y: number;
  host: Document;
  items: { label: string; onSelect: () => void }[];
  /** The button that opened the menu, which toggles it itself. */
  anchor: HTMLElement | null;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const view = host.defaultView;
  useLayoutEffect(() => {
    const menu = ref.current;
    if (menu === null || view === null) return;
    menu.style.left = `${String(Math.max(0, Math.min(x, view.innerWidth - menu.offsetWidth)))}px`;
    menu.style.top = `${String(Math.max(0, Math.min(y, view.innerHeight - menu.offsetHeight)))}px`;
    menu.querySelector("button")?.focus({ preventScroll: true });
  }, [x, y, view]);
  useEffect(() => {
    if (view === null) return;
    const close = (event: Event) => {
      if (
        isNode(event.target) &&
        (ref.current?.contains(event.target) === true || anchor?.contains(event.target) === true)
      )
        return;
      onClose();
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") onClose();
    };
    view.addEventListener("mousedown", close);
    view.addEventListener("blur", close);
    view.addEventListener("keydown", escape);
    return () => {
      view.removeEventListener("mousedown", close);
      view.removeEventListener("blur", close);
      view.removeEventListener("keydown", escape);
    };
  }, [view, anchor, onClose]);
  return createPortal(
    <div ref={ref} className="stream-menu dock-tab-menu" role="menu">
      {items.map((item) => (
        <button
          key={item.label}
          type="button"
          role="menuitem"
          className="stream-menu-item"
          onClick={() => {
            onClose();
            item.onSelect();
          }}
        >
          {item.label}
        </button>
      ))}
    </div>,
    host.body,
  );
}

function ToolTab({ api, containerApi }: IDockviewPanelHeaderProps) {
  const { items: tools, windows } = useContext(Tools);
  const item = tools.find((tool) => tool.value === api.id);
  const [more, setMore] = useState<HTMLButtonElement | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number; host: Document } | null>(null);
  const title = item?.label ?? api.title ?? api.id;
  const undocked =
    api.group.api.location.type === "floating" || !sameDock(mainDockOf(containerApi), containerApi);
  const items = [
    {
      label: "Hide panel",
      onSelect: () => {
        api.close();
      },
    },
    ...(windows
      ? [
          undocked
            ? {
                label: "Dock",
                onSelect: () => {
                  windows.dock(containerApi, api.id);
                },
              }
            : {
                label: "Undock",
                onSelect: () => {
                  windows.undock(containerApi, api.id);
                },
              },
        ]
      : []),
  ];
  return (
    <div
      className="dv-default-tab"
      data-menu-open={menu === null ? undefined : ""}
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ x: event.clientX, y: event.clientY, host: event.currentTarget.ownerDocument });
      }}
    >
      <span className="dv-default-tab-content">
        {item?.label} {item?.badge}
      </span>
      <button
        ref={setMore}
        type="button"
        className="dock-tab-more"
        aria-label={`${title} options`}
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        onPointerDown={(event) => {
          // Neither drag the tab nor select it.
          event.stopPropagation();
        }}
        onClick={(event) => {
          const box = event.currentTarget.getBoundingClientRect();
          const host = event.currentTarget.ownerDocument;
          setMenu((open) => (open === null ? { x: box.left, y: box.bottom + 4, host } : null));
        }}
      >
        <MoreIcon className="rotate-90" />
      </button>
      {menu !== null && (
        <TabMenu
          x={menu.x}
          y={menu.y}
          host={menu.host}
          items={items}
          anchor={more}
          onClose={() => {
            setMenu(null);
          }}
        />
      )}
    </div>
  );
}
const components = { tool: ToolPanel };
const tabComponents = { tool: ToolTab };
const streamTheme: DockviewTheme = {
  ...themeLight,
  tabAnimation: "smooth",
  dndTabIndicator: "line",
  // Edge zones measured on the whole group, which keeps its size while a
  // gap opens inside it, so the zone doesn't flip as the content moves.
  dndPanelOverlay: "group",
};

const boxOf = (element: Element): Box => {
  const rect = element.getBoundingClientRect();
  return { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
};

/** The groups of `dock` itself, not of a dock nested in one. */
const groupsOf = (dock: Element) =>
  [...dock.querySelectorAll<HTMLElement>(".dv-groupview")].filter(
    (candidate) => candidate.closest(".dv-dockview") === dock,
  );

/** The group a drag moves whole: a dragged group, or the group of its only dragged tab. */
const MOVING = "data-drag-moving";

const movingIn = (groups: readonly HTMLElement[]) =>
  groups.findIndex((group) => group.hasAttribute(MOVING));

/** The group at (`x`, `y`) in `doc`, with the others in its dock. */
function groupAtPointer(doc: Document, x: number, y: number) {
  // By geometry: panel content can sit in an overlay outside its group.
  const inside = (box: Box) =>
    x >= box.left && x < box.left + box.width && y >= box.top && y < box.top + box.height;
  const dock = [...doc.querySelectorAll<HTMLElement>(".dv-dockview")].find((candidate) =>
    inside(boxOf(candidate)),
  );
  if (!dock) return null;
  const groups = groupsOf(dock);
  const boxes = groups.map(boxOf);
  const index = boxes.findIndex(inside);
  const group = groups[index];
  const box = boxes[index];
  return group && box ? { dock, groups, boxes, index, group, box } : null;
}

/**
 * A drop at (`x`, `y`) in `doc` that makes a new column (or row) its dock's
 * full length, at the dock's edge or between columns (see `spanAt`). Null
 * when the pointer isn't in the part of a gap that spans. `zone` is the
 * side of the group under the pointer; `reference`, the group the new
 * column goes beside.
 */
function spanAtPointer(doc: Document, x: number, y: number) {
  const under = groupAtPointer(doc, x, y);
  if (!under) return null;
  const { dock, groups, boxes, index, box } = under;
  const zone = columnFirst({
    x: x - box.left,
    y: y - box.top,
    width: box.width,
    height: box.height,
    zones: allPositions,
  })?.position;
  if (zone !== "left" && zone !== "right" && zone !== "bottom") return null;
  const dockBox = boxOf(dock);
  const size = gapSize(zone === "bottom" ? dockBox.height : dockBox.width);
  const moving = movingIn(groups);
  const span = spanAt(dockBox, boxes, index, zone, x, y, size, moving === -1 ? undefined : moving);
  if (!span) return null;
  const along = span.along.flatMap((at) => {
    const found = groups[at];
    return found ? [found] : [];
  });
  const reference = along[0];
  if (!reference) return null;
  const rect = {
    ...span.rect,
    left: span.rect.left - dockBox.left,
    top: span.rect.top - dockBox.top,
  };
  return {
    dock,
    reference,
    zone,
    edge: span.edge,
    outer: span.outer,
    stays: span.stays,
    groups: along,
    size,
    rect,
  };
}

/**
 * The one slot a drop at `edge` of `group` makes (see `slotAt`): the line
 * between two groups is one slot, shown and dropped on the group before
 * it. Null when the drop would leave the group moving where it is.
 */
function slotOf(group: HTMLElement, edge: Edge) {
  const dock = group.closest(".dv-dockview");
  if (!dock) return { group, edge };
  const groups = groupsOf(dock);
  const moving = movingIn(groups);
  const slot = slotAt(
    groups.map(boxOf),
    groups.indexOf(group),
    edge,
    moving === -1 ? undefined : moving,
  );
  const found = slot && groups[slot.index];
  return slot && found ? { group: found, edge: slot.edge } : null;
}

const allPositions = new Set(["left", "right", "top", "bottom", "center"] as const);

const isEdge = (position: string): position is Edge =>
  position === "left" || position === "right" || position === "top" || position === "bottom";

/**
 * Where a panel dragged over a group drops (see `columnFirst`). At the dock's
 * own edge it's marked `edge`, so Dockview docks it against the whole
 * layout: a new column (or row) its full length. Nowhere beside the group
 * moving: the drop would leave it where it is.
 */
const dropPositions = {
  resolve(args: PositionResolverArgs): PositionResolverResult | null {
    const result = columnFirst(args);
    if (!result || !isEdge(result.position)) return result;
    const doc = args.event.view?.document ?? document;
    const { clientX: x, clientY: y } = args.event;
    const span = spanAtPointer(doc, x, y);
    if (span?.zone === result.position) {
      if (span.stays) return null;
      return span.outer ? { ...result, edge: true } : result;
    }
    const group = groupAtPointer(doc, x, y)?.group;
    if (group && !slotOf(group, result.position)) return null;
    return result;
  },
};

const towards = { left: "left", right: "right", top: "above", bottom: "below" } as const;

/**
 * Drops beside a group, as one slot per line (see `slotOf`). Between columns
 * that span the dock (see `spanAtPointer`), Dockview would split the group
 * under the pointer, so add a group beside the whole column instead (`span`,
 * a MergeTray patch to Dockview). On the far side of a line, move to the
 * group before it, the one the slot shows on. Drops at the dock's edge are
 * Dockview's own.
 */
function slotDrops(api: DockviewApi) {
  api.onWillDrop((event) => {
    if (event.kind !== "content" || !isEdge(event.position)) return;
    const data = event.getData();
    if (data?.viewId !== api.id) return;
    const panel = data.panelId === null ? undefined : api.getPanel(data.panelId);
    const source = api.getGroup(data.groupId);
    if (!panel && !source) return;
    const move = (group: DockviewGroupPanel, position: Edge | "center") => {
      if (panel) panel.api.moveTo({ group, position });
      else source?.api.moveTo({ group, position });
    };
    const native = event.nativeEvent;
    const doc = native.view?.document ?? document;
    const span = spanAtPointer(doc, native.clientX, native.clientY);
    if (span?.zone === event.position) {
      if (span.stays) event.preventDefault();
      if (span.stays || span.outer) return;
      const reference = api.groups.find((group) => group.element === span.reference);
      if (!reference) return;
      event.preventDefault();
      const group = api.addGroup({
        referenceGroup: reference,
        direction: towards[span.edge],
        span: true,
      });
      move(group, "center");
      return;
    }
    const over = event.group;
    if (!over) return;
    const slot = slotOf(over.element, event.position);
    if (slot?.group === over.element && slot.edge === event.position) return;
    event.preventDefault();
    if (!slot) return;
    const target = api.groups.find((group) => group.element === slot.group);
    if (target) move(target, slot.edge);
  });
}

/** No new row above: not on a group (see `columnFirst`), nor the dock's top edge. */
function noRowAbove(event: { position: string; preventDefault(): void }) {
  if (event.position === "top") event.preventDefault();
}

export function revealTool(
  api: DockviewApi,
  item: TabsItem<string>,
  options?: Pick<AddPanelOptions, "position" | "inactive" | "initialWidth">,
) {
  const panel = findPanel(api, item.value);
  const group = api.activeGroup ?? api.groups[0];
  if (panel) panel.api.setActive();
  else {
    const { contentComponent, ...optionsForTool } = toolPanel(item);
    api.addPanel({
      ...optionsForTool,
      component: contentComponent,
      ...(group && { position: { referenceGroup: group, direction: "within" } }),
      ...options,
    });
  }
}

function toolPanel(item: TabsItem<string>) {
  return {
    id: item.value,
    title: item.label,
    contentComponent: "tool",
    tabComponent: "tool",
    renderer: item.value === "design" ? "always" : "onlyWhenVisible",
  } as const;
}

export function applyBuiltInToolLayout(
  api: Pick<DockviewApi, "width" | "height" | "fromJSON">,
  items: TabsItem<string>[],
  active: string,
  sessionsOnRight: boolean,
  tabsShare: number,
) {
  const { width, height } = api;
  // Without a Sessions tool (as in the website's single-panel scenes), the tools take the width.
  const hasSessions = items.some((item) => item.value === "sessions");
  const sessionsWidth = hasSessions
    ? Math.round(width * (tabsShare > 0 && tabsShare < 1 ? 1 - tabsShare : 0.5))
    : 0;
  const sessions = {
    type: "leaf" as const,
    size: sessionsWidth,
    data: { id: "sessions", views: ["sessions"], activeView: "sessions" },
  };
  const toolIds = items.map((item) => item.value).filter((id) => id !== "sessions");
  const tools = {
    type: "leaf" as const,
    size: width - sessionsWidth,
    data: { id: "tools", views: toolIds, activeView: active },
  };
  // Just two tools and no Sessions (the website's build scene): side by side,
  // in their order, from the start.
  const pair =
    !hasSessions && toolIds.length === 2
      ? toolIds.map((id, i) => ({
          type: "leaf" as const,
          size: i === 0 ? Math.round(width / 2) : width - Math.round(width / 2),
          data: { id: i === 0 ? "tools" : `tools-${id}`, views: [id], activeView: id },
        }))
      : null;
  api.fromJSON(
    {
      grid: {
        width,
        height,
        orientation: Orientation.HORIZONTAL,
        root: {
          type: "branch",
          data:
            pair ??
            (!hasSessions ? [tools] : sessionsOnRight ? [tools, sessions] : [sessions, tools]),
        },
      },
      panels: Object.fromEntries(items.map((item) => [item.value, toolPanel(item)])),
      activeGroup: active === "sessions" && hasSessions ? "sessions" : "tools",
    },
    { reuseExistingPanels: true },
  );
}

function hasLayoutShape(layout: unknown): layout is SerializedDockview {
  return (
    typeof layout === "object" &&
    layout !== null &&
    "grid" in layout &&
    typeof layout.grid === "object" &&
    layout.grid !== null &&
    "root" in layout.grid &&
    typeof layout.grid.root === "object" &&
    layout.grid.root !== null &&
    "panels" in layout &&
    typeof layout.panels === "object" &&
    layout.panels !== null
  );
}

type FittedNode = { size: number | undefined } & (
  { type: "branch"; data: FittedNode[] } | { type: "leaf"; data: object }
);

/** Keeps a grid node's known tools and collapses any single-child split. */
function fitNode(
  node: unknown,
  known: Set<string>,
  groups: Set<string>,
  root = true,
): FittedNode[] {
  if (typeof node !== "object" || node === null || !("data" in node)) return [];
  const { data } = node;
  const size = "size" in node && typeof node.size === "number" ? node.size : undefined;
  if (Array.isArray(data)) {
    const children = data.flatMap((child: unknown) => fitNode(child, known, groups, false));
    const [child] = children;
    if (!child) return [];
    if (root || children.length > 1) return [{ ...node, type: "branch", size, data: children }];
    if (child.type === "leaf") return [{ ...child, size }];

    // Axes alternate, so the surviving split's children share the parent's axis.
    // Give them the removed split's space in proportion to their saved sizes.
    if (size === undefined) return child.data;
    const total = child.data.reduce((sum, entry) => sum + (entry.size ?? 0), 0);
    return child.data.map((entry) => ({
      ...entry,
      size: total > 0 ? (size * (entry.size ?? 0)) / total : size / child.data.length,
    }));
  }
  if (typeof data !== "object" || data === null || !("views" in data) || !Array.isArray(data.views))
    return [];
  const views = data.views.filter((id): id is string => typeof id === "string" && known.has(id));
  const [first] = views;
  if (first === undefined) return [];
  const active =
    "activeView" in data && typeof data.activeView === "string" && views.includes(data.activeView)
      ? data.activeView
      : first;
  if ("id" in data && typeof data.id === "string") groups.add(data.id);
  return [{ ...node, type: "leaf", size, data: { ...data, views, activeView: active } }];
}

/**
 * Fits a saved layout to the tools this stream can show. Tools it doesn't know,
 * such as retired ones, are left out with any group or split they leave empty,
 * so the rest of the layout still opens. Keeps a layout saved with every tool closed.
 * Dockview checks the grid tree itself during deserialization.
 */
function fitToolLayout(
  layout: unknown,
  items: TabsItem<string>[],
): (SerializedDockview & { sessionsDocked?: true }) | null {
  if (!hasLayoutShape(layout)) return null;
  const { root: savedRoot } = layout.grid;
  if (
    savedRoot.type === "branch" &&
    Array.isArray(savedRoot.data) &&
    savedRoot.data.length === 0 &&
    Object.keys(layout.panels).length === 0
  )
    return layout;

  // Each tool keeps its current name, not the one the layout was saved with.
  const savedPanels = Object.entries(layout.panels).flatMap(([id, panel]) => {
    const item = items.find((candidate) => candidate.value === id);
    return item ? [[id, { ...panel, title: item.label }] as const] : [];
  });
  const known = new Set(savedPanels.map(([id]) => id));
  const groups = new Set<string>();
  const [root] = fitNode(layout.grid.root, known, groups);
  if (!root) return null;
  const [firstGroup] = groups;
  const activeGroup =
    layout.activeGroup !== undefined && groups.has(layout.activeGroup)
      ? layout.activeGroup
      : firstGroup;
  // Floating and popout groups are turned off in the stream dock.
  const rest = Object.fromEntries(
    Object.entries(layout).filter(
      ([key]) => !["activeGroup", "floatingGroups", "popoutGroups", "windows"].includes(key),
    ),
  );
  const fitted = {
    ...rest,
    grid: { ...layout.grid, root },
    panels: Object.fromEntries(savedPanels),
    ...(activeGroup !== undefined ? { activeGroup } : {}),
  };
  return hasLayoutShape(fitted) ? fitted : null;
}

interface GridLeaf {
  id: string | undefined;
  views: string[];
}

/** A saved grid's groups, in order. */
function gridLeaves(node: unknown): GridLeaf[] {
  if (typeof node !== "object" || node === null || !("data" in node)) return [];
  const { data } = node;
  if (Array.isArray(data)) return data.flatMap((child: unknown) => gridLeaves(child));
  if (typeof data !== "object" || data === null || !("views" in data) || !Array.isArray(data.views))
    return [];
  return [
    {
      id: "id" in data && typeof data.id === "string" ? data.id : undefined,
      views: data.views.filter((view): view is string => typeof view === "string"),
    },
  ];
}

/** Adds `tool` to the group `group`, after the views that came before it there. */
function addView(node: unknown, group: string, tool: string, before: readonly string[]): unknown {
  if (typeof node !== "object" || node === null || !("data" in node)) return node;
  const { data } = node;
  if (Array.isArray(data))
    return { ...node, data: data.map((child: unknown) => addView(child, group, tool, before)) };
  const [leaf] = gridLeaves(node);
  if (leaf?.id !== group || typeof data !== "object" || data === null) return node;
  const index = Math.max(0, ...leaf.views.map((view, at) => (before.includes(view) ? at + 1 : 0)));
  return {
    ...node,
    data: { ...data, views: [...leaf.views.slice(0, index), tool, ...leaf.views.slice(index)] },
  };
}

/** A saved grid's node at `path`, the index of each child down from the root. */
function nodeAt(root: unknown, path: readonly number[]): unknown {
  let node = root;
  for (const index of path) {
    if (typeof node !== "object" || node === null || !("data" in node)) return undefined;
    const { data } = node;
    if (!Array.isArray(data)) return undefined;
    const children: unknown[] = data;
    node = children[index];
  }
  return node;
}

/** A saved grid's groups, in order, with the path to each. */
function leafPaths(node: unknown, path: number[] = []): { path: number[]; leaf: GridLeaf }[] {
  if (typeof node !== "object" || node === null || !("data" in node)) return [];
  const { data } = node;
  if (Array.isArray(data)) {
    const children: unknown[] = data;
    return children.flatMap((child, index) => leafPaths(child, [...path, index]));
  }
  const [leaf] = gridLeaves(node);
  return leaf ? [{ path, leaf }] : [];
}

function nodeSize(node: unknown): number | undefined {
  if (typeof node !== "object" || node === null || !("size" in node)) return undefined;
  return typeof node.size === "number" ? node.size : undefined;
}

/** Splits run along alternating axes, starting with the grid's own. */
function axisAt(grid: SerializedDockview["grid"], depth: number): Orientation {
  if (depth % 2 === 0) return grid.orientation;
  return grid.orientation === Orientation.HORIZONTAL
    ? Orientation.VERTICAL
    : Orientation.HORIZONTAL;
}

/** How far the node at `path` reaches along `axis`. */
function extentAlong(
  grid: SerializedDockview["grid"],
  path: readonly number[],
  axis: Orientation,
): number | undefined {
  if (path.length === 0) return axis === Orientation.HORIZONTAL ? grid.width : grid.height;
  const parent = path.slice(0, -1);
  return axisAt(grid, parent.length) === axis
    ? nodeSize(nodeAt(grid.root, path))
    : extentAlong(grid, parent, axis);
}

/** Replaces the node at `path` with what `change` makes of it. */
function changeNodeAt(
  root: unknown,
  path: readonly number[],
  change: (node: unknown) => unknown,
): unknown {
  const [index, ...rest] = path;
  if (index === undefined) return change(root);
  if (typeof root !== "object" || root === null || !("data" in root)) return root;
  const { data } = root;
  if (!Array.isArray(data)) return root;
  const children: unknown[] = data;
  return {
    ...root,
    data: children.map((child, at) => (at === index ? changeNodeAt(child, rest, change) : child)),
  };
}

const scaled = (size: number | undefined, by: number) =>
  size === undefined ? undefined : size * by;

/** `root` as a grid's root, if it can be one. */
function gridRoot(root: unknown): SerializedDockview["grid"]["root"] | undefined {
  const layout = { grid: { root }, panels: {} };
  return hasLayoutShape(layout) ? layout.grid.root : undefined;
}

/**
 * Puts `tool`'s group from `previous` back into `next`, beside what was beside
 * it there, for when the group itself is gone: it held only tools the saving
 * stream can't show, so fitting the layout to that stream left it out.
 */
function addGroup(
  next: SerializedDockview["grid"],
  previous: SerializedDockview["grid"],
  home: { path: number[]; leaf: GridLeaf },
  tool: string,
): SerializedDockview["grid"] {
  const taken = new Set(gridLeaves(next.root).flatMap((leaf) => (leaf.id ? [leaf.id] : [])));
  const base = home.leaf.id ?? `${tool}-group`;
  let id = base;
  for (let count = 2; taken.has(id); count += 1) id = `${base}-${String(count)}`;
  const parentPath = home.path.slice(0, -1);
  const homeIndex = home.path.at(-1) ?? 0;
  const axis = axisAt(previous, parentPath.length);
  const parent = nodeAt(previous.root, parentPath);
  const siblings: unknown[] =
    typeof parent === "object" && parent !== null && "data" in parent && Array.isArray(parent.data)
      ? parent.data
      : [];
  const nextLeaves = leafPaths(next.root);

  // The nearest group beside it then, and the most of the grid now that's
  // made of only what was there.
  let anchor: { path: number[]; after: boolean; share: number } | undefined;
  for (let distance = 1; anchor === undefined && distance < siblings.length; distance += 1)
    for (const index of [homeIndex - distance, homeIndex + distance]) {
      const sibling = siblings[index];
      if (sibling === undefined || anchor !== undefined) continue;
      const views = new Set(gridLeaves(sibling).flatMap((leaf) => leaf.views));
      const found = nextLeaves.find(({ leaf }) => leaf.views.some((view) => views.has(view)));
      if (!found) continue;
      let path = found.path;
      while (path.length > 0) {
        const up = path.slice(0, -1);
        const within = gridLeaves(nodeAt(next.root, up)).every((leaf) =>
          leaf.views.every((view) => views.has(view)),
        );
        if (!within) break;
        path = up;
      }
      const homeSize = nodeSize(siblings[homeIndex]);
      const besideSize = nodeSize(sibling);
      const share =
        homeSize !== undefined && besideSize !== undefined && homeSize + besideSize > 0
          ? homeSize / (homeSize + besideSize)
          : 0.5;
      anchor = { path, after: index < homeIndex, share };
    }
  // Nothing that was beside it is left: it goes beside everything.
  anchor ??= { path: [], after: homeIndex > 0, share: 0.5 };

  const { path, after, share } = anchor;
  const group = (size: number | undefined) => ({
    type: "leaf",
    data: { views: [tool], activeView: tool, id },
    ...(size === undefined ? {} : { size }),
  });
  const pair = (beside: unknown, extent: number | undefined) => {
    const kept = { ...(typeof beside === "object" ? beside : {}) };
    const sized = extent === undefined ? kept : { ...kept, size: extent * (1 - share) };
    const added = group(scaled(extent, share));
    return after ? [sized, added] : [added, sized];
  };

  if (path.length > 0 && axisAt(next, path.length - 1) === axis) {
    // Beside it in the split it's in.
    const index = path.at(-1) ?? 0;
    const root = changeNodeAt(next.root, path.slice(0, -1), (node) => {
      if (typeof node !== "object" || node === null || !("data" in node)) return node;
      const { data } = node;
      if (!Array.isArray(data)) return node;
      const children: unknown[] = data;
      const beside = children[index];
      return {
        ...node,
        data: [
          ...children.slice(0, index),
          ...pair(beside, nodeSize(beside)),
          ...children.slice(index + 1),
        ],
      };
    });
    const fitted = gridRoot(root);
    return fitted ? { ...next, root: fitted } : next;
  }
  if (path.length > 0) {
    // In a new split across the one it's in.
    const extent = extentAlong(next, path, axis);
    const root = changeNodeAt(next.root, path, (node) => ({
      type: "branch",
      data: pair(node, extent),
      ...(nodeSize(node) === undefined ? {} : { size: nodeSize(node) }),
    }));
    const fitted = gridRoot(root);
    return fitted ? { ...next, root: fitted } : next;
  }
  if (next.orientation === axis) {
    // Beside everything, along the grid's own axis.
    const old = next.root;
    if (!Array.isArray(old.data)) return next;
    const children: unknown[] = old.data;
    const extent = extentAlong(next, [], axis);
    const kept = children.map((child) => {
      const size = nodeSize(child);
      return {
        ...(typeof child === "object" ? child : {}),
        ...(size === undefined ? {} : { size: size * (1 - share) }),
      };
    });
    const added = group(scaled(extent, share));
    const fitted = gridRoot({ ...old, data: after ? [...kept, added] : [added, ...kept] });
    return fitted ? { ...next, root: fitted } : next;
  }
  // Beside everything, across the grid's axis: a new outer split.
  const extent = extentAlong(next, [], axis);
  const across = extentAlong(next, [], next.orientation);
  const fitted = gridRoot({
    type: "branch",
    data: pair(next.root, extent),
    ...(across === undefined ? {} : { size: across }),
  });
  return fitted ? { ...next, orientation: axis, root: fitted } : next;
}

/** Puts `previous`'s hidden tools back in `next`'s grid where they were. */
function keepHiddenInGrid<T extends SerializedDockview>(
  next: T,
  previous: SerializedDockview,
  hidden: readonly string[],
  elsewhere: ReadonlySet<string>,
): T {
  let grid: SerializedDockview["grid"] = next.grid;
  const panels: SerializedDockview["panels"] = { ...next.panels };
  const was = leafPaths(previous.grid.root);
  for (const tool of hidden) {
    const panel = previous.panels[tool];
    const home = was.find(({ leaf }) => leaf.views.includes(tool));
    if (tool in panels || elsewhere.has(tool) || panel === undefined || home === undefined)
      continue;
    const before = home.leaf.views.slice(0, home.leaf.views.indexOf(tool));
    // Found by what's in it, not by its id: Dockview numbers groups afresh, so
    // a new group can have the id a left-out one had.
    const group = gridLeaves(grid.root).find((leaf) =>
      leaf.views.some((view) => home.leaf.views.includes(view)),
    );
    if (group?.id !== undefined) {
      const root = gridRoot(addView(grid.root, group.id, tool, before));
      if (!root) continue;
      grid = { ...grid, root };
    } else {
      const added = addGroup(grid, previous.grid, home, tool);
      if (added === grid) continue;
      grid = added;
    }
    panels[tool] = panel;
  }
  return { ...next, grid, panels };
}

/** The tools a saved arrangement shows. */
function toolsIn(layout: SerializedDockview) {
  return Object.keys(layout.panels);
}

/** `layout` with only `tools` in it, or null if it has none of them. */
function onlyTools(layout: SerializedDockview, tools: readonly string[]) {
  const groups = new Set<string>();
  const [root] = fitNode(layout.grid.root, new Set(tools), groups);
  if (!root) return null;
  const [firstGroup] = groups;
  const activeGroup =
    layout.activeGroup !== undefined && groups.has(layout.activeGroup)
      ? layout.activeGroup
      : firstGroup;
  const rest = Object.fromEntries(Object.entries(layout).filter(([key]) => key !== "activeGroup"));
  const fitted = {
    ...rest,
    grid: { ...layout.grid, root },
    panels: Object.fromEntries(Object.entries(layout.panels).filter(([id]) => tools.includes(id))),
    ...(activeGroup !== undefined ? { activeGroup } : {}),
  };
  return hasLayoutShape(fitted) ? fitted : null;
}

/**
 * Puts tools this stream can't show back where `previous` had them, so a
 * stream without them (one with no GitHub remote has no Pull Request) doesn't
 * drop them from the layout every stream shares: in the main window's grid,
 * beside what was beside them, or in the undocked window they were in. A
 * window this stream had nothing for is kept with just those tools.
 */
function keepHiddenTools(
  next: ReturnType<typeof serialize>,
  previous: unknown,
  hidden: readonly string[],
): unknown {
  if (hidden.length === 0 || !hasLayoutShape(previous)) return next;
  const windows = savedWindows(next);
  const shown = new Set([...toolsIn(next), ...windows.flatMap((saved) => toolsIn(saved.layout))]);
  const matched = new Set<number>();
  for (const saved of savedWindows(previous)) {
    const missing = hidden.filter((tool) => tool in saved.layout.panels && !shown.has(tool));
    if (missing.length === 0) continue;
    const others = toolsIn(saved.layout).filter((tool) => !hidden.includes(tool));
    const index = windows.findIndex(
      (candidate, at) =>
        !matched.has(at) && toolsIn(candidate.layout).some((tool) => others.includes(tool)),
    );
    const match = windows[index];
    if (match) {
      matched.add(index);
      windows[index] = {
        ...match,
        layout: keepHiddenInGrid(match.layout, saved.layout, missing, new Set()),
      };
    } else {
      const kept = onlyTools(saved.layout, missing);
      if (!kept) continue;
      windows.push({ ...saved, layout: kept });
    }
    for (const tool of missing) shown.add(tool);
  }
  const main = keepHiddenInGrid(next, previous, hidden, shown);
  return { ...main, ...(windows.length > 0 ? { windows } : {}) };
}

/**
 * The arrangement an undocked window had for a stream, with the tools it
 * can't show kept from the one it was given, for the next stream to fill it with.
 */
function windowFill(
  now: SerializedDockview,
  given: SerializedDockview | null,
  items: readonly TabsItem<string>[] = [],
): SerializedDockview {
  if (!given) return now;
  const hidden = toolsIn(given).filter((tool) => !items.some((item) => item.value === tool));
  return hidden.length === 0 ? now : keepHiddenInGrid(now, given, hidden, new Set());
}

function applyToolLayout(api: DockviewApi, layout: unknown, items: TabsItem<string>[]) {
  const fitted = fitToolLayout(layout, items);
  if (!fitted) return null;
  try {
    api.fromJSON(fitted, { reuseExistingPanels: true });
  } catch {
    return null;
  }
  reopenWindows(layout, items);
  return "sessionsDocked" in fitted ? "current" : "legacy";
}

/**
 * Restores the layout every stream shares, or else the saved default. Returns
 * null when neither applies, so the caller builds the built-in arrangement.
 * Applying the default saves nothing.
 */
export function restoreToolLayout(api: DockviewApi, tools: ToolSet, items: TabsItem<string>[]) {
  return (
    applyToolLayout(api, rememberedToolLayout(tools), items) ??
    applyToolLayout(api, defaultToolLayout(tools), items)
  );
}

/**
 * Closes the stream's undocked windows, taking their panels with them, and
 * applies the default if there is one. Returns null without a default, so the
 * caller builds the built-in arrangement. Save the result with
 * `saveResetToolLayout` so every stream opens in it.
 */
export function resetToolLayout(api: DockviewApi, tools: ToolSet, items: TabsItem<string>[]) {
  const main = mainDockOf(api);
  // Emptied windows close themselves (see `WindowDock`).
  for (const dock of allDocks(main).slice(1))
    for (const panel of [...dock.panels]) dock.removePanel(panel);
  return applyToolLayout(main, defaultToolLayout(tools), items);
}

function serialize(api: DockviewApi) {
  // Older layouts had a separate Sessions column. The marker distinguishes those
  // layouts from ones where someone has since closed the Sessions tool.
  const windows = windowsToSave(mainDockOf(api));
  return { ...api.toJSON(), sessionsDocked: true, ...(windows.length > 0 ? { windows } : {}) };
}

/** `hidden`: tools this stream can't show, kept where the shared layout had them. */
export function saveToolLayout(api: DockviewApi, tools: ToolSet, hidden: readonly string[] = []) {
  rememberToolLayout(tools, keepHiddenTools(serialize(api), rememberedToolLayout(tools), hidden));
}

/**
 * Saves what a reset shows as every stream's layout. `restored` is what
 * `resetToolLayout` returned. A default's undocked windows only start opening
 * during the reset, and saving the dock now would leave them and their panels
 * out, so a default with windows is saved as it is. Each window saves again
 * once it has loaded.
 */
export function saveResetToolLayout(
  api: DockviewApi,
  tools: ToolSet,
  restored: ReturnType<typeof resetToolLayout>,
  hidden: readonly string[] = [],
) {
  const fallback = defaultToolLayout(tools);
  if (restored !== null && savedWindows(fallback).length > 0) rememberToolLayout(tools, fallback);
  else saveToolLayout(api, tools, hidden);
}

export function saveDefaultToolLayout(
  api: DockviewApi,
  tools: ToolSet,
  hidden: readonly string[] = [],
) {
  rememberDefaultToolLayout(
    tools,
    keepHiddenTools(serialize(api), defaultToolLayout(tools), hidden),
  );
}

/** Lets a drag cross the native Design view without losing it. */
/** The main window's document and each open undocked window's. */
function appDocuments() {
  return [
    document,
    ...panelWindowList.flatMap((record) => (record.window.closed ? [] : [record.window.document])),
  ];
}

/**
 * While a tab is dragged in this dock, shows where it would land, following
 * Dockview: beside a group, a gap opening there; between tabs, a marked slot.
 */
function showDropsIn(element: HTMLElement) {
  return (
    event: { nativeEvent: DragEvent | PointerEvent } & (
      | { panel: { id: string; group: { element: HTMLElement; panels: readonly unknown[] } } }
      | { group: { element: HTMLElement } }
    ),
  ) => {
    const { nativeEvent } = event;
    if (!isPointerEvent(nativeEvent)) return;
    const view = windowOf(element);
    const source = "panel" in event ? event.panel.group.element : event.group.element;
    const sourceGroup = source.closest<HTMLElement>(".dv-groupview") ?? source;
    addEdgeStrips(element, sourceGroup);
    // A group, or a group's only tab, moves whole: the slots beside it would leave it there.
    const whole = !("panel" in event) || event.panel.group.panels.length === 1;
    if (whole) sourceGroup.setAttribute(MOVING, "");
    for (const doc of appDocuments()) {
      // No text selected across panels while dragging, in any window.
      doc.documentElement.classList.add("dock-dragging");
      doc.getSelection()?.removeAllRanges();
      // Dockview's tab strips follow every pointer drag in the app, testing
      // this window's pointer position against their own window's page. Docks
      // in other windows ignore the pointer, or they'd open tab spaces and
      // commit drops for a drag that isn't theirs.
      if (doc !== element.ownerDocument)
        doc.documentElement.classList.add("dock-drag-from-elsewhere");
    }
    // Dockview hides the dragged tab at once but opens its space with an
    // animation, so the tabs after it would jump left and slide back. Skip
    // animations for the first frames, so nothing moves as a drag starts.
    element.classList.add("dock-drag-start");
    view.requestAnimationFrame(() =>
      view.requestAnimationFrame(() => {
        element.classList.remove("dock-drag-start");
      }),
    );
    // The slot after the last tab is as wide as the dragged tab.
    const tab =
      "panel" in event
        ? element.querySelector(`.dv-tab[data-tab-panel-id="${CSS.escape(event.panel.id)}"]`)
        : null;
    element.style.setProperty("--dock-drag-tab", `${String(tab?.clientWidth ?? 100)}px`);
    let pointer = { x: nativeEvent.clientX, y: nativeEvent.clientY };
    const move = (event: PointerEvent) => {
      pointer = { x: event.clientX, y: event.clientY };
    };
    // Every frame while the drag lasts, not just on moves: the slot between
    // tabs follows Dockview's animation of the space it opens.
    const sync = () => {
      if ("dragElsewhere" in element.ownerDocument.documentElement.dataset) {
        closeGaps(element);
        syncTabSlots(element, null);
      } else {
        const span = spanAtPointer(element.ownerDocument, pointer.x, pointer.y);
        if (span && element.contains(span.dock)) {
          if (span.stays) closeGaps(element);
          else openDockGap(span.dock, span.groups, span.edge, span.size, span.rect);
        } else {
          syncGaps(element, slotOf);
        }
        const under = element.ownerDocument.elementFromPoint(pointer.x, pointer.y);
        syncTabSlots(element, under?.closest(".dv-tabs-container") ?? null);
      }
      frame = view.requestAnimationFrame(sync);
    };
    let frame = view.requestAnimationFrame(sync);
    const finish = () => {
      view.cancelAnimationFrame(frame);
      view.removeEventListener("pointermove", move, true);
      view.removeEventListener("pointerup", finish, true);
      view.removeEventListener("pointercancel", finish, true);
      closeGaps(element);
      removeEdgeStrips(element);
      for (const slot of element.querySelectorAll<HTMLElement>("[data-drop-before]"))
        delete slot.dataset["dropBefore"];
      view.setTimeout(() => {
        // After the drop, which reads it.
        sourceGroup.removeAttribute(MOVING);
        for (const doc of appDocuments()) {
          doc.documentElement.classList.remove("dock-dragging", "dock-drag-from-elsewhere");
          doc.getSelection()?.removeAllRanges();
        }
      }, 0);
      // After Dockview's own 300ms cleanup, unless another drag has started.
      view.setTimeout(() => {
        if (!("dragging" in element.dataset)) clearTabSpaces(element);
      }, 400);
    };
    view.addEventListener("pointermove", move, true);
    view.addEventListener("pointerup", finish, true);
    view.addEventListener("pointercancel", finish, true);
  };
}

function shieldPreviewIn(element: HTMLElement) {
  return ({ nativeEvent }: { nativeEvent: DragEvent | PointerEvent }) => {
    if (!isPointerEvent(nativeEvent)) return;
    // Keep events in this webview while crossing a native preview.
    element.setPointerCapture(nativeEvent.pointerId);
    element.dataset["dragging"] = "";
  };
}

/**
 * Keeps Dockview tab strips from painting half-sliced tabs or trailing slivers
 * next to the overflow menu: snaps leading scroll offsets to whole-tab edges
 * and visually hides partially clipped tabs (which Dockview already lists in
 * its overflow dropdown) without altering layout geometry.
 */
export function watchDockTabOverflow(
  root: HTMLElement,
  api: Pick<
    DockviewApi,
    "onDidLayoutChange" | "onDidActivePanelChange" | "onDidAddPanel" | "onDidRemovePanel"
  >,
): () => void {
  const view = windowOf(root);
  let frame: number | null = null;
  let shouldSnap = false;
  const observed = new Set<HTMLElement>();

  const syncStrip = (strip: HTMLElement, snap: boolean) => {
    const tabs = [...strip.querySelectorAll<HTMLElement>(':scope > .dv-tab[role="tab"]')];
    if ("dragging" in root.dataset) {
      for (const tab of tabs) delete tab.dataset["dockTabClipped"];
      return;
    }
    const clientWidth = strip.clientWidth;
    if (clientWidth <= 0) return;
    const stripRect = strip.getBoundingClientRect();
    const currentScroll = strip.scrollLeft;
    const boxes = tabs.map((tab) => {
      const rect = tab.getBoundingClientRect();
      return {
        left: rect.left - stripRect.left + currentScroll,
        width: rect.width,
        active: tab.getAttribute("aria-selected") === "true",
      };
    });
    if (snap) {
      const target = snapTabScrollLeft(boxes, currentScroll, clientWidth);
      if (Math.abs(target - currentScroll) > 1) strip.scrollLeft = target;
    }
    const clipped = clippedTabIndices(boxes, strip.scrollLeft, clientWidth);
    for (let index = 0; index < tabs.length; index++) {
      const tab = tabs[index];
      if (tab === undefined) continue;
      if (clipped.has(index)) tab.dataset["dockTabClipped"] = "true";
      else delete tab.dataset["dockTabClipped"];
    }
  };

  const resizeObserver =
    typeof view.ResizeObserver === "undefined"
      ? null
      : new view.ResizeObserver(() => {
          schedule(true);
        });

  const mutationObserver =
    typeof view.MutationObserver === "undefined"
      ? null
      : new view.MutationObserver(() => {
          schedule(true);
        });

  const refreshObserved = () => {
    const strips = new Set(root.querySelectorAll<HTMLElement>(".dv-tabs-container"));
    for (const element of observed) {
      if (!strips.has(element)) {
        resizeObserver?.unobserve(element);
        observed.delete(element);
      }
    }
    for (const strip of strips) {
      if (!observed.has(strip)) {
        resizeObserver?.observe(strip);
        mutationObserver?.observe(strip, { childList: true, subtree: true, characterData: true });
        observed.add(strip);
      }
    }
  };

  const syncAll = () => {
    frame = null;
    const snap = shouldSnap;
    shouldSnap = false;
    refreshObserved();
    for (const strip of root.querySelectorAll<HTMLElement>(".dv-tabs-container")) {
      syncStrip(strip, snap);
    }
  };

  const schedule = (snap: boolean) => {
    shouldSnap = shouldSnap || snap;
    if (frame !== null) return;
    frame = view.requestAnimationFrame(syncAll);
  };

  const onScroll = (event: Event) => {
    if (
      event.target instanceof view.HTMLElement &&
      event.target.classList.contains("dv-tabs-container")
    )
      schedule(false);
  };
  const onDragEnd = () => {
    schedule(true);
  };
  root.addEventListener("scroll", onScroll, true);
  root.addEventListener("lostpointercapture", onDragEnd);

  const disposables = [
    api.onDidLayoutChange(() => {
      schedule(true);
    }),
    api.onDidActivePanelChange(() => {
      schedule(true);
    }),
    api.onDidAddPanel(() => {
      schedule(true);
    }),
    api.onDidRemovePanel(() => {
      schedule(true);
    }),
  ];
  schedule(true);

  return () => {
    if (frame !== null) view.cancelAnimationFrame(frame);
    root.removeEventListener("scroll", onScroll, true);
    root.removeEventListener("lostpointercapture", onDragEnd);
    resizeObserver?.disconnect();
    mutationObserver?.disconnect();
    for (const disposable of disposables) disposable.dispose();
  };
}

/** A full dock in an undocked window, drawn into that window's page. */
function WindowDock({
  record,
  main,
  items,
}: {
  record: PanelWindow;
  main: DockviewApi;
  items: TabsItem<string>[];
}) {
  const [dock, setDock] = useState<DockviewApi | null>(null);
  const frame = useRef<HTMLDivElement>(null);
  // The arrangement this stream was given and the tools it had then, so tools
  // it can't show stay in the window for the next stream.
  const given = useRef<{ layout: SerializedDockview; items: TabsItem<string>[] } | null>(null);
  // Registered in an effect, not in onReady, so React's development
  // double mount (cleanup, then mount again) leaves it registered.
  useEffect(() => {
    if (!dock) return;
    let docks = windowDocks.get(main.id);
    if (!docks) {
      docks = new Map();
      windowDocks.set(main.id, docks);
    }
    docks.set(record.label, dock);
    mainDocks.set(dock.id, main);
    dockDocuments.set(dock.id, record.window.document);
    // The main window may have saved as its panels moved here, before this
    // window was registered and could be saved with it. Save it again.
    if (!record.leaving) windowLayoutChanged(main);
    return () => {
      windowDocks.get(main.id)?.delete(record.label);
      mainDocks.delete(dock.id);
      dockDocuments.delete(dock.id);
    };
  }, [dock, main, record]);
  // Remembers the arrangement when the stream closes, for the next one. A
  // layout effect's cleanup runs before Dockview takes its panels down.
  useLayoutEffect(() => {
    if (!dock) return;
    // Set as the dock loaded, before this runs.
    const restored = given.current;
    return () => {
      // A move still waiting to be saved belongs to this stream's layout.
      flushPanelWindowPlaceSave(record.label);
      // Dockview takes the panels down next: not a change to save.
      record.leaving = true;
      if (dock.panels.length > 0)
        record.fill = {
          layout: windowFill(dock.toJSON(), restored?.layout ?? null, restored?.items),
        };
    };
  }, [dock, record]);
  // Dockview watches its size from this window, which misses another
  // window's resizes, so lay it out again when its own window changes size.
  // It fills the window below the title bar. Where that is comes from the
  // copied style sheets, which a built app links and so may still be loading
  // here: the frame changes size once they apply, so fit again when it does.
  // The observer comes from the window itself, which draws the frame.
  useEffect(() => {
    if (!dock) return;
    const view = record.window;
    const fit = () => {
      const below = frame.current?.getBoundingClientRect().top ?? 0;
      dock.layout(view.innerWidth, view.innerHeight - below, true);
    };
    view.addEventListener("resize", fit);
    // Not every environment has a ResizeObserver (tests), so it may be missing.
    const target = frame.current;
    let observer: ResizeObserver | null = null;
    if (target) {
      const frameView = windowOf(target);
      if (typeof frameView.ResizeObserver !== "undefined") {
        observer = new frameView.ResizeObserver(fit);
        observer.observe(target);
      }
    }
    fit();
    return () => {
      view.removeEventListener("resize", fit);
      observer?.disconnect();
    };
  }, [dock, record.window]);
  useEffect(() => {
    if (!dock || !frame.current) return;
    return watchDockTabOverflow(frame.current, dock);
  }, [dock]);
  return createPortal(
    <div
      ref={frame}
      className="stream-tool-dock stream-tool-window"
      onLostPointerCapture={(event) => {
        delete event.currentTarget.dataset["dragging"];
      }}
    >
      <DockviewReact
        theme={streamTheme}
        components={components}
        tabComponents={tabComponents}
        disableFloatingGroups
        dndStrategy="pointer"
        dropPositionResolver={dropPositions}
        onReady={({ api: dock }) => {
          setDock(dock);
          if (frame.current) {
            const shield = shieldPreviewIn(frame.current);
            dock.onWillDragPanel(shield);
            dock.onWillDragGroup(shield);
            const gaps = showDropsIn(frame.current);
            dock.onWillDragPanel(gaps);
            dock.onWillDragGroup(gaps);
          }
          followDragsOut(dock, panelWindowActions);
          dock.onWillShowOverlay(noRowAbove);
          slotDrops(dock);
          const { fill } = record;
          if ("layout" in fill) {
            given.current = { layout: fill.layout, items };
            restoreWindowLayout(main, dock, fill.layout, items);
          } else {
            // From the main window, or another of this stream's windows.
            const from = allDocks(main).find((candidate) => sameDock(candidate, fill.from)) ?? main;
            movePanel(from, dock, fill.first);
          }
          dock.onDidRemovePanel(() => {
            if (dock.panels.length === 0) closePanelWindow(record.label);
          });
          dock.onDidLayoutChange(() => {
            if (!record.leaving) windowLayoutChanged(main);
          });
          // A window that moved or changed size: saved again. The app
          // reports moves; the page itself reports size changes.
          const placed = () => {
            if (!record.leaving) windowLayoutChanged(main);
          };
          panelWindowMoveListeners.set(record.label, placed);
          record.window.addEventListener("resize", () => {
            savePanelWindowPlaceSoon(record.label);
          });
          // Where it opened, for a save before it's moved.
          notePanelWindowPlace(record.label);
          // This stream has nothing for the window.
          if (dock.panels.length === 0) closePanelWindow(record.label);
        }}
      />
    </div>,
    record.container,
  );
}

export function StreamToolDock({
  items,
  panels,
  endActions,
  onReady,
}: {
  items: TabsItem<string>[];
  panels: Record<string, ReactNode>;
  endActions: ReactNode;
  onReady: (api: DockviewApi) => void;
}) {
  const dock = useRef<HTMLDivElement>(null);
  const [main, setMain] = useState<DockviewApi | null>(null);
  const panelWindows = useSyncExternalStore(subscribePanelWindows, () => panelWindowList);

  // The windows show this stream while it's open.
  useEffect(() => {
    if (!main) return;
    panelWindowOwner = main;
    return () => {
      if (panelWindowOwner === main) panelWindowOwner = null;
      windowDocks.delete(main.id);
      dockDocuments.delete(main.id);
    };
  }, [main]);

  useEffect(() => {
    if (!main || !dock.current) return;
    return watchDockTabOverflow(dock.current, main);
  }, [main]);

  return (
    <Tools.Provider value={{ items, panels, endActions, windows: panelWindowActions }}>
      <div
        ref={dock}
        className="stream-tool-dock"
        onLostPointerCapture={(event) => {
          delete event.currentTarget.dataset["dragging"];
        }}
      >
        <DockviewReact
          theme={streamTheme}
          components={components}
          tabComponents={tabComponents}
          rightHeaderActionsComponent={HeaderEnd}
          disableFloatingGroups
          dndStrategy="pointer"
          dropPositionResolver={dropPositions}
          onReady={({ api }) => {
            dockDocuments.set(api.id, document);
            if (dock.current) {
              const shield = shieldPreviewIn(dock.current);
              api.onWillDragPanel(shield);
              api.onWillDragGroup(shield);
              const gaps = showDropsIn(dock.current);
              api.onWillDragPanel(gaps);
              api.onWillDragGroup(gaps);
            }
            followDragsOut(api, panelWindowActions);
            api.onWillShowOverlay(noRowAbove);
            slotDrops(api);
            setMain(api);
            onReady(api);
          }}
        />
      </div>
      {main &&
        panelWindows.map((record) => (
          <WindowDock key={record.label} record={record} main={main} items={items} />
        ))}
    </Tools.Provider>
  );
}

function buildToolMenu(
  api: DockviewApi | undefined,
  items: TabsItem<string>[],
  onSaveDefault: () => void,
  onReset: () => void,
): { entries: ToolMenuEntry[]; actions: Map<string, () => void> } {
  const entries: ToolMenuEntry[] = [];
  const actions = new Map<string, () => void>();
  const addItem = (id: string, label: string, onSelect: () => void) => {
    entries.push({ type: "item", id, label });
    actions.set(id, onSelect);
  };

  if (api) {
    for (const [open, label] of [
      [true, "Open panels"],
      [false, "Hidden panels"],
    ] as const) {
      const matching = items.filter((item) => Boolean(findPanel(api, item.value)) === open);
      if (!matching.length) continue;
      if (entries.length) entries.push({ type: "separator" });
      entries.push({ type: "heading", label });
      for (const item of matching) {
        addItem(`tool:${item.value}`, item.label, () => {
          revealTool(api, item);
        });
      }
    }

    const panel = api.activePanel;
    if (panel) {
      const group = panel.group;
      const index = group.panels.indexOf(panel);
      const addMove = (
        id: string,
        label: string,
        options: Parameters<typeof panel.api.moveTo>[0],
      ) => {
        addItem(id, label, () => {
          panel.api.moveTo(options);
        });
      };
      entries.push({ type: "separator" }, { type: "heading", label: `Arrange ${panel.title}` });
      if (index > 0) addMove("arrange:move-left", "Move tab left", { group, index: index - 1 });
      if (index < group.panels.length - 1)
        addMove("arrange:move-right", "Move tab right", { group, index: index + 1 });
      if (group.panels.length > 1) {
        addMove("arrange:split-right", "Split right", { group, position: "right" });
        addMove("arrange:split-below", "Split below", { group, position: "bottom" });
      }
      for (const target of api.groups) {
        if (target !== group && target.activePanel)
          addMove(
            `arrange:move-group:${target.id}`,
            `Move to group with ${target.activePanel.title}`,
            { group: target },
          );
      }
      if (api.groups.length > 1) {
        for (const [id, label, axis, delta] of [
          ["arrange:widen", "Widen group", "width", 64],
          ["arrange:narrow", "Narrow group", "width", -64],
          ["arrange:taller", "Increase group height", "height", 64],
          ["arrange:shorter", "Decrease group height", "height", -64],
        ] as const) {
          addItem(id, label, () => {
            group.api.setSize({ [axis]: group.api[axis] + delta });
          });
        }
      }
      addItem("arrange:close", `Hide ${panel.title}`, () => {
        panel.api.close();
      });
    }
    entries.push({ type: "separator" }, { type: "heading", label: "Layout" });
    addItem("layout:save-default", "Save layout as default", onSaveDefault);
    addItem("layout:reset", "Reset layout", onReset);
  }
  return { entries, actions };
}

/** Keeps the app's native View menu in sync with the open stream's dock. */
function useToolMenu({
  api,
  items,
  onSaveDefault,
  onReset,
}: {
  api: DockviewApi | undefined;
  items: TabsItem<string>[];
  onSaveDefault: () => void;
  onReset: () => void;
}) {
  const { entries, actions } = buildToolMenu(api, items, onSaveDefault, onReset);
  const ownerRef = useRef<ToolMenuOwner>({ entries: [], actions: new Map() });
  const serialized = JSON.stringify(entries);

  useEffect(() => addToolMenuOwner(ownerRef.current), []);

  useEffect(() => {
    ownerRef.current.entries = entries;
    ownerRef.current.actions = actions;
    syncActiveToolMenu();
  }, [serialized, entries, actions]);
}

export function ToolMenu(props: Parameters<typeof useToolMenu>[0]) {
  useToolMenu(props);
  return null;
}
