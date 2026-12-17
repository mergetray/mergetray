export const FAB_SIZE = 60;
export const VIEWPORT_MARGIN = 16;
export const FLYOUT_GAP = 12;

export const DEFAULT_FLYOUT_SIZE: Size = { width: 460, height: 700 };
export const MIN_FLYOUT_SIZE: Size = { width: 320, height: 340 };

export interface Point {
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export type ResizeHandle = "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

export interface FlyoutBox {
  left: number;
  top: number;
  width: number;
  height: number;
  placement: "above" | "below";
  horizontalAlign: "left" | "right";
}

function clamp(value: number, min: number, max: number): number {
  if (max < min) return min;
  return Math.min(Math.max(value, min), max);
}

/** Default bottom-left anchor for the Oracle floating action button. */
export function defaultFabPosition(viewport: Size): Point {
  return {
    x: VIEWPORT_MARGIN,
    y: Math.max(VIEWPORT_MARGIN, viewport.height - FAB_SIZE - VIEWPORT_MARGIN),
  };
}

/** Keeps the floating button reachable inside the current viewport. */
export function clampFabPosition(point: Point, viewport: Size): Point {
  return {
    x: clamp(point.x, VIEWPORT_MARGIN, viewport.width - FAB_SIZE - VIEWPORT_MARGIN),
    y: clamp(point.y, VIEWPORT_MARGIN, viewport.height - FAB_SIZE - VIEWPORT_MARGIN),
  };
}

/** Computes the next preferred flyout size while dragging an edge or corner handle. */
export function resizeFlyout(
  start: Size,
  handle: ResizeHandle,
  delta: Point,
  viewport: Size,
): Size {
  const maxWidth = Math.max(MIN_FLYOUT_SIZE.width, viewport.width - VIEWPORT_MARGIN * 2);
  const maxHeight = Math.max(MIN_FLYOUT_SIZE.height, viewport.height - VIEWPORT_MARGIN * 2);

  let width = start.width;
  if (handle.includes("e")) width = start.width + delta.x;
  else if (handle.includes("w")) width = start.width - delta.x;

  let height = start.height;
  if (handle.includes("s")) height = start.height + delta.y;
  else if (handle.includes("n")) height = start.height - delta.y;

  return {
    width: Math.round(clamp(width, MIN_FLYOUT_SIZE.width, maxWidth)),
    height: Math.round(clamp(height, MIN_FLYOUT_SIZE.height, maxHeight)),
  };
}

/**
 * Anchors the Oracle flyout beside the floating button without leaving the viewport.
 * Opens above when the button sits in the lower half, below in the upper half.
 */
export function flyoutGeometry(fab: Point, viewport: Size, preferred: Size): FlyoutBox {
  const maxWidth = Math.max(280, viewport.width - VIEWPORT_MARGIN * 2);
  const width = Math.min(preferred.width, maxWidth);

  const spaceAbove = fab.y - VIEWPORT_MARGIN - FLYOUT_GAP;
  const spaceBelow = viewport.height - (fab.y + FAB_SIZE) - VIEWPORT_MARGIN - FLYOUT_GAP;
  const placement: "above" | "below" = spaceAbove >= spaceBelow ? "above" : "below";

  const availableHeight = placement === "above" ? spaceAbove : spaceBelow;
  const fallbackMaxHeight = Math.max(240, viewport.height - VIEWPORT_MARGIN * 2);
  const height = Math.min(
    preferred.height,
    Math.max(240, Math.min(availableHeight, fallbackMaxHeight)),
  );

  const rawTop =
    placement === "above" ? fab.y - FLYOUT_GAP - height : fab.y + FAB_SIZE + FLYOUT_GAP;
  const top = clamp(rawTop, VIEWPORT_MARGIN, viewport.height - VIEWPORT_MARGIN - height);

  const fabCenterX = fab.x + FAB_SIZE / 2;
  const horizontalAlign: "left" | "right" = fabCenterX <= viewport.width / 2 ? "left" : "right";
  const rawLeft = horizontalAlign === "left" ? fab.x : fab.x + FAB_SIZE - width;
  const left = clamp(rawLeft, VIEWPORT_MARGIN, viewport.width - VIEWPORT_MARGIN - width);

  return { left, top, width, height, placement, horizontalAlign };
}
