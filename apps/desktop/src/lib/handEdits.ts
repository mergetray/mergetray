/**
 * Word that someone just changed a stream's files themselves, such as on the
 * Design canvas, so the Code tab types the change in when it arrives.
 */
import type { StreamId } from "../bindings/StreamId";

const listeners = new Set<(streamId: StreamId) => void>();

export function noteHandEdit(streamId: StreamId) {
  for (const listener of listeners) listener(streamId);
}

export function onHandEdit(listener: (streamId: StreamId) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
