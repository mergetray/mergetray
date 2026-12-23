export const FAB_SIZE = 60;
export const VIEWPORT_MARGIN = 16;
export const FLYOUT_GAP = 12;
/** How decisively another corner must win before Dingus hops, so pointer jitter can't flip him. */
const HOP_MARGIN = 8;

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

/** A span of window positions along one axis. */
interface Range {
  min: number;
  max: number;
}

/**
 * Whether to swap to the other side of an axis: only when it gets the window closer to the
 * target. Sides that overlap already leave room before swapping back; the rest need a margin.
 */
function shouldHop(target: number, current: Range, other: Range): boolean {
  const miss = (range: Range) => Math.abs(target - clamp(target, range.min, range.max));
  const overlap = Math.min(current.max, other.max) - Math.max(current.min, other.min);
  return miss(current) - miss(other) > clamp(HOP_MARGIN - overlap, 0, HOP_MARGIN);
}

/**
 * Finds the button position that puts the flyout at `start` + `delta`, or as near as fits.
 * The inverse of `flyoutGeometry`: the button stays on `current`'s corner of the window, and hops
 * to another when that gets the window closer. The axes are independent, so each picks its side.
 */
export function moveFlyout(
  start: FlyoutBox,
  delta: Point,
  current: Pick<FlyoutBox, "placement" | "horizontalAlign">,
  viewport: Size,
): Point {
  const { width, height } = start;
  const target = { x: start.left + delta.x, y: start.top + delta.y };

  // The button's coordinates where `flyoutGeometry` changes sides.
  const middle = { x: (viewport.width - FAB_SIZE) / 2, y: (viewport.height - FAB_SIZE) / 2 };
  const last = clampFabPosition({ x: Infinity, y: Infinity }, viewport);

  // From the window's top or left edge to the button's, on each side.
  const offset = {
    above: height + FLYOUT_GAP,
    below: -(FAB_SIZE + FLYOUT_GAP),
    left: 0,
    right: width - FAB_SIZE,
  };

  // Where the window can go with the button on each side, in its half, and both on screen.
  // If a cramped viewport leaves no such place, `clamp` falls back to `min`.
  const above = {
    min: Math.min(Math.max(middle.y, VIEWPORT_MARGIN + offset.above), last.y) - offset.above,
    max: last.y - offset.above,
  };
  const below = {
    min: VIEWPORT_MARGIN - offset.below,
    max: Math.min(
      Math.ceil(middle.y) - 1 - offset.below,
      viewport.height - VIEWPORT_MARGIN - height,
    ),
  };
  const left = {
    min: VIEWPORT_MARGIN,
    max: Math.min(middle.x, viewport.width - VIEWPORT_MARGIN - width),
  };
  const right = {
    min: Math.max(Math.floor(middle.x) + 1 - offset.right, VIEWPORT_MARGIN),
    max: last.x - offset.right,
  };

  const vertical = { above, below };
  const otherPlacement = current.placement === "above" ? "below" : "above";
  const placement = shouldHop(target.y, vertical[current.placement], vertical[otherPlacement])
    ? otherPlacement
    : current.placement;

  const horizontal = { left, right };
  const otherAlign = current.horizontalAlign === "left" ? "right" : "left";
  const align = shouldHop(target.x, horizontal[current.horizontalAlign], horizontal[otherAlign])
    ? otherAlign
    : current.horizontalAlign;

  return {
    x: clamp(target.x, horizontal[align].min, horizontal[align].max) + offset[align],
    y: clamp(target.y, vertical[placement].min, vertical[placement].max) + offset[placement],
  };
}
