import type { StreamId } from "../bindings/StreamId";

/**
 * Asks a stream's Code tab to show one file: open its card and scroll to it.
 * The request waits until that tab has mounted and drawn the file, since the
 * tab may only be switching in. Only that stream's tab takes it, and it's
 * dropped when the stream closes.
 */
let pending: { streamId: StreamId; path: string } | null = null;
const listeners = new Set<(streamId: StreamId) => void>();

export function requestCodeFile(streamId: StreamId, path: string) {
  pending = { streamId, path };
  for (const listener of listeners) listener(streamId);
}

/** The file waiting to be shown in this stream, taken so it's shown once. */
export function takeCodeFile(
  streamId: StreamId,
  available: (path: string) => boolean,
): string | null {
  if (pending?.streamId !== streamId || !available(pending.path)) return null;
  const { path } = pending;
  pending = null;
  return path;
}

/** Drops this stream's request, if it's still waiting. */
export function cancelCodeFile(streamId: StreamId) {
  if (pending?.streamId === streamId) pending = null;
}

/** Calls `listener` with the stream each new request is for. */
export function onCodeFileRequest(listener: (streamId: StreamId) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
