import { readStored, writeStored } from "../storage";
import type { Rect } from "./fit";

export type DockPlacement = "left" | "right" | "top" | "bottom";
export type DockPreference = "auto" | DockPlacement;
export type DockAxis = "width" | "height";

/** Pane width at or above which details dock beside the graph by default. */
const SIDE_DOCK_MIN_WIDTH = 760;
export const MIN_DOCK_WIDTH = 260;
export const MIN_DOCK_HEIGHT = 120;
/** Room the canvas keeps beside or above a resized dock. */
const MIN_CANVAS_WIDTH = 320;
const MIN_CANVAS_HEIGHT = 160;

const PLACEMENT_KEY = "mergetray.workflowDockPlacement";
const COLLAPSED_KEY = "mergetray.workflowDockCollapsed";
const SIZE_KEYS: Record<DockAxis, string> = {
  width: "mergetray.workflowDockWidth",
  height: "mergetray.workflowDockHeight",
};

const CYCLE: Record<DockPlacement, DockPlacement> = {
  top: "right",
  right: "bottom",
  bottom: "left",
  left: "top",
};

export function autoDockPlacement(width: number): DockPlacement {
  return width >= SIDE_DOCK_MIN_WIDTH ? "right" : "top";
}

export function resolveDockPlacement(preference: DockPreference, width: number): DockPlacement {
  return preference === "auto" ? autoDockPlacement(width) : preference;
}

/** The position after `placement`, going clockwise: top, right, bottom, left. */
export function nextDockPlacement(placement: DockPlacement): DockPlacement {
  return CYCLE[placement];
}

/**
 * Moves to the next position. Landing on what the current width would choose
 * automatically restores adaptive mode.
 */
export function cycleDockPreference(preference: DockPreference, width: number): DockPreference {
  const next = nextDockPlacement(resolveDockPlacement(preference, width));
  return next === autoDockPlacement(width) ? "auto" : next;
}

/** Sides resize their width; top and bottom their height. */
export function dockAxis(placement: DockPlacement): DockAxis {
  return placement === "left" || placement === "right" ? "width" : "height";
}

export function minDockSize(axis: DockAxis): number {
  return axis === "width" ? MIN_DOCK_WIDTH : MIN_DOCK_HEIGHT;
}

/** The largest dock that leaves the canvas room in `pane`, but never under the minimum. */
export function maxDockSize(axis: DockAxis, pane: number): number {
  const room = axis === "width" ? MIN_CANVAS_WIDTH : MIN_CANVAS_HEIGHT;
  return Math.round(Math.max(minDockSize(axis), pane - room));
}

/** Keeps a dock size above its minimum while leaving the canvas room in `pane`. */
export function clampDockSize(size: number, axis: DockAxis, pane: number): number {
  return Math.round(Math.max(minDockSize(axis), Math.min(size, maxDockSize(axis, pane))));
}

/**
 * The stored size fitted to the pane it's shown in, so a size saved in a
 * larger pane doesn't crowd out the canvas. Null keeps the default size; an
 * unmeasured pane (0) shows the stored size until it's measured.
 */
export function shownDockSize(size: number | null, axis: DockAxis, pane: number): number | null {
  if (size === null || pane <= 0) return size;
  return clampDockSize(size, axis, pane);
}

export function parseDockPreference(stored: string | null): DockPreference {
  if (stored === "side") return "right";
  return stored === "left" || stored === "right" || stored === "top" || stored === "bottom"
    ? stored
    : "auto";
}

export function readDockPreference(): DockPreference {
  return parseDockPreference(readStored(PLACEMENT_KEY));
}

export function writeDockPreference(preference: DockPreference): void {
  writeStored(PLACEMENT_KEY, preference === "auto" ? "" : preference);
}

export function parseDockSize(stored: string | null): number | null {
  if (stored === null || stored === "") return null;
  const size = Number(stored);
  return Number.isFinite(size) && size > 0 ? size : null;
}

export function readDockSize(axis: DockAxis): number | null {
  return parseDockSize(readStored(SIZE_KEYS[axis]));
}

/** Null forgets the size, returning to the default. */
export function writeDockSize(axis: DockAxis, size: number | null): void {
  writeStored(SIZE_KEYS[axis], size === null ? "" : String(size));
}

export function readDockCollapsed(): boolean {
  return readStored(COLLAPSED_KEY) === "true";
}

export function writeDockCollapsed(collapsed: boolean): void {
  writeStored(COLLAPSED_KEY, collapsed ? "true" : "false");
}

const STEP_ZOOM = 0.85;
const STEP_MIN_ZOOM = 0.3;
const STEP_MARGIN_X = 24;
const STEP_TOP_MARGIN = 28;

/**
 * Combines a focused step with its immediate forward targets horizontally so
 * side branches (such as "Finish with findings") stay visible instead of
 * clipping past the canvas edge.
 */
export function stepFrameBounds(step: Rect, neighbors: readonly Rect[]): Rect {
  let left = step.x;
  let right = step.x + step.width;
  for (const neighbor of neighbors) {
    // Ignore loop-back edges pointing to steps far above the current step.
    if (neighbor.y < step.y - 20) continue;
    left = Math.min(left, neighbor.x);
    right = Math.max(right, neighbor.x + neighbor.width);
  }
  return { x: left, y: step.y, width: right - left, height: step.height };
}

/**
 * Computes the React Flow center and zoom that frame `node` inside an
 * unobstructed canvas, keeping it horizontally centered and clear of the top
 * edge even in shorter top-docked panes.
 */
export function frameStep(
  node: Rect,
  canvas: Pick<Rect, "width" | "height">,
  top: boolean,
): { x: number; y: number; zoom: number } {
  const fitWidthZoom = node.width > 0 ? (canvas.width - STEP_MARGIN_X * 2) / node.width : STEP_ZOOM;
  const zoom = Math.min(STEP_ZOOM, Math.max(STEP_MIN_ZOOM, fitWidthZoom));
  const nodeScreenHeight = node.height * zoom;
  const centerX = node.x + node.width / 2;
  const desiredTop = top
    ? Math.min(48, Math.max(STEP_TOP_MARGIN, canvas.height * 0.08))
    : Math.max(STEP_TOP_MARGIN, canvas.height / 3 - nodeScreenHeight / 2);
  const maxTop = Math.max(STEP_TOP_MARGIN, canvas.height - nodeScreenHeight - STEP_TOP_MARGIN);
  const screenTop = Math.min(desiredTop, maxTop);
  const centerY = node.y + (canvas.height / 2 - screenTop) / zoom;
  return { x: centerX, y: centerY, zoom };
}
