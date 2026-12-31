// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Action } from "../bindings/Action";
import type { AttachedWorkflowView } from "../bindings/AttachedWorkflowView";
import type { NodeBody } from "../bindings/NodeBody";
import type { StreamRun } from "../bindings/StreamRun";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import { AttachedWorkflow, AttachedWorkflowPanel, type MergeStep } from "./AttachedWorkflow";
import { StreamWorkflowDock } from "./workflow/StreamWorkflowDock";

function run(body: NodeBody, change: Partial<StreamRun> = {}): StreamRun {
  return {
    id: "run",
    streamId: "stream",
    workflowId: "semi",
    revision: 1,
    definition: {
      id: "semi",
      name: "Semi-automatic",
      repositoryIds: [],
      target: { kind: "trigger_stream" },
      failurePolicy: "keep_enabled",
      memoryEnabled: false,
      requiresReview: false,
      nodes: [{ id: "step", label: "The step", body }],
      edges: [],
    },
    cursor: "step",
    activeStateAction: null,
    stateActionFingerprints: {},
    visit: 4,
    state: "needs_you",
    detail: null,
    held: false,
    personStarted: false,
    origin: "default",
    agent: null,
    askedAboutClose: false,
    switchTo: null,
    steps: [],
    startedAt: 0,
    finishedAt: null,
    ...change,
  };
}

function view(
  current: StreamRun | null,
  actions: StreamWorkflowAction[] = [],
): AttachedWorkflowView {
  return {
    run: current,
    now: current === null ? null : "The step",
    buildAction: null,
    reviewSuggestion: null,
    stopsNext: ["Open the pull request"],
    choices: [
      { workflowId: "manual", name: "Manual", stops: ["Planning", "Build"], unavailable: null },
      { workflowId: "semi", name: "Semi-automatic", stops: ["Planning"], unavailable: null },
      { workflowId: "short", name: "Short", stops: [], unavailable: "It has no Build stage." },
    ],
    newerVersion: false,
    defaultWorkflow: "manual",
    defaultReviewWorkflow: "teammate-pr",
    manualWorkflow: "manual",
    actions,
  };
}

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;
const onAction = vi.fn<(action: Action) => void>();
const onCreatePullRequest = vi.fn();
const onUpdatePullRequest = vi.fn();
const onOpenSession = vi.fn();
const onOpenStream = vi.fn();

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
  vi.clearAllMocks();
});

function show(shown: AttachedWorkflowView, merge: MergeStep | null = null) {
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <AttachedWorkflowPanel
          streamId="stream"
          view={shown}
          buildUnavailable={null}
          busy={false}
          merge={merge}
          sessionActivityError={null}
          pending={false}
          onAction={onAction}
          onCreatePullRequest={onCreatePullRequest}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onUpdatePullRequest={onUpdatePullRequest}
          onOpenSession={onOpenSession}
          onOpenStream={onOpenStream}
        />
      </QueryClientProvider>,
    );
  });
}

function press(label: string) {
  const found = [...host.querySelectorAll("button")].find(
    (item) => item.textContent.trim() === label,
  );
  if (found === undefined) throw new Error(`Expected a ${label} button`);
  act(() => {
    found.click();
  });
}

const mergeAction: Extract<Action, { type: "merge_pull_request" }> = {
  type: "merge_pull_request",
  streamId: "stream",
  method: null,
  leaveLocalWork: false,
  whenReady: false,
};

it("confirms before merging when local changes would be left behind", () => {
  queryClient.setQueryData(["merge-methods", "stream"], {
    allowed: ["squash"],
    preferred: "squash",
    autoMerge: false,
  });
  show(view(run({ kind: "your_turn", task: "respond_to_pull_request" })), {
    action: mergeAction,
    primary: true,
    unavailable: null,
    caution: "#42 doesn't have your uncommitted changes.",
  });

  press("Squash and merge");
  expect(onAction).not.toHaveBeenCalled();
  expect(document.body.textContent).toContain("Merge without your local changes?");

  const confirm = [...document.body.querySelectorAll("button")].find(
    (found) => found.textContent.trim() === "Merge without them",
  );
  if (confirm === undefined) throw new Error("Expected Merge without them button");
  act(() => {
    confirm.click();
  });
  expect(onAction).toHaveBeenCalledExactlyOnceWith({ ...mergeAction, leaveLocalWork: true });
});

it("renders multiple active state-action choices and dispatches start_state_action", () => {
  const stateActions: StreamWorkflowAction[] = [
    {
      id: "state:merge-base",
      label: "Merge base branch",
      source: {
        kind: "state_action",
        ruleId: "merge-base",
        state: "pr_branch_update_available",
        stateLabel: "Branch update available",
        automatic: false,
      },
      action: {
        kind: "run_action",
        name: "Merge base branch",
        action: {
          type: "continue_stream_run",
          runId: "run",
          visit: 4,
          choice: { kind: "start_state_action", ruleId: "merge-base", agent: null, commentIds: [] },
        },
      },
      primary: true,
      unavailable: null,
      provider: "codex",
      caution: null,
    },
    {
      id: "state:rebase-branch",
      label: "Rebase branch",
      source: {
        kind: "state_action",
        ruleId: "rebase-branch",
        state: "pr_branch_update_available",
        stateLabel: "Branch update available",
        automatic: false,
      },
      action: {
        kind: "run_action",
        name: "Rebase branch",
        action: {
          type: "continue_stream_run",
          runId: "run",
          visit: 4,
          choice: {
            kind: "start_state_action",
            ruleId: "rebase-branch",
            agent: null,
            commentIds: [],
          },
        },
      },
      primary: false,
      unavailable: null,
      provider: "codex",
      caution: null,
    },
  ];
  show(view(run({ kind: "your_turn", task: "respond_to_pull_request" }), stateActions));

  press("Rebase branch");
  expect(onAction).toHaveBeenCalledExactlyOnceWith({
    type: "continue_stream_run",
    runId: "run",
    visit: 4,
    choice: { kind: "start_state_action", ruleId: "rebase-branch", agent: null, commentIds: [] },
  });
});

