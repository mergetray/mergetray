import type { AgentTaskKind } from "../../bindings/AgentTaskKind";

/** What each task purpose is called. */
export const TASK_PURPOSES: Record<AgentTaskKind, string> = {
  review_pull_request: "Review a pull request",
  resolve_merge_conflicts: "Resolve conflicts",
  address_review: "Address review",
  fix_failing_checks: "Fix checks",
  local_review: "Review local work",
  address_comments: "Address local comments",
  merge_base_branch: "Merge base branch",
  rebase_branch: "Rebase branch",
  automation_task: "Run an automation task",
  prepare_pull_request: "Prepare pull request",
};
