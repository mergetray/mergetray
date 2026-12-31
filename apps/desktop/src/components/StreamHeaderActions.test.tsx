// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { Readiness } from "../bindings/Readiness";
import type { StreamPlace } from "../bindings/StreamPlace";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
import { mockBackend } from "../api/mock";
import { headerHasPrimaryAction, StreamHeaderActions } from "./StreamHeaderActions";

const baseReadiness: Readiness = {
  category: "needs_you",
  rule: "pr_conflicts",
  nextAction: "Merge conflicts on #42",
  explanation: {
    facts: [],
    candidates: [],
    rollup: [],
  },
  target: {
    kind: "pull_request",
    number: 42,
    url: "https://github.com/acme/widgets/pull/42",
    canMerge: false,
    mergeQueueEnabled: false,
  },
  fromStream: null,
  actions: [],
};

function stateAction(
  id: string,
  label: string,
  stateLabel: string,
  primary = false,
  state: Extract<
    StreamWorkflowAction["source"],
    { kind: "state_action" }
  >["state"] = "pr_conflicts",
): StreamWorkflowAction {
  return {
    id: `state:${id}`,
    label,
    source: {
      kind: "state_action",
      ruleId: id,
      state,
      stateLabel,
      automatic: false,
    },
    action: {
      kind: "run_action",
      name: label,
      action: {
        type: "continue_stream_run",
        runId: "run-1",
        visit: 2,
        choice: { kind: "start_state_action", ruleId: id, agent: null, commentIds: [] },
      },
    },
    primary,
    unavailable: null,
    provider: "codex",
    caution: null,
  };
}

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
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

it("shows the top 2 workflow actions inline and puts remaining actions in overflow", () => {
  const mutate = vi.fn<(action: Action) => void>();
  const actions: StreamWorkflowAction[] = [
    stateAction("resolve-conflicts", "Resolve merge conflicts", "Merge conflicts", true),
    stateAction("fix-checks", "Fix failing checks", "Checks failing"),
    stateAction("merge-base", "Merge base branch", "Branch update available"),
  ];

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="stream-1"
          readiness={baseReadiness}
          actions={actions}
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  const buttons = [...host.querySelectorAll("button")].map((button) => button.textContent.trim());
  expect(buttons).toContain("Resolve merge conflicts");
  expect(buttons).toContain("Fix failing checks");
  expect(buttons).not.toContain("Merge base branch");
  expect(buttons.some((label) => label.includes("More (+1)"))).toBe(true);

  const primary = [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Resolve merge conflicts",
  );
  if (primary === undefined) throw new Error("Expected primary button");
  act(() => {
    primary.click();
  });
  expect(mutate).toHaveBeenCalledTimes(1);
  expect(mutate.mock.calls[0]?.[0]).toEqual({
    type: "continue_stream_run",
    runId: "run-1",
    visit: 2,
    choice: {
      kind: "start_state_action",
      ruleId: "resolve-conflicts",
      agent: null,
      commentIds: [],
    },
  });
});

it("shows Merge when ready as primary in the header and keeps branch updates in More", () => {
  queryClient.setQueryData(["merge-methods", "stream-1"], {
    allowed: ["squash"],
    preferred: "squash",
    autoMerge: false,
  });
  const mutate = vi.fn<(action: Action) => void>();
  const mergeAction: Extract<Action, { type: "merge_pull_request" }> = {
    type: "merge_pull_request",
    streamId: "stream-1",
    method: null,
    leaveLocalWork: false,
    whenReady: false,
  };
  const readyReadiness: Readiness = {
    ...baseReadiness,
    rule: "pr_ready_to_merge",
    nextAction: "#42 · approved, checks passing",
    target: {
      kind: "pull_request",
      number: 42,
      url: "https://github.com/acme/widgets/pull/42",
      canMerge: true,
      mergeQueueEnabled: true,
    },
    actions: [
      {
        action: { kind: "run_action", name: "Merge when ready", action: mergeAction },
        primary: true,
        unavailable: null,
        caution: null,
      },
    ],
  };
  const actions: StreamWorkflowAction[] = [
    stateAction(
      "pr-merge-base",
      "Merge base branch",
      "Branch update available",
      false,
      "pr_branch_update_available",
    ),
    stateAction(
      "pr-rebase-branch",
      "Rebase branch",
      "Branch update available",
      false,
      "pr_branch_update_available",
    ),
  ];

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="stream-1"
          readiness={readyReadiness}
          actions={actions}
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  const buttons = [...host.querySelectorAll("button")].map((button) => button.textContent.trim());
  expect(buttons).toContain("Merge when ready");
  expect(buttons).not.toContain("Merge base branch");
  expect(buttons).not.toContain("Rebase branch");
  expect(buttons.some((label) => label.includes("More (+2)"))).toBe(true);

  const mergeButton = [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Merge when ready",
  );
  if (mergeButton === undefined) throw new Error("Expected Merge when ready button");
  act(() => {
    mergeButton.click();
  });
  expect(mutate).toHaveBeenCalledExactlyOnceWith(mergeAction);
});

