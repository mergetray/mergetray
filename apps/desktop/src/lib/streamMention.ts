/**
 * A stream named in a message, as a chip in the composer. In the message itself it's a
 * Markdown link to the stream, `[name](mergetray://stream/<id>)`, so whoever reads it (Dingus)
 * knows exactly which stream is meant, and the transcript can show it as a chip again.
 */

export interface StreamMention {
  id: string;
  title: string;
}

const ID = "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}";
const LINK = new RegExp(`^mergetray://stream/(${ID})$`, "i");
/** A mention at the very start, and the space after it. */
const LEADING = new RegExp(
  String.raw`^\[((?:\\[^\n]|[^\]\\\n])+)\]\(mergetray://stream/(${ID})\) ?`,
  "i",
);

/** Escaped for a Markdown link's text, on one line. */
const escapeTitle = (title: string) =>
  title.replace(/\s*\n\s*/g, " ").replace(/[\\[\]]/g, (character) => `\\${character}`);

const unescapeTitle = (title: string) => title.replace(/\\([\\[\]])/g, "$1");

const linkOf = ({ id, title }: StreamMention) =>
  `[${escapeTitle(title)}](mergetray://stream/${id})`;

/** The stream id a `mergetray://stream/<id>` link names, or null for any other link. */
export function streamLinkId(href: string): string | null {
  return LINK.exec(href)?.[1] ?? null;
}

/** The streams named at the start of `text`, and the rest of it as typed. */
export function splitStreamMentions(text: string): { mentions: StreamMention[]; rest: string } {
  const mentions: StreamMention[] = [];
  let rest = text;
  for (let match = LEADING.exec(rest); match !== null; match = LEADING.exec(rest)) {
    const [whole, title = "", id = ""] = match;
    mentions.push({ id, title: unescapeTitle(title) });
    rest = rest.slice(whole.length);
  }
  return { mentions, rest };
}

/** `rest` with these streams named at its start, as `splitStreamMentions` reads them. */
export function joinStreamMentions(mentions: readonly StreamMention[], rest: string): string {
  return mentions.map((mention) => `${linkOf(mention)} `).join("") + rest;
}

/** Names `stream` at the start of `text`, after any already there, unless it's one of them. */
export function withStreamMention(text: string, stream: StreamMention): string {
  const { mentions, rest } = splitStreamMentions(text);
  if (mentions.some(({ id }) => id === stream.id)) return text;
  return joinStreamMentions([...mentions, stream], rest);
}
