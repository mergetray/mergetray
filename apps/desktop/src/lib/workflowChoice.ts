import type { StreamOrigin } from "../bindings/StreamOrigin";
import type { StreamRunState } from "../bindings/StreamRunState";
import type { StreamWorkflowTemplate } from "../bindings/StreamWorkflowTemplate";
import type { WorkflowChoice } from "../bindings/WorkflowChoice";

/** What choosing a workflow needs to know about the stream's run. */
interface ChosenRun {
  workflowId: string;
  state: StreamRunState;
  definition: { name: string };
  switchTo: { definition: { name: string } } | null;
}

function active(run: ChosenRun | null): ChosenRun | null {
  return run === null || run.state === "finished" || run.state === "replaced" ? null : run;
}

/** The stream's workflow, and the one it switches to after this step. */
export function workflowLabel(run: ChosenRun | null): string {
  if (run === null || run.state === "replaced") return "Choose workflow";
  return run.state !== "finished" && run.switchTo !== null
    ? `Workflow: ${run.definition.name}, then ${run.switchTo.definition.name}`
    : `Workflow: ${run.definition.name}`;
}

/** Each workflow, with where it stops for the person or why it can't be used. */
export function workflowItems({
  run,
  choices,
  newerVersion,
}: {
  run: ChosenRun | null;
  choices: WorkflowChoice[];
  /** Its workflow has a newer version than the stream uses. */
  newerVersion: boolean;
}) {
  const current = active(run)?.workflowId;
  return choices.map(({ workflowId, name, stops, unavailable }) => ({
    workflowId,
    label:
      workflowId !== current
        ? name
        : newerVersion
          ? `Update ${name} to the new version`
          : `${name} (current)`,
    description:
      unavailable ??
      (stops.length > 0 ? `Stops for you: ${stops.join(", ")}` : "State actions only"),
    disabled: (workflowId === current && !newerVersion) || unavailable !== null,
  }));
}

/** Workflows are for streams in a repository, until their PR merges. */
export function canChooseWorkflow({
  repositoryId,
  origin,
  pullState,
  hasRun = false,
}: {
  repositoryId: string | null;
  origin: StreamOrigin;
  template: StreamWorkflowTemplate;
  pullState: "open" | "closed" | "merged" | null;
  hasRun?: boolean;
}): boolean {
  return repositoryId !== null && (origin !== "automation" || hasRun) && pullState !== "merged";
}
