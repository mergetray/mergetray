/**
 * Merging a context save that started from an older version into the newer
 * one, section by section, and the line diff the doc's history shows.
 */

import { fromMarkdown, toMarkdown } from "./contextDoc";
import { joinSections, splitSections } from "./issueSections";

const HEADING = /^ {0,3}#{1,6}(?:\s+(.*?))?(?:\s+#+)?\s*$/;
const FENCE = /^ {0,3}(`{3,}|~{3,})/;

/** A doc cut at its headings, in order: what comes before the first, then each heading's part, by name. */
function partList(doc: string): [string, string][] {
  const chunks: { key: string; lines: string[] }[] = [{ key: "", lines: [] }];
  const seen = new Map<string, number>();
  let fence = "";
  for (const line of doc.split("\n")) {
    const delimiter = FENCE.exec(line)?.[1];
    if (fence !== "") {
      if (delimiter?.startsWith(fence) === true) fence = "";
    } else if (delimiter !== undefined) fence = delimiter;
    else {
      const heading = HEADING.exec(line);
      if (heading) {
        const name = (heading[1] ?? "").trim().toLowerCase();
        const count = (seen.get(name) ?? 0) + 1;
        seen.set(name, count);
        chunks.push({ key: count === 1 ? name : `${name}#${String(count)}`, lines: [] });
      }
    }
    chunks.at(-1)?.lines.push(line);
  }
  return chunks.map(({ key, lines }) => [key, lines.join("\n").trim()]);
}

/** A doc's parts by name. */
const parts = (doc: string) => new Map(partList(doc));

/** One value from three, or `null` when both sides changed it differently. */
function pick<T>(base: T, mine: T, theirs: T): { value: T } | null {
  if (mine === theirs || mine === base) return { value: theirs };
  if (theirs === base) return { value: mine };
  return null;
}

/** Keys in `theirs`' order, then any only `mine` has, in its order. */
function order(theirs: Iterable<string>, mine: Iterable<string>): string[] {
  const keys = [...theirs];
  for (const key of mine) if (!keys.includes(key)) keys.push(key);
  return keys;
}

function mergeDoc(base: string, mine: string, theirs: string): string | null {
  const whole = pick(base, mine, theirs);
  if (whole) return whole.value;
  const [b, m, t] = [parts(base), parts(mine), parts(theirs)];
  const merged: string[] = [];
  for (const key of order(t.keys(), m.keys())) {
    const part = pick(b.get(key), m.get(key), t.get(key));
    if (!part) return null;
    if (part.value !== undefined && part.value !== "") merged.push(part.value);
  }
  return merged.join("\n\n");
}

/**
 * `mine`, saved from `base`, laid over `theirs`, which someone saved since:
 * each issue's doc and each heading's section merges on its own. `null` when
 * both changed the same section differently.
 */
export function mergeContext(base: string, mine: string, theirs: string): string | null {
  const [b, m, t] = [splitSections(base), splitSections(mine), splitSections(theirs)];
  const preamble = mergeDoc(b.preamble, m.preamble, t.preamble);
  if (preamble === null) return null;
  const docs: [string, string][] = [];
  for (const key of order(t.sections.keys(), m.sections.keys())) {
    const doc = mergeDoc(
      b.sections.get(key) ?? "",
      m.sections.get(key) ?? "",
      t.sections.get(key) ?? "",
    );
    if (doc === null) return null;
    docs.push([key, doc]);
  }
  return joinSections(preamble, docs);
}

/** `edited` with each part it left as the editor shows `original` spelled as `original` has it. */
function keepDoc(original: string, edited: string): string {
  if (edited === original) return edited;
  const written = parts(original);
  const shown = parts(toMarkdown(fromMarkdown(original)));
  const list = partList(edited);
  const merged = list.map(([key, text]) => {
    const was = written.get(key);
    return was !== undefined && shown.get(key) === text ? was : text;
  });
  return merged.some((text, at) => text !== list[at]?.[1])
    ? merged.filter((text) => text !== "").join("\n\n")
    : edited;
}

/**
 * A save from the editor, with each section the person didn't change kept as
 * `original` wrote it. The editor writes the whole doc back in its own Markdown
 * (`-` for `*`, joined lines), which would otherwise change sections nobody
 * edited, such as an agent's edit still waiting to be accepted or undone.
 */
export function keepUntouched(original: string, edited: string): string {
  if (edited === original) return edited;
  const [o, e] = [splitSections(original), splitSections(edited)];
  const preamble = keepDoc(o.preamble, e.preamble);
  const docs: [string, string][] = [...e.sections].map(([key, doc]) => [
    key,
    keepDoc(o.sections.get(key) ?? "", doc),
  ]);
  const changed = preamble !== e.preamble || docs.some(([key, doc]) => doc !== e.sections.get(key));
  return changed ? joinSections(preamble, docs) : edited;
}

interface DiffLine {
  kind: "same" | "added" | "removed";
  text: string;
}

/** The lines of `after` against `before`, with what was removed where it was. */
export function lineDiff(before: string, after: string): DiffLine[] {
  const a = before === "" ? [] : before.split("\n");
  const b = after === "" ? [] : after.split("\n");
  // Longest common subsequence lengths, from the end.
  const width = b.length + 1;
  const lengths = new Array<number>((a.length + 1) * width).fill(0);
  const at = (i: number, j: number) => lengths[i * width + j] ?? 0;
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      lengths[i * width + j] =
        a[i] === b[j] ? at(i + 1, j + 1) + 1 : Math.max(at(i + 1, j), at(i, j + 1));
  const lines: DiffLine[] = [];
  let [i, j] = [0, 0];
  while (i < a.length || j < b.length) {
    const [x, y] = [a[i], b[j]];
    if (x !== undefined && y !== undefined && x === y) {
      lines.push({ kind: "same", text: x });
      i++;
      j++;
    } else if (x !== undefined && (y === undefined || at(i + 1, j) >= at(i, j + 1))) {
      lines.push({ kind: "removed", text: x });
      i++;
    } else if (y !== undefined) {
      lines.push({ kind: "added", text: y });
      j++;
    }
  }
  return lines;
}
