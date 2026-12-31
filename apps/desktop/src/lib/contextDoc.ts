/**
 * A stream's context doc: an ordered list of blocks (headings, text, lists,
 * to-dos, quotes, callouts, code, math, tables, footnotes, collapsible
 * sections, dividers, images) with inline formatting. It is saved as
 * markdown (GitHub's flavor, plus footnotes and $math$) in the stream's
 * intent, so agents read plain markdown, and pasted markdown becomes blocks.
 *
 * Inline formatting is a small HTML subset the editor produces itself: b, i,
 * u, s, code, mark, a, br, sup (a footnote reference), and var (inline
 * math, as TeX). Everything here is plain string work, so it runs without a
 * DOM.
 */
import { emojiFor } from "./emoji";

export type BlockType =
  | "p"
  | "h1"
  | "h2"
  | "h3"
  | "h4"
  | "h5"
  | "h6"
  | "bullet"
  | "numbered"
  | "todo"
  | "quote"
  | "callout"
  | "code"
  | "math"
  | "table"
  | "footnote"
  | "toggle"
  | "divider"
  | "image"
  /** Raw HTML, as bots write it on GitHub: shown as GitHub shows it, saved as it was. */
  | "html";

/** A table column's alignment; null is the default (left). */
type Align = "left" | "center" | "right" | null;

export interface Block {
  id: string;
  type: BlockType;
  /**
   * Inline HTML for text blocks (a toggle's summary, a footnote's text);
   * escaped text for code and math; empty otherwise.
   */
  html: string;
  /** Indent level for paragraphs and lists, or a quote's depth, 0 to 5. */
  lvl: number;
  checked: boolean;
  /** A callout's icon. */
  emoji: string;
  /** A code block's language, as the editor names it. */
  lang: string;
  /** An image's address. */
  src: string;
  /** An image's caption, as inline HTML. */
  cap: string;
  /** An image's width, as a percentage of the doc. */
  width: number;
  /** A table's cells as inline HTML, the header row first. */
  rows: string[][];
  /** A table's column alignment. */
  align: Align[];
  /** A footnote's label: the `1` of `[^1]`. */
  fn: string;
  /** A collapsible section's contents, as markdown; raw HTML's source. */
  body: string;
  /** Whether a collapsible section shows its contents. */
  open: boolean;
  /**
   * HTML comments written just before the block, as markdown, with the line
   * breaks around them: hidden in the editor, as GitHub hides them, and saved
   * as they were. Bots like CodeRabbit mark their sections with them.
   */
  hidden: string;
  /** Raw HTML that broke into the paragraph before it: saved on the next line, not after a blank one. */
  tight: boolean;
}

export const HEADING_TYPES: ReadonlySet<BlockType> = new Set(["h1", "h2", "h3", "h4", "h5", "h6"]);
/** Blocks that hold text the caret can go into. */
export const TEXT_TYPES: ReadonlySet<BlockType> = new Set([
  "p",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "bullet",
  "numbered",
  "todo",
  "quote",
  "callout",
  "code",
  "math",
  "footnote",
  "toggle",
]);
/** Text blocks whose text is literal (code, TeX), not formatted. */
export const LITERAL_TYPES: ReadonlySet<BlockType> = new Set(["code", "math"]);
export const LIST_TYPES: ReadonlySet<BlockType> = new Set(["bullet", "numbered", "todo"]);
export const INDENTABLE_TYPES: ReadonlySet<BlockType> = new Set([
  "p",
  "bullet",
  "numbered",
  "todo",
]);

export const CALLOUT_EMOJI = ["💡", "⚠️", "📌", "✅", "🧪", "🔥", "❓", "🧭"] as const;
/** A code block's languages; "Auto" detects one as you type. */
export const CODE_LANGUAGES = [
  "Auto",
  "Plain text",
  "TypeScript",
  "JavaScript",
  "Rust",
  "Shell",
  "JSON",
  "SQL",
  "Diff",
  "HTML",
  "CSS",
  "Python",
  "Go",
  "YAML",
  "Markdown",
] as const;

const FENCE: Record<string, string> = {
  "Plain text": "text",
  TypeScript: "ts",
  JavaScript: "js",
  Rust: "rust",
  Shell: "sh",
  JSON: "json",
  SQL: "sql",
  Diff: "diff",
  HTML: "html",
  CSS: "css",
  Python: "python",
  Go: "go",
  YAML: "yaml",
  Markdown: "md",
};
const FENCE_ALIASES: Record<string, string> = {
  text: "Plain text",
  txt: "Plain text",
  plaintext: "Plain text",
  ts: "TypeScript",
  tsx: "TypeScript",
  typescript: "TypeScript",
  js: "JavaScript",
  jsx: "JavaScript",
  javascript: "JavaScript",
  rs: "Rust",
  rust: "Rust",
  sh: "Shell",
  bash: "Shell",
  zsh: "Shell",
  shell: "Shell",
  json: "JSON",
  sql: "SQL",
  diff: "Diff",
  html: "HTML",
  xml: "HTML",
  css: "CSS",
  py: "Python",
  python: "Python",
  go: "Go",
  yml: "YAML",
  yaml: "YAML",
  md: "Markdown",
  markdown: "Markdown",
};

let counter = 0;
export function newId(): string {
  counter += 1;
  return `b${String(counter)}${Math.random().toString(36).slice(2, 6)}`;
}

