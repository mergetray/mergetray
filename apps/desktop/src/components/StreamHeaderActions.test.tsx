// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { Action } from "../bindings/Action";
import type { Readiness } from "../bindings/Readiness";
import type { StreamWorkflowAction } from "../bindings/StreamWorkflowAction";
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
  };
}

let host: HTMLDivElement;
let root: Root;
let queryClient: QueryClient;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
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
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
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
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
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
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  const buttons = [...host.querySelectorAll("button")].map((button) => button.textContent.trim());
  expect(buttons).not.toContain("Merge base branch");
  expect(buttons).not.toContain("Rebase branch");
  expect(buttons.some((label) => label.includes("More (+2)"))).toBe(true);
});

it("wraps PR next-move link text for clean ellipsis and demotes open_session when that session is visible", () => {
  const mutate = vi.fn<(action: Action) => void>();
  const approvalAction: StreamWorkflowAction = {
    id: "interrupt:approval",
    label: "Review approval",
    source: { kind: "interrupt" },
    action: { kind: "open_session", sessionId: "session-1" },
    primary: true,
    unavailable: null,
    provider: null,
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
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
        />
      </QueryClientProvider>,
    );
  });

  expect(host.querySelector(".next-move-link .next-move-link-text")?.textContent).toBe(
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
          onCreatePullRequest={vi.fn()}
          onUpdatePullRequest={vi.fn()}
          onMarkDone={vi.fn()}
          onGo={vi.fn()}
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
  expect(host.querySelector(".next-move-label")?.classList.contains("next-move-shimmer")).toBe(
    true,
  );
});

