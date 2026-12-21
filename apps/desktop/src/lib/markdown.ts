/**
 * The Markdown agents and issue trackers write, read well enough to show it:
 * headings, lists (with task boxes), quotes, rules, fenced code, and inline
 * code, bold, italics, strikethrough, links, images, bare URLs,
 * and tables.
 * Anything else is text.
 */

export type Inline =
  | { kind: "text"; text: string }
  | { kind: "code"; text: string }
  | { kind: "strong"; parts: Inline[] }
  | { kind: "emphasis"; parts: Inline[] }
  | { kind: "strike"; parts: Inline[] }
  /** `external` for web links; otherwise `href` is a file path or other target. */
  | { kind: "image"; text: string; href: string; external: boolean }
  | { kind: "link"; text: string; href: string; external: boolean };

export type Block =
  | { kind: "code"; text: string; language: string; unclosed?: true }
  | { kind: "paragraph"; parts: Inline[] }
  | { kind: "heading"; level: number; parts: Inline[] }
  | { kind: "list"; ordered: boolean; start: number; items: ListItem[] }
  | { kind: "table"; headers: Inline[][]; rows: Inline[][][] }
  | { kind: "details"; open: boolean; summary: Inline[]; blocks: Block[] }
  | { kind: "quote"; blocks: Block[] }
  | { kind: "rule" };

/** `checked` is null for an ordinary item, or the state of a `[ ]`/`[x]` task. */
interface ListItem {
  checked: boolean | null;
  blocks: Block[];
}

const PUNCTUATION = String.raw`[!-/:-@[-\x60{-~]`;
const DESTINATION = String.raw`(<[^<>\n]*>|(?:[^()<>\s]|\([^()\s]*\))+)`;
const INLINE = new RegExp(
  [
    String.raw`\\(${PUNCTUATION})`,
    "(?<!`)(`+)(?!`)([^\\n]*?)(?<!`)\\2(?!`)",
    String.raw`!\[([^\]\n]*)\]\(${DESTINATION}(?:\s+"[^"\n]*")?\)`,
    String.raw`\[((?:\\[^\n]|[^\]\\\n])+)\]\(${DESTINATION}(?:\s+"[^"\n]*")?\)`,
    String.raw`<(https?:\/\/[^>\s]+)>`,
    String.raw`\*\*(?!\s)(.+?)(?<!\s)\*\*`,
    String.raw`(?<!\w)__(?!\s)(.+?)(?<!\s)__(?!\w)`,
    String.raw`~~(?!\s)(.+?)(?<!\s)~~`,
    String.raw`\*(?![\s*])([^*\n]+?)(?<!\s)\*`,
    String.raw`(?<!\w)_(?![\s_])([^_\n]+?)(?<!\s)_(?!\w)`,
    String.raw`(https?:\/\/(?:[^\s()<>\]]|\([^()\s]*\))*(?:[^\s()<>\].,;:!?'"]|\([^()\s]*\)))`,
    String.raw`:codex-file-citation\{path="([^"\n]+)"(?: [^}\n]*)?\}`,
  ].join("|"),
  "g",
);
const ESCAPE = new RegExp(String.raw`\\(${PUNCTUATION})`, "g");

