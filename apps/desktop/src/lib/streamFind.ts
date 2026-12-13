/** Shorter queries match nearly everything and stall the window. */
const FIND_MIN_LENGTH = 2;

/** How long typing must pause before the stream is searched. */
export const FIND_DEBOUNCE_MS = 150;

export function isSearchable(query: string): boolean {
  return query.length >= FIND_MIN_LENGTH;
}

/** Where one text node's text sits in the joined search text. */
export interface Segment {
  start: number;
  end: number;
}

/** A match as segment indexes and offsets within those segments. */
interface Span {
  start: number;
  startOffset: number;
  end: number;
  endOffset: number;
}

/**
 * Finds `query` in `text`, case-insensitively and literally, and locates each
 * match in `segments` (sorted, non-overlapping). Matches come in order, so one
 * forward pass places them all.
 */
export function findSpans(text: string, segments: readonly Segment[], query: string): Span[] {
  if (!isSearchable(query)) return [];
  const pattern = new RegExp(query.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "gi");
  const spans: Span[] = [];
  let first = 0;
  for (const match of text.matchAll(pattern)) {
    const offset = match.index;
    const endOffset = offset + match[0].length;
    while (first < segments.length && (segments[first]?.end ?? 0) <= offset) first += 1;
    let last = first;
    while (last < segments.length && (segments[last]?.end ?? 0) < endOffset) last += 1;
    const start = segments[first];
    const end = segments[last];
    if (start && end)
      spans.push({
        start: first,
        startOffset: offset - start.start,
        end: last,
        endOffset: endOffset - end.start,
      });
  }
  return spans;
}
