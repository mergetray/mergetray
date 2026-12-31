import type { EventWatchFilter } from "../bindings/EventWatchFilter";

const plural = (n: number, word: string) => `${String(n)} ${word}${n === 1 ? "" : "s"}`;

/** What a session's watch waits for, like "2 sessions and 1 stream". */
export function watchedTargets({ sessionIds, streamIds, runIds }: EventWatchFilter): string {
  return new Intl.ListFormat("en").format(
    [
      { ids: sessionIds, word: "session" },
      { ids: streamIds, word: "stream" },
      { ids: runIds, word: "workflow run" },
    ].flatMap(({ ids, word }) => (ids.length === 0 ? [] : [plural(ids.length, word)])),
  );
}

/** Whether MergeTray sent this message, to wake a session whose watch fired. */
export const isWakeMessage = (text: string) =>
  text.startsWith("MergeTray: something you were watching happened.\n\nEvents:\n");
