/**
 * GitHub comment bodies are Markdown with some HTML in them, as bots like
 * Vercel and CodeRabbit write them. This turns that HTML into the Markdown
 * our renderer reads, and drops what GitHub doesn't show: link definitions,
 * comments and decorative images (no alt text). Images with alt text become
 * Markdown images, from a `<picture>`'s source for `scheme`. Code is left alone.
 */
const FENCE_OPEN = /^( *)(`{3,}(?!`)(?=[^`]*$)|~{3,})/;

export type ColorScheme = "light" | "dark";

export function githubMarkdown(text: string, scheme: ColorScheme = "light"): string {
  // Fenced blocks are kept as they are; everything between them is cleaned.
  const lines = text.replace(/\r\n?/g, "\n").split("\n");
  const out: string[] = [];
  let prose: string[] = [];
  let fence: { char: string; length: number; lines: string[] } | null = null;
  const flushProse = () => {
    if (prose.length === 0) return;
    out.push(clean(prose.join("\n"), scheme));
    prose = [];
  };
  for (const line of lines) {
    if (fence !== null) {
      fence.lines.push(line);
      const trimmed = line.trim();
      if (trimmed.length >= fence.length && trimmed === fence.char.repeat(trimmed.length)) {
        out.push(fence.lines.join("\n"));
        fence = null;
      }
      continue;
    }
    const open = FENCE_OPEN.exec(line);
    if (open !== null) {
      flushProse();
      const marker = open[2] ?? "```";
      fence = { char: marker.charAt(0), length: marker.length, lines: [line] };
      continue;
    }
    prose.push(line);
  }
  if (fence !== null) out.push(fence.lines.join("\n"));
  flushProse();
  return out.join("\n").replace(/^\n+/, "");
}

/*
 * Comment bodies are untrusted, so every pattern here stays linear when tags
 * don't close: a tag's attributes (`ATTRS`) stop at the next tag outside
 * quotes, and an element's content can't run past the next tag of its own
 * kind. Otherwise each of `"<span ".repeat(n)` would scan to the end of the text.
 *
 * A double-quoted value may hold `<`, as in `title="a<b"`, but not `>`. A quote
 * that doesn't close before the tag's `>` is read as a character.
 */
const ATTRS = String.raw`(?:[^<>"]|"[^">]*"|"(?=[^">]*>))*`;
const tag = (source: string, flags = "gi") => new RegExp(source.replaceAll("ATTRS", ATTRS), flags);
const CODE_SEGMENT = tag(
  String.raw`(<code\bATTRS>(?:(?!<code\b)[\s\S])*?<\/code>|\`[^\`\n]*\`)`,
  "i",
);
const IMAGE_DEST = String.raw`(?:<[^<>\n]*>|(?:[^()<>\s]|\([^()\s]*\))+)`;
const LINKED_IMAGE = new RegExp(
  String.raw`\[!\[([^\]\n]*)\]\(${IMAGE_DEST}(?:\s+"[^"\n]*")?\)\]\((${IMAGE_DEST})(?:\s+"[^"\n]*")?\)`,
  "g",
);
const MARKDOWN_IMAGE = new RegExp(
  String.raw`!\[([^\]\n]*)\]\(${IMAGE_DEST}(?:\s+"[^"\n]*")?\)`,
  "g",
);
const MARKDOWN_LINK = new RegExp(String.raw`\[([^\]\n]+)\]\(${IMAGE_DEST}(?:\s+"[^"\n]*")?\)`, "g");

