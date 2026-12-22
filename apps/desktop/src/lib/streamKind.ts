import type { StreamKind } from "../bindings/StreamKind";

/** The stream's Type, in the order both controls offer it. */
export const STREAM_KIND_OPTIONS: readonly {
  value: StreamKind;
  label: string;
  description: string;
}[] = [
  { value: "issue", label: "Issue", description: "Document an issue or write a plan" },
  { value: "delivery", label: "Delivery", description: "Build and ship a change" },
];

export function streamKindLabel(kind: StreamKind): string {
  return kind === "issue" ? "Issue" : "Delivery";
}

/**
 * Why a stream can't become an Issue, or null if it can. The core refuses
 * Delivery → Issue once there's work to ship or a build is underway; the
 * controls disable the option so the refusal never comes as a surprise.
 */
export function issueUnavailable({
  kind,
  hasPullRequest,
  commits,
  uncommitted,
  building,
  inspection,
}: {
  kind: StreamKind;
  hasPullRequest: boolean;
  commits: number | null;
  /** Changed paths in the worktree, or null when not inspected. */
  uncommitted: number | null;
  /** A workflow step or a session other than Plan's is working. */
  building: boolean;
  /** Whether the worktree's changes are known yet; "ready" without a worktree. */
  inspection: "ready" | "pending" | "failed";
}): string | null {
  if (kind === "issue") return null;
  if (hasPullRequest) return "Has a pull request";
  if (commits !== null && commits > 0)
    return `Has ${String(commits)} commit${commits === 1 ? "" : "s"}`;
  if (uncommitted !== null && uncommitted > 0) return "Has uncommitted changes";
  if (building) return "Building right now";
  if (inspection === "pending") return "Checking for changes…";
  if (inspection === "failed") return "Couldn't check for changes";
  return null;
}
