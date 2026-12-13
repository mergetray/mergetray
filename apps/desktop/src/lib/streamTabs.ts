import { readStored, writeStored } from "./storage";

/**
 * Remembers the last tab viewed on each stream. A convenience only: it lives
 * in browser storage and silently starts fresh if storage is unavailable.
 */
const STORAGE_KEY = "mergetray.streamTabs";
const MAX_REMEMBERED = 200;

function load(): Map<string, string> {
  try {
    const raw = readStored(STORAGE_KEY);
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    if (!Array.isArray(parsed)) return new Map();
    const entries = parsed.filter(
      (entry): entry is [string, string] =>
        Array.isArray(entry) && typeof entry[0] === "string" && typeof entry[1] === "string",
    );
    return new Map(entries);
  } catch {
    return new Map();
  }
}

const remembered = load();

export function rememberedTab<T extends string>(
  streamId: string,
  allowed: readonly T[],
  fallback: T,
): T {
  const stored = remembered.get(streamId);
  return allowed.find((tab) => tab === stored) ?? fallback;
}

export function rememberTab(streamId: string, tab: string): void {
  // Re-insert so the most recently used streams are kept when trimming.
  remembered.delete(streamId);
  remembered.set(streamId, tab);
  while (remembered.size > MAX_REMEMBERED) {
    const oldest = remembered.keys().next();
    if (oldest.done === true) break;
    remembered.delete(oldest.value);
  }
  writeStored(STORAGE_KEY, JSON.stringify([...remembered]));
}