function escapeRegex(value: string): string {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function mapOutsideCode(text: string, transform: (chunk: string) => string): string {
  return text
    .split(CODE_SEGMENT)
    .map((part, index) => (index % 2 === 1 ? part : transform(part)))
    .join("");
}

/** Splits a Markdown table row on unescaped `|` outside inline code spans. */
function splitTableCells(line: string): string[] {
  const cells: string[] = [];
  let current = "";
  const parts = line.split(CODE_SEGMENT);
  for (let partIndex = 0; partIndex < parts.length; partIndex++) {
    const part = parts[partIndex] ?? "";
    if (partIndex % 2 === 1) {
      current += part;
      continue;
    }
    for (let i = 0; i < part.length; i++) {
      const ch = part[i] ?? "";
      if (ch === "\\" && part[i + 1] === "|") {
        current += "\\|";
        i += 1;
      } else if (ch === "|") {
        cells.push(current);
        current = "";
      } else {
        current += ch;
      }
    }
  }
  cells.push(current);
  return cells;
}

/** Visible text of a table cell outside code spans and image/link URLs. */
function visibleCellText(cell: string): string {
  return mapOutsideCode(cell, (chunk) =>
    chunk
      .replace(MARKDOWN_IMAGE, " ")
      .replace(MARKDOWN_LINK, "$1")
      .replace(/<[^<>]+>/g, " "),
  );
}

function containsWholePhrase(haystack: string, needle: string): boolean {
  const pattern = new RegExp(
    `(?:^|[^\\p{L}\\p{N}_])${escapeRegex(needle)}(?:$|[^\\p{L}\\p{N}_])`,
    "iu",
  );
  return pattern.test(haystack);
}

function cleanTableRow(line: string): string {
  const withoutBreaks = mapOutsideCode(line, (chunk) => chunk.replace(/<br\s*\/?>/gi, " "));
  return splitTableCells(withoutBreaks)
    .map((cell) => cleanTableCell(cell))
    .join("|");
}

function cleanTableCell(cell: string): string {
  // Unwrap linked badge images like `[![Docs](badge.svg)](url)` into `[Docs](url)`.
  const unwrapped = mapOutsideCode(cell, (chunk) =>
    chunk.replace(LINKED_IMAGE, (_match, alt: string, href: string) => {
      const label = alt.trim();
      return label === "" ? "" : `[${label}](${href})`;
    }),
  );
  // Drop empty-alt icons or status badge images whose alt text duplicates visible text/link in the same cell.
  const visible = visibleCellText(unwrapped);
  return mapOutsideCode(unwrapped, (chunk) =>
    chunk
      .replace(MARKDOWN_IMAGE, (match, alt: string) => {
        const label = alt.trim();
        if (label === "") return "";
        if (containsWholePhrase(visible, label)) return "";
        return match;
      })
      .replace(/[ \t]{2,}/g, " "),
  );
}

const CODE_OPEN_AT = tag(String.raw`<code\bATTRS>`, "iy");
const CODE_CLOSE = /<\/code>/gi;

/** Drops `<!-- … -->` comments outside inline code spans. An unclosed comment stays text. */
function stripComments(text: string): string {
  let out = "";
  let from = 0;
  let i = 0;
  let noMoreCodeClose = false;
  while (i < text.length) {
    const ch = text[i];
    if (ch === "`") {
      let ticks = 1;
      while (text[i + ticks] === "`") ticks += 1;
      const lineEnd = text.indexOf("\n", i + ticks);
      const limit = lineEnd < 0 ? text.length : lineEnd;
      const needle = "`".repeat(ticks);
      let search = i + ticks;
      let close = -1;
      while (search < limit) {
        const found = text.indexOf(needle, search);
        if (found < 0 || found >= limit) break;
        if (text[found - 1] !== "`" && text[found + ticks] !== "`") {
          close = found + ticks;
          break;
        }
        search = found + 1;
      }
      i = close < 0 ? i + ticks : close;
      continue;
    }
    if (ch === "<") {
      if (text.startsWith("<!--", i)) {
        const close = text.indexOf("-->", i + 4);
        if (close < 0) break;
        out += text.slice(from, i);
        i = close + 3;
        from = i;
        continue;
      }
      if (!noMoreCodeClose) {
        CODE_OPEN_AT.lastIndex = i;
        if (CODE_OPEN_AT.exec(text) !== null) {
          CODE_CLOSE.lastIndex = CODE_OPEN_AT.lastIndex;
          const closeMatch = CODE_CLOSE.exec(text);
          if (closeMatch !== null) {
            i = CODE_CLOSE.lastIndex;
            continue;
          }
          noMoreCodeClose = true;
        }
      }
    }
    i += 1;
  }
  return out + text.slice(from);
}

const LINK_OR_CODE = tag(
  String.raw`(<a\bATTRS>(?:(?!<a\b)[\s\S])*?<\/a>|<code\bATTRS>(?:(?!<code\b)[\s\S])*?<\/code>|\`[^\`\n]*\`)`,
  "i",
);
const CODE_ELEMENT = tag(String.raw`^<code\bATTRS>([\s\S]*?)<\/code>$`, "i");
const HEADING_DETAILS = tag(
  String.raw`<h[1-6]\bATTRS>\s*(<details\b(?:(?!<h[1-6]\bATTRS>\s*<details\b)[\s\S])*?<\/details>)\s*<\/h[1-6]>`,
);
const HEADING_OPEN = tag(String.raw`<h([1-6])\bATTRS>`);
const DETAILS_OPEN = tag(String.raw`<details\bATTRS>`);
const DETAILS_CLOSE = /<\/details\s*>/gi;
// CodeRabbit indents a collapsible's content with a blockquote around it.
const BLOCKQUOTE_TAG = tag(String.raw`<\/?blockquote\bATTRS>`);
const LIST_TAG = tag(String.raw`<\/?(?:dl|dt|dd)\bATTRS>`);
const IMAGE_TAG = tag(String.raw`<img\bATTRS>`);
// A picture's content stops at the next picture tag, like CODE_SEGMENT's elements.
const PICTURE = tag(String.raw`<picture\bATTRS>((?:(?!<\/?picture\b)[\s\S])*?)<\/picture>`);
const SOURCE_TAG = tag(String.raw`<source\bATTRS>`);
const ALERT = /^((?: {0,3}>[ \t]?)+)\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\][ \t]*$/gim;
const RELATIVE_TIME = tag(String.raw`<relative-time\bATTRS>([^<]*)<\/relative-time>`);
const DROPPED_TAG = tag(
  String.raw`<\/?(?:sup|sub|span|p|div|picture|source|kbd|small|center)\bATTRS>`,
);
const INLINE_ICON_TAG = String.raw`(?:<img\bATTRS>|<\/?(?:picture|source|span)\bATTRS>)`;
const MARKDOWN_BOLD_OPEN_ICON = tag(String.raw`(^|[\s(>\[])\*\*${INLINE_ICON_TAG}+[ \t]+(?=\S)`);
const MARKDOWN_BOLD_CLOSE_ICON = tag(
  String.raw`(?<=\S)[ \t]+${INLINE_ICON_TAG}+\*\*(?=$|[\s.,;:!?)\]'"])`,
);
const EMPHASIS = tag(String.raw`<(b|strong|i|em)\bATTRS>([^<]*?)<\/\1>`);
const BOLD_TAG = tag(String.raw`<\/?(?:b|strong)\bATTRS>`);
const ITALIC_TAG = tag(String.raw`<\/?(?:i|em)\bATTRS>`);