it("keeps ambient branch-update actions out of inline header buttons while waiting", () => {
  const mutate = vi.fn<(action: Action) => void>();
  const waitingReadiness: Readiness = {
    ...baseReadiness,
    category: "waiting",
    rule: "pr_awaiting_review",
    nextAction: "#42 · waiting for review",
    actions: [],
  };
  const actions: StreamWorkflowAction[] = [
    stateAction(
      "pr-merge-base",
      "Merge base branch",
      "Branch update available",
      false,
      "pr_branch_update_available",
    ),
    stateAction(
      "pr-rebase-branch",
      "Rebase branch",
      "Branch update available",
      false,
      "pr_branch_update_available",
    ),
  ];

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="stream-1"
          readiness={waitingReadiness}
          actions={actions}
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  const buttons = [...host.querySelectorAll("button")].map((button) => button.textContent.trim());
  expect(buttons).not.toContain("Merge base branch");
  expect(buttons).not.toContain("Rebase branch");
  expect(buttons.some((label) => label.includes("More (+2)"))).toBe(true);
});

it("wraps PR next-move text for clean ellipsis and demotes open_session when that session is visible", () => {
  const mutate = vi.fn<(action: Action) => void>();
  const approvalAction: StreamWorkflowAction = {
    id: "interrupt:approval",
    label: "Review approval",
    source: { kind: "interrupt" },
    action: { kind: "open_session", sessionId: "session-1" },
    primary: true,
    unavailable: null,
    provider: null,
    caution: null,
  };

  expect(headerHasPrimaryAction(baseReadiness, [approvalAction])).toBe(true);
  expect(headerHasPrimaryAction(baseReadiness, [approvalAction], "session-1")).toBe(false);

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="stream-1"
          readiness={baseReadiness}
          actions={[approvalAction]}
          visibleSessionId="session-1"
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  expect(host.querySelector(".next-move-label .next-move-text")?.textContent).toBe(
    "Merge conflicts on #42",
  );
  const reviewButton = [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Review approval",
  );
  expect(reviewButton?.getAttribute("data-variant")).toBe("outline");
});

function renderHeader(
  readiness: Readiness,
  actions: StreamWorkflowAction[] = [],
  mutate: (action: Action) => void = vi.fn(),
  onOpenPlace: (place: StreamPlace) => void = vi.fn(),
) {
  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="stream-1"
          readiness={readiness}
          actions={actions}
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={onOpenPlace}
        />
      </QueryClientProvider>,
    );
  });
}

it("shows a spinner and shimmering text while working", () => {
  renderHeader({
    ...baseReadiness,
    category: "working",
    rule: "session_working",
    nextAction: "Claude Code is working",
    target: { kind: "sessions" },
  });

  const badge = host.querySelector(".next-move-badge");
  const spinner = badge?.querySelector("svg.animate-spin");
  expect(spinner).not.toBeNull();
  // Same greyscale spinner as the sidebar, not tinted with the Working colour.
  expect(spinner?.getAttribute("class")).toContain("text-[var(--text-muted)]");
  expect(host.querySelector(".next-move-state")?.classList.contains("next-move-shimmer")).toBe(
    true,
  );
  expect(host.querySelector(".next-move-text")?.classList.contains("next-move-shimmer")).toBe(true);
});

it("shimmers the text, not the GitHub link, when working on a pull request", () => {
  renderHeader({
    ...baseReadiness,
    category: "working",
    rule: "pr_checks_pending",
    nextAction: "Checks running on #42",
  });

  expect(host.querySelector(".next-move-label")?.classList.contains("next-move-shimmer")).toBe(
    false,
  );
  expect(host.querySelector(".next-move-link")?.classList.contains("next-move-shimmer")).toBe(
    false,
  );
  const linkText = host.querySelector(".next-move-label .next-move-text");
  expect(linkText?.textContent).toBe("Checks running on #42");
  expect(linkText?.classList.contains("next-move-shimmer")).toBe(true);
});

