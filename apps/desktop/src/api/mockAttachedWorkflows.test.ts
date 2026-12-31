import { expect, it } from "vitest";

import type { Readiness } from "../bindings/Readiness";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import { leadWithNextStep } from "./mockAttachedWorkflows";

it("shows a workflow step that does readiness's step once, as the workflow's", () => {
  const merge = {
    kind: "run_action" as const,
    name: "Merge into main",
    action: { type: "merge_into_base" as const, streamId: "stream-1" },
  };
  const gate: StreamWorkflowAction = {
    id: "flow:open-pr:merge",
    label: "Merge into main",
    source: { kind: "flow_step", nodeId: "open-pr" },
    action: merge,
    primary: true,
    unavailable: null,
    provider: null,
    caution: "This merges the stream's branch into main in the main checkout.",
  };
  const readiness: Readiness = {
    category: "needs_you",
    rule: "local_ready_to_merge",
    nextAction: "Continue building or merge into main",
    explanation: { facts: [], candidates: [], rollup: [] },
    target: { kind: "worktree" },
    fromStream: null,
    actions: [{ action: merge, primary: true, unavailable: null, caution: "Can't undo." }],
  };
  const header = leadWithNextStep([gate], readiness);
  expect(header.map((item) => item.id)).toEqual(["flow:open-pr:merge"]);
});
