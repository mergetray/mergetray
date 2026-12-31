import type { StreamMention } from "./streamMention";

/**
 * "Ask Dingus" about a stream, from wherever it's offered (the sidebar's stream menu): his chat
 * opens with the stream as a chip in its composer. His overlay is the one listener.
 */
type Listener = (stream: StreamMention) => void;

const listeners = new Set<Listener>();

export function askDingus(stream: StreamMention) {
  for (const listener of listeners) listener(stream);
}

export function onAskDingus(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
