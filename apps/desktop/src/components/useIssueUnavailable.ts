import { useEnvironmentInspection } from "../api/queries";
import type { StreamDetail } from "../bindings/StreamDetail";
import { issueUnavailable } from "../lib/streamKind";

/** Why this stream can't become an Issue right now, or null if it can. */
export function useIssueUnavailable(detail: StreamDetail): string | null {
  const { stream } = detail.summary;
  const inspection = useEnvironmentInspection(
    stream.id,
    stream.kind === "delivery" && detail.environment !== null,
  );
  const run = detail.attachedWorkflow.run;
  // Matches the core: a session waiting for approval or input still counts.
  // Plan's own session may keep working: it doesn't build.
  const building =
    run?.state === "ready" ||
    run?.state === "running" ||
    detail.summary.status.completion.some(
      (blocker) =>
        (blocker.kind === "executing" || blocker.kind === "awaiting_input") &&
        blocker.sessionId !== run?.planningSessionId,
    );
  return issueUnavailable({
    kind: stream.kind,
    hasPullRequest: detail.pullRequest !== null,
    commits: inspection.data?.commitsAheadOfBase ?? null,
    uncommitted: inspection.data?.changedPaths ?? null,
    building,
  });
}
