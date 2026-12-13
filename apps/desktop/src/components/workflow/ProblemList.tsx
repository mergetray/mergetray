import type { Problem, WorkflowDefinition } from "../../lib/workflow/model";

/** What's left to fix: the workflow's own problems, then each step's. */
export function ProblemList({
  definition,
  problems,
}: {
  definition: WorkflowDefinition;
  problems: Problem[];
}) {
  const general = problems.filter((problem) => problem.nodeId === null);
  const steps = problems.filter((problem) => problem.nodeId !== null);
  const names = new Map(definition.nodes.map((node) => [node.id, node.label]));
  return (
    <ul className="workflow-problems">
      {general.map((problem) => (
        <li key={problem.message}>{problem.message}</li>
      ))}
      {steps.map((problem) => (
        <li key={`${problem.nodeId ?? ""}:${problem.message}`}>
          <span className="font-medium">{names.get(problem.nodeId ?? "") ?? "Step"}:</span>{" "}
          {problem.message}
        </li>
      ))}
    </ul>
  );
}