function clean(text: string, scheme: ColorScheme): string {
  const parts = stripComments(text.replace(/^.*\|.*$/gm, cleanTableRow))
    .replace(/^ {0,3}\[[^\]\n]+\]:[ \t]*\S[^\n]*(?:\n|$)/gm, "")
    .replace(ALERT, (_match, quote: string, kind: string) => `${quote}**${alertLabel(kind)}**`)
    .split(LINK_OR_CODE);
  return parts
    .map((part, index) =>
      index % 2 === 1
        ? part
            .replace(CODE_ELEMENT, codeSpan)
            .replace(
              /^<a\b[^>]*?href="([^"]*)"[^>]*>([\s\S]*?)<\/a>$/i,
              (_match, href: string, label: string) => {
                // Linked images don't render, so a linked image is labeled by its alt text.
                const content = clean(imagesAsText(label), scheme);
                // Brackets in the text would end the link's text early.
                const text = content.replace(/(?<!\\)[[\]]/g, "\\$&");
                return content.trim() === "" ? "" : `[${text}](${href})`;
              },
            )
        : inlineHtml(part, scheme, { start: index === 0, end: index === parts.length - 1 }),
    )
    .join("");
}

/**
 * Whether a prose part's start and end are a line's start and end. Every prose part but
 * the first follows a code span or link, and every one but the last is followed by one.
 */
