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

const CODE_SEGMENT = /(<code\b[^>]*>[\s\S]*?<\/code>|`[^`\n]*`)/i;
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
      .replace(/<[^>]+>/g, " "),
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

function clean(text: string): string {
  return text
    .replace(/^.*\|.*$/gm, cleanTableRow)
    .replace(/<!--[\s\S]*?-->/g, "")
    .replace(/^ {0,3}\[[^\]\n]+\]:[ \t]*\S[^\n]*(?:\n|$)/gm, "")
    .split(/(<a\b[^>]*>[\s\S]*?<\/a>|<code\b[^>]*>[\s\S]*?<\/code>|`[^`\n]*`)/i)
    .map((part, index, parts) =>
      index % 2 === 1
        ? part
            .replace(/^<code\b[^>]*>([\s\S]*?)<\/code>$/i, codeSpan)
            .replace(
              /^<a\b[^>]*?href="([^"]*)"[^>]*>([\s\S]*?)<\/a>$/i,
              (_match, href: string, label: string) => {
                const content = clean(label);
                return content.trim() === "" ? "" : `[${content}](${href})`;
              },
            )
        : inlineHtml(part, parts[index - 1]?.at(-1), parts[index + 1]?.[0]),
    )
    .join("");
}

function stripRepeatedly(text: string, pattern: RegExp): string {
  let previous: string;
  let current = text;
  do {
    previous = current;
    current = current.replace(pattern, "");
  } while (current !== previous);
  return current;
}

function inlineHtml(text: string, before: string | undefined, after: string | undefined): string {
  const withoutMedia = stripRepeatedly(
    text
      .replace(/<h[1-6]\b[^>]*>\s*(<details\b[\s\S]*?<\/details>)\s*<\/h[1-6]>/gi, "$1")
      .replace(
        /<h([1-6])\b[^>]*>/gi,
        (_match, level: string) => `\n\n${"#".repeat(Number(level))} `,
      )
      .replace(/<\/h[1-6]>/gi, "\n\n")
      .replace(/<\/(?:dt|dd)>/gi, "\n\n")
      .replace(/<\/?(?:dl|dt|dd)\b[^>]*>/gi, ""),
    /<\/?(?:img|picture|source)\b[^>]*>/gi,
  );
  return stripRepeatedly(
    withoutMedia.replace(/<br\s*\/?>/gi, "\n"),
    /<(b|strong|i|em)\b[^>]*>\s*<\/\1>/gi,
  )
    .replace(/<(?:b|strong)\b[^>]*>([ \t]*)/gi, opening("**", before))
    .replace(/([ \t]*)<\/(?:b|strong)>/gi, closing("**", after))
    .replace(/<(?:i|em)\b[^>]*>([ \t]*)/gi, opening("*", before))
    .replace(/([ \t]*)<\/(?:i|em)>/gi, closing("*", after))
    .replace(/<relative-time\b[^>]*>([\s\S]*?)<\/relative-time>/gi, "$1")
    .replace(/<\/?(?:sup|sub|span|p|div|kbd|small|center)\b[^>]*>/gi, "");
}

/*
 * Emphasis markers go outside the tag's spaces, as `** Minimal**` isn't bold.
 * A moved space next to another space or a line's edge is dropped, since
 * GitHub wouldn't show it.
 */
const isEdge = (ch: string | undefined) => ch === undefined || /\s/.test(ch);

function opening(marker: string, before: string | undefined) {
  return (_match: string, space: string, offset: number, text: string) =>
    `${isEdge(text[offset - 1] ?? before) ? "" : space}${marker}`;
}

function closing(marker: string, after: string | undefined) {
  return (match: string, space: string, offset: number, text: string) =>
    `${marker}${isEdge(text[offset + match.length] ?? after) ? "" : space}`;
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