export function makeBlock(
  type: BlockType,
  html = "",
  extra: Partial<Omit<Block, "id">> = {},
): Block {
  return {
    id: newId(),
    type,
    html,
    lvl: 0,
    checked: false,
    emoji: type === "callout" ? "💡" : "",
    lang: type === "code" ? "Auto" : "",
    src: "",
    cap: "",
    width: 100,
    rows:
      type === "table"
        ? [
            ["", ""],
            ["", ""],
          ]
        : [],
    align: type === "table" ? [null, null] : [],
    fn: "",
    body: "",
    open: false,
    hidden: "",
    tight: false,
    ...extra,
  };
}

/* ---------- inline HTML ---------- */

const ESCAPES: Record<string, string> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

export function escapeHtml(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ESCAPES[c] ?? c);
}

const NAMED: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: "\u00a0",
};

function decodeCodePoint(value: string, radix: number, fallback: string): string {
  const code = Number.parseInt(value, radix);
  if (!Number.isInteger(code) || code < 0 || code > 0x10ffff || (code >= 0xd800 && code <= 0xdfff))
    return fallback;
  return String.fromCodePoint(code);
}

export function decodeEntities(text: string): string {
  return text.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, name: string) => {
    if (name.startsWith("#x") || name.startsWith("#X"))
      return decodeCodePoint(name.slice(2), 16, whole);
    if (name.startsWith("#")) return decodeCodePoint(name.slice(1), 10, whole);
    return NAMED[name.toLowerCase()] ?? whole;
  });
}

// HTML comments come first: they're hidden text, kept as they are.
const TOKEN = /<!--[\s\S]*?-->|<(\/?)([a-zA-Z]+)([^>]*)>|([^<]+)/g;

/**
 * Whether `<!--body-->` is one comment the HTML parser reads back the same.
 * Others, like `<!-- a --!> b -->`, stay text: as HTML they would end early
 * and the rest would become markup. A nested `<!--` is checked first: it ends
 * the scan at the next opener, so the checks stay linear over many openers.
 */
function isWholeComment(body: string): boolean {
  return !(
    body.includes("<!--") ||
    /^-?>/.test(body) ||
    body.endsWith("<!-") ||
    body.includes("--!>")
  );
}

const HTML_COMMENT = /<!--[\s\S]*?-->/g;

/** The HTML comments in the editor's inline HTML. Code holds them as escaped text, not comments. */
export function htmlComments(html: string): string[] {
  return html.match(HTML_COMMENT) ?? [];
}

/** The text of inline HTML, with line breaks as newlines. */
export function plainText(html: string): string {
  let out = "";
  for (const match of html.matchAll(TOKEN)) {
    const [, , tag, , text] = match;
    if (text !== undefined) out += decodeEntities(text);
    else if (tag?.toLowerCase() === "br") out += "\n";
  }
  return out.replace(/\u200b/g, "");
}

/* ---------- inline: markdown → HTML ---------- */

const ESCAPABLE = /[!"#$%&'()*+,\-./:;<=>?@[\\\]^_`{|}~]/;
const ALLOWED_URL = /^(?:https?:|mailto:)/i;
const isSpace = (c: string | undefined) => c === undefined || /\s/.test(c);
const isWord = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}_]/u.test(c);
const link = (href: string, inner: string) =>
  `<a href="${escapeHtml(href)}" target="_blank" rel="noopener">${inner}</a>`;

/** The index of the run of `mark` that closes emphasis opened at `from`, or -1. */
function closingRun(s: string, from: number, mark: string, length: number): number {
  for (let j = from; j < s.length; j += 1) {
    const c = s[j];
    if (c === "\\") {
      j += 1;
      continue;
    }
    if (c === "`") {
      const run = /^`+/.exec(s.slice(j))?.[0] ?? "`";
      const end = s.indexOf(run, j + run.length);
      if (end >= 0) j = end + run.length - 1;
      continue;
    }
    if (c !== mark) continue;
    let k = j;
    while (s[k] === mark) k += 1;
    const run = k - j;
    if (run >= length && !isSpace(s[j - 1]) && (mark !== "_" || !isWord(s[j + length]))) {
      // A longer run closes from its end: `***a***` closes ** inside *.
      return run > length && length < 3 ? j + run - length : j;
    }
    j = k - 1;
  }
  return -1;
}

