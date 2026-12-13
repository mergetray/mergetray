export type StepState = "done" | "active" | "pending";

/**
 * The welcome screen's three steps: connect an agent, add a repository, create
 * a stream. The first unfinished one is active. The welcome screen goes away
 * with the first stream, so the last step is never done here.
 */
export function welcomeSteps({
  agent,
  repositories,
}: {
  agent: boolean;
  repositories: number;
}): [StepState, StepState, StepState] {
  const finished = [agent, repositories > 0, false];
  const active = finished.indexOf(false);
  const state = (index: number): StepState =>
    finished[index] === true ? "done" : index === active ? "active" : "pending";
  return [state(0), state(1), state(2)];
}
