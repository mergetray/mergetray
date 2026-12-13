/**
 * A stream's context holds a doc per linked issue: each follows a marker
 * naming its issue, in the order the issues were linked. Anything before the
 * first marker is the stream's own doc, which is all there is until an issue
 * is linked. It stays one markdown document, so agents read every doc.
 */

const MARKER = /^<!-- mergetray:issue (\S+) -->$/;
const marker = (key: string) => `<!-- mergetray:issue ${key} -->`;

interface Sections {
  /** The stream's own doc, before any issue's. */
  preamble: string;
  /** Each issue's doc, by its reference (`owner/repo#12`), in order. */
  sections: Map<string, string>;
}

export function splitSections(intent: string): Sections {
  const preamble: string[] = [];
  const lines = new Map<string, string[]>();
  let current = preamble;
  let fence = "";
  for (const line of intent.replace(/\r\n?/g, "\n").split("\n")) {
    const opening = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
    const delimiter = opening?.[1];
    if (fence !== "") {
      if (delimiter?.startsWith(fence) && opening?.[2]?.trim() === "") fence = "";
      current.push(line);
      continue;
    }
    if (delimiter !== undefined && !(delimiter.startsWith("`") && opening?.[2]?.includes("`")))
      fence = delimiter;
    const key = MARKER.exec(line.trim())?.[1];
    if (key === undefined) current.push(line);
    else {
      current = lines.get(key) ?? [];
      lines.set(key, current);
    }
  }
  const sections = new Map([...lines].map(([key, text]) => [key, text.join("\n").trim()]));
  return { preamble: preamble.join("\n").trim(), sections };
}

/** The context, from the stream's own doc and each issue's, in the order given. Empty docs are left out. */
export function joinSections(preamble: string, docs: Iterable<[string, string]>): string {
  const parts = preamble.trim() === "" ? [] : [preamble.trim()];
  for (const [key, doc] of docs) if (doc.trim() !== "") parts.push(`${marker(key)}\n${doc.trim()}`);
  return parts.join("\n\n");
}

/** Docs joined in order, leaving out empty ones. */
const together = (docs: readonly string[]) => docs.filter((doc) => doc !== "").join("\n\n");

/**
 * Each doc the interface shows, given the linked issues. Nothing written is
 * dropped: the first issue takes the stream's own doc, and an unlinked issue's
 * doc stays in the first issue's (or, with none linked, the stream's own), in
 * the order it was written. An issue still linking counts as linked after the others.
 */
function arrange(intent: string, keys: readonly string[], linking: string | null) {
  const linked = linking === null || keys.includes(linking) ? keys : [...keys, linking];
  const { preamble, sections } = splitSections(intent);
  const first = linked[0];
  const firstDoc = together([
    preamble,
    ...[...sections]
      .filter(([key]) => key === first || !linked.includes(key))
      .map(([, doc]) => doc),
  ]);
  if (first === undefined) return { own: firstDoc, docs: new Map<string, string>() };
  const docs = new Map(linked.map((key) => [key, sections.get(key) ?? ""]));
  docs.set(first, firstDoc);
  return { own: "", docs };
}

/** The doc shown for an issue (or, with `key` null, the stream's own). */
export function docText(intent: string, key: string | null, keys: readonly string[]): string {
  const { own, docs } = arrange(intent, keys, key);
  return key === null ? own : (docs.get(key) ?? "");
}

/** The context with one doc changed: every linked issue's doc in link order. */
export function withDoc(
  intent: string,
  key: string | null,
  doc: string,
  keys: readonly string[],
): string {
  const { own, docs } = arrange(intent, keys, key);
  if (key === null) return joinSections(docs.size === 0 ? doc : own, docs);
  docs.set(key, doc);
  return joinSections(own, docs);
}

/** The context laid out for the linked issues, as `docText` reads it; nothing is dropped. */
export function arranged(intent: string, keys: readonly string[]): string {
  const { own, docs } = arrange(intent, keys, null);
  return joinSections(own, docs);
}

/** The doc an edit to `doc` (an issue's reference, or null for the stream's own) shows in. */
export function docShowing(doc: string | null, keys: readonly string[]): string | null {
  const first = keys[0];
  if (first === undefined) return null;
  return doc !== null && keys.includes(doc) ? doc : first;
}
