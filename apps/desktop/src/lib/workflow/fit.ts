/** Fitting a workflow in the part of its canvas that its card doesn't cover. */

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

interface Insets {
  left?: number;
  right: number;
  bottom: number;
}

/** How far a loop runs below its source, above its target, and out past the steps. */
export const LOOP_DROP = 24;
export const LOOP_OUT = 40;

const MIN_ROW_PITCH = 114;
// Leave room for the label below the line where a loop turns.
const ROW_GAP = LOOP_DROP + 16;

/**
 * Each card with the top of its row. A row is as tall as its tallest card
 * plus room for labels; a skipped row takes the minimum height, and a
 * fractional row sits just below the row before it.
 */
export function workflowRowTops<T extends { row: number; height: number }>(cards: readonly T[]) {
  const pitches = new Map<number, number>();
  for (const { row, height } of cards) {
    pitches.set(row, Math.max(pitches.get(row) ?? MIN_ROW_PITCH, height + ROW_GAP));
  }
  const tops = new Map<number, number>();
  let previous: { row: number; top: number; pitch: number } | null = null;
  for (const [row, pitch] of [...pitches].sort(([a], [b]) => a - b)) {
    const top: number =
      previous === null
        ? 0
        : previous.top +
          previous.pitch +
          MIN_ROW_PITCH * Math.max(0, Math.ceil(row - previous.row) - 1);
    tops.set(row, top);
    previous = { row, top, pitch };
  }
  return cards.map((card) => ({ ...card, top: tops.get(card.row) ?? 0 }));
}

/** Space around the graph. */
const MARGIN = 24;
/** Space at the left for the zoom controls. */
const CONTROLS = 56;
/** Target readable zoom when opening a workflow editor canvas. */
const READABLE_OPEN_ZOOM = 0.8;
/** Floor below which step labels become hard to read on initial open. */
const MIN_OPEN_ZOOM = 0.72;

/**
 * Reserve enough space for the card so changes to its content leave the
 * current view alone. A card most of the canvas wide sits under the graph.
 */
export function cardInsets(canvas: Rect, card: Rect | null): Insets {
  if (card === null || card.width === 0) return { right: 0, bottom: 0 };
  if (card.width > canvas.width * 0.6) {
    const bottomGap = Math.max(0, canvas.y + canvas.height - (card.y + card.height));
    // Match the narrow card's max-height in styles.css.
    return { right: 0, bottom: Math.min(canvas.height, bottomGap + canvas.height * 0.4) };
  }
  return { right: Math.max(0, canvas.x + canvas.width - card.x), bottom: 0 };
}

/** Less room than this between two cards isn't worth keeping clear of both. */
const MIN_ROOM = 240;

/** How much a card on the left takes, unless that would leave hardly any room. */
export function leftInset(canvas: Rect, card: Rect | null, right: number): number {
  if (card === null || card.width === 0) return 0;
  const left = card.x + card.width - canvas.x;
  return canvas.width - left - right < MIN_ROOM ? 0 : Math.max(0, left);
}

/**
 * The largest view of the steps at `bounds`, with the loops drawn round them,
 * centered in the space that's left.
 */
export function fitViewport(
  bounds: Rect,
  canvas: Pick<Rect, "width" | "height">,
  insets: Insets,
  zooms: { min: number; max: number },
) {
  const width = bounds.width + LOOP_OUT * 2;
  const height = bounds.height + LOOP_DROP * 2;
  const left = Math.max(CONTROLS, insets.left ?? 0);
  const roomX = canvas.width - insets.right - left - MARGIN;
  const roomY = canvas.height - insets.bottom - MARGIN * 2;
  const zoom = Math.min(zooms.max, Math.max(zooms.min, Math.min(roomX / width, roomY / height)));
  return {
    x: left + (roomX - width * zoom) / 2 - (bounds.x - LOOP_OUT) * zoom,
    y: MARGIN + (roomY - height * zoom) / 2 - (bounds.y - LOOP_DROP) * zoom,
    zoom,
  };
}

/**
 * Initial viewport for the workflow editor: fits the whole graph when labels
 * stay legible, or frames the start of a large workflow at a readable zoom so
 * step labels can be read without zooming in first.
 */
export function fitOpenViewport(
  bounds: Rect,
  canvas: Pick<Rect, "width" | "height">,
  insets: Insets,
  zooms: { min: number; max: number },
) {
  const full = fitViewport(bounds, canvas, insets, zooms);
  if (full.zoom >= READABLE_OPEN_ZOOM) return full;
  const width = bounds.width + LOOP_OUT * 2;
  const left = Math.max(CONTROLS, insets.left ?? 0);
  const roomX = Math.max(1, canvas.width - insets.right - left - MARGIN);
  const widthZoom = Math.min(zooms.max, Math.max(zooms.min, roomX / width));
  const target = Math.min(READABLE_OPEN_ZOOM, Math.max(MIN_OPEN_ZOOM, widthZoom));
  const zoom = Math.min(zooms.max, Math.max(full.zoom, target));
  if (zoom <= full.zoom) return full;
  const x =
    width * zoom <= roomX
      ? left + (roomX - width * zoom) / 2 - (bounds.x - LOOP_OUT) * zoom
      : left + MARGIN - bounds.x * zoom;
  return {
    x,
    y: MARGIN - (bounds.y - LOOP_DROP) * zoom,
    zoom,
  };
}