interface Edges {
  start: boolean;
  end: boolean;
}

function inlineHtml(text: string, scheme: ColorScheme, edges: Edges): string {
  // See CODE_SEGMENT: every pattern stops at the next tag, so unclosed ones stay linear.
  // A heading that wraps a collapsible is unwrapped. Its content may hold other headings, and
  // stops only at the next heading that wraps a collapsible.
  const lineStart = (whole: string, offset: number) => onlySpacesBefore(whole, offset, edges.start);
  const lineEnd = (whole: string, offset: number) => onlySpacesAfter(whole, offset, edges.end);
  return (
    text
      .replace(HEADING_DETAILS, "$1")
      .replace(HEADING_OPEN, (_match, level: string) => `\n\n${"#".repeat(Number(level))} `)
      .replace(/<\/h[1-6]>/gi, "\n\n")
      .replace(BLOCKQUOTE_TAG, "")
      // Collapsibles start and end on lines of their own, as the renderer reads them.
      .replace(DETAILS_OPEN, (open, offset: number, whole: string) => {
        const plain = /\sopen\b/i.test(open) ? "<details open>" : "<details>";
        return lineStart(whole, offset) ? plain : `\n${plain}`;
      })
      .replace(DETAILS_CLOSE, (close, offset: number, whole: string) => {
        const before = lineStart(whole, offset) ? "" : "\n";
        const after = lineEnd(whole, offset + close.length) ? "" : "\n";
        return `${before}</details>${after}`;
      })
      .replace(/<\/(?:dt|dd)>/gi, "\n\n")
      .replace(LIST_TAG, "")
      .replace(MARKDOWN_BOLD_OPEN_ICON, "$1**")
      .replace(MARKDOWN_BOLD_CLOSE_ICON, "**")
      .replace(PICTURE, (_match, content: string) => pictureImage(content, scheme))
      .replace(IMAGE_TAG, (img) => markdownImage(attribute(img, "alt"), attribute(img, "src")))
      .replace(/<br\s*\/?>/gi, "\n")
      .replace(RELATIVE_TIME, "$1")
      .replace(DROPPED_TAG, "")
      .replace(EMPHASIS, emphasis)
      .replace(BOLD_TAG, "**")
      .replace(ITALIC_TAG, "*")
  );
}

/**
 * Whether only spaces come before `offset` on its line. Reads back no further than that;
 * `atStart` answers for the text's own start.
 */
function onlySpacesBefore(text: string, offset: number, atStart: boolean): boolean {
  for (let at = offset - 1; at >= 0; at--) {
    const ch = text[at];
    if (ch === "\n") return true;
    if (ch !== " " && ch !== "\t") return false;
  }
  return atStart;
}

/** Whether only spaces come after `offset` on its line; `atEnd` answers for the text's end. */
function onlySpacesAfter(text: string, offset: number, atEnd: boolean): boolean {
  for (let at = offset; at < text.length; at++) {
    const ch = text[at];
    if (ch === "\n") return true;
    if (ch !== " " && ch !== "\t") return false;
  }
  return atEnd;
}

