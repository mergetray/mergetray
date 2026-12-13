/**
 * Example workflows, each the graph form of an automation shape MergeTray
 * runs today. They seed the browser preview so there is something to pull apart.
 * `crates/core/tests/fixtures/workflows/examples.json` holds them as JSON for the
 * core's tests; `mockWorkflows.test.ts` keeps the two the same.
 */
import type { RepositoryId } from "../bindings/RepositoryId";
import type { WorkflowDefinition } from "../bindings/WorkflowDefinition";
import type { WorkflowEdge } from "../bindings/WorkflowEdge";
import type { WorkflowNode } from "../bindings/WorkflowNode";

function edge(from: string, port: string, to: string): WorkflowEdge {
  return { id: `${from}:${port}->${to}`, from, port, to };
}

/** A scheduled task with review at the end: the plain automation of today. */
function nightlyAudit(repositoryId: RepositoryId): WorkflowDefinition {
  const nodes: WorkflowNode[] = [
    {
      id: "audit-trigger",
      label: "Weekday mornings",
      body: {
        kind: "trigger",
        source: {
          kind: "schedule",
          schedule: {
            kind: "weekly",
            days: ["monday", "tuesday", "wednesday", "thursday", "friday"],
            time: "07:00",
          },
          timeZone: "America/Los_Angeles",
        },
        bindings: [],
      },
    },
    {
      id: "audit-agent",
      label: "Audit dependencies",
      body: {
        kind: "agent_task",
        taskDefinitionId: null,
        instructions:
          "Check the repository's dependencies for new advisories and outdated majors. Open a pull request with safe upgrades and list anything that needs a person.",
        executionPolicy: { kind: "ordinary" },
        model: null,
        effort: null,
        resultSchema: null,
        outputs: [],
      },
    },
    {
      id: "audit-review",
      label: "Review the result",
      body: {
        kind: "human_review",
        question: "Does the upgrade PR look right?",
        choices: [
          { id: "choice-0", label: "Looks good" },
          { id: "choice-1", label: "Needs changes" },
        ],
        answerVariable: "verdict",
      },
    },
    {
      id: "audit-fix",
      label: "Address the review",
      body: {
        kind: "agent_task",
        taskDefinitionId: null,
        instructions:
          "The reviewer answered “{{verdict}}”. Work through their comments on the pull request.",
        executionPolicy: { kind: "ordinary" },
        model: null,
        effort: null,
        resultSchema: null,
        outputs: [],
      },
    },
    {
      id: "audit-end",
      label: "Done",
      body: { kind: "end", outcome: "succeeded", resolveStream: false },
    },
    {
      id: "audit-failed",
      label: "Failed",
      body: { kind: "end", outcome: "failed", resolveStream: false },
    },
  ];
  return {
    id: "0192f000-0000-7000-8000-000000000001",
    name: "Dependency audit",
    repositoryIds: [repositoryId],
    target: { kind: "new_stream" },
    failurePolicy: "pause_after_failures",
    requiresReview: false,
    memoryEnabled: true,
    nodes,
    edges: [
      edge("audit-trigger", "next", "audit-agent"),
      edge("audit-agent", "next", "audit-review"),
      edge("audit-agent", "failed", "audit-failed"),
      edge("audit-review", "choice-0", "audit-end"),
      edge("audit-review", "choice-1", "audit-fix"),
      edge("audit-fix", "next", "audit-review"),
    ],
  };
}

/** The result-aware monitor loop, with its hidden branch and wait made visible. */
function deploymentMonitor(repositoryId: RepositoryId): WorkflowDefinition {
  const nodes: WorkflowNode[] = [
    {
      id: "mon-trigger",
      label: "PR merged",
      body: {
        kind: "trigger",
        source: { kind: "pull_request_merged" },
        bindings: ["pull_request_url", "merge_sha"],
      },
    },
    {
      id: "mon-check",
      label: "Check the deployment",
      body: {
        kind: "agent_task",
        taskDefinitionId: null,
        instructions:
          "Use the deployment-monitor skill to check whether {{merge_sha}} from {{pull_request_url}} is healthy in production. Report disposition continue, complete, or attention with your evidence.",
        executionPolicy: { kind: "observation", tools: [] },
        model: null,
        effort: null,
        resultSchema: JSON.stringify(
          {
            type: "object",
            properties: {
              disposition: { type: "string", enum: ["continue", "complete", "attention"] },
              summary: { type: "string" },
            },
            required: ["disposition", "summary"],
            additionalProperties: false,
          },
          null,
          2,
        ),
        outputs: ["disposition", "summary"],
      },
    },
    {
      id: "mon-branch",
      label: "What did it find?",
      body: {
        kind: "branch",
        conditions: [
          {
            id: "mon-continue",
            label: "Keep watching",
            variable: "disposition",
            operator: "equals",
            value: "continue",
          },
          {
            id: "mon-attention",
            label: "Problem",
            variable: "disposition",
            operator: "equals",
            value: "attention",
          },
        ],
      },
    },
    {
      id: "mon-wait",
      label: "Wait five minutes",
      body: { kind: "wait", until: { kind: "duration", minutes: 5 } },
    },
    {
      id: "mon-attention-end",
      label: "Needs a person",
      body: { kind: "end", outcome: "attention", resolveStream: false },
    },
    {
      id: "mon-healthy",
      label: "Healthy",
      body: { kind: "end", outcome: "succeeded", resolveStream: true },
    },
  ];
  return {
    id: "0192f000-0000-7000-8000-000000000002",
    name: "Deployment monitor",
    repositoryIds: [repositoryId],
    target: { kind: "new_stream" },
    failurePolicy: "pause_after_failures",
    requiresReview: false,
    memoryEnabled: true,
    nodes,
    edges: [
      edge("mon-trigger", "next", "mon-check"),
      edge("mon-check", "next", "mon-branch"),
      edge("mon-branch", "mon-continue", "mon-wait"),
      edge("mon-branch", "mon-attention", "mon-attention-end"),
      edge("mon-branch", "otherwise", "mon-healthy"),
      edge("mon-wait", "next", "mon-check"),
    ],
  };
}