/** Markdown's inline syntax as the editor's HTML. Anything else stays text. */
export function markdownToHtmlInline(s: string): string {
  let out = "";
  let i = 0;
  // Where the next `-->` is (-1: there's none), found once for all the openers before it, so
  // text with many unclosed `<!--` is read in linear time.
  let close = -2;
  const commentAt = (at: number): string | null => {
    if (!s.startsWith("<!--", at)) return null;
    if (close !== -1 && close < at + 4) close = s.indexOf("-->", at + 4);
    if (close < 0 || !isWholeComment(s.slice(at + 4, close))) return null;
    return s.slice(at, close + 3);
  };
  while (i < s.length) {
    const c = s.charAt(i);
    const rest = s.slice(i);
    let m: RegExpExecArray | null;
    if (c === "\\" && ESCAPABLE.test(s.charAt(i + 1))) {
      out += escapeHtml(s.charAt(i + 1));
      i += 2;
      continue;
    }
    if (c === "`") {
      const run = /^`+/.exec(rest)?.[0] ?? "`";
      let end = s.indexOf(run, i + run.length);
      while (end >= 0 && s[end + run.length] === "`") end = s.indexOf(run, end + run.length + 1);
      if (end >= 0) {
        let code = s.slice(i + run.length, end);
        if (/^ .* $/.test(code) && code.trim() !== "") code = code.slice(1, -1);
        out += `<code>${escapeHtml(code)}</code>`;
        i = end + run.length;
      } else {
        out += escapeHtml(run);
        i += run.length;
      }
      continue;
    }
    const comment = commentAt(i);
    if (comment !== null) {
      // Hidden in the editor, as GitHub hides it, and saved where it was.
      out += comment;
      i += comment.length;
      continue;
    }
    if (rest.startsWith("<br>")) {
      out += "<br>";
      i += 4;
      continue;
    }
    if (rest.startsWith("<u>")) {
      const end = s.indexOf("</u>", i + 3);
      if (end >= 0) {
        out += `<u>${markdownToHtmlInline(s.slice(i + 3, end))}</u>`;
        i = end + 4;
        continue;
      }
    }
    if ((m = /^<((?:https?:\/\/|mailto:)[^\s<>]+)>/i.exec(rest))) {
      const href = m[1] ?? "";
      out += link(href, escapeHtml(href));
      i += m[0].length;
      continue;
    }
    if ((m = /^\[\^([^\]\s]+)\]/.exec(rest))) {
      out += `<sup>${escapeHtml(m[1] ?? "")}</sup>`;
      i += m[0].length;
      continue;
    }
    if (c === "[") {
      const parsed = parseLink(s, i);
      if (parsed) {
        out += link(parsed.href, markdownToHtmlInline(parsed.text));
        i = parsed.end;
        continue;
      }
    }
    if (c === "*" || c === "_") {
      let k = i;
      while (s[k] === c) k += 1;
      const run = k - i;
      const opens = !isSpace(s[k]) && (c !== "_" || !isWord(s[i - 1]));
      if (opens) {
        const length = Math.min(run, 3);
        const end = closingRun(s, i + length, c, length);
        if (end >= 0) {
          const inner = markdownToHtmlInline(s.slice(i + length, end));
          out +=
            escapeHtml(c.repeat(run - length)) +
            (length === 3
              ? `<b><i>${inner}</i></b>`
              : length === 2
                ? `<b>${inner}</b>`
                : `<i>${inner}</i>`);
          i = end + length;
          continue;
        }
      }
      out += escapeHtml(c.repeat(run));
      i = k;
      continue;
    }
    if (rest.startsWith("~~") || rest.startsWith("==")) {
      const mark = rest.slice(0, 2);
      const end = s.indexOf(mark, i + 2);
      if (end > i + 2 && !isSpace(s[i + 2]) && !isSpace(s[end - 1])) {
        const tag = mark === "~~" ? "s" : "mark";
        out += `<${tag}>${markdownToHtmlInline(s.slice(i + 2, end))}</${tag}>`;
        i = end + 2;
        continue;
      }
    }
    if (c === "$" && s[i + 1] !== "$" && !isSpace(s[i + 1])) {
      let end = s.indexOf("$", i + 1);
      while (
        end >= 0 &&
        (isSpace(s[end - 1]) || s[end - 1] === "\\" || /\d/.test(s.charAt(end + 1)))
      )
        end = s.indexOf("$", end + 1);
      if (end > i + 1) {
        out += `<var>${escapeHtml(s.slice(i + 1, end))}</var>`;
        i = end + 1;
        continue;
      }
    }
    if ((m = /^:([a-z0-9_+-]+):/.exec(rest)) && emojiFor(m[1] ?? "") !== undefined) {
      out += emojiFor(m[1] ?? "") ?? "";
      i += m[0].length;
      continue;
    }
    out += escapeHtml(c);
    i += 1;
  }
  return out;
}

/** A `[text](url)` link at `start`, if it is one and points somewhere safe. */
function parseLink(s: string, start: number): { text: string; href: string; end: number } | null {
  let depth = 0;
  let close = -1;
  for (let j = start; j < s.length; j += 1) {
    const c = s[j];
    if (c === "\\") j += 1;
    else if (c === "[") depth += 1;
    else if (c === "]") {
      depth -= 1;
      if (depth === 0) {
        close = j;
        break;
      }
    }
  }
  if (close < 0 || s[close + 1] !== "(") return null;
  let parens = 0;
  let end = -1;
  for (let j = close + 1; j < s.length; j += 1) {
    if (s[j] === "(") parens += 1;
    else if (s[j] === ")") {
      parens -= 1;
      if (parens === 0) {
        end = j;
        break;
      }
    }
  }
  if (end < 0) return null;
  const href = s
    .slice(close + 2, end)
    .trim()
    .replace(/\s+"[^"]*"$/, "");
  if (!ALLOWED_URL.test(href)) return null;
  return { text: s.slice(start + 1, close), href, end: end + 1 };
}

/* ---------- inline: HTML → markdown ---------- */

const MARK: Record<string, string> = {
  b: "**",
  strong: "**",
  i: "*",
  em: "*",
  s: "~~",
  mark: "==",
};

