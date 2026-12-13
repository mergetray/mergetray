/**
 * Inline comments' quotes: where they are in the doc. Mirrors `shown_text`
 * and `find_quote` in `crates/core/src/context.rs`, which check a quote when
 * the comment is written; here they tell whether it's still there.
 */

/** The reactions there are, as `context_comments::REACTIONS` in the core. */
export const REACTIONS = ["👍", "👎", "👀", "✅", "🎉"] as const;

const HEADING = /^ {0,3}(#{1,6})\s+(.*?)(?:\s+#+)?\s*$/;

/** Roughly what the doc shows: links as their text, without marks, on one line. */
function shown(markdown: string): string {
  return markdown
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[*_`~]/g, "")
    .split(/\s+/)
    .filter((word) => word !== "")
    .join(" ");
}

/** Each section named `name`: its heading line and the text under it, up to the next heading at its level or above. */
function sectionTexts(markdown: string, name: string): string[] {
  const wanted = name.trim().toLowerCase();
  const found: string[] = [];
  let open: { level: number; lines: string[] } | null = null;
  for (const line of markdown.split("\n")) {
    const heading = HEADING.exec(line);
    const depth = heading?.[1]?.length;
    if (open !== null && depth !== undefined && depth <= open.level) {
      found.push(open.lines.join("\n"));
      open = null;
    }
    if (open !== null) open.lines.push(line);
    else if (depth !== undefined && (heading?.[2] ?? "").toLowerCase() === wanted)
      open = { level: depth, lines: [heading?.[2] ?? ""] };
  }
  if (open !== null) found.push(open.lines.join("\n"));
  return found;
}

/** Whether an inline comment's quote is still in a section of its name, or anywhere in the doc without one. */
export function quoteInDoc(markdown: string, section: string | null, quote: string): boolean {
  const texts = section === null ? [markdown] : sectionTexts(markdown, section);
  return texts.some((text) => shown(text).includes(shown(quote)));
}

/** Where `quote` is in `text`, matching any run of whitespace between its words; [start, end). */
export function findQuote(text: string, quote: string): [number, number] | null {
  const words = quote.split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) return null;
  const pattern = new RegExp(
    words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("\\s+"),
  );
  const match = pattern.exec(text);
  return match === null ? null : [match.index, match.index + match[0].length];
}

/** The section a block is in: the nearest heading at or above it, by block index. A heading is in the section it opens. */
export function sectionAt(
  headings: readonly { index: number; text: string }[],
  index: number,
): string | null {
  let found: string | null = null;
  for (const heading of headings) {
    if (heading.index > index) break;
    found = heading.text;
  }
  return found;
}
