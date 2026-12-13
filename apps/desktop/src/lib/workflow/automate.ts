import type { WorkflowDefinition } from "../../bindings/WorkflowDefinition";

/** The Automate page's tabs. */
export type AutomateTab = "workflows" | "routines" | "nodes";

/**
 * Where a saved workflow belongs: whatever creates streams is a routine, and
 * the rest work in a stream. One-step buttons do too, until they're retired.
 */
export function automateTab({
  nodes,
  target,
}: Pick<WorkflowDefinition, "nodes" | "target">): "workflows" | "routines" {
  const button = nodes.some(
    ({ body }) => body.kind === "trigger" && body.source.kind === "person_started",
  );
  return !button && target.kind === "new_stream" ? "routines" : "workflows";
}
