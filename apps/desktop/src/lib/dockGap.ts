import { gapSize, overlayEdge, type Box, type Edge } from "./dockDrop";
import { windowOf } from "./realms";

const GAP = "dock-drop-gap";

/**
 * Opens a gap on one edge of a dock group, where a dragged panel would make
 * a new column or row. The group's own content shrinks (CSS animates the
 * padding) and a highlight fills the space. The highlight sits inside the
 * group's content container so Dockview's drop target still owns the
 * pointer there and the drop lands.
 */
export function openGap(group: HTMLElement, edge: Edge, size?: number) {
  const content = group.querySelector(":scope > .dv-content-container");
  if (!content) return;
  const across = edge === "left" || edge === "right" ? group.offsetWidth : group.offsetHeight;
  group.style.setProperty("--dock-gap", `${String(size ?? gapSize(across))}px`);
  group.dataset["dropGap"] = edge;
  delete group.dataset["dropSpan"];
  if (content.querySelector(`:scope > .${GAP}`)) return;
  const highlight = group.ownerDocument.createElement("div");
  highlight.className = GAP;
  content.append(highlight);
}

const SPAN = "dock-span-gap";

/**
 * Opens a gap of `size` px in each of `groups`, the groups beside a line
 * that runs the dock's full length, for a new column or row that long; the
 * dock draws one highlight over `rect` (relative to `dock`) across them.
 * Closes the other gaps.
 */
export function openDockGap(
  dock: HTMLElement,
  groups: readonly HTMLElement[],
  edge: Edge,
  size: number,
  rect: Box,
) {
  for (const group of groups) {
    openGap(group, edge, size);
    group.dataset["dropSpan"] = "";
  }
  closeGaps(dock.ownerDocument, groups);
  const highlight =
    dock.querySelector<HTMLElement>(`:scope > .${SPAN}`) ??
    dock.appendChild(dock.ownerDocument.createElement("div"));
  highlight.className = SPAN;
  highlight.style.left = `${String(rect.left)}px`;
  highlight.style.top = `${String(rect.top)}px`;
  highlight.style.width = `${String(rect.width)}px`;
  highlight.style.height = `${String(rect.height)}px`;
}

/** Closes the gaps under `root`, except in `keep`. */
export function closeGaps(root: ParentNode, keep?: Element | readonly Element[]) {
  const kept = keep === undefined ? [] : "length" in keep ? keep : [keep];
  for (const group of root.querySelectorAll<HTMLElement>("[data-drop-span]")) {
    if (!kept.includes(group)) delete group.dataset["dropSpan"];
  }
  // The one highlight stays while the groups kept are a span's.
  if (!kept.some((group) => group.hasAttribute("data-drop-span"))) {
    for (const highlight of root.querySelectorAll(`.${SPAN}`)) highlight.remove();
  }
  for (const group of root.querySelectorAll<HTMLElement>("[data-drop-gap]")) {
    if (kept.includes(group)) continue;
    delete group.dataset["dropGap"];
    group.querySelector(`.${GAP}`)?.remove();
  }
}

/** Where a drop at `edge` of `group` shows its gap; null to show none. */
type GapSlot = (group: HTMLElement, edge: Edge) => { group: HTMLElement; edge: Edge } | null;

/**
 * Shows Dockview's edge drop under `root` as an opening gap, in the slot
 * `slot` gives for it; returns the group the gap opens in.
 */
export function syncGaps(root: ParentNode, slot: GapSlot = (group, edge) => ({ group, edge })) {
  for (const selection of root.querySelectorAll(".dv-drop-target-selection")) {
    const edge = overlayEdge(selection.className);
    const over = selection.closest<HTMLElement>(".dv-groupview");
    if (!edge || !over) continue;
    const shown = slot(over, edge);
    if (!shown) break;
    openGap(shown.group, shown.edge);
    closeGaps(root, shown.group);
    return shown.group;
  }
  closeGaps(root);
  return null;
}

/**
 * Marks the space Dockview opens between tabs while a tab is dragged over a
 * tab strip, so the spot it would land in shows, as wide as the tab. Only
 * in `strip`, the one under the pointer: the strip a tab left keeps its
 * space open too.
 */
export function syncTabSlots(root: ParentNode, strip: Element | null) {
  for (const tab of root.querySelectorAll<HTMLElement>(".dv-tab")) {
    // The space open now, mid-animation: the inline margin is where it's
    // going, and a slot that wide would cover the tab before it.
    const width = Number.parseFloat(windowOf(tab).getComputedStyle(tab).marginLeft);
    if (strip?.contains(tab) && tab.classList.contains("dv-tab--shifting") && width > 0) {
      tab.dataset["dropBefore"] = "";
      tab.style.setProperty("--dock-tab-slot", `${String(width)}px`);
    } else if ("dropBefore" in tab.dataset) {
      delete tab.dataset["dropBefore"];
      tab.style.removeProperty("--dock-tab-slot");
    }
  }
}

const STRIP = "dock-edge-strip";

/**
 * While a tab is dragged, lays a strip over each group's side edges, the
 * width of the gap a drop there opens, tab bar included. They sit in the
 * content container, so the pointer there is over the group's drop target
 * and makes a column, not over the neighbor's tabs. Not in `source`, the
 * dragged tab's own group, where the strip edges are for reordering.
 */
export function addEdgeStrips(root: ParentNode, source?: Element) {
  for (const group of root.querySelectorAll<HTMLElement>(".dv-groupview")) {
    if (group === source) continue;
    const content = group.querySelector(":scope > .dv-content-container");
    if (!content || content.querySelector(`:scope > .${STRIP}`)) continue;
    group.style.setProperty("--dock-band", `${String(gapSize(group.offsetWidth))}px`);
    for (const side of ["left", "right"]) {
      const strip = group.ownerDocument.createElement("div");
      strip.className = STRIP;
      strip.dataset["side"] = side;
      content.append(strip);
    }
  }
}

export function removeEdgeStrips(root: ParentNode) {
  for (const strip of root.querySelectorAll(`.${STRIP}`)) strip.remove();
}

/**
 * Clears the space Dockview opened between tabs, once a drag is over. Dockview
 * normally closes it itself, but sometimes leaves a tab pushed over.
 */
export function clearTabSpaces(root: ParentNode) {
  for (const tab of root.querySelectorAll<HTMLElement>(".dv-tab")) {
    tab.style.removeProperty("margin-left");
    tab.classList.remove("dv-tab--shifting");
  }
}
