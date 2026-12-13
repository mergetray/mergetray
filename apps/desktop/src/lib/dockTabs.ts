/** Horizontal layout box of one Dockview tab inside its `.dv-tabs-container`. */
export interface TabBox {
  left: number;
  width: number;
  active: boolean;
}

const EPSILON = 1;

function isFullyVisible(tab: TabBox, scrollLeft: number, clientWidth: number): boolean {
  return (
    tab.left >= scrollLeft - EPSILON && tab.left + tab.width <= scrollLeft + clientWidth + EPSILON
  );
}

/**
 * Aligns a tab strip's `scrollLeft` to a whole-tab boundary so a leading tab
 * is not left sliced mid-word after Dockview scrolls an active tab into view.
 */
export function snapTabScrollLeft(
  tabs: readonly TabBox[],
  scrollLeft: number,
  clientWidth: number,
): number {
  if (tabs.length === 0 || clientWidth <= 0) return 0;
  const last = tabs[tabs.length - 1];
  if (last === undefined) return 0;
  const totalWidth = last.left + last.width;
  const maxScroll = Math.max(0, totalWidth - clientWidth);
  if (maxScroll <= EPSILON) return 0;

  const active = tabs.find((tab) => tab.active);
  let candidate = Math.max(0, Math.min(scrollLeft, maxScroll));
  if (active !== undefined) {
    if (active.left < candidate) candidate = active.left;
    else if (active.left + active.width > candidate + clientWidth) {
      candidate = Math.min(maxScroll, Math.max(0, active.left + active.width - clientWidth));
    }
  }

  const slicedIndex = tabs.findIndex(
    (tab) => tab.left < candidate - EPSILON && tab.left + tab.width > candidate + EPSILON,
  );
  if (slicedIndex === -1) return candidate;

  const sliced = tabs[slicedIndex];
  const next = tabs[slicedIndex + 1];
  const keepsActive = (scroll: number) =>
    active === undefined ||
    active.width > clientWidth ||
    isFullyVisible(active, scroll, clientWidth);

  if (next !== undefined && next.left <= maxScroll + EPSILON && keepsActive(next.left)) {
    return Math.min(maxScroll, next.left);
  }
  if (sliced !== undefined && sliced.left >= 0 && keepsActive(sliced.left)) {
    return sliced.left;
  }
  return candidate;
}

/**
 * Indices of tabs that do not fit completely within `[scrollLeft, scrollLeft + clientWidth]`.
 * Never marks the active tab when it is wider than the container on its own.
 */
export function clippedTabIndices(
  tabs: readonly TabBox[],
  scrollLeft: number,
  clientWidth: number,
): Set<number> {
  const clipped = new Set<number>();
  if (clientWidth <= 0) return clipped;
  for (let index = 0; index < tabs.length; index++) {
    const tab = tabs[index];
    if (tab === undefined) continue;
    if (tab.active && tab.width > clientWidth) continue;
    if (!isFullyVisible(tab, scrollLeft, clientWidth)) clipped.add(index);
  }
  return clipped;
}
