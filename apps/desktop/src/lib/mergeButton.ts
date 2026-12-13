import type { MergeMethod } from "../bindings/MergeMethod";
import type { MergeMethods } from "../bindings/MergeMethods";

const LABEL: Record<MergeMethod, string> = {
  merge: "Merge",
  squash: "Squash and merge",
  rebase: "Rebase and merge",
};

interface MergeButtonState {
  /** Checks are running and the repository has no auto-merge: Merge waits. */
  waiting: boolean;
  label: string;
  /** Why it looks this way, when that isn't plain. */
  hint: string | null;
  /** The other allowed methods, for the menu beside it. */
  others: { method: MergeMethod; label: string }[];
}

/**
 * How Merge shows. While checks run (`whenReady`) it's Merge when ready,
 * unless GitHub says the repository has no auto-merge; then it waits for them,
 * as Merge did before. Until GitHub answers, or if it can't, it stays usable so
 * merging reports what's wrong.
 */
export function mergeButtonState(
  whenReady: boolean,
  methods: MergeMethods | undefined,
  mergeQueue = false,
): MergeButtonState {
  // Until GitHub answers, the core picks the method.
  const preferred = methods?.preferred ?? null;
  const waiting = whenReady && methods?.autoMerge === false;
  const ready = whenReady && !waiting;
  if (mergeQueue) {
    return {
      waiting,
      label: "Merge when ready",
      hint: ready
        ? "Adds to GitHub's merge queue once checks pass"
        : waiting
          ? "Checks are running"
          : "Adds to GitHub's merge queue",
      others: [],
    };
  }
  // Every label names its method, so the button and menu never match.
  const name = (method: MergeMethod) => (ready ? `${LABEL[method]} when ready` : LABEL[method]);
  return {
    waiting,
    label: name(preferred ?? "merge"),
    hint: ready ? "Merges on GitHub once checks pass" : waiting ? "Checks are running" : null,
    others: (methods?.allowed ?? [])
      .filter((method) => method !== preferred)
      .map((method) => ({ method, label: name(method) })),
  };
}
