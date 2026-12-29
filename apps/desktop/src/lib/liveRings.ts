import type { InboxGroup } from "../bindings/InboxGroup";

/**
 * Happening now's rings, sized to the card: the outermost reaches the card's
 * edges, the bands between rings share the room by how much each holds, and
 * a crowded Needs you ring grows until its labels have space.
 *
 * A ring sits at a fraction `t` of the way from the hub's edge to the card's
 * edge, on each axis, so the ovals take the card's own aspect ratio.
 */

export const HUB_RADIUS = 15;
/** Where the rings begin: just outside the hub. */
export const HUB_INNER = HUB_RADIUS + 10;

/** The label line height a stack of labels down a ring's side needs. */
const LABEL_PITCH = 17;
/** The inner ring stays under this, so the outer rings keep their bands. */
const MAX_INNER = 0.6;

export interface Extent {
  x: number;
  y: number;
}

/** How far the rings may reach from the centre, per axis, leaving an edge for labels. */
export function ringExtent(width: number, height: number, detailed: boolean): Extent {
  // The full view labels every stream and titles each ring above or below it.
  const padX = detailed ? 64 : 24;
  const padY = detailed ? 40 : 16;
  const least = HUB_INNER + 48;
  return { x: Math.max(least, width / 2 - padX), y: Math.max(least, height / 2 - padY) };
}

/** Each ring's fraction of the way out, from how many streams each holds. */
export function ringFractions(
  counts: Readonly<Record<InboxGroup, number>>,
  extent: Extent,
): Record<InboxGroup, number> {
  const n = counts.needs_you;
  // Labels stack down each side of the ring, about ry · 2π/n apart.
  const labelsNeed = (LABEL_PITCH * n) / (2 * Math.PI) + 6;
  const forLabels = (labelsNeed - HUB_INNER) / Math.max(1, extent.y - HUB_INNER);
  const inner = Math.min(MAX_INNER, Math.max(0.28 + 0.022 * Math.min(n, 15), forLabels));

  // The rest share what's left, a fuller ring taking a wider band. Idle is
  // dust and takes a thin one, and none at all when there is none.
  const weight = (count: number) => 1 + Math.min(count, 12) / 12;
  const bands: [InboxGroup, number][] = [
    ["working", weight(counts.working)],
    ["waiting", weight(counts.waiting)],
  ];
  if (counts.idle > 0) bands.push(["idle", 0.6]);
  const total = bands.reduce((sum, [, w]) => sum + w, 0);
  const fractions: Record<InboxGroup, number> = {
    needs_you: inner,
    working: 1,
    waiting: 1,
    idle: 1,
  };
  let at = 0;
  for (const [ring, w] of bands) {
    at += w;
    fractions[ring] = at === total ? 1 : inner + ((1 - inner) * at) / total;
  }
  return fractions;
}

/** A ring's semi-axes in pixels. */
export function ringRadius(fraction: number, extent: Extent): Extent {
  return {
    x: HUB_INNER + fraction * (extent.x - HUB_INNER),
    y: HUB_INNER + fraction * (extent.y - HUB_INNER),
  };
}

export function ringRadii(
  fractions: Readonly<Record<InboxGroup, number>>,
  extent: Extent,
): Record<InboxGroup, Extent> {
  return {
    needs_you: ringRadius(fractions.needs_you, extent),
    working: ringRadius(fractions.working, extent),
    waiting: ringRadius(fractions.waiting, extent),
    idle: ringRadius(fractions.idle, extent),
  };
}

/**
 * The band's height for what it shows. A few steps, not a height per count,
 * so it doesn't jump as streams come and go. Idle dust needs no height.
 */
export function stageSize(
  counts: Readonly<Record<InboxGroup, number>>,
): "compact" | "regular" | "roomy" {
  const live = counts.needs_you + counts.working + counts.waiting;
  if (live <= 3) return "compact";
  if (counts.needs_you <= 6 && live <= 10) return "regular";
  return "roomy";
}
