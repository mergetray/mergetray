/**
 * Dingus docked at the window's left or right edge, outside the sidebar and the streams. A
 * convenience only: it lives in browser storage and falls back to floating.
 */
import { MAX_SIDEBAR_WIDTH, clampSidebarWidth } from "./sidebarWidth";
import { forgetStored, readStored, writeStored } from "./storage";

const SIDE_KEY = "mergetray.oracleDock";
const WIDTH_KEY = "mergetray.oracleDockWidth";
const CLOSED_KEY = "mergetray.oracleDockClosed";

export type DockSide = "left" | "right";

export const DEFAULT_DOCK_WIDTH = 400;
/** Wide enough for the row of controls beside Dingus. */
export const MIN_DOCK_WIDTH = 360;
const MAX_DOCK_WIDTH = 720;
/** What the dock leaves for the app, besides the sidebar. */
const MIN_MAIN_WIDTH = 400;
/** What the sidebar leaves for the view, when even the narrowest dock is a squeeze. */
const LEAST_MAIN_WIDTH = 320;

/** The widest the dock can be in this window, never below its minimum. */
export function maxDockWidth(windowWidth: number, sidebarWidth: number): number {
  return Math.max(
    MIN_DOCK_WIDTH,
    Math.min(MAX_DOCK_WIDTH, windowWidth - sidebarWidth - MIN_MAIN_WIDTH),
  );
}

/** The widest the sidebar can be beside an open dock: it narrows before the view gets unusable. */
export function maxSidebarWidth(windowWidth: number, dockWidth: number): number {
  return Math.min(MAX_SIDEBAR_WIDTH, clampSidebarWidth(windowWidth - dockWidth - LEAST_MAIN_WIDTH));
}

export function loadDock(): { side: DockSide | null; width: number; open: boolean } {
  const saved = readStored(SIDE_KEY);
  const side = saved === "left" || saved === "right" ? saved : null;
  const width = Number(readStored(WIDTH_KEY) ?? DEFAULT_DOCK_WIDTH);
  return {
    side,
    width: Number.isFinite(width)
      ? Math.round(Math.min(MAX_DOCK_WIDTH, Math.max(MIN_DOCK_WIDTH, width)))
      : DEFAULT_DOCK_WIDTH,
    open: side !== null && readStored(CLOSED_KEY) !== "true",
  };
}

export function saveDockSide(side: DockSide | null): void {
  if (side === null) forgetStored(SIDE_KEY);
  else writeStored(SIDE_KEY, side);
}

export function saveDockWidth(width: number): void {
  writeStored(WIDTH_KEY, String(width));
}

/** Whether a docked chat comes back open after a restart. */
export function saveDockOpen(open: boolean): void {
  if (open) forgetStored(CLOSED_KEY);
  else writeStored(CLOSED_KEY, "true");
}
