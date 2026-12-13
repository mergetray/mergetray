import type { CodeReview } from "../bindings/CodeReview";

type Round = Pick<CodeReview, "id" | "sessionId" | "status">;

/** Initial loading and already running rounds never take over the panel. */
export function startedReviewSession(
  before: readonly Round[] | undefined,
  rounds: readonly Round[],
): string | null {
  if (before === undefined) return null;
  return (
    rounds.find(
      (round) =>
        round.status === "running" &&
        !before.some((old) => old.id === round.id && old.status === "running"),
    )?.sessionId ?? null
  );
}
