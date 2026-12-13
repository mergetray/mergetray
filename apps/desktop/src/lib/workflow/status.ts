import type { AttachedWorkflowSummary } from "../../bindings/AttachedWorkflowSummary";

/** Whether streams can use a workflow. */
export function workflowStatus({
  approvedRevision,
}: Pick<AttachedWorkflowSummary, "approvedRevision">): {
  label: string;
  detail: string;
  on: boolean;
} {
  if (approvedRevision === null)
    return {
      label: "Draft",
      detail: "Draft. Turn it on before streams can use it.",
      on: false,
    };
  return { label: "On", detail: "On", on: true };
}

export function streamCount(count: number): string {
  return count === 1 ? "1 stream" : `${String(count)} streams`;
}

type ArchiveFacts = Pick<
  AttachedWorkflowSummary,
  "activeStreams" | "defaultFor" | "reviewDefaultFor" | "handoffFrom"
>;

/** Plain reason a stream workflow can't be archived right now, or undefined when it can. */
export function archiveBlocker({
  activeStreams,
  defaultFor,
  reviewDefaultFor,
  handoffFrom,
}: ArchiveFacts): string | undefined {
  const isDefault = defaultFor.length > 0 || reviewDefaultFor.length > 0;
  const inUse = activeStreams > 0;
  if (isDefault && inUse)
    return "Change the repository default and switch or finish active streams first.";
  if (isDefault) return "Change the repository default first.";
  if (inUse) return "Switch or finish active streams using this workflow first.";
  if (handoffFrom.length > 0) return `Change the handoff in ${handoffFrom.join(", ")} first.`;
  return undefined;
}