/** Text, escaped so it reads back as the same text. */
function escapeText(text: string): string {
  let out = text
    .replace(/\\/g, "\\\\")
    .replace(/([*`[])/g, "\\$1")
    .replace(/~~/g, "\\~\\~")
    .replace(/==/g, "\\=\\=")
    .replace(/<(?=br>|u>|\/u>|!--|https?:|mailto:)/gi, "\\<")
    .replace(/:([a-z0-9_+-]+):/g, (whole, name: string) =>
      emojiFor(name) === undefined ? whole : `\\${whole}`,
    );
  if (/(^|[^\p{L}\p{N}_])_[^_\s][^_]*_(?![\p{L}\p{N}_])/u.test(out)) out = out.replace(/_/g, "\\_");
  if (/\$[^\s$](?:[^$]*[^\s\\$])?\$(?!\d)/.test(out)) out = out.replace(/\$/g, "\\$");
  return out;
}

/** Code's text between enough backticks that it can hold backticks itself. */
function codeSpan(code: string): string {
  const longest = Math.max(0, ...[...code.matchAll(/`+/g)].map((m) => m[0].length));
  const fence = "`".repeat(longest + 1);
  const pad = code.startsWith("`") || code.endsWith("`") ? " " : "";
  return `${fence}${pad}${code}${pad}${fence}`;
}

/**
 * Inline HTML as markdown: **bold**, *italic*, ~~strike~~, `code`, ==mark==,
 * <u>, links, footnote references, and $math$.
 */
export function htmlToMarkdownInline(html: string): string {
  let out = "";
  const links: { href: string; start: number }[] = [];
  let literal: { tag: "code" | "sup" | "var"; text: string } | null = null;
  for (const match of html.matchAll(TOKEN)) {
    const [whole, closing, rawTag, attrs, text] = match;
    if (whole.startsWith("<!--")) {
      if (!literal) out += whole;
      continue;
    }
    if (text !== undefined) {
      const decoded = decodeEntities(text).replace(/\u200b/g, "");
      if (literal) literal.text += decoded;
      else out += escapeText(decoded);
      continue;
    }
    const tag = (rawTag ?? "").toLowerCase();
    if (tag === "code" || tag === "sup" || tag === "var") {
      if (closing !== "/") literal = { tag, text: "" };
      else if (literal) {
        out +=
          literal.tag === "code"
            ? codeSpan(literal.text)
            : literal.tag === "sup"
              ? `[^${literal.text}]`
              : `$${literal.text}$`;
        literal = null;
      }
      continue;
    }
    const mark = MARK[tag];
    if (mark !== undefined) out += mark;
    else if (tag === "u") out += closing === "/" ? "</u>" : "<u>";
    else if (tag === "br") out += "<br>";
    else if (tag === "a") {
      if (closing !== "/") {
        links.push({
          href: decodeEntities(/href="([^"]*)"/.exec(attrs ?? "")?.[1] ?? ""),
          start: out.length,
        });
        out += "[";
      } else {
        const opened = links.pop();
        if (!opened) continue;
        const inner = out.slice(opened.start + 1);
        out =
          inner === opened.href
            ? `${out.slice(0, opened.start)}<${opened.href}>`
            : `${out}](${opened.href})`;
      }
    }
  }
  return out;
}

/* ---------- blocks → markdown ---------- */

const HEADING_LEVEL: Partial<Record<BlockType, number>> = {
  h1: 1,
  h2: 2,
  h3: 3,
  h4: 4,
  h5: 5,
  h6: 6,
};
const HEADING_OF = ["h1", "h2", "h3", "h4", "h5", "h6"] as const;

