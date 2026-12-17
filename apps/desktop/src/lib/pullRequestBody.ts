/**
 * A pull request description is edited as formatted text in the context
 * doc's block editor, which reads Markdown into blocks and writes them back.
 * That is only safe when writing back shows the same on GitHub: otherwise an
 * edit in the Preview would quietly change parts of the description the
 * person never touched. Formatting may be normalized.
 */
import { fromMarkdown, toMarkdown } from "./contextDoc";
import { parseMarkdown } from "./markdown";

interface Line {
  text: string;
  /** Whether a blank line comes right before it. */
  spaced: boolean;
}

/** The written lines, without trailing spaces, and whether a blank line separates each from the one before. */
function lines(markdown: string): Line[] {
  const out: Line[] = [];
  let spaced = false;
  for (const raw of markdown.replace(/\r\n?/g, "\n").split("\n")) {
    const text = raw.trimEnd();
    if (text === "") {
      spaced = true;
      continue;
    }
    out.push({ text, spaced: out.length > 0 && spaced });
    spaced = false;
  }
  return out;
}

const ATX_HEADING = /^ {0,3}#{1,6}(?:[ \t]|$)/;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;
// A thematic break that can't be read as a setext heading's underline (`---` and `===` can).
const BREAK = /^ {0,3}([*_])(?:[ \t]*\1){2,}[ \t]*$/;
const ANY_BREAK = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
const QUOTE = /^ {0,3}>/;
const BULLET = /^ {0,3}[-+*][ \t]+\S/;
// Only an ordered list that starts at 1 interrupts a paragraph.
const FIRST_NUMBERED = /^ {0,3}1[.)][ \t]+\S/;

/**
 * Whether GitHub reads this line the same whatever directly follows it: a
 * heading, a thematic break, or the fence that closes a code block. Anything
 * else (a paragraph, a quote, a list item, a table row) can be continued by
 * the next line, so a blank line after it matters.
 */
function closes(line: string, closingFence: boolean): boolean {
  return closingFence || ATX_HEADING.test(line) || ANY_BREAK.test(line);
}

/** Whether this line starts a new block even right after a paragraph, so a blank line before it doesn't matter. */
function interrupts(line: string): boolean {
  return (
    ATX_HEADING.test(line) ||
    FENCE.test(line) ||
    BREAK.test(line) ||
    QUOTE.test(line) ||
    BULLET.test(line) ||
    FIRST_NUMBERED.test(line)
  );
}

const LIST_ITEM = /^([ \t]*)([-+*]|\d{1,9}([.)]))[ \t]+\S/;

/** A list item: whether it's indented under another, and its kind (its bullet, or an ordered list's delimiter). */
function listItem(line: string): { indented: boolean; kind: string } | null {
  if (ANY_BREAK.test(line)) return null;
  const match = LIST_ITEM.exec(line);
  if (!match) return null;
  return { indented: (match[1] ?? "") !== "", kind: match[3] ?? match[2] ?? "" };
}

/**
 * For each line, the kind of the list it's part of (as an item or indented
 * under one), or null outside a list. Items of another kind start a new list.
 */
function listKinds(source: readonly Line[]): (string | null)[] {
  let list: string | null = null;
  return source.map(({ text }) => {
    const item = listItem(text);
    if (item !== null) list = item.indented ? (list ?? "") : item.kind;
    else if (!/^[ \t]/.test(text)) list = null;
    return list;
  });
}

const ITEM_MARKER = /^([ \t]*)([-+*]|\d{1,9}([.)]))([ \t]+)(?=\S)/;
const DELIMITER_CELL = /^(:?)-+(:?)$/;
const BULLET_MARKERS = new Set(["-", "+", "*"]);

/** Visual width of leading/gap whitespace in CommonMark (tabs advance to a 4-column stop). */
function columnWidth(whitespace: string, startColumn = 0): number {
  let col = startColumn;
  for (const ch of whitespace) {
    col = ch === "\t" ? col + (4 - (col % 4)) : col + 1;
  }
  return col - startColumn;
}

/** A table row's cells, trimmed, split at pipes that aren't escaped. */
function cells(row: string): string[] {
  return row
    .trim()
    .replace(/^\|/, "")
    .replace(/(?<!\\)\|$/, "")
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim());
}

interface OpenList {
  /** Column where child content begins (parent indent + marker + gap). */
  contentCol: number;
  /** Marker kind: "-", "+", "*", ".", or ")". */
  kind: string;
}

/**
 * Lines with only the formatting GitHub shows the same normalized, as the
 * editor writes it: a list item's marker, number, and CommonMark nesting depth,
 * a task's `[X]`, and a table row's padding and delimiter dashes. Everything
 * else must stay as written: our parser can't judge text it doesn't understand
 * (a reference link, an entity), which the editor would escape. Also reports
 * whether adjacent sibling lists use different bullet markers (which GitHub
 * renders as separate lists, while the editor writes both as `-`).
 */