it("keeps the status dot and still text when not working", () => {
  renderHeader(baseReadiness);

  expect(host.querySelector(".next-move-badge svg")).toBeNull();
  expect(host.querySelector(".next-move-shimmer")).toBeNull();
});

function pendingMergeReadiness(
  category: Readiness["category"],
  rule: Readiness["rule"],
  nextAction: string,
  { whenReady = false, unavailable = null }: { whenReady?: boolean; unavailable?: string | null },
): Readiness {
  return {
    ...baseReadiness,
    category,
    rule,
    nextAction,
    actions: [
      {
        action: {
          kind: "run_action",
          name: whenReady ? "Merge when ready" : "Merge",
          action: {
            type: "merge_pull_request",
            streamId: "stream-1",
            method: null,
            leaveLocalWork: false,
            whenReady,
          },
        },
        primary: false,
        unavailable,
        caution: null,
      },
    ],
  };
}

const checksPending = (): Readiness =>
  pendingMergeReadiness("waiting", "pr_checks_pending", "Checks running on #42", {
    whenReady: true,
  });

function mergeButton(): HTMLButtonElement | undefined {
  return [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Merge",
  );
}

it("shows a disabled Merge with a spinner while checks run on the new pull request", () => {
  renderHeader(checksPending());

  const button = mergeButton();
  expect(button?.disabled).toBe(true);
  expect(button?.getAttribute("aria-busy")).toBe("true");
  expect(button?.title).toBe("Checks running on #42. Merge when ready is in the PR #42 menu.");
});

it("lets you merge from the header when GitHub could merge but another step comes first", () => {
  const mutate = vi.fn<(action: Action) => void>();
  renderHeader(
    pendingMergeReadiness("waiting", "pr_review_not_requested", "No review requested on #42", {}),
    [],
    mutate,
  );

  const button = mergeButton();
  expect(button?.disabled).toBe(false);
  expect(button?.getAttribute("aria-busy")).toBeNull();
  expect(button?.getAttribute("data-variant")).toBe("outline");

  act(() => {
    button?.click();
  });
  expect(mutate).toHaveBeenCalledWith(
    expect.objectContaining({ type: "merge_pull_request", streamId: "stream-1", whenReady: false }),
  );
});

it("keeps the recommended agent action solid beside an available Merge", () => {
  renderHeader(
    pendingMergeReadiness("needs_you", "pr_agent_review_needed", "Get an agent review on #42", {}),
    [stateAction("agent-review", "Run agent review", "PR agent review needed", true)],
  );

  expect(mergeButton()?.getAttribute("data-variant")).toBe("outline");
  const review = [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === "Run agent review",
  );
  expect(review?.getAttribute("data-variant")).toBe("solid");
});

it("shows Merge disabled without a spinner when the pull request needs you first", () => {
  renderHeader(
    pendingMergeReadiness("needs_you", "pr_checks_failing", "A check failed on #42", {
      unavailable: "Checks are failing",
    }),
  );

  const button = mergeButton();
  expect(button?.disabled).toBe(true);
  expect(button?.getAttribute("aria-busy")).toBeNull();
  expect(button?.title).toBe("Checks are failing");
});

it("gives a pending Merge the same slot as a ready one", () => {
  const actions = [
    stateAction("fix-checks", "Fix failing checks", "Checks failing"),
    stateAction("resolve-conflicts", "Resolve merge conflicts", "Merge conflicts"),
    stateAction("merge-base", "Merge base branch", "Branch update available"),
  ];
  renderHeader(checksPending(), actions);

  const buttons = [...host.querySelectorAll("button")].map((button) => button.textContent.trim());
  expect(buttons).toContain("Fix failing checks");
  expect(buttons).not.toContain("Resolve merge conflicts");
  expect(buttons.some((label) => label.includes("More (+2)"))).toBe(true);
});

it("shows no pending Merge for another stream's pull request", () => {
  renderHeader({
    ...checksPending(),
    fromStream: { id: "stream-2", title: "Child" },
  });

  expect(mergeButton()).toBeUndefined();
});

