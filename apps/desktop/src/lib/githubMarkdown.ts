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
    .map((part, index) =>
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
        : inlineHtml(part),
    )
    .join("");
}

function inlineHtml(text: string): string {
  return text
    .replace(/<h[1-6]\b[^>]*>\s*(<details\b[\s\S]*?<\/details>)\s*<\/h[1-6]>/gi, "$1")
    .replace(/<h([1-6])\b[^>]*>/gi, (_match, level: string) => `\n\n${"#".repeat(Number(level))} `)
    .replace(/<\/h[1-6]>/gi, "\n\n")
    .replace(/<\/(?:dt|dd)>/gi, "\n\n")
    .replace(/<\/?(?:dl|dt|dd)\b[^>]*>/gi, "")
    .replace(/<img\b[^>]*>/gi, "")
    .replace(/<br\s*\/?>/gi, "\n")
    .replace(/<relative-time\b[^>]*>([\s\S]*?)<\/relative-time>/gi, "$1")
    .replace(/<\/?(?:sup|sub|span|p|div|picture|source|kbd|small|center)\b[^>]*>/gi, "")
    .replace(/<(b|strong|i|em)\b[^>]*>([^<]*?)<\/\1>/gi, emphasis)
    .replace(/<\/?(?:b|strong)\b[^>]*>/gi, "**")
    .replace(/<\/?(?:i|em)\b[^>]*>/gi, "*");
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
  // An edge space next to one already outside isn't doubled.
  const spaced = (char: string | undefined) => char === undefined || /\s/.test(char);
  const before = spaced(whole[offset - 1]) ? "" : (/^\s*/.exec(content)?.[0] ?? "");
  const after = spaced(whole[offset + match.length]) ? "" : (/\s*$/.exec(content)?.[0] ?? "");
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
