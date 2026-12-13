import type { PositionResolverArgs, PositionResolverResult } from "dockview-react";

/**
 * Where a panel dragged in from another window lands in a group: in the
 * group, or beside it on the side whose edge the pointer is near.
 */
export type DropZone = "within" | "left" | "right" | "top" | "bottom";

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** How far down a group, as a share of its height, a new row below starts. */
const ROW_BELOW = 0.5;

/**
 * Where a panel dragged over a group (not its tab bar) lands: within the
 * gap's width of a side, a new column; from halfway down, a new row below;
 * never a row above. Its middle takes nothing: a tab joins a group through
 * the group's tab bar.
 */
export function dropZone(box: Box, x: number, y: number): DropZone | null {
  const side = gapSize(box.width);
  if (x < box.left + side) return "left";
  if (x > box.left + box.width - side) return "right";
  if (y > box.top + box.height * ROW_BELOW) return "bottom";
  return null;
}

/** The part of the group a panel dropped in `zone` would take. */
export function zoneBox(box: Box, zone: DropZone): Box {
  const halfWidth = box.width / 2;
  const halfHeight = box.height / 2;
  switch (zone) {
    case "within":
      return box;
    case "left":
      return { ...box, width: halfWidth };
    case "right":
      return { ...box, left: box.left + halfWidth, width: halfWidth };
    case "top":
      return { ...box, height: halfHeight };
    case "bottom":
      return { ...box, top: box.top + halfHeight, height: halfHeight };
  }
}

export type Edge = Exclude<DropZone, "within">;

/** How wide a gap opens beside a group for a new column or row: 100px at most. */
export function gapSize(length: number): number {
  return Math.min(100, Math.round(length / 3));
}

/** The edge Dockview's drop overlay is on, from its classes; null in the middle. */
export function overlayEdge(className: string): Edge | null {
  const classes = className.split(/\s+/);
  for (const edge of ["left", "right", "top", "bottom"] as const)
    if (classes.includes(`dv-drop-target-${edge}`)) return edge;
  return null;
}

/** Dockview's drop over a group, resolved as `dropZone` does: nothing in the middle. */
export function columnFirst({
  x,
  y,
  width,
  height,
  zones,
}: Pick<
  PositionResolverArgs,
  "x" | "y" | "width" | "height" | "zones"
>): PositionResolverResult | null {
  const zone = dropZone({ left: 0, top: 0, width, height }, x, y);
  return zone && zone !== "within" && zones.has(zone) ? { position: zone } : null;
}

/** The part of a gap nearest its line, in px, that spans the whole dock. */
const OUTER = 40;

const NEAR = 1;

const end = (box: Box, edge: Edge) =>
  ({
    left: box.left,
    right: box.left + box.width,
    top: box.top,
    bottom: box.top + box.height,
  })[edge];

const opposite = { left: "right", right: "left", top: "bottom", bottom: "top" } as const;

const near = (a: number, b: number) => Math.abs(a - b) <= NEAR;

/** Whether `a` and `b` cover the same stretch along a line at `edge`. */
const level = (a: Box, b: Box, edge: Edge) =>
  edge === "left" || edge === "right"
    ? near(a.top, b.top) && near(a.height, b.height)
    : near(a.left, b.left) && near(a.width, b.width);

/** The group across `edge` of `groups[index]` that shares that edge whole. */
function across(groups: readonly Box[], index: number, edge: Edge) {
  const group = groups[index];
  if (!group) return -1;
  return groups.findIndex(
    (other, at) =>
      at !== index &&
      level(group, other, edge) &&
      near(end(other, opposite[edge]), end(group, edge)),
  );
}

/**
 * The one slot a drop at `edge` of `groups[index]` makes. A line between two
 * groups that share it whole is one slot, named by the group before it (left
 * or above), whichever side the pointer is on. Null when `source`, the index
 * of a group moving whole, lies on either side of it: the drop would leave
 * it where it is.
 */
export function slotAt(
  groups: readonly Box[],
  index: number,
  edge: Edge,
  source?: number,
): { index: number; edge: Edge } | null {
  const before = edge === "left" || edge === "top" ? across(groups, index, edge) : -1;
  const slot = before === -1 ? { index, edge } : { index: before, edge: opposite[edge] };
  if (source === undefined) return slot;
  if (slot.index === source || across(groups, slot.index, slot.edge) === source) return null;
  return slot;
}

/**
 * A drop at `edge` of `groups[index]` that makes a new column (or row) the
 * dock's full length. That edge has to lie on a line that runs the dock's
 * full length (its own edge, or one between columns), and the pointer at
 * (`x`, `y`) be within the gap's part nearest that line. A line between
 * columns is one slot from either side, named by the groups before it:
 * `edge` and `along`, the groups whose gaps open. `rect` is the space the
 * new column takes, `size` px across. It `stays` when `source`, the index of
 * a group moving whole, is a column the dock's full length beside the line:
 * the drop would leave it where it is.
 */
export function spanAt(
  dock: Box,
  groups: readonly Box[],
  index: number,
  pointerEdge: Edge,
  x: number,
  y: number,
  size: number,
  source?: number,
) {
  const group = groups[index];
  if (!group) return null;
  const line = end(group, pointerEdge);
  const vertical = pointerEdge === "left" || pointerEdge === "right";
  const crosses = (box: Box) =>
    vertical
      ? box.left < line - NEAR && box.left + box.width > line + NEAR
      : box.top < line - NEAR && box.top + box.height > line + NEAR;
  if (groups.some(crosses)) return null;
  const depth = { left: x - line, right: line - x, top: y - line, bottom: line - y }[pointerEdge];
  if (depth >= OUTER) return null;
  const outer = near(end(dock, pointerEdge), line);
  const edge =
    !outer && (pointerEdge === "left" || pointerEdge === "top")
      ? opposite[pointerEdge]
      : pointerEdge;
  const along = groups.flatMap((box, at) => (near(end(box, edge), line) ? [at] : []));
  const rect = vertical
    ? {
        left: edge === "left" ? line : line - size,
        top: dock.top,
        width: size,
        height: dock.height,
      }
    : {
        left: dock.left,
        top: edge === "top" ? line : line - size,
        width: dock.width,
        height: size,
      };
  const moving = source === undefined ? undefined : groups[source];
  const stays =
    moving !== undefined &&
    (near(end(moving, edge), line) || near(end(moving, opposite[edge]), line)) &&
    (vertical
      ? near(moving.top, dock.top) && near(moving.height, dock.height)
      : near(moving.left, dock.left) && near(moving.width, dock.width));
  return { edge, outer, along, rect, stays };
}
