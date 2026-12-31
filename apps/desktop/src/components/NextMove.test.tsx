// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import { useDispatch } from "../api/queries";
import type { Action } from "../bindings/Action";
import type { Readiness } from "../bindings/Readiness";
import type { WorkflowRun } from "../bindings/WorkflowRun";
import { rememberAgent } from "../lib/agentPreference";
import { NextMove } from "./NextMove";

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  localStorage.clear();
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => {
    root.unmount();
  });
  queryClient.clear();
  host.remove();
  vi.restoreAllMocks();
});

async function press(label: string) {
  const match = [...host.querySelectorAll("button")].find((button) =>
    button.textContent.trim().includes(label),
  );
  if (!match) throw new Error(`Expected button "${label}"`);
  await act(async () => {
    match.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

it("dispatches core agent actions verbatim in NextMove without overriding provider", async () => {
  rememberAgent("antigravity");
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    return Promise.resolve({ type: "worktrees_cleaned_up", cleaned: 0 });
  });

  const build: Action = {
    type: "start_stream_work",
    streamId: "stream-1",
    provider: "claude_code",
    rows: 0,
    cols: 0,
    model: null,
    effort: null,
  };
  const plan: Action = {
    type: "start_planning",
    streamId: "stream-1",
    provider: "claude_code",
    model: null,
    effort: null,
    prompt: "",
    files: [],
  };
  const workflow: Action = {
    type: "start_workflow_in_stream",
    streamId: "stream-1",
    workflowId: "wf-1",
    provider: "claude_code",
  };
  const comment: Action = {
    type: "respond_to_issue_comment",
    streamId: "stream-1",
    linkId: "link-1",
    commentId: "IC_1",
    provider: "claude_code",
  };
  const readiness: Readiness = {
    category: "needs_you",
    nextAction: "Plan or build",
    rule: "planning",
    target: { kind: "intent" },
    fromStream: null,
    explanation: { facts: [], candidates: [], rollup: [] },
    actions: [
      {
        action: { kind: "run_action", name: "Build it", action: build },
        primary: true,
        unavailable: null,
        caution: null,
      },
      {
        action: { kind: "run_action", name: "Plan", action: plan },
        primary: false,
        unavailable: null,
        caution: null,
      },
      {
        action: { kind: "run_action", name: "Agent review", action: workflow },
        primary: false,
        unavailable: null,
        caution: null,
      },
      {
        action: { kind: "run_action", name: "Start a session", action: comment },
        primary: false,
        unavailable: null,
        caution: null,
      },
    ],
  };

  function Harness() {
    const dispatch = useDispatch();
    return (
      <NextMove
        readiness={readiness}
        dispatch={dispatch}
        streamId="stream-1"
        onGo={() => undefined}
        onStart={() => undefined}
        onSelectStream={() => undefined}
        onSessionStarted={() => undefined}
        onWorkflowStarted={() => undefined}
        onCommit={() => undefined}
        onCommitAndMerge={() => undefined}
        onCreatePullRequest={() => undefined}
        onUpdatePullRequest={() => undefined}
        onMarkDone={() => undefined}
      />
    );
  }

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <Harness />
      </QueryClientProvider>,
    );
  });

  await press("Build it");
  await press("Plan");
  await press("Agent review");
  await press("Start a session");
  expect(dispatched).toEqual([build, plan, workflow, comment]);
});

const reReview: Action = {
  type: "start_workflow_in_stream",
  streamId: "stream-1",
  workflowId: "wf-1",
  provider: "claude_code",
};

const startedRun: WorkflowRun = {
  id: "run-1",
  workflowId: "wf-1",
  revision: 1,
  definition: {
    id: "wf-1",
    name: "Re-review",
    repositoryIds: [],
    target: { kind: "trigger_stream" },
    failurePolicy: "keep_enabled",
    memoryEnabled: false,
    requiresReview: false,
    nodes: [],
    edges: [],
  },
  tasks: [],
  provider: "claude_code",
  status: "queued",
  trigger: "manual",
  retryOf: null,
  cursor: "trigger",
  variables: {},
  streamId: "stream-1",
  repositoryId: null,
  triggeringEvent: null,
  scheduledFor: null,
  queuedAt: 0,
  finishedAt: null,
  detail: null,
  steps: [],
  stopRequested: null,
  conditionKey: null,
  waitEventCursor: null,
  result: null,
  needsAttention: false,
  reviewedAt: null,
};

function workflowReadiness(fromStream: Readiness["fromStream"]): Readiness {
  return {
    category: "needs_you",
    nextAction: "Re-review",
    rule: "pr_agent_re_review_needed",
    target: { kind: "workflow_run", workflowId: "wf-1", runId: "run-0" },
    fromStream,
    explanation: { facts: [], candidates: [], rollup: [] },
    actions: [
      {
        action: { kind: "run_action", name: "Re-review", action: reReview },
        primary: true,
        unavailable: null,
        caution: null,
      },
    ],
  };
}

