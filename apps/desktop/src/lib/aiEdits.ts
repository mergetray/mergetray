/** Where agents' edits sit in the doc, for the editor to highlight and type them in. */

import { HEADING_TYPES, plainText, type Block } from "./contextDoc";

const levelOf = (b: Block) => (HEADING_TYPES.has(b.type) ? Number(b.type.slice(1)) : null);

/**
 * The blocks of the named sections: each heading and what follows it, up to
 * the next heading at its level or above, as the core reads sections. A null
 * name is the whole doc.
 */
export function sectionBlocks(
  blocks: readonly Block[],
  names: readonly (string | null)[],
): Set<number> {
  if (names.includes(null)) return new Set(blocks.keys());
  const wanted = new Set(
    names.flatMap((name) => (name === null ? [] : [name.trim().toLowerCase()])),
  );
  const found = new Set<number>();
  let within: number | null = null;
  blocks.forEach((b, i) => {
    const level = levelOf(b);
    if (level !== null) {
      if (within !== null && level <= within) within = null;
      if (within === null && wanted.has(plainText(b.html).trim().toLowerCase())) within = level;
    }
    if (within !== null) found.add(i);
  });
  return found;
}

/** Indexes of the blocks in `after` that `before` doesn't have, counting repeats. */
export function changedBlocks(before: readonly string[], after: readonly string[]): number[] {
  const left = new Map<string, number>();
  for (const block of before) left.set(block, (left.get(block) ?? 0) + 1);
  return after.flatMap((block, i) => {
    const count = left.get(block) ?? 0;
    if (count === 0) return [i];
    left.set(block, count - 1);
    return [];
  });
}