/** A line that starts with a tag, opening or closing. */
const HTML_START = /^ {0,3}<\/?([a-z][a-z0-9-]*)(?=[\s/>]|$)/i;
/** Tags that start something other than raw HTML: text's underlines and breaks, and collapsibles. */
const NOT_RAW_HTML = new Set(["u", "br", "details", "summary"]);
/** CommonMark's HTML block type 1: these run to their closing tag, blank lines and all. */
const HTML_VERBATIM = /^ {0,3}<(pre|script|style|textarea)(?=[\s>]|$)/i;
const HTML_VERBATIM_END = /<\/(?:pre|script|style|textarea)>/i;
/** CommonMark's HTML block type 6: block-level tags, which also interrupt a paragraph. */
const HTML_BLOCK_TAGS = new Set(
  (
    "address article aside base basefont blockquote body caption center col colgroup dd " +
    "dialog dir div dl dt fieldset figcaption figure footer form frame frameset h1 h2 h3 h4 " +
    "h5 h6 head header hr html iframe legend li link main menu menuitem nav noframes ol " +
    "optgroup option p param search section table tbody td tfoot th thead title tr track ul"
  ).split(" "),
);
const HTML_BLOCK_TAG = /^ {0,3}<\/?([a-z][a-z0-9]*)(?=[\s>]|\/>|$)/i;
/** CommonMark's HTML block type 7: a line that's one complete open or close tag, alone. */
const HTML_LONE_TAG =
  /^ {0,3}(?:<([a-z][a-z0-9-]*)(?:\s+[a-z_:][\w.:-]*(?:\s*=\s*(?:[^\s"'=<>`]+|'[^']*'|"[^"]*"))?)*\s*\/?>|<\/([a-z][a-z0-9-]*)\s*>)\s*$/i;
/** Images in a paragraph's raw HTML, which text can't show. */
const HTML_IMAGE = /<(?:img|picture|video)\b/i;

/**
 * How `line` starts raw HTML, as GitHub reads it: `verbatim` runs to its closing tag, `block`
 * to a blank line. `interrupting` is when a paragraph is open, which only block-level tags
 * and the verbatim ones can break into. Beyond CommonMark, a line that starts with a tag and
 * shows an image (a bot's badge) is kept as raw HTML too, so it's drawn and not rewritten,
 * even right under a line of text.
 */
function rawHtmlStart(line: string, interrupting: boolean): "verbatim" | "block" | null {
  if (HTML_VERBATIM.test(line)) return "verbatim";
  const block = HTML_BLOCK_TAG.exec(line)?.[1]?.toLowerCase();
  if (block !== undefined && HTML_BLOCK_TAGS.has(block)) return "block";
  const tag = HTML_START.exec(line)?.[1]?.toLowerCase();
  if (tag === undefined || NOT_RAW_HTML.has(tag)) return null;
  if (HTML_IMAGE.test(line)) return "block";
  if (interrupting) return null;
  const lone = HTML_LONE_TAG.exec(line);
  return lone && !/^(?:pre|script|style|textarea)$/i.test(lone[1] ?? lone[2] ?? "")
    ? "block"
    : null;
}

/** A paragraph that would read back as something else gets a backslash. */
function escapeLineStart(md: string): string {
  if (/^\d+[.)]\s/.test(md)) return md.replace(/^(\d+)([.)])/, "$1\\$2");
  if (/^([-*_])(\s*\1){2,}\s*$/.test(md)) return `\\${md}`;
  if (/^(#{1,6}(\s|$)|[-+]\s|>|~~~|\[[ xX]?\]\s|\$\$|<details|!\[|\|)/i.test(md)) return `\\${md}`;
  // Text that would read back as raw HTML.
  if (rawHtmlStart(md, false) !== null) return `\\${md}`;
  return md;
}

function tableMarkdown(b: Block): string {
  const width = Math.max(1, ...b.rows.map((row) => row.length));
  const line = (row: string[]) =>
    `| ${Array.from({ length: width }, (_, k) => htmlToMarkdownInline(row[k] ?? "").replace(/\|/g, "\\|")).join(" | ")} |`;
  const sep = Array.from({ length: width }, (_, k) => {
    const a = b.align[k] ?? null;
    return a === "left" ? ":---" : a === "center" ? ":---:" : a === "right" ? "---:" : "---";
  });
  const [head, ...body] = b.rows;
  return [line(head ?? []), `| ${sep.join(" | ")} |`, ...body.map(line)].join("\n");
}

/**
 * A block's hidden comments with the breaks they had: one or two newlines
 * before them (none at the start of the doc), and after them when the block
 * has text. Comments that ended on the block's own line end without a newline,
 * so its text stays on that line.
 */
function hiddenMarkdown(hidden: string, first: boolean, empty: boolean): string {
  const comments = hidden.replace(/^\n+|\n+$/g, "");
  const before = first ? "" : hidden.startsWith("\n\n") ? "\n\n" : "\n";
  const after = empty ? "" : hidden.endsWith("\n\n") ? "\n\n" : hidden.endsWith("\n") ? "\n" : "";
  return `${before}${comments}${after}`;
}

export function toMarkdown(blocks: readonly Block[]): string {
  // Empty paragraphs are only spacing in the editor; they don't save, unless they hold comments.
  const written = blocks.filter(
    (b) =>
      !(
        b.type === "p" &&
        plainText(b.html).trim() === "" &&
        b.hidden === "" &&
        !b.html.includes("<!--")
      ),
  );
  let out = "";
  let prev: Block | null = null;
  // Open lists: the width of each level's marker (children indent under it), and its count.
  let widths: number[] = [];
  let counts: number[] = [];
  for (const b of written) {
    const isList = LIST_TYPES.has(b.type);
    if (!isList) {
      widths = [];
      counts = [];
    }
    const text = htmlToMarkdownInline(b.html);
    let line: string;
    switch (b.type) {
      case "h1":
      case "h2":
      case "h3":
      case "h4":
      case "h5":
      case "h6":
        line = `${"#".repeat(HEADING_LEVEL[b.type] ?? 1)} ${text}`;
        break;
      case "bullet":
      case "numbered":
      case "todo": {
        const lvl = Math.min(b.lvl, widths.length);
        widths.length = lvl;
        if (b.type === "numbered") {
          counts.length = lvl + 1;
          counts[lvl] = (counts[lvl] ?? 0) + 1;
        } else counts.length = Math.min(counts.length, lvl);
        const marker = b.type === "numbered" ? `${String(counts[lvl] ?? 1)}. ` : "- ";
        const indent = " ".repeat(widths.reduce((sum, w) => sum + w, 0));
        widths.push(marker.length);
        line = `${indent}${marker}${b.type === "todo" ? `[${b.checked ? "x" : " "}] ` : ""}${text}`;
        break;
      }
      case "quote": {
        const prefix = Array.from({ length: b.lvl + 1 }, () => ">").join(" ");
        line = b.html
          .split(/<br\s*\/?>/)
          .map((part) => {
            const md = htmlToMarkdownInline(part);
            return md === "" ? prefix : `${prefix} ${md}`;
          })
          .join("\n");
        break;
      }
      case "callout":
        line = `> ${b.emoji || "💡"} ${text}`;
        break;
      case "code": {
        const code = plainText(b.html);
        const longest = Math.max(2, ...[...code.matchAll(/^`{3,}/gm)].map((m) => m[0].length));
        const fence = "`".repeat(longest + 1);
        line = `${fence}${FENCE[b.lang] ?? (b.lang === "Auto" ? "" : b.lang)}\n${code}\n${fence}`;
        break;
      }
      case "math":
        line = `$$\n${plainText(b.html)}\n$$`;
        break;
      case "table":
        line = tableMarkdown(b);
        break;
      case "footnote":
        line = `[^${b.fn}]: ${text}`;
        break;
      case "toggle":
        line = `<details${b.open ? " open" : ""}>\n<summary>${text}</summary>\n\n${b.body.trim() === "" ? "" : `${b.body.trim()}\n\n`}</details>`;
        break;
      case "divider":
        line = "---";
        break;
      case "html":
        line = b.body;
        break;
      case "image":
        line = `![${plainText(b.cap)}](${b.src.startsWith("data:") ? "" : imageDestination(b.src)})`;
        break;
      case "p":
        line = "  ".repeat(b.lvl) + escapeLineStart(text);
        break;
    }
    const tight =
      prev !== null &&
      ((isList &&
        LIST_TYPES.has(prev.type) &&
        (b.lvl > 0 || (b.type === "numbered") === (prev.type === "numbered"))) ||
        (b.type === "footnote" && prev.type === "footnote") ||
        (b.type === "html" && b.tight));
    const gap = prev === null ? "" : tight ? "\n" : "\n\n";
    out += (b.hidden === "" ? gap : hiddenMarkdown(b.hidden, prev === null, line === "")) + line;
    prev = b;
  }
  return out;
}

/* ---------- markdown → blocks ---------- */

const INDENTED_CODE = /^(?: {4}| {0,3}\t)(?=\s*\S)/;
const HR = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
const FENCE_OPEN = /^ {0,3}(`{3,}|~{3,})\s*([^`\s]*)[^`]*$/;
const HEADING = /^ {0,3}(#{1,6})(?:\s+(.*?))?(?:\s+#+)?\s*$/;
const QUOTE = /^ {0,3}((?:>\s?)+)(.*)$/;
const COMMENT_OPEN = /^ {0,3}<!--/;
/** An image's address as a markdown link destination: in angle brackets when it has spaces, as local paths can. */
function imageDestination(src: string): string {
  return /[\s()<>]/.test(src) ? `<${src.replace(/[<>\n]/g, "")}>` : src;
}
const IMAGE = /^!\[([^\]]*)\]\((?:<([^<>\n]*)>|(\S*?))(?:\s+"[^"]*")?\)\s*$/;
const FOOTNOTE = /^\[\^([^\]\s]+)\]:\s?(.*)$/;
const TABLE_SEP = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;
const DETAILS = /^\s*<details(\s+open)?\s*>(.*)$/i;
const SUMMARY = /<summary>(.*?)<\/summary>/i;

/** A table row's cells, split on pipes that aren't escaped. */
function cells(line: string): string[] {
  const trimmed = line
    .trim()
    .replace(/^\|/, "")
    .replace(/(?<!\\)\|$/, "");
  return trimmed.split(/(?<!\\)\|/).map((cell) => cell.trim());
}

function alignOf(cell: string): Align {
  const left = cell.startsWith(":");
  const right = cell.endsWith(":");
  return left && right ? "center" : right ? "right" : left ? "left" : null;
}

export function fromMarkdown(markdown: string): Block[] {
  if (markdown.trim() === "") return [makeBlock("p")];
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  // HTML comments read since the last block, for the next one to keep hidden; closed once
  // the next block's first line is read.
  let hidden = { text: "", closed: false };
  const out = {
    get length() {
      return blocks.length;
    },
    at: (k: number) => blocks[k],
    push(...added: Block[]) {
      for (const b of added) {
        if (hidden.closed) {
          b.hidden = hidden.text;
          hidden = { text: "", closed: false };
        }
        blocks.push(b);
      }
    },
  };
  let para: { lines: string[]; lvl: number } | null = null;
  // The indents of the list items open around the current line.
  let listIndents: number[] = [];
  const currentPara = () => para;
  const flush = () => {
    const open = para;
    para = null;
    if (!open) return;
    // A line ending in two spaces is a hard break; other line ends are spaces.
    const text = open.lines
      .map((l, k) =>
        k < open.lines.length - 1 && / {2,}$/.test(l) ? `${l.trimEnd()}<br>` : l.trim(),
      )
      .join(" ")
      .replace(/<br> /g, "<br>");
    out.push(makeBlock("p", markdownToHtmlInline(text), { lvl: open.lvl }));
  };
  // Whether the line being read is the rest of one a comment ended on.
  let sameLine = false;
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i] ?? "";
    let m: RegExpExecArray | null;
    if (raw.trim() === "") {
      flush();
      continue;
    }
    const blankBefore = !sameLine && i > 0 && (lines[i - 1] ?? "").trim() === "";
    const sep = sameLine ? "" : blankBefore ? "\n\n" : "\n";
    sameLine = false;
    if (COMMENT_OPEN.test(raw)) {
      // An HTML block of comments: it runs to the line that closes it, and can interrupt a
      // paragraph. Text after the close is read as its own line, so it stays visible.
      flush();
      const comment: string[] = [];
      for (; i < lines.length; i += 1) {
        const l = lines[i] ?? "";
        const close = l.indexOf("-->", comment.length === 0 ? l.indexOf("<!--") + 4 : 0);
        if (close < 0) {
          comment.push(l);
          continue;
        }
        const end = close + 3;
        const rest = l.slice(end);
        if (rest.trim() === "") comment.push(l);
        else {
          const gap = /^\s*/.exec(rest)?.[0] ?? "";
          comment.push(l.slice(0, end) + gap);
          lines[i] = rest.slice(gap.length);
          i -= 1;
          sameLine = true;
        }
        break;
      }
      hidden = { text: `${hidden.text}${sep}${comment.join("\n")}`, closed: false };
      continue;
    }
    if (hidden.text !== "" && !hidden.closed)
      hidden = { text: `${hidden.text}${sep}`, closed: true };
    const lead = /^(\s*)/.exec(raw)?.[1]?.replace(/\t/g, "    ") ?? "";
    const line = raw.trimStart();
    const listItem = /^([-*+•]|\d{1,9}[.)])\s+/.test(line) && !HR.test(raw);
    if (!listItem) listIndents = [];

    // Two or more indented lines are code. One alone is the editor's indented paragraph, and
    // after a list, indented lines belong to its item.
    const afterList = out.length > 0 && LIST_TYPES.has(out.at(out.length - 1)?.type ?? "p");
    if (
      currentPara() === null &&
      !listItem &&
      !afterList &&
      INDENTED_CODE.test(raw) &&
      INDENTED_CODE.test(lines[i + 1] ?? "")
    ) {
      const code: string[] = [];
      for (; i < lines.length; i += 1) {
        const l = lines[i] ?? "";
        if (l.trim() === "") {
          const next = lines.slice(i).find((rest) => rest.trim() !== "") ?? "";
          if (!INDENTED_CODE.test(next)) break;
          code.push("");
        } else if (INDENTED_CODE.test(l)) code.push(l.replace(INDENTED_CODE, ""));
        else break;
      }
      i -= 1;
      out.push(makeBlock("code", escapeHtml(code.join("\n"))));
      continue;
    }

    if ((m = FENCE_OPEN.exec(raw))) {
      flush();
      const fence = m[1] ?? "```";
      const label = m[2] ?? "";
      const code: string[] = [];
      for (i += 1; i < lines.length; i += 1) {
        const l = lines[i] ?? "";
        if (
          l.trimStart().startsWith(fence.charAt(0).repeat(fence.length)) &&
          l.trim().replace(/[`~]/g, "") === ""
        )
          break;
        code.push(l);
      }
      out.push(
        makeBlock("code", escapeHtml(code.join("\n")), {
          lang: label === "" ? "Auto" : (FENCE_ALIASES[label.toLowerCase()] ?? label),
        }),
      );
      continue;
    }
    if (line.startsWith("$$")) {
      flush();
      const same = /^\$\$(.+)\$\$\s*$/.exec(line);
      if (same) {
        out.push(makeBlock("math", escapeHtml((same[1] ?? "").trim())));
        continue;
      }
      const tex: string[] = [line.slice(2)].filter((t) => t.trim() !== "");
      for (i += 1; i < lines.length; i += 1) {
        const l = lines[i] ?? "";
        if (l.trim().endsWith("$$")) {
          const last = l.trim().slice(0, -2);
          if (last.trim() !== "") tex.push(last);
          break;
        }
        tex.push(l);
      }
      out.push(makeBlock("math", escapeHtml(tex.join("\n"))));
      continue;
    }
    const rawHtml = rawHtmlStart(raw, currentPara() !== null);
    if (rawHtml !== null) {
      // Raw HTML runs to a blank line (or a verbatim tag's close), as GitHub reads it, and is
      // kept exactly as written, on the paragraph's next line if it broke into one.
      const tight = currentPara() !== null;
      flush();
      const html: string[] = [];
      if (rawHtml === "verbatim") {
        for (; i < lines.length; i += 1) {
          const l = lines[i] ?? "";
          html.push(l);
          if (HTML_VERBATIM_END.test(l)) break;
        }
      } else {
        for (; i < lines.length && (lines[i] ?? "").trim() !== ""; i += 1)
          html.push(lines[i] ?? "");
        i -= 1;
      }
      out.push(makeBlock("html", "", { body: html.join("\n"), tight }));
      continue;
    }
    if ((m = DETAILS.exec(line))) {
      flush();
      const open = m[1] !== undefined;
      let summary = "";
      const body: string[] = [];
      let depth = 1;
      const first = m[2] ?? "";
      const firstSummary = SUMMARY.exec(first);
      if (firstSummary) summary = firstSummary[1] ?? "";
      for (i += 1; i < lines.length; i += 1) {
        const l = lines[i] ?? "";
        if (/^\s*<details[\s>]/i.test(l)) depth += 1;
        if (/^\s*<\/details>\s*$/i.test(l)) {
          depth -= 1;
          if (depth === 0) break;
        }
        const s = SUMMARY.exec(l);
        if (s && summary === "" && depth === 1) {
          summary = s[1] ?? "";
          continue;
        }
        body.push(l);
      }
      while (body.length && (body[0] ?? "").trim() === "") body.shift();
      while (body.length && (body[body.length - 1] ?? "").trim() === "") body.pop();
      out.push(
        makeBlock("toggle", markdownToHtmlInline(summary.trim()), { body: body.join("\n"), open }),
      );
      continue;
    }
    if (
      line.includes("|") &&
      TABLE_SEP.test(lines[i + 1] ?? "") &&
      (lines[i + 1] ?? "").includes("-")
    ) {
      flush();
      const head = cells(line);
      const align = cells(lines[i + 1] ?? "").map(alignOf);
      const rows = [head];
      for (
        i += 2;
        i < lines.length && (lines[i] ?? "").includes("|") && (lines[i] ?? "").trim() !== "";
        i += 1
      )
        rows.push(cells(lines[i] ?? ""));
      i -= 1;
      const width = Math.max(head.length, align.length);
      out.push(
        makeBlock("table", "", {
          rows: rows.map((row) =>
            Array.from({ length: width }, (_, k) => markdownToHtmlInline(row[k] ?? "")),
          ),
          align: Array.from({ length: width }, (_, k) => align[k] ?? null),
        }),
      );
      continue;
    }
    if ((m = HEADING.exec(raw)) && !line.startsWith("\\")) {
      flush();
      out.push(
        makeBlock(HEADING_OF[(m[1]?.length ?? 1) - 1] ?? "h6", markdownToHtmlInline(m[2] ?? "")),
      );
      continue;
    }
    if (HR.test(raw)) {
      flush();
      out.push(makeBlock("divider"));
      continue;
    }
    if (QUOTE.test(raw)) {
      flush();
      // Consecutive quote lines at one depth are one block; a deeper run nests.
      const run: { depth: number; text: string }[] = [];
      for (; i < lines.length; i += 1) {
        const q = QUOTE.exec(lines[i] ?? "");
        if (!q) break;
        run.push({ depth: (q[1] ?? ">").replace(/\s/g, "").length, text: q[2] ?? "" });
      }
      i -= 1;
      let k = 0;
      while (k < run.length) {
        const depth = run[k]?.depth ?? 1;
        const texts: string[] = [];
        while (k < run.length && run[k]?.depth === depth) {
          texts.push(run[k]?.text ?? "");
          k += 1;
        }
        while (texts.length && texts[texts.length - 1]?.trim() === "") texts.pop();
        while (texts.length && texts[0]?.trim() === "") texts.shift();
        if (!texts.length) continue;
        const first = texts[0] ?? "";
        const emoji =
          depth === 1 && texts.length === 1
            ? CALLOUT_EMOJI.find((e) => first.startsWith(`${e} `))
            : undefined;
        out.push(
          emoji === undefined
            ? makeBlock("quote", texts.map(markdownToHtmlInline).join("<br>"), {
                lvl: Math.min(5, depth - 1),
              })
            : makeBlock("callout", markdownToHtmlInline(first.slice(emoji.length + 1)), { emoji }),
        );
      }
      continue;
    }
    if ((m = IMAGE.exec(line))) {
      flush();
      out.push(makeBlock("image", "", { src: m[2] ?? m[3] ?? "", cap: escapeHtml(m[1] ?? "") }));
      continue;
    }
    if ((m = FOOTNOTE.exec(line))) {
      flush();
      out.push(makeBlock("footnote", markdownToHtmlInline(m[2] ?? ""), { fn: m[1] ?? "" }));
      continue;
    }
    if (listItem || /^\[( |x|X)?\]\s/.test(line)) {
      flush();
      const n = lead.length;
      while (listIndents.length && n < (listIndents[listIndents.length - 1] ?? 0))
        listIndents.pop();
      if (!listIndents.length || n > (listIndents[listIndents.length - 1] ?? 0))
        listIndents.push(n);
      const lvl = Math.min(5, listIndents.length - 1);
      if (
        (m = /^[-*+•]\s+\[( |x|X)\]\s+(.*)$/.exec(line)) ||
        (m = /^\[( |x|X)?\]\s+(.*)$/.exec(line))
      )
        out.push(
          makeBlock("todo", markdownToHtmlInline(m[2] ?? ""), {
            checked: m[1] !== undefined && m[1] !== " ",
            lvl,
          }),
        );
      else if ((m = /^[-*+•]\s+(.*)$/.exec(line)))
        out.push(makeBlock("bullet", markdownToHtmlInline(m[1] ?? ""), { lvl }));
      else if ((m = /^\d{1,9}[.)]\s+(.*)$/.exec(line)))
        out.push(makeBlock("numbered", markdownToHtmlInline(m[1] ?? ""), { lvl }));
      continue;
    }
    const lvl = Math.min(5, Math.floor(lead.length / 2));
    // flush() reassigns para, which TypeScript can't see here; read it through a call.
    const open = currentPara();
    if (open?.lvl === lvl) open.lines.push(line);
    else {
      flush();
      para = { lines: [line], lvl };
    }
  }
  flush();
  // Comments after the last block stay with an empty paragraph at the end, on their own
  // lines, so text typed there later doesn't join the last comment's line.
  if (hidden.text !== "")
    blocks.push(makeBlock("p", "", { hidden: hidden.closed ? hidden.text : `${hidden.text}\n` }));
  return blocks.length > 0 ? blocks : [makeBlock("p")];
}

/** Whether nothing has been written yet: only empty paragraphs, without hidden comments. */
export function isBlank(blocks: readonly Block[]): boolean {
  return blocks.every((b) => b.type === "p" && plainText(b.html).trim() === "" && b.hidden === "");
}
