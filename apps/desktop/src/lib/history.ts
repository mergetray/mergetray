/** Where you've been, for the header's back and forward buttons. Kept in
 *  memory only: a restart starts a fresh history at the remembered view. */
interface History<T> {
  readonly entries: readonly T[];
  readonly index: number;
}

/** Enough to walk back through a long session without growing forever. */
const MAX_HISTORY = 100;

export function startHistory<T>(first: T): History<T> {
  return { entries: [first], index: 0 };
}

export function currentEntry<T>(history: History<T>): T | undefined {
  return history.entries[history.index];
}

/** Opens `next`: drops anything forward of here, as a browser does. Opening
 *  the view you're already on (same key) changes nothing. */
export function pushEntry<T>(history: History<T>, next: T, key: (entry: T) => string): History<T> {
  const current = currentEntry(history);
  if (current !== undefined && key(current) === key(next)) return history;
  const entries = [...history.entries.slice(0, history.index + 1), next].slice(-MAX_HISTORY);
  return { entries, index: entries.length - 1 };
}

export function canGoBack<T>(history: History<T>): boolean {
  return history.index > 0;
}

export function canGoForward<T>(history: History<T>): boolean {
  return history.index < history.entries.length - 1;
}

export function goBack<T>(history: History<T>): History<T> {
  return canGoBack(history) ? { ...history, index: history.index - 1 } : history;
}

export function goForward<T>(history: History<T>): History<T> {
  return canGoForward(history) ? { ...history, index: history.index + 1 } : history;
}