const FENCE = /^( *)(`{3,}(?!`)(?=[^`]*$)|~{3,})/;
const DETAILS = /^\s*<details(\s+open)?\s*>/i;
const HEADING = /^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$/;
const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
const QUOTE = /^ {0,3}> ?(.*)$/;
const ITEM = /^( *)([-*+]|\d{1,9}[.)])( +|$)(.*)$/;
const TASK = /^\[([ xX])\](?: +|$)(.*)$/;
const TABLE_SEPARATOR = /^:?-+:?$/;

function tableCells(line: string): string[] {
  return line
    .trim()
    .replace(/^\||\|$/g, "")
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim());
}

function tableColumns(lines: readonly string[], at: number): number {
  const header = lines[at] ?? "";
  const separator = lines[at + 1] ?? "";
  if (!header.includes("|") || !separator.includes("|")) return 0;
  const columns = tableCells(header).length;
  return columns > 0 &&
    tableCells(separator).length === columns &&
    tableCells(separator).every((cell) => TABLE_SEPARATOR.test(cell))
    ? columns
    : 0;
}

const isExternal = (href: string) => /^https?:\/\//i.test(href);
const unescape = (text: string) => text.replace(ESCAPE, "$1");

export function parseInline(text: string): Inline[] {
  const parts: Inline[] = [];
  let last = 0;
  const pushText = (chunk: string) => {
    if (chunk === "") return;
    const previous = parts.at(-1);
    if (previous?.kind === "text") previous.text += chunk;
    else parts.push({ kind: "text", text: chunk });
  };
  for (const match of text.matchAll(INLINE)) {
    const index = match.index;
    pushText(text.slice(last, index));
    const [
      whole,
      escaped,
      ,
      rawCode,
      alt,
      rawSource,
      label,
      rawTarget,
      autolink,
      strong,
      strongUnderscore,
      strike,
      emphasis,
      emphasisUnderscore,
      url,
      citationPath,
    ] = match;
    const code =
      rawCode?.startsWith(" ") && rawCode.endsWith(" ") && /[^ ]/.test(rawCode)
        ? rawCode.slice(1, -1)
        : rawCode;
    const source = rawSource === undefined ? undefined : unescape(rawSource.replace(/^<|>$/g, ""));
    const target = rawTarget === undefined ? undefined : unescape(rawTarget.replace(/^<|>$/g, ""));
    if (escaped !== undefined) pushText(escaped);
    else if (code !== undefined)
      parts.push(
        /^https?:\/\/\S+$/i.test(code)
          ? { kind: "link", text: code, href: code, external: true }
          : { kind: "code", text: code },
      );
    else if (source !== undefined)
      parts.push({
        kind: "image",
        text: unescape(alt ?? "") || "Image",
        href: source,
        external: isExternal(source),
      });
    else if (label !== undefined && target !== undefined)
      parts.push({
        kind: "link",
        text: unescape(label),
        href: target,
        external: isExternal(target),
      });
    else if (autolink !== undefined)
      parts.push({ kind: "link", text: autolink, href: autolink, external: true });
    else if (strong !== undefined || strongUnderscore !== undefined)
      parts.push({ kind: "strong", parts: parseInline(strong ?? strongUnderscore ?? "") });
    else if (strike !== undefined) parts.push({ kind: "strike", parts: parseInline(strike) });
    else if (emphasis !== undefined || emphasisUnderscore !== undefined)
      parts.push({ kind: "emphasis", parts: parseInline(emphasis ?? emphasisUnderscore ?? "") });
    else if (url !== undefined) parts.push({ kind: "link", text: url, href: url, external: true });
    else if (citationPath !== undefined)
      parts.push({
        kind: "link",
        text: citationPath.split("/").at(-1) ?? citationPath,
        href: citationPath,
        external: false,
      });
    last = index + whole.length;
  }
  pushText(text.slice(last));
  return parts;
}

export function parseMarkdown(text: string): Block[] {
  const lines = text
    .replace(/\r\n?/g, "\n")
    .split("\n")
    .map((line) => line.replace(/^\t+/, (tabs) => "    ".repeat(tabs.length)));
  return parseBlocks(lines);
}

const indentOf = (line: string) => line.length - line.trimStart().length;

/** Whether a line starts a new block, and so ends a paragraph before it. */
function startsBlock(line: string): boolean {
  const item = ITEM.exec(line);
  return (
    DETAILS.test(line) ||
    FENCE.test(line) ||
    HEADING.test(line) ||
    RULE.test(line) ||
    QUOTE.test(line) ||
    (item !== null && (item[4] ?? "") !== "")
  );
}

function parseBlocks(lines: readonly string[]): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  const flush = () => {
    if (paragraph.length === 0) return;
    blocks.push({ kind: "paragraph", parts: parseInline(paragraph.join("\n")) });
    paragraph = [];
  };

  let at = 0;
  while (at < lines.length) {
    const line = lines[at] ?? "";
    if (line.trim() === "") {
      flush();
      at += 1;
      continue;
    }

    const details = DETAILS.exec(line);
    if (details) {
      flush();
      const body: string[] = [line.slice(details[0].length)];
      let depth = 1;
      let fenceMarker = "";
      at += 1;
      while (at < lines.length) {
        const next = lines[at] ?? "";
        at += 1;
        const fence = FENCE.exec(next);
        if (fenceMarker !== "") {
          const trimmed = next.trim();
          if (
            trimmed.length >= fenceMarker.length &&
            trimmed === fenceMarker.charAt(0).repeat(trimmed.length)
          )
            fenceMarker = "";
        } else if (fence) fenceMarker = fence[2] ?? "";
        else {
          if (DETAILS.test(next)) depth += 1;
          if (/^\s*<\/details>\s*$/i.test(next)) {
            depth -= 1;
            if (depth === 0) break;
          }
        }
        body.push(next);
      }
      const content = body.join("\n");
      const summary = /^\s*<summary>([\s\S]*?)<\/summary>/i.exec(content);
      blocks.push({
        kind: "details",
        open: details[1] !== undefined,
        summary: parseInline(summary?.[1] ?? "Details"),
        blocks: parseMarkdown(summary ? content.slice(summary[0].length) : content),
      });
      continue;
    }

    const columns = tableColumns(lines, at);
    if (columns > 0) {
      flush();
      const headers = tableCells(line).map(parseInline);
      const rows: Inline[][][] = [];
      at += 2;
      while (at < lines.length && (lines[at] ?? "").trim() !== "") {
        const cells = tableCells(lines[at] ?? "");
        if (cells.length !== columns) break;
        rows.push(cells.map(parseInline));
        at += 1;
      }
      blocks.push({ kind: "table", headers, rows });
      continue;
    }

    const fence = FENCE.exec(line);
    if (fence) {
      flush();
      const indent = (fence[1] ?? "").length;
      const marker = fence[2] ?? "```";
      const body: string[] = [];
      let closed = false;
      at += 1;
      while (at < lines.length) {
        const next = lines[at] ?? "";
        const trimmed = next.trim();
        at += 1;
        if (
          trimmed.length >= marker.length &&
          trimmed === marker.charAt(0).repeat(trimmed.length)
        ) {
          closed = true;
          break;
        }
        body.push(next.slice(Math.min(indent, indentOf(next))));
      }
      blocks.push({
        kind: "code",
        text: body.join("\n"),
        language: line.slice(fence[0].length).trim().split(/\s+/)[0]?.toLowerCase() ?? "",
        ...(closed ? {} : { unclosed: true as const }),
      });
      continue;
    }

    const heading = HEADING.exec(line);
    if (heading) {
      flush();
      blocks.push({
        kind: "heading",
        level: (heading[1] ?? "#").length,
        parts: parseInline(heading[2] ?? ""),
      });
      at += 1;
      continue;
    }

    if (RULE.test(line)) {
      flush();
      blocks.push({ kind: "rule" });
      at += 1;
      continue;
    }

    if (QUOTE.test(line)) {
      flush();
      const body: string[] = [];
      while (at < lines.length) {
        const next = lines[at] ?? "";
        const quoted = QUOTE.exec(next);
        if (quoted) body.push(quoted[1] ?? "");
        // A lazy continuation of the quote's last paragraph.
        else if (next.trim() !== "" && (body.at(-1) ?? "").trim() !== "" && !startsBlock(next))
          body.push(next);
        else break;
        at += 1;
      }
      blocks.push({ kind: "quote", blocks: parseBlocks(body) });
      continue;
    }

    if (ITEM.test(line)) {
      flush();
      const [list, next] = parseList(lines, at);
      blocks.push(list);
      at = next;
      continue;
    }

    paragraph.push(line.trim());
    at += 1;
  }
  flush();
  return blocks;
}

