/**
 * GitHub comment bodies are Markdown with some HTML in them, as bots like
 * Vercel and CodeRabbit write them. This turns that HTML into the Markdown
 * our renderer reads, and drops what GitHub doesn't show as text: link
 * definitions, comments and images. Code is left alone.
 */
export function githubMarkdown(text: string): string {
  // Fenced blocks are kept as they are; everything between them is cleaned.
  const parts = text.split(/(^```[^\n]*\n[\s\S]*?^```[^\n]*$)/m);
  return parts
    .map((part, index) => (index % 2 === 1 ? part : clean(part)))
    .join("")
    .replace(/^\n+/, "");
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

/** Drops `<!-- … -->` comments. An unclosed one stays text, as it did as a regex. */
function stripComments(text: string): string {
  let out = "";
  let from = 0;
  for (;;) {
    const open = text.indexOf("<!--", from);
    if (open < 0) break;
    const close = text.indexOf("-->", open + 4);
    if (close < 0) break;
    out += text.slice(from, open);
    from = close + 3;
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
const LIST_TAG = tag(String.raw`<\/?(?:dl|dt|dd)\bATTRS>`);
const IMAGE_TAG = tag(String.raw`<img\bATTRS>`);
const RELATIVE_TIME = tag(String.raw`<relative-time\bATTRS>([^<]*)<\/relative-time>`);
const DROPPED_TAG = tag(
  String.raw`<\/?(?:sup|sub|span|p|div|picture|source|kbd|small|center)\bATTRS>`,
);
const EMPHASIS = tag(String.raw`<(b|strong|i|em)\bATTRS>([^<]*?)<\/\1>`);
const BOLD_TAG = tag(String.raw`<\/?(?:b|strong)\bATTRS>`);
const ITALIC_TAG = tag(String.raw`<\/?(?:i|em)\bATTRS>`);

function clean(text: string): string {
  return stripComments(text.replace(/^.*\|.*$/gm, cleanTableRow))
    .replace(/^ {0,3}\[[^\]\n]+\]:[ \t]*\S[^\n]*(?:\n|$)/gm, "")
    .split(LINK_OR_CODE)
    .map((part, index) =>
      index % 2 === 1
        ? part
            .replace(CODE_ELEMENT, codeSpan)
            .replace(
              /^<a\b[^>]*?href="([^"]*)"[^>]*>([\s\S]*?)<\/a>$/i,
              (_match, href: string, label: string) => {
                const content = clean(label);
                return content.trim() === "" ? "" : `[${content}](${href})`;
              },
            )
        : inlineHtml(part),
    )
    .join("");
}

function inlineHtml(text: string): string {
  // See CODE_SEGMENT: every pattern stops at the next tag, so unclosed ones stay linear.
  // A heading that wraps a collapsible is unwrapped. Its content may hold other headings, and
  // stops only at the next heading that wraps a collapsible.
  return text
    .replace(HEADING_DETAILS, "$1")
    .replace(HEADING_OPEN, (_match, level: string) => `\n\n${"#".repeat(Number(level))} `)
    .replace(/<\/h[1-6]>/gi, "\n\n")
    .replace(/<\/(?:dt|dd)>/gi, "\n\n")
    .replace(LIST_TAG, "")
    .replace(IMAGE_TAG, "")
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(RELATIVE_TIME, "$1")
    .replace(DROPPED_TAG, "")
    .replace(EMPHASIS, emphasis)
    .replace(BOLD_TAG, "**")
    .replace(ITALIC_TAG, "*");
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