function normalizeLines(source: readonly Line[]): {
  lines: string[];
  mergedBulletLists: boolean;
} {
  let openFence: { char: string; length: number } | null = null;
  const stack: OpenList[] = [];
  let mergedBulletLists = false;

  const normalizedLines = source.map(({ text }) => {
    const fence = FENCE.exec(text)?.[1];
    if (openFence !== null) {
      if (
        fence !== undefined &&
        fence.startsWith(openFence.char) &&
        fence.length >= openFence.length &&
        text.trim() === fence
      ) {
        openFence = null;
      }
      return text;
    }

    const leading = /^[ \t]*/.exec(text)?.[0] ?? "";
    const indentCol = columnWidth(leading);

    if (fence !== undefined) {
      while (stack.length > 0 && indentCol < (stack.at(-1)?.contentCol ?? 0)) {
        stack.pop();
      }
      openFence = { char: fence.charAt(0), length: fence.length };
      return text;
    }

    if (text.trimStart().startsWith("|")) {
      while (stack.length > 0 && indentCol < (stack.at(-1)?.contentCol ?? 0)) {
        stack.pop();
      }
      const row = cells(text);
      const delimiter = row.map((cell) => DELIMITER_CELL.exec(cell));
      const out = delimiter.every((match) => match !== null)
        ? delimiter.map((match) => `${match[1] ?? ""}---${match[2] ?? ""}`)
        : row;
      return `| ${out.join(" | ")} |`;
    }

    const item = ANY_BREAK.test(text) ? null : ITEM_MARKER.exec(text);
    if (item !== null) {
      const marker = item[2] ?? "";
      const orderedDelimiter = item[3];
      const gap = item[4] ?? "";
      const gapWidth = columnWidth(gap, indentCol + marker.length);

      let closed: OpenList | null = null;
      while (stack.length > 0 && indentCol < (stack.at(-1)?.contentCol ?? 0)) {
        closed = stack.pop() ?? null;
      }

      const parentContentCol = stack.at(-1)?.contentCol ?? 0;
      // In CommonMark, a list item nests only within 0..3 columns past its
      // parent's content column, and a 5+-column gap after the marker starts an
      // indented code block instead of plain item text.
      if (indentCol <= parentContentCol + 3 && gapWidth <= 4) {
        const kind = orderedDelimiter ?? marker;
        if (
          closed !== null &&
          BULLET_MARKERS.has(closed.kind) &&
          BULLET_MARKERS.has(kind) &&
          closed.kind !== kind
        ) {
          mergedBulletLists = true;
        }
        const depth = stack.length;
        const contentCol = indentCol + marker.length + gapWidth;
        stack.push({ contentCol, kind });
        const normalizedMarker = orderedDelimiter === undefined ? "-" : `1${orderedDelimiter}`;
        return `${"  ".repeat(depth)}${normalizedMarker} ${text.slice(item[0].length).replace(/^\[X\]/, "[x]")}`;
      }
    }

    while (stack.length > 0 && indentCol < (stack.at(-1)?.contentCol ?? 0)) {
      stack.pop();
    }
    return text;
  });

  return { lines: normalizedLines, mergedBulletLists };
}

/** For each line, whether it closes a fenced code block. */
function closingFences(source: readonly Line[]): boolean[] {
  let open: { char: string; length: number } | null = null;
  return source.map(({ text }) => {
    const fence = FENCE.exec(text)?.[1];
    if (fence === undefined) return false;
    if (open === null) {
      open = { char: fence.charAt(0), length: fence.length };
      return false;
    }
    if (fence.startsWith(open.char) && fence.length >= open.length && text.trim() === fence) {
      open = null;
      return true;
    }
    return false;
  });
}

/**
 * Whether the block editor can edit this Markdown without changing what GitHub
 * shows: once read and written back, it has the same lines and reads as the
 * same document. Only formatting GitHub shows the same may be normalized (as on
 * the pull request page): list markers, numbers and indents, and table padding.
 * Blank lines between blocks may change only where GitHub can't
 * tell the difference; our own parser can't be the judge of that, since it
 * doesn't know every way GitHub joins adjacent lines (a setext heading's
 * underline, a quote's lazy continuation, a table's extra row) or that a
 * blank line between list items makes the list loose.
 */
export function editsLosslessly(markdown: string): boolean {
  const blocks = fromMarkdown(markdown);
  // A collapsible section's contents get an editor of their own, which writes them back too.
  if (!blocks.every((block) => block.type !== "toggle" || editsLosslessly(block.body))) {
    return false;
  }
  const written = toMarkdown(blocks);
  const before = lines(markdown);
  const after = lines(written);
  // Formatting may change (`*` bullets, `|---|` delimiters, renumbered lists): GitHub
  // shows it the same. A lost line can't: the editor joins a soft-wrapped paragraph,
  // which GitHub shows on two lines. Nor can other text, which the editor escapes
  // where it doesn't understand it (a reference link's brackets).
  if (before.length !== after.length) return false;
  const beforeNormalized = normalizeLines(before);
  if (beforeNormalized.mergedBulletLists) return false;
  const afterNormalized = normalizeLines(after);
  const sameText = beforeNormalized.lines.every(
    (line, index) => line === (afterNormalized.lines[index] ?? ""),
  );
  if (!sameText) return false;
  const closing = closingFences(before);
  const lists = listKinds(before);
  const spacingKept = before.every((line, index) => {
    const previous = before[index - 1];
    if (previous === undefined || line.spaced === after[index]?.spaced) return true;
    const list = lists[index - 1] ?? null;
    const item = listItem(line.text);
    // A blank line between a list's items, or before an item nested in one, makes
    // the list loose on GitHub. Only an item starting a new list can take either.
    if (list !== null && item !== null) return !item.indented && item.kind !== list;
    return closes(previous.text, closing[index - 1] ?? false) || interrupts(line.text);
  });
  return (
    spacingKept &&
    JSON.stringify(parseMarkdown(markdown)) === JSON.stringify(parseMarkdown(written))
  );
}