/** A webhook-started implementation: the Linear “AI ready” label shape. */
function labelledIssue(repositoryId: RepositoryId): WorkflowDefinition {
  const nodes: WorkflowNode[] = [
    {
      id: "issue-trigger",
      label: "Issue labelled AI ready",
      body: {
        kind: "trigger",
        source: { kind: "webhook", triggerId: null },
        bindings: ["issue_id", "issue_url"],
      },
    },
    {
      id: "issue-implement",
      label: "Implement the issue",
      body: {
        kind: "agent_task",
        taskDefinitionId: null,
        instructions:
          "Read Linear issue {{issue_id}} at {{issue_url}}, including comments and attachments. Carry out its requested work, run the repository checks, and open a pull request when done. Say whether you opened one.",
        executionPolicy: { kind: "ordinary" },
        model: null,
        effort: null,
        resultSchema: JSON.stringify(
          {
            type: "object",
            properties: { opened_pull_request: { type: "boolean" }, blocker: { type: "string" } },
            required: ["opened_pull_request", "blocker"],
            additionalProperties: false,
          },
          null,
          2,
        ),
        outputs: ["opened_pull_request", "blocker"],
      },
    },
    {
      id: "issue-branch",
      label: "Did it open a PR?",
      body: {
        kind: "branch",
        conditions: [
          {
            id: "issue-opened",
            label: "Yes",
            variable: "opened_pull_request",
            operator: "equals",
            value: "true",
          },
        ],
      },
    },
    {
      id: "issue-wait-review",
      label: "Wait for review",
      body: { kind: "wait", until: { kind: "pr_condition", rule: "pr_changes_requested" } },
    },
    {
      id: "issue-address",
      label: "Address the review",
      body: {
        kind: "agent_task",
        taskDefinitionId: null,
        instructions: "Work through the review on your pull request.",
        executionPolicy: { kind: "ordinary" },
        model: null,
        effort: null,
        resultSchema: null,
        outputs: [],
      },
    },
    {
      id: "issue-blocked",
      label: "Blocked",
      body: { kind: "end", outcome: "attention", resolveStream: false },
    },
    {
      id: "issue-done",
      label: "Done",
      body: { kind: "end", outcome: "succeeded", resolveStream: false },
    },
  ];
  return {
    id: "0192f000-0000-7000-8000-000000000003",
    name: "Triggered AI ready",
    repositoryIds: [repositoryId],
    target: { kind: "new_stream" },
    failurePolicy: "pause_after_failures",
    requiresReview: false,
    memoryEnabled: true,
    nodes,
    edges: [
      edge("issue-trigger", "next", "issue-implement"),
      edge("issue-implement", "next", "issue-branch"),
      edge("issue-implement", "failed", "issue-blocked"),
      edge("issue-branch", "issue-opened", "issue-wait-review"),
      edge("issue-branch", "otherwise", "issue-blocked"),
      edge("issue-wait-review", "next", "issue-address"),
      edge("issue-address", "next", "issue-done"),
    ],
  };
}

/** The direct-action automation: no agent at all. */
function closeMerged(repositoryId: RepositoryId): WorkflowDefinition {
  return {
    id: "0192f000-0000-7000-8000-000000000004",
    name: "Close merged streams",
    repositoryIds: [repositoryId],
    target: { kind: "trigger_stream" },
    failurePolicy: "pause_after_failures",
    requiresReview: false,
    memoryEnabled: true,
    nodes: [
      {
        id: "close-trigger",
        label: "PR merged",
        body: {
          kind: "trigger",
          source: { kind: "pull_request_merged" },
          bindings: ["pull_request_url"],
        },
      },
      {
        id: "close-done",
        label: "Mark stream done",
        body: { kind: "direct_action", action: "mark_stream_done" },
      },
      {
        id: "close-end",
        label: "Done",
        body: { kind: "end", outcome: "succeeded", resolveStream: false },
      },
    ],
    edges: [edge("close-trigger", "next", "close-done"), edge("close-done", "next", "close-end")],
  };
}

export function exampleWorkflows(repositoryId: RepositoryId): WorkflowDefinition[] {
  return [
    nightlyAudit(repositoryId),
    deploymentMonitor(repositoryId),
    labelledIssue(repositoryId),
    closeMerged(repositoryId),
  ];
}