/**
 * Bold or italic HTML as Markdown. Spaces at its edges, as a dropped icon
 * leaves, go outside the delimiters: `** Low**` isn't bold.
 */
function emphasis(
  match: string,
  tag: string,
  content: string,
  offset: number,
  whole: string,
): string {
  const text = content.trim();
  if (text === "") return content;
  const mark = /^(?:b|strong)$/i.test(tag) ? "**" : "*";
  // An edge space next to one already outside isn't doubled, but line breaks are kept. The
  // text may end where a link or code was split out, so an edge with nothing beside it keeps
  // its spaces.
  const edge = (space: string, beside: string | undefined) =>
    beside !== undefined && /\s/.test(beside) ? space.replace(/[^\n]/g, "") : space;
  const before = edge(/^\s*/.exec(content)?.[0] ?? "", whole[offset - 1]);
  const after = edge(/\s*$/.exec(content)?.[0] ?? "", whole[offset + match.length]);
  return `${before}${mark}${text}${mark}${after}`;
}

function codeSpan(_match: string, content: string): string {
  const longest = (content.match(/`+/g) ?? []).reduce(
    (length, run) => Math.max(length, run.length),
    0,
  );
  const delimiter = "`".repeat(longest + 1);
  const padding =
    content.startsWith("`") ||
    content.endsWith("`") ||
    (content.startsWith(" ") && content.endsWith(" ") && /[^ ]/.test(content))
      ? " "
      : "";
  return `${delimiter}${padding}${content}${padding}${delimiter}`;
}

function alertLabel(kind: string): string {
  return kind.charAt(0).toUpperCase() + kind.slice(1).toLowerCase();
}

/** An attribute's value in one tag, quoted either way; null when it's missing. */
function attribute(tagText: string, name: string): string | null {
  const match = new RegExp(String.raw`\s${name}\s*=\s*(?:"([^"]*)"|'([^']*)')`, "i").exec(tagText);
  return match === null ? null : (match[1] ?? match[2] ?? null);
}

/** A picture's image: its `<source>` for the scheme, or else its `<img>`. */
function pictureImage(content: string, scheme: ColorScheme): string {
  const img = IMAGE_TAG.exec(content);
  IMAGE_TAG.lastIndex = 0;
  if (img === null) return "";
  const source = [...content.matchAll(SOURCE_TAG)]
    .map(([tagText]) => tagText)
    .find((tagText) =>
      new RegExp(String.raw`prefers-color-scheme:\s*${scheme}\b`, "i").test(
        attribute(tagText, "media") ?? "",
      ),
    );
  const srcset = source === undefined ? null : attribute(source, "srcset");
  // A srcset may list several candidates; the first address is enough.
  const sourceUrl = srcset?.trim().split(/[\s,]+/)[0];
  return markdownImage(attribute(img[0], "alt"), sourceUrl ?? attribute(img[0], "src"));
}

/** A Markdown image, or nothing for a decorative image (no alt text) or one without a source. */
function markdownImage(alt: string | null, src: string | null): string {
  const text = alt?.trim() ?? "";
  const url = src?.trim() ?? "";
  if (text === "" || url === "") return "";
  const label = text.replace(/[[\]\\]/g, "\\$&");
  const destination = /[\s()<>]/.test(url) ? `<${url.replace(/[<>]/g, "")}>` : url;
  return `![${label}](${destination})`;
}

/** Pictures and images replaced by their alt text. */
function imagesAsText(text: string): string {
  const alt = (tagText: string) => attribute(tagText, "alt")?.trim() ?? "";
  return text
    .replace(PICTURE, (_match, content: string) => {
      const img = IMAGE_TAG.exec(content);
      IMAGE_TAG.lastIndex = 0;
      return img === null ? "" : alt(img[0]);
    })
    .replace(IMAGE_TAG, alt);
}
