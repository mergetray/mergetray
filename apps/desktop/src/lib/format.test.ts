import { expect, it } from "vitest";

import { actionLabel, reviewCountLabel } from "./format";

it("formats action kinds in consistent sentence-cased past tense", () => {
  for (const kind of [
    "set_settings",
    "start_stream_work",
    "edit_context",
    "continue_stream_run",
    "merge_pull_request",
    "clean_up_worktrees",
    "approve_workflow",
    "attach_workflow",
    "run_workflow_now",
  ]) {
    const label = actionLabel(kind);
    expect(label[0]).toBe(label[0]?.toUpperCase());
    expect(label).not.toContain("_");
    expect(label).not.toBe(kind.replaceAll("_", " "));
  }
  expect(actionLabel("some_future_action")).toBe("Some future action");
});

it("pluralizes review counts grammatically", () => {
  expect(reviewCountLabel(1)).toBe("1 needs review");
  expect(reviewCountLabel(2)).toBe("2 need review");
});
