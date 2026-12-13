/**
 * The sidebar's width, which the person sets by dragging its edge, and
 * whether it's shown (⌘B hides it entirely). A
 * convenience only: it lives in browser storage and silently falls back to
 * the default if storage is unavailable.
 */
import { readStored, writeStored } from "./storage";

const STORAGE_KEY = "mergetray.sidebarWidth";

export const DEFAULT_SIDEBAR_WIDTH = 264;
export const MIN_SIDEBAR_WIDTH = 208;
export const MAX_SIDEBAR_WIDTH = 560;

/** Keeps a width in range, whole pixels. Anything unreadable is the default. */
export function clampSidebarWidth(width: number, maxWidth = MAX_SIDEBAR_WIDTH): number {
  if (!Number.isFinite(width)) return DEFAULT_SIDEBAR_WIDTH;
  return Math.round(Math.max(MIN_SIDEBAR_WIDTH, Math.min(maxWidth, width)));
}

export function loadSidebarWidth(): number {
  const raw = readStored(STORAGE_KEY);
  return raw === null ? DEFAULT_SIDEBAR_WIDTH : clampSidebarWidth(Number(raw));
}

const OPEN_KEY = "mergetray.sidebar";

export function loadSidebarOpen(): boolean {
  return readStored(OPEN_KEY) !== "hidden";
}

export function saveSidebarOpen(open: boolean): void {
  writeStored(OPEN_KEY, open ? "shown" : "hidden");
}

export function saveSidebarWidth(width: number): void {
  writeStored(STORAGE_KEY, String(width));
}