it("shimmers the link text, not its wrapper, when working on a pull request", () => {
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
  const linkText = host.querySelector(".next-move-link .next-move-link-text");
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

/** The header's buttons in order, `*` marking a solid (primary) one. */
function headerButtons(): string[] {
  return [...host.querySelectorAll<HTMLButtonElement>("button")]
    .filter((button) => button.closest(".next-move-status") === null)
    .map(
      (button) =>
        `${button.getAttribute("data-variant") === "solid" ? "*" : ""}${button.textContent.trim()}`,
    );
}

function openMore() {
  const trigger = [...host.querySelectorAll("button")].find((button) =>
    button.textContent.includes("More ("),
  );
  if (trigger === undefined) throw new Error("Expected a More menu");
  act(() => {
    trigger.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  });
  act(() => {
    trigger.click();
  });
}

function moreItem(label: string): HTMLElement | undefined {
  return [...document.querySelectorAll<HTMLElement>('[role="menu"] [role="menuitem"]')].find(
    (item) => item.textContent.trim().startsWith(label),
  );
}

it("leads with Agent review when the PR needs one, with Merge under More", () => {
  const mutate = vi.fn<(action: Action) => void>();
  renderHeader(
    pendingMergeReadiness("needs_you", "pr_agent_review_needed", "Get an agent review on #42", {
      whenReady: false,
    }),
    [stateAction("agent-review", "Agent review", "PR agent review needed", true)],
    mutate,
  );

  expect(headerButtons()).toEqual(["*Agent review", "More (+1)"]);
  openMore();
  const merge = moreItem("Merge");
  expect(merge?.getAttribute("aria-disabled")).not.toBe("true");
  act(() => {
    merge?.click();
  });
  expect(mutate).toHaveBeenCalledWith(
    expect.objectContaining({ type: "merge_pull_request", streamId: "stream-1" }),
  );
});

it("leads with Re-review when the PR changed since the agent's review", () => {
  renderHeader(
    pendingMergeReadiness(
      "needs_you",
      "pr_agent_re_review_needed",
      "Re-review #42 with the agent",
      {},
    ),
    [stateAction("re-review", "Re-review", "PR agent re-review needed", true)],
  );

  expect(headerButtons()).toEqual(["*Re-review", "More (+1)"]);
});

it("asks nothing while checks run, keeping Merge when ready under More", () => {
  renderHeader(checksPending());

  expect(headerButtons()).toEqual(["More (+1)"]);
  openMore();
  expect(moreItem("Merge when ready")?.getAttribute("aria-disabled")).not.toBe("true");
});

it("leads with Merge when ready when it's time to merge, with Agent review under More", () => {
  const ready = pendingMergeReadiness(
    "needs_you",
    "pr_ready_to_merge",
    "#42 · agent approved, checks passing",
    {},
  );
  renderHeader(
    {
      ...ready,
      target: {
        ...baseReadiness.target,
        kind: "pull_request",
        number: 42,
        url: "https://github.com/acme/widgets/pull/42",
        canMerge: true,
        mergeQueueEnabled: true,
      },
      actions: ready.actions.map((step) => ({ ...step, primary: true })),
    },
    [stateAction("agent-review", "Agent review", "PR agent review needed")],
  );

  expect(headerButtons()).toEqual(["*Merge when ready", "More (+1)"]);
  openMore();
  expect(moreItem("Agent review")).toBeDefined();
});

it("keeps a Merge GitHub can't do yet under More, disabled with the reason", () => {
  renderHeader(
    pendingMergeReadiness("needs_you", "pr_checks_failing", "A check failed on #42", {
      unavailable: "Checks are failing",
    }),
    [stateAction("fix-checks", "Fix failing checks", "Checks failing", true)],
  );

  expect(headerButtons()).toEqual(["*Fix failing checks", "More (+1)"]);
  openMore();
  const merge = moreItem("Merge");
  expect(merge?.getAttribute("aria-disabled")).toBe("true");
  expect(merge?.textContent).toContain("Checks are failing");
});

const leftBehind = "#42 doesn't have your uncommitted changes.";

function cautiousReview(
  caution: string | null,
  {
    whenReady = false,
    unavailable = null,
  }: { whenReady?: boolean; unavailable?: string | null } = {},
): Readiness {
  const readiness = pendingMergeReadiness(
    "needs_you",
    "pr_agent_review_needed",
    "Get an agent review on #42",
    { whenReady, unavailable },
  );
  return {
    ...readiness,
    actions: readiness.actions.map((step) => ({ ...step, caution })),
  };
}

const reviewAction = (): StreamWorkflowAction[] => [
  stateAction("agent-review", "Agent review", "PR agent review needed", true),
];

function cautionDialogOpen(): boolean {
  return document.body.textContent.includes("Merge without your local changes?");
}

function pressInDocument(label: string) {
  const found = [...document.body.querySelectorAll("button")].find(
    (button) => button.textContent.trim() === label,
  );
  if (found === undefined) throw new Error(`Expected a ${label} button`);
  act(() => {
    found.click();
  });
}

it("confirms a Merge from More when local changes would be left behind", () => {
  const mutate = vi.fn<(action: Action) => void>();
  renderHeader(cautiousReview(leftBehind), reviewAction(), mutate);

  openMore();
  act(() => {
    moreItem("Merge")?.click();
  });
  expect(mutate).not.toHaveBeenCalled();
  expect(cautionDialogOpen()).toBe(true);

  // A refresh while the dialog is open: Merge when ready now.
  renderHeader(cautiousReview(leftBehind, { whenReady: true }), reviewAction(), mutate);
  pressInDocument("Merge without them");
  expect(mutate).toHaveBeenCalledExactlyOnceWith({
    type: "merge_pull_request",
    streamId: "stream-1",
    method: null,
    leaveLocalWork: true,
    whenReady: true,
  });
  expect(cautionDialogOpen()).toBe(false);
});

it("doesn't reopen the caution dialog by itself after its caution went away", () => {
  const mutate = vi.fn<(action: Action) => void>();
  renderHeader(cautiousReview(leftBehind), reviewAction(), mutate);
  openMore();
  act(() => {
    moreItem("Merge")?.click();
  });
  expect(cautionDialogOpen()).toBe(true);

  // The local work was pushed, then new local work appeared.
  renderHeader(cautiousReview(null), reviewAction(), mutate);
  expect(cautionDialogOpen()).toBe(false);
  renderHeader(cautiousReview(leftBehind), reviewAction(), mutate);
  expect(cautionDialogOpen()).toBe(false);
  expect(mutate).not.toHaveBeenCalled();
});

it("closes the caution dialog when its Merge becomes unavailable", () => {
  const mutate = vi.fn<(action: Action) => void>();
  renderHeader(cautiousReview(leftBehind), reviewAction(), mutate);
  openMore();
  act(() => {
    moreItem("Merge")?.click();
  });
  expect(cautionDialogOpen()).toBe(true);

  // A refresh while the dialog is open: a check failed.
  renderHeader(
    cautiousReview(leftBehind, { unavailable: "Checks are failing" }),
    reviewAction(),
    mutate,
  );
  expect(cautionDialogOpen()).toBe(false);
  expect(mutate).not.toHaveBeenCalled();
});

it("shows no Merge for another stream's pull request", () => {
  renderHeader({
    ...checksPending(),
    fromStream: { id: "stream-2", title: "Child" },
  });

  expect(headerButtons()).toEqual([]);
});
