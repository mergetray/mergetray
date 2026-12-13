import type { StreamSummary } from "../bindings/StreamSummary";

/**
 * The types people have given streams, to suggest when typing one. Spellings
 * that differ only in case are one type, shown as its most common spelling.
 */
export function workTypesInUse(streams: readonly StreamSummary[]): string[] {
  const spellings = new Map<string, Map<string, number>>();
  for (const { stream } of streams) {
    if (stream.workType === null) continue;
    const key = stream.workType.toLocaleLowerCase();
    const counts = spellings.get(key) ?? new Map<string, number>();
    counts.set(stream.workType, (counts.get(stream.workType) ?? 0) + 1);
    spellings.set(key, counts);
  }
  return [...spellings.values()]
    .map(
      (counts) =>
        [...counts].sort(([a, m], [b, n]) => n - m || (a < b ? -1 : a > b ? 1 : 0))[0]?.[0] ?? "",
    )
    .sort((a, b) => a.localeCompare(b));
}