it("reads Needs you · Continue planning or [Build it now] for a planned Issue", async () => {
  const flow = (label: string, action: Action, primary: boolean): StreamWorkflowAction => ({
    id: `flow:planning:${label}`,
    label,
    source: { kind: "flow_step", nodeId: "planning" },
    action: { kind: "run_action", name: label, action },
    primary,
    unavailable: null,
    provider: "codex",
    caution: null,
  });
  const actions = [
    flow(
      "Build it now",
      { type: "start_delivery", streamId: "issue-1", provider: "codex", model: null, effort: null },
      true,
    ),
  ];
  const readiness: Readiness = {
    ...baseReadiness,
    rule: "planning",
    nextAction: "Continue planning or build",
    target: { kind: "sessions" },
  };
  const selected: string[] = [];
  const startedHere: string[] = [];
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
  const mutate = vi.fn(
    (action: Action, options?: { onSuccess?: (outcome: ActionOutcome) => void }) => {
      if (action.type !== "start_delivery") return;
      void mockBackend.dispatch({ ...action, streamId: issueId }).then((outcome) => {
        options?.onSuccess?.(outcome);
      });
    },
  );

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="issue-1"
          readiness={readiness}
          actions={actions}
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={(id) => selected.push(id)}
          onSessionStarted={(id) => startedHere.push(id)}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  expect(host.querySelector(".next-move-state")?.textContent).toBe("Needs you");
  expect(host.querySelector(".next-move-label")?.textContent).toBe("Continue planning or");
  const buttons = [...host.querySelectorAll("button")].filter(
    (button) => !button.classList.contains("next-move-link"),
  );
  expect(buttons.map((button) => button.textContent.trim())).toEqual(["Build it now"]);
  expect(buttons[0]?.className.includes("bg-[var(--primary)]")).toBe(true);

  // Build it now starts the Delivery sub-stream and opens it.
  act(() => {
    buttons[0]?.click();
  });
  await vi.waitFor(() => {
    expect(selected).toHaveLength(1);
  });
  expect(selected[0]).not.toBe(issueId);
  expect(startedHere).toEqual([]);
});

