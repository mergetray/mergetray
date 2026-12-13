import type { RuleId } from "../bindings/RuleId";

export const PERSON_STARTED_RULE_LABELS: Partial<Record<RuleId, string>> = {
  pr_conflicts: "Your PR has conflicts",
  pr_changes_requested: "Changes requested on your PR",
  pr_checks_failing: "Checks failing on your PR",
  pr_merge_queue_rejected: "Your PR was removed from the merge queue",
  pr_review_requested_from_you: "Your review requested",
  pr_changed_since_your_review: "PR changed since your review",
  pr_review_comments_open: "Your PR has open review comments",
  agent_review_finished: "An agent review finished",
  agent_review_failed: "An agent review failed",
  pr_review_not_requested: "Your PR needs reviewers",
  pr_awaiting_review: "Your PR is awaiting review",
  pr_agent_review_needed: "Your PR needs an agent review",
  pr_agent_re_review_needed: "Your PR changed since the agent's review",
  local_comments_open: "Local comments are open",
  local_review_available: "Local work has no pull request",
  local_re_review_available: "Local work changed since its review",
  pr_review_available: "A pull request is open",
  pr_re_review_available: "A local PR review has finished",
  pr_branch_update_available: "An open PR has no merge conflicts",
};

export const PR_CONDITION_LABELS: Partial<Record<RuleId, string>> = {
  pr_conflicts: "Your PR has conflicts",
  pr_changes_requested: "Changes requested on your PR",
  pr_checks_failing: "Checks failing on your PR",
  pr_review_requested_from_you: "Your review requested",
  pr_changed_since_your_review: "PR changed since your review",
};
