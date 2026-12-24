import type { PreviewColor } from "../api/backend";

/** A box in whole pixels. */
export interface Rect {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** An element's box, as `getBoundingClientRect` gives it. */
export interface Edges {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/**
 * Marks an overlay the Design page's native view fades out under, rather than
 * blinking out, when the two overlap: Dingus, and a dialog's backdrop.
 */
export const PREVIEW_FADE = "data-preview-fade";

/** How long the page takes to fade; the veil's transition in `preview_view.rs`. */
export const FADE_MS = 150;

/**
 * The boxes of `document`'s `[data-preview-fade]` elements, from their layout
 * box rather than `getBoundingClientRect`. That leaves out transforms, which
 * change without anything the view's resync listens for: the flyout's poof
 * (a WAAPI animation, firing no `animationend`), the button's hover lift and
 * drag scale. Measuring mid-poof would cut the view to a shrunken box and
 * leave it over the flyout once the animation ends. The marked elements are
 * `position: fixed` at the top level, so their offsets are viewport
 * coordinates, or are positioned directly inside one that is, like Dingus's
 * controls. Elements with no box, like hidden ones, are skipped.
 */
export function fadingEdges(document: Document): Edges[] {
  const edges: Edges[] = [];
  for (const element of document.querySelectorAll<HTMLElement>(`[${PREVIEW_FADE}]`)) {
    const { offsetWidth: width, offsetHeight: height } = element;
    if (width < 1 || height < 1) continue;
    const outer = element.offsetParent?.closest<HTMLElement>(`[${PREVIEW_FADE}]`);
    const left = element.offsetLeft + (outer?.offsetLeft ?? 0);
    const top = element.offsetTop + (outer?.offsetTop ?? 0);
    edges.push({ left, top, right: left + width, bottom: top + height });
  }
  return edges;
}

/** Whether any of `edges` overlaps `box`; touching an edge doesn't count. */
export function overlapsAny(box: Rect, edges: readonly Edges[]): boolean {
  return edges.some(
    (over) =>
      over.left < box.left + box.width &&
      over.right > box.left &&
      over.top < box.top + box.height &&
      over.bottom > box.top,
  );
}

/**
 * The opaque colour in a computed `rgb()`/`rgba()` value, or `null` for
 * anything else, including a transparent one.
 */
export function rgbOf(css: string): PreviewColor | null {
  const match = /^rgba?\((\d+)[,\s]+(\d+)[,\s]+(\d+)(?:\s*[,/]\s*([\d.]+))?\)$/.exec(css.trim());
  if (!match) return null;
  const [red, green, blue] = [match[1], match[2], match[3]].map(Number);
  const alpha = match[4] === undefined ? 1 : Number(match[4]);
  if (red === undefined || green === undefined || blue === undefined || alpha === 0) return null;
  if ([red, green, blue].some((channel) => channel > 255)) return null;
  return { red, green, blue };
}
