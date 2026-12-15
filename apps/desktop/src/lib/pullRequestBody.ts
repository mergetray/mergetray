/**
 * A pull request description is edited as formatted text in the context
 * doc's block editor, which reads Markdown into blocks and writes them back.
 * That is only safe when writing back keeps what was written: otherwise an
 * edit in the Preview would quietly rewrite parts of the description the
 * person never touched.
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
 * Whether the block editor can edit this Markdown without rewriting it: once
 * read and written back, it has the same lines and reads as the same
 * document. Blank lines between blocks may change only where GitHub can't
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
  if (
    before.length !== after.length ||
    !before.every((line, index) => line.text === after[index]?.text)
  ) {
    return false;
  }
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
