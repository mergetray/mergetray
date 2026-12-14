import { docShowing } from "./issueSections";

/**
 * The agents' edits on screen when `selected` is the doc showing and the editor has loaded
 * version `loaded`. An edit newer than the editor's text (it waits while you type) isn't on
 * screen yet, so it can't have been seen.
 */
export function editsInView<Id extends string>(
  edits: readonly { id: Id; doc: string | null; revision: number }[],
  keys: readonly string[],
  selected: string | null,
  loaded: number,
): Id[] {
  return edits
    .filter((edit) => docShowing(edit.doc, keys) === selected && edit.revision <= loaded)
    .map((edit) => edit.id);
}

export type SeenEdits<Id extends string> = ReturnType<typeof seenEdits<Id>>;

export interface SeenTimers {
  setTimeout: (run: () => void, ms: number) => number;
  clearTimeout: (id: number) => void;
}

/**
 * Clears agents' edits once you've seen them: the doc has been on screen `after` ms with them in
 * view, or you typed in it. Each edit is sent once, so a timer and a keystroke can't both clear it;
 * a send that fails is forgotten, so the next timer or keystroke tries again.
 */
export function seenEdits<Id extends string>({
  inView,
  send,
  after,
  timers,
}: {
  /** The edits that count as seen if the doc is seen now. */
  inView: () => readonly Id[];
  /** Marks edits seen; rejects if that failed. */
  send: (ids: readonly Id[]) => Promise<unknown>;
  after: number;
  timers: SeenTimers;
}) {
  const sent = new Set<Id>();
  let waiting: string | null = null;
  let timer: number | undefined;
  const schedule = () => {
    timer = timers.setTimeout(() => {
      timer = undefined;
      clear();
    }, after);
  };
  const clear = () => {
    const ids = inView().filter((id) => !sent.has(id));
    if (ids.length === 0) return;
    for (const id of ids) sent.add(id);
    send(ids).catch(() => {
      for (const id of ids) sent.delete(id);
      // Still on screen with nothing pending: wait again, so a failure retries without a keystroke.
      if (waiting !== null && timer === undefined) schedule();
    });
  };
  const stop = () => {
    if (timer !== undefined) timers.clearTimeout(timer);
    timer = undefined;
    waiting = null;
  };
  return {
    /** You typed in the doc: what's in view is seen now. */
    clear,
    /**
     * What's on screen, as a key that changes when it does; `null` when the doc isn't on screen
     * or has nothing to clear. A new key starts the wait over; the same one keeps it going.
     */
    wait(key: string | null) {
      if (key === waiting) return;
      stop();
      if (key === null) return;
      waiting = key;
      schedule();
    },
    stop,
  };
}