/** A list starting at `start`, and the index of the first line after it. */
function parseList(lines: readonly string[], start: number): [Block, number] {
  const first = ITEM.exec(lines[start] ?? "");
  const indent = (first?.[1] ?? "").length;
  const ordered = /^\d/.test(first?.[2] ?? "");
  const items: ListItem[] = [];

  let at = start;
  while (at < lines.length) {
    const item = ITEM.exec(lines[at] ?? "");
    if (!item) break;
    const [, itemIndent = "", marker = "", gap = "", text = ""] = item;
    if (itemIndent.length !== indent || /^\d/.test(marker) !== ordered) break;
    // Where the item's own content starts; deeper lines belong to it.
    const contentIndent = indent + marker.length + (gap.length > 4 || text === "" ? 1 : gap.length);

    const task = TASK.exec(text);
    const content = [task ? (task[2] ?? "") : text];
    at += 1;
    while (at < lines.length) {
      const next = lines[at] ?? "";
      if (next.trim() === "") content.push("");
      else if (indentOf(next) > indent)
        content.push(next.slice(Math.min(indentOf(next), contentIndent)));
      // A lazy continuation of the item's last paragraph.
      else if ((content.at(-1) ?? "") !== "" && !startsBlock(next)) content.push(next.trim());
      else break;
      at += 1;
    }
    // Blank lines between items or after the list aren't part of this item.
    while (content.length > 1 && content.at(-1) === "") content.pop();

    items.push({
      checked: task ? (task[1] ?? " ") !== " " : null,
      blocks: parseBlocks(content),
    });
  }

  const startNumber = ordered ? Number.parseInt(first?.[2] ?? "1", 10) : 1;
  return [{ kind: "list", ordered, start: startNumber, items }, at];
}

function inlineText(parts: readonly Inline[]): string {
  return parts.map((part) => ("parts" in part ? inlineText(part.parts) : part.text)).join("");
}

/** The text a reader sees, for one-line places like titles: link labels, no markup. */
export function plainText(text: string): string {
  return inlineText(parseInline(text));
}