it("reads Needs you · Continue planning or [Build it] for a planned Delivery stream", () => {
  const build: StreamWorkflowAction = {
    id: "flow:planning:build",
    label: "Build it",
    source: { kind: "flow_step", nodeId: "planning" },
    action: {
      kind: "run_action",
      name: "Build it",
      action: {
        type: "start_stream_work",
        streamId: "stream-1",
        provider: "codex",
        rows: 0,
        cols: 0,
        model: null,
        effort: null,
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
        <StreamHeaderActions
          streamId="stream-1"
          readiness={{
            ...baseReadiness,
            rule: "planning",
            nextAction: "Continue planning or build it",
            target: { kind: "sessions" },
          }}
          actions={[build]}
          dispatch={{ mutate: vi.fn(), isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={vi.fn()}
          onCommitAndMerge={vi.fn()}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });
  expect(host.querySelector(".next-move-label")?.textContent).toBe("Continue planning or");
  const buttons = [...host.querySelectorAll("button")].map((button) => button.textContent.trim());
  expect(buttons).toEqual(["Build it"]);
});

/** As the core sends a step the workflow has no action for (`attached_view.rs`). */
function nextStep(label: string, action: StreamWorkflowAction["action"]): StreamWorkflowAction {
  return {
    id: "next:0",
    label,
    source: { kind: "next_step", rule: "pr_review_sync_pending" },
    action,
    primary: true,
    unavailable: null,
    provider: null,
    caution: null,
  };
}

function buttonNamed(label: string) {
  const found = [...host.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === label,
  );
  if (found === undefined) throw new Error(`Expected a ${label} button`);
  return found;
}

it("does the step it names from its button, and only links to GitHub from the link", () => {
  const mutate = vi.fn<(action: Action) => void>();
  const openUrl = vi.spyOn(mockBackend, "openUrl").mockResolvedValue(undefined);
  const sync: Action = {
    type: "sync_review_comments_to_github",
    streamId: "stream-1",
    commentIds: [],
  };
  const text = "Post 3 replies on #42";
  renderHeader(
    { ...baseReadiness, rule: "pr_review_sync_pending", nextAction: text },
    [
      nextStep("Post 3 replies to GitHub", {
        kind: "run_action",
        name: "Post 3 replies to GitHub",
        action: sync,
      }),
      stateAction("pr-agent-review", "Agent review", "Needs an agent review"),
    ],
    mutate,
  );

  // The text is only text: clicking it does nothing.
  const label = host.querySelector<HTMLElement>(".next-move-label");
  expect(label?.textContent).toBe(text);
  expect(label?.closest("button")).toBeNull();
  expect(label?.querySelector("button")).toBeNull();
  act(() => {
    label?.click();
  });
  expect(openUrl).not.toHaveBeenCalled();
  expect(mutate).not.toHaveBeenCalled();

  const link = buttonNamed("GitHub");
  expect(link.getAttribute("aria-label")).toBe("Open #42 on GitHub");
  act(() => {
    link.click();
  });
  expect(openUrl).toHaveBeenCalledExactlyOnceWith("https://github.com/acme/widgets/pull/42");

  const button = buttonNamed("Post 3 replies to GitHub");
  expect(button.getAttribute("data-variant")).toBe("solid");
  act(() => {
    button.click();
  });
  expect(mutate.mock.calls.map(([action]) => action)).toEqual([sync]);
});

it("goes to the place a step is done when no button can do it", () => {
  const onOpenPlace = vi.fn<(place: StreamPlace) => void>();
  renderHeader(
    { ...baseReadiness, rule: "pr_review_comments_open", nextAction: "Address 1 comment on #42" },
    [nextStep("Open Code", { kind: "open_place", name: "Open Code", place: "code" })],
    vi.fn(),
    onOpenPlace,
  );
  act(() => {
    buttonNamed("Open Code").click();
  });
  expect(onOpenPlace).toHaveBeenCalledExactlyOnceWith("code");
});

it("offers GitHub once when opening it is the step", () => {
  const openUrl = vi.spyOn(mockBackend, "openUrl").mockResolvedValue(undefined);
  renderHeader(baseReadiness, [
    nextStep("Open #42 on GitHub", {
      kind: "open_pull_request",
      number: 42,
      url: "https://github.com/acme/widgets/pull/42",
    }),
  ]);
  expect(host.querySelector(".next-move-link")).toBeNull();
  act(() => {
    buttonNamed("Open #42 on GitHub").click();
  });
  expect(openUrl).toHaveBeenCalledOnce();
});

it("shows Agent review, Commit, and Commit and merge inline for a local build", () => {
  const mutate = vi.fn<(action: Action) => void>();
  const onCommit = vi.fn();
  const onCommitAndMerge = vi.fn<(into: string) => void>();
  const flow = (
    kind: string,
    label: string,
    action: StreamWorkflowAction["action"],
    primary = false,
  ): StreamWorkflowAction => ({
    id: `flow:build:${kind}`,
    label,
    source: { kind: "flow_step", nodeId: "build" },
    action,
    primary,
    unavailable: null,
    provider: null,
    caution: null,
  });
  const review: Action = {
    type: "continue_stream_run",
    runId: "run-1",
    visit: 2,
    choice: { kind: "follow", port: "next", agent: null },
  };
  const actions = [
    flow(
      "ready_for_review",
      "Agent review",
      { kind: "run_action", name: "Agent review", action: review },
      true,
    ),
    flow("commit", "Commit", { kind: "commit" }),
    flow("commit_and_merge", "Commit and merge into trunk", {
      kind: "commit_and_merge",
      into: "trunk",
    }),
  ];
  const readiness: Readiness = {
    ...baseReadiness,
    rule: "local_review_available",
    nextAction: "Review changes before committing",
    target: { kind: "worktree" },
  };

  act(() => {
    root.render(
      <QueryClientProvider client={queryClient}>
        <StreamHeaderActions
          streamId="stream-1"
          readiness={readiness}
          actions={actions}
          dispatch={{ mutate, isPending: false, variables: undefined }}
          onSelectStream={vi.fn()}
          onSessionStarted={vi.fn()}
          onWorkflowStarted={vi.fn()}
          onCommit={onCommit}
          onCommitAndMerge={onCommitAndMerge}
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
          onOpenPlace={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  const buttons = [...host.querySelectorAll("button")];
  const labels = buttons.map((button) => button.textContent.trim());
  expect(labels).toEqual(["Agent review", "Commit", "Commit and merge into trunk"]);
  expect(labels.some((label) => label.startsWith("More"))).toBe(false);

  act(() => {
    buttons[0]?.click();
    buttons[1]?.click();
    buttons[2]?.click();
  });
  expect(mutate.mock.calls[0]?.[0]).toEqual(review);
  expect(onCommit).toHaveBeenCalledOnce();
  expect(onCommitAndMerge).toHaveBeenCalledWith("trunk");
});
