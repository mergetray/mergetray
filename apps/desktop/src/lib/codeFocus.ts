/**
 * Asks the Code tab to show one file: open its card and scroll to it. The
 * request waits until the tab has mounted and loaded that file, since the
 * tab may only be switching in.
 */
let pending: string | null = null;
const listeners = new Set<() => void>();

export function requestCodeFile(path: string) {
  pending = path;
  for (const listener of listeners) listener();
}

/** The file waiting to be shown, taken so it's shown once. */
export function takeCodeFile(available: (path: string) => boolean): string | null {
  if (pending === null || !available(pending)) return null;
  const path = pending;
  pending = null;
  return path;
}

export function onCodeFileRequest(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
