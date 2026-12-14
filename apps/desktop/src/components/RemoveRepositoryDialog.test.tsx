// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { Action } from "../bindings/Action";
import type { AttachedWorkflowSummary } from "../bindings/AttachedWorkflowSummary";
import type { Repository } from "../bindings/Repository";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { WorkflowState } from "../bindings/WorkflowState";
import type { WorkflowView } from "../bindings/WorkflowView";
import { stream } from "../lib/streamFixture.test-support";
import { RemoveRepositoryDialog } from "./RemoveRepositoryDialog";

const REPO: Repository = {
  id: "repo-1",
  repo: { owner: "acme", name: "widgets" },
  clonePath: "/Users/dev/code/widgets",
  defaultBranch: "main",
  createdAt: 1,
  launchCommand: "",
  checksCommand: "",
  excludedFiles: [],
  mergeMethod: null,
  previewCommand: "",
  previewUrl: "",
  previewTeardownCommand: "",
  previewUnavailable: "",
  agentConfigTrusted: null,
};

function makeRoutine(
  id: string,
  name: string,
  repositoryIds: string[],
  state: WorkflowState = "enabled",
): WorkflowView {
  return {
    workflow: {
      definition: {
        id,
        name,
        repositoryIds,
        target: { kind: "new_stream" },
        failurePolicy: "pause_after_failures",
        memoryEnabled: true,
        requiresReview: false,
        nodes: [],
        edges: [],
      },
      revision: 1,
      state,
      stateReason: null,
      startedAt: null,
      createdAt: 1,
      updatedAt: 1,
    },
    problems: [],
    runs: [],
    nextDueAt: null,
    health: {
      lastPassAt: null,
      lastError: null,
      queued: 0,
    },
    attentionCount: 0,
    memory: [],
  };
}

function makeAttachedWorkflow(
  id: string,
  name: string,
  repositoryIds: string[],
): AttachedWorkflowSummary {
  return {
    definition: {
      id,
      name,
      repositoryIds,
      target: { kind: "trigger_stream" },
      failurePolicy: "keep_enabled",
      memoryEnabled: false,
      requiresReview: false,
      nodes: [],
      edges: [],
    },
    revision: 1,
    approvedRevision: 1,
    shipped: false,
    stops: [],
    stateActionCount: 0,
    handoffSteps: [],
    activeStreams: 0,
    defaultFor: [],
    reviewDefaultFor: [],
    handoffFrom: [],
    availableFor: repositoryIds,
  };
}

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

async function flush() {
  for (let i = 0; i < 6; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
}

function buttonByText(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
}

async function mountDialog({
  streams = [],
  workflows = [],
  attachedWorkflows = [],
  onRemoved = vi.fn(),
  onClose = vi.fn(),
}: {
  streams?: StreamSummary[];
  workflows?: WorkflowView[];
  attachedWorkflows?: AttachedWorkflowSummary[];
  onRemoved?: () => void;
  onClose?: () => void;
}) {
  vi.spyOn(backend, "listStreams").mockResolvedValue(streams);
  vi.spyOn(backend, "listWorkflows").mockResolvedValue(workflows);
  vi.spyOn(backend, "attachedWorkflows").mockResolvedValue(attachedWorkflows);

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <RemoveRepositoryDialog repository={REPO} onClose={onClose} onRemoved={onRemoved} />
      </QueryClientProvider>,
    );
  });
  await flush();
  return {
    onRemoved,
    onClose,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

it("blocks removal while open streams, routines, or scoped workflows exist", async () => {
  const dispatch = vi.spyOn(backend, "dispatch");
  const { cleanup } = await mountDialog({
    streams: [
      stream("Open feature", { repository: REPO.id, attention: "active" }),
      stream("Snoozed feature", { repository: REPO.id, attention: "snoozed" }),
      stream("Archived work", { repository: REPO.id, attention: "done" }),
    ],
    workflows: [
      makeRoutine("w1", "Nightly triage", [REPO.id], "enabled"),
      makeRoutine("w2", "Old archived routine", [REPO.id], "archived"),
    ],
    attachedWorkflows: [
      makeAttachedWorkflow("a1", "Manual", []),
      makeAttachedWorkflow("a2", "Widgets custom", [REPO.id]),
    ],
  });

  const text = document.body.textContent;
  expect(text).toContain("2 open streams");
  expect(text).toContain("Open feature");
  expect(text).toContain("Snoozed feature");
  expect(text).toContain("1 routine");
  expect(text).toContain("Nightly triage");
  expect(text).not.toContain("Old archived routine");
  expect(text).toContain("1 workflow");
  expect(text).toContain("Widgets custom");
  expect(text).not.toContain("Manual");

  const confirm = buttonByText("Remove repository");
  expect(confirm).toBeDefined();
  expect(confirm?.disabled).toBe(true);
  expect(dispatch).not.toHaveBeenCalled();

  cleanup();
});

it("keeps archived streams by default and removes them when the checkbox is checked", async () => {
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    return Promise.resolve({
      type: "repository_removed",
      repository: REPO,
      archivedStreamsRemoved:
        action.type === "remove_repository" && action.removeArchivedStreams ? 2 : 0,
    });
  });

  const archived = [
    stream("Shipped A", { repository: REPO.id, attention: "done" }),
    stream("Shipped B", { repository: REPO.id, attention: "done" }),
  ];

  // Default: unchecked keeps archived streams.
  const first = await mountDialog({
    streams: archived,
    workflows: [makeRoutine("w-old", "Archived routine", [REPO.id], "archived")],
    attachedWorkflows: [makeAttachedWorkflow("a-global", "Manual", [])],
  });

  expect(document.body.textContent).toContain("Also remove all archived streams");
  const checkbox = document.querySelector<HTMLButtonElement>("[role='checkbox']");
  expect(checkbox).not.toBeNull();
  expect(checkbox?.getAttribute("aria-checked")).toBe("false");

  const confirm = buttonByText("Remove repository");
  expect(confirm?.disabled).toBe(false);
  act(() => {
    confirm?.click();
  });
  await flush();

  expect(dispatched).toEqual([
    {
      type: "remove_repository",
      repositoryId: REPO.id,
      removeArchivedStreams: false,
    },
  ]);
  expect(first.onRemoved).toHaveBeenCalledTimes(1);
  first.cleanup();

  // Checked: also removes archived streams.
  dispatched.length = 0;
  const second = await mountDialog({ streams: archived });
  const checkbox2 = document.querySelector<HTMLButtonElement>("[role='checkbox']");
  act(() => {
    checkbox2?.click();
  });
  expect(checkbox2?.getAttribute("aria-checked")).toBe("true");
  act(() => {
    buttonByText("Remove repository")?.click();
  });
  await flush();

  expect(dispatched).toEqual([
    {
      type: "remove_repository",
      repositoryId: REPO.id,
      removeArchivedStreams: true,
    },
  ]);
  expect(second.onRemoved).toHaveBeenCalledTimes(1);
  second.cleanup();
});

it("omits the archived streams checkbox when there are no archived streams", async () => {
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    return Promise.resolve({
      type: "repository_removed",
      repository: REPO,
      archivedStreamsRemoved: 0,
    });
  });

  const { onRemoved, cleanup } = await mountDialog({});
  expect(document.body.textContent).not.toContain("Also remove all archived streams");
  act(() => {
    buttonByText("Remove repository")?.click();
  });
  await flush();

  expect(dispatched).toEqual([
    {
      type: "remove_repository",
      repositoryId: REPO.id,
      removeArchivedStreams: false,
    },
  ]);
  expect(onRemoved).toHaveBeenCalledTimes(1);
  cleanup();
});
