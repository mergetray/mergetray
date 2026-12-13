/** Saves one piece of text; rejects if it wasn't saved. */
type Send = (text: string) => Promise<unknown>;

/**
 * Context waiting to be acknowledged, by stream: on its way, or failed and
 * kept to save again. A draft outlives the editor, so a failed save isn't lost
 * by leaving the stream. One save runs at a time per stream, and the newest
 * text is the one that lands.
 */
export function createDrafts() {
  const drafts = new Map<string, { text: string; sending: boolean }>();

  /** Resolves to the text acknowledged, or null if there's nothing to send or a save is running. */
  const retry = async (key: string, send: Send): Promise<string | null> => {
    const draft = drafts.get(key);
    if (draft === undefined || draft.sending) return null;
    draft.sending = true;
    try {
      for (;;) {
        const { text } = draft;
        await send(text);
        if (draft.text === text) {
          drafts.delete(key);
          return text;
        }
      }
    } finally {
      draft.sending = false;
    }
  };

  return {
    /** The newest unacknowledged text, if there is any. */
    held: (key: string) => drafts.get(key)?.text ?? null,
    save: (key: string, text: string, send: Send) => {
      const draft = drafts.get(key);
      if (draft === undefined) drafts.set(key, { text, sending: false });
      else draft.text = text;
      return retry(key, send);
    },
    retry,
  };
}
