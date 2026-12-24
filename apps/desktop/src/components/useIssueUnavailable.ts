import { useEnvironmentInspection } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { issueUnavailable } from "../lib/streamKind";

/** Why this stream can't become an Issue right now, or null if it can. */
export function useIssueUnavailable(detail: StreamDetail): string | null {
  const { stream } = detail.summary;
  const inspects = stream.kind === "delivery" && detail.environment !== null;
  const inspection = useEnvironmentInspection(stream.id, inspects);
  const run = detail.attachedWorkflow.run;
  // Matches the core: a session waiting for approval or input still counts.
  // Plan's own sessions may keep working: they don't build.
  const planning = new Set(
    detail.sessions.filter((summary) => summary.planning).map(({ session }) => session.id),
  );
  const building =
    run?.state === "ready" ||
    run?.state === "running" ||
    detail.summary.status.completion.some(
      (blocker) =>
        (blocker.kind === "executing" || blocker.kind === "awaiting_input") &&
        !planning.has(blocker.sessionId),
    );
  return issueUnavailable({
    kind: stream.kind,
    hasPullRequest: detail.pullRequest !== null,
    commits: inspection.data?.commitsAheadOfBase ?? null,
    uncommitted: inspection.data?.changedPaths ?? null,
    building,
    // A failed check keeps the data of the last good one, so the error counts first.
    inspection: !inspects
      ? "ready"
      : inspection.isError
        ? "failed"
        : inspection.data === undefined
          ? "pending"
          : "ready",
  });
}