it("shows the next human stop with the current step", () => {
  show(view(run({ kind: "your_turn", task: "respond_to_pull_request" })));

  expect(host.querySelector("section")?.textContent).toContain(
    "Your next stop is Open the pull request.",
  );
  expect(host.textContent).not.toContain("What’s next");
  expect(host.querySelector(".stream-workflow-template")).toBeNull();
  expect(host.querySelector(".stream-workflow-heading")?.textContent).toBe("The step");
});

it("uses the workflow name as the heading for a state-action-only workflow", () => {
  const stateOnlyRun = run(
    { kind: "your_turn", task: "respond_to_pull_request" },
    {
      cursor: null,
      definition: {
        id: "teammate-pr",
        name: "Teammate PR",
        repositoryIds: [],
        target: { kind: "trigger_stream" },
        failurePolicy: "keep_enabled",
        memoryEnabled: false,
        requiresReview: false,
        nodes: [],
        edges: [],
      },
    },
  );
  const shown: AttachedWorkflowView = {
    ...view(stateOnlyRun),
    now: null,
  };
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <AttachedWorkflow
          streamId="stream"
          run={stateOnlyRun}
          view={shown}
          buildUnavailable={null}
          busy={false}
          merge={null}
          sessionActivityError={null}
          pending={false}
          onAction={onAction}
          onCreatePullRequest={onCreatePullRequest}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onUpdatePullRequest={onUpdatePullRequest}
          onOpenSession={onOpenSession}
          onOpenStream={onOpenStream}
        />
      </QueryClientProvider>,
    );
  });

  expect(host.querySelector(".stream-workflow-template")).toBeNull();
  expect(host.querySelector(".stream-workflow-heading")?.textContent).toBe("Teammate PR");
});

it("shows the workflow name in the dock header bar when provided", () => {
  act(() => {
    root.render(
      <StreamWorkflowDock
        status="needs_you"
        title="Semi-automatic"
        canvas={<div>Canvas</div>}
        details={<div>Details</div>}
      />,
    );
  });

  expect(host.querySelector(".stream-workflow-dock-label")?.textContent).toBe("Semi-automatic");
});

it("demotes panel primary actions to outline when the header already owns the primary CTA", () => {
  const buildAction: StreamWorkflowAction = {
    id: "flow:build",
    label: "Build it",
    source: { kind: "flow_step", nodeId: "step" },
    action: {
      kind: "run_action",
      name: "Build it",
      action: {
        type: "continue_stream_run",
        runId: "run",
        visit: 4,
        choice: { kind: "follow", port: "build", agent: null },
      },
    },
    primary: true,
    unavailable: null,
    provider: "codex",
    caution: null,
  };
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <AttachedWorkflowPanel
          streamId="stream"
          view={view(run({ kind: "planning" }), [buildAction])}
          buildUnavailable={null}
          busy={false}
          merge={null}
          demotePrimary
          sessionActivityError={null}
          pending={false}
          onAction={onAction}
          onCreatePullRequest={onCreatePullRequest}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onUpdatePullRequest={onUpdatePullRequest}
          onOpenSession={onOpenSession}
          onOpenStream={onOpenStream}
        />
      </QueryClientProvider>,
    );
  });

  const buildButton = [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Build it",
  );
  expect(buildButton?.getAttribute("data-variant")).toBe("outline");
});

it("points to the session composer for planning, since there's no Plan button", () => {
  const show = (buildAction: Action | null) => {
    act(() => {
      root.render(
        <QueryClientProvider client={queryClient}>
          <AttachedWorkflowPanel
            streamId="stream"
            view={{ ...view(run({ kind: "planning" })), buildAction }}
            buildUnavailable={null}
            busy={false}
            merge={null}
            demotePrimary
            sessionActivityError={null}
            pending={false}
            onAction={onAction}
            onCreatePullRequest={onCreatePullRequest}
            onCommit={vi.fn()}
            onCommitAndMerge={vi.fn()}
            onUpdatePullRequest={onUpdatePullRequest}
            onOpenSession={onOpenSession}
            onOpenStream={onOpenStream}
          />
        </QueryClientProvider>,
      );
    });
    return host.querySelector(".stream-workflow-mover")?.textContent;
  };
  expect(
    show({
      type: "start_stream_work",
      streamId: "stream",
      provider: "codex",
      rows: 0,
      cols: 0,
      model: null,
      effort: null,
    }),
  ).toBe("Keep planning in a session, or build it.");
  // An Issue has no build of its own.
  expect(show(null)).toBe("Keep planning in a session, or build it in a Delivery sub-stream.");
});
