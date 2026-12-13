/**
 * Inline comments in the block editor: each open thread's quote found in the
 * doc as shown, and painted with the CSS Custom Highlight API, which styles
 * ranges without changing the editable text.
 */
import { findQuote } from "./contextComments";

interface QuoteAnchor {
  id: string;
  quote: string;
  section: string | null;
}

const HIGHLIGHT = "ctx-comment";
const ACTIVE = "ctx-comment-active";

const headingLevel = (block: Element): number | null => {
  const match = /\bt-h([1-6])\b/.exec(block.className);
  return match ? Number(match[1]) : null;
};

const textOf = (block: Element): HTMLElement | null =>
  block.querySelector<HTMLElement>(":scope > .row-in > .ce");

/** The editor's top-level blocks in each section named `section`: its heading and what follows, up to the next at its level or above. */
function blocksIn(blocks: readonly Element[], section: string | null): Element[] {
  if (section === null) return [...blocks];
  const wanted = section.trim().toLowerCase();
  const found: Element[] = [];
  let level: number | null = null;
  for (const block of blocks) {
    const depth = headingLevel(block);
    if (level !== null && depth !== null && depth <= level) level = null;
    if (
      level === null &&
      depth !== null &&
      (textOf(block)?.textContent ?? "").trim().toLowerCase() === wanted
    )
      level = depth;
    if (level !== null) found.push(block);
  }
  return found;
}

/** A range over `[start, end)` of the text inside `element`. */
function rangeOver(element: HTMLElement, start: number, end: number): Range | null {
  const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  let seen = 0;
  let begun = false;
  for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
    const length = node.textContent?.length ?? 0;
    if (!begun && start < seen + length) {
      range.setStart(node, start - seen);
      begun = true;
    }
    if (begun && end <= seen + length) {
      range.setEnd(node, end - seen);
      return range;
    }
    seen += length;
  }
  return null;
}

/** Where each anchor's quote is in the editor under `root`; anchors not found are left out. */
export function quoteRanges(
  root: HTMLElement,
  anchors: readonly QuoteAnchor[],
): Map<string, Range> {
  const blocks = [...root.querySelectorAll(":scope > .blk")];
  const found = new Map<string, Range>();
  for (const anchor of anchors) {
    for (const block of blocksIn(blocks, anchor.section)) {
      const text = textOf(block);
      const at = text && findQuote(text.textContent, anchor.quote);
      const range = text && at ? rangeOver(text, at[0], at[1]) : null;
      if (range) {
        found.set(anchor.id, range);
        break;
      }
    }
  }
  return found;
}

/** Whether the browser paints highlights: test DOMs may have the registry without `Highlight`. */
const supported = () =>
  typeof CSS !== "undefined" && "highlights" in CSS && typeof Highlight !== "undefined";

/** Paint the quotes, the active thread's more strongly. */
export function paintQuotes(ranges: ReadonlyMap<string, Range>, active: string | null): void {
  if (!supported()) return;
  const rest = [...ranges].flatMap(([id, range]) => (id === active ? [] : [range]));
  CSS.highlights.set(HIGHLIGHT, new Highlight(...rest));
  const current = active === null ? undefined : ranges.get(active);
  if (current) CSS.highlights.set(ACTIVE, new Highlight(current));
  else CSS.highlights.delete(ACTIVE);
}

export function clearQuotes(): void {
  if (!supported()) return;
  CSS.highlights.delete(HIGHLIGHT);
  CSS.highlights.delete(ACTIVE);
}

/** The thread whose quote holds the caret at `node`/`offset`, if any. */
export function threadAt(
  ranges: ReadonlyMap<string, Range>,
  node: Node,
  offset: number,
): string | null {
  for (const [id, range] of ranges) {
    try {
      if (range.isPointInRange(node, offset)) return id;
    } catch {
      // A point in another document or a detached node is in no range.
    }
  }
  return null;
}