function renderStartingWorkflow(readiness: Readiness) {
  vi.spyOn(backend, "dispatch").mockResolvedValue({
    type: "workflow_run_updated",
    run: startedRun,
  });
  const onGo = vi.fn<(readiness: Readiness) => void>();
  const onWorkflowStarted = vi.fn<(workflowId: string, runId: string) => void>();
  function Harness() {
    const dispatch = useDispatch();
    return (
      <NextMove
        readiness={readiness}
        dispatch={dispatch}
        streamId="stream-1"
        onGo={onGo}
        onStart={() => undefined}
        onSelectStream={() => undefined}
        onSessionStarted={() => undefined}
        onWorkflowStarted={onWorkflowStarted}
        onCommit={() => undefined}
        onCommitAndMerge={() => undefined}
        onCreatePullRequest={() => undefined}
        onUpdatePullRequest={() => undefined}
        onMarkDone={() => undefined}
      />
    );
  }
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <Harness />
      </QueryClientProvider>,
    );
  });
  return { onGo, onWorkflowStarted };
}

it("keeps the person on the stream when a step starts a workflow run", async () => {
  const { onGo, onWorkflowStarted } = renderStartingWorkflow(workflowReadiness(null));

  await press("Re-review");

  expect(onWorkflowStarted).toHaveBeenCalledWith("wf-1", "run-1");
  expect(onGo).not.toHaveBeenCalled();
});

it("opens the sub-stream's sessions when a step starts a workflow run there", async () => {
  const { onGo, onWorkflowStarted } = renderStartingWorkflow(
    workflowReadiness({ id: "stream-2", title: "Sub-stream" }),
  );

  await press("Re-review");

  expect(onWorkflowStarted).not.toHaveBeenCalled();
  expect(onGo).toHaveBeenCalledTimes(1);
  expect(onGo.mock.calls[0]?.[0]).toMatchObject({
    fromStream: { id: "stream-2" },
    target: { kind: "sessions" },
  });
});

it("offers a planned Issue Build it now, and opens the delivery stream", async () => {
  const build: Action = {
    type: "start_delivery",
    streamId: "issue-1",
    provider: "claude_code",
    model: null,
    effort: null,
  };
  // The browser mock runs Build like the core: a Delivery child of the Issue.
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title: "Importer",
    intent: "Stream large files in chunks.",
    repositoryId: null,
    parentId: null,
    source: null,
    localCheckout: false,
    kind: "issue",
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  const issueId = created.stream.id;
  vi.spyOn(backend, "dispatch").mockImplementation((action) =>
    mockBackend.dispatch(
      action.type === "start_delivery" ? { ...action, streamId: issueId } : action,
    ),
  );
  const selected: string[] = [];
  const startedHere: string[] = [];
  const readiness: Readiness = {
    category: "needs_you",
    nextAction: "Continue planning or build",
    rule: "planning",
    target: { kind: "sessions" },
    fromStream: null,
    explanation: { facts: [], candidates: [], rollup: [] },
    actions: [
      {
        action: { kind: "run_action", name: "Build it now", action: build },
        primary: true,
        unavailable: null,
        caution: null,
      },
    ],
  };

  function Harness() {
    const dispatch = useDispatch();
    return (
      <NextMove
        readiness={readiness}
        dispatch={dispatch}
        streamId="issue-1"
        onGo={() => undefined}
        onStart={() => undefined}
        onSelectStream={(id) => selected.push(id)}
        onSessionStarted={(id) => startedHere.push(id)}
        onWorkflowStarted={() => undefined}
        onCommit={() => undefined}
        onCommitAndMerge={() => undefined}
        onCreatePullRequest={() => undefined}
        onUpdatePullRequest={() => undefined}
        onMarkDone={() => undefined}
      />
    );
  }
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <Harness />
      </QueryClientProvider>,
    );
  });

  expect(host.querySelector(".next-move-state")?.textContent).toBe("Needs you");
  expect(host.querySelector(".next-move-label")?.textContent).toBe("Continue planning or build");
  const buttons = [...host.querySelectorAll("button")];
  expect(buttons.map((button) => button.textContent.trim())).toEqual(["Build it now"]);
  expect(buttons[0]?.className.includes("bg-[var(--primary)]")).toBe(true);

  // Build it now opens the new delivery stream, where the build runs.
  await press("Build it now");
  await vi.waitFor(() => {
    expect(selected).toHaveLength(1);
  });
  expect(selected[0]).not.toBe(issueId);
  expect(startedHere).toEqual([]);
});
