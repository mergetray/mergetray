import type { FactCheck } from "../../bindings/FactCheck";
import type { WorkflowFact } from "../../bindings/WorkflowFact";

export const FACT_LABEL: Record<WorkflowFact, string> = {
  review_clean: "Review is clean",
  findings_open: "Findings are open",
  comments_open: "PR comments are open",
  changes_requested: "Changes requested",
  checks_failing: "Checks failing",
  conflicts: "Merge conflicts",
};

const FACTS: readonly WorkflowFact[] = [
  "review_clean",
  "findings_open",
  "comments_open",
  "changes_requested",
  "checks_failing",
  "conflicts",
];

export function isFact(value: string): value is WorkflowFact {
  return FACTS.some((fact) => fact === value);
}

export function unusedFacts(checks: readonly FactCheck[]): WorkflowFact[] {
  return FACTS.filter((fact) => !checks.some((check) => check.fact === fact));
}

/** Adds a way out for a fact. Its id is the connection's, so it never changes. */
export function addFact(checks: readonly FactCheck[], fact: WorkflowFact): FactCheck[] {
  return unusedFacts(checks).includes(fact)
    ? [...checks, { id: fact, label: FACT_LABEL[fact], fact }]
    : [...checks];
}

export function removeFact(checks: readonly FactCheck[], id: string): FactCheck[] {
  return checks.filter((check) => check.id !== id);
}
