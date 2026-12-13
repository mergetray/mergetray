// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { Action } from "../bindings/Action";
import type { WorktreeEntry } from "../bindings/WorktreeEntry";
import type { WorktreesView } from "../bindings/WorktreesView";
import { openDialog } from "../lib/keyboardTargets";
import { WorktreesPanel } from "./WorktreesPanel";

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

function buttonByText(label: string, root: ParentNode = document): HTMLButtonElement | undefined {
  return [...root.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
}

function makeEntry(
  overrides: Partial<WorktreeEntry> & Pick<WorktreeEntry, "path" | "kind">,
): WorktreeEntry {
  return {
    repositoryId: "repo-1",
    repository: "acme/widgets",
    branch: "mergetray/work",
    stream: null,
    changedPaths: 0,
    blocker: null,
    forceCleanable: false,
    ...overrides,
  };
}

async function mountPanel() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <WorktreesPanel onSelectStream={() => undefined} />
      </QueryClientProvider>,
    );
  });
  await flush();
  return {
    host,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

it("cleans safe worktrees first, then warns and confirms before force-cleaning dirty ones", async () => {
  const dirtyEntries: WorktreeEntry[] = [
    makeEntry({
      path: "/worktrees/acme-widgets/terminal-stream",
      kind: "finished",
      branch: "mergetray/terminal-stream",
      stream: { id: "s-term", title: "Open terminal stream", attention: "done" },
      blocker: "a terminal or agent is running in it",
      forceCleanable: true,
    }),
    makeEntry({
      path: "/worktrees/acme-widgets/dirty-stream",
      kind: "finished",
      branch: "mergetray/dirty-stream",
      stream: { id: "s-dirty", title: "Dirty stream", attention: "done" },
      changedPaths: 2,
      blocker: "2 uncommitted changes",
      forceCleanable: true,
    }),
  ];
  const initialEntries: WorktreeEntry[] = [
    makeEntry({
      path: "/worktrees/acme-widgets/clean-1",
      kind: "finished",
      stream: { id: "s-1", title: "Clean 1", attention: "done" },
    }),
    makeEntry({
      path: "/worktrees/acme-widgets/clean-2",
      kind: "orphaned",
      branch: "orphan-2",
    }),
    makeEntry({
      path: "/worktrees/acme-widgets/clean-3",
      kind: "missing",
      branch: "missing-3",
    }),
    ...dirtyEntries,
  ];

  let currentEntries = initialEntries;
  vi.spyOn(backend, "worktrees").mockImplementation((): Promise<WorktreesView> =>
    Promise.resolve({
      root: "/worktrees",
      entries: currentEntries,
      problems: [],
    }),
  );

  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "clean_up_worktrees" && !action.force) {
      currentEntries = dirtyEntries;
      return Promise.resolve({ type: "worktrees_cleaned_up", cleaned: 3 });
    }
    if (action.type === "clean_up_worktrees" && action.force) {
      currentEntries = [];
      return Promise.resolve({ type: "worktrees_cleaned_up", cleaned: 2 });
    }
    return Promise.reject(new Error(`Unexpected action: ${action.type}`));
  });

  const { cleanup } = await mountPanel();
  try {
    const cleanAll = buttonByText("Clean up all");
    expect(cleanAll).toBeDefined();
    expect(cleanAll?.disabled).toBe(false);

    act(() => {
      cleanAll?.click();
    });
    await flush();

    // Step 1 ran safe cleanup first.
    expect(dispatched).toEqual([{ type: "clean_up_worktrees", force: false }]);

    // Step 2 opened the warning dialog listing the 2 remaining dirty/open-terminal worktrees.
    const dialog = openDialog();
    expect(dialog).not.toBeNull();
    expect(dialog?.textContent).toContain("Open terminal stream");
    expect(dialog?.textContent).toContain("Dirty stream");
    expect(dialog?.textContent).toContain("a terminal or agent is running in it");
    expect(dialog?.textContent).toContain("2 uncommitted changes");

    const confirm = buttonByText("Clean up anyway", dialog ?? document);
    expect(confirm).toBeDefined();
    act(() => {
      confirm?.click();
    });
    await flush();

    expect(dispatched).toEqual([
      { type: "clean_up_worktrees", force: false },
      { type: "clean_up_worktrees", force: true },
    ]);
    expect(openDialog()).toBeNull();
  } finally {
    cleanup();
  }
});

it("opens the warning dialog immediately when only force-cleanable worktrees remain", async () => {
  const dirtyEntries: WorktreeEntry[] = [
    makeEntry({
      path: "/worktrees/acme-widgets/dirty-stream",
      kind: "finished",
      stream: { id: "s-dirty", title: "Dirty stream", attention: "done" },
      changedPaths: 1,
      blocker: "1 uncommitted change",
      forceCleanable: true,
    }),
  ];
  vi.spyOn(backend, "worktrees").mockResolvedValue({
    root: "/worktrees",
    entries: dirtyEntries,
    problems: [],
  });
  const dispatchSpy = vi.spyOn(backend, "dispatch");

  const { cleanup } = await mountPanel();
  try {
    const cleanAll = buttonByText("Clean up all");
    expect(cleanAll).toBeDefined();
    expect(cleanAll?.disabled).toBe(false);

    act(() => {
      cleanAll?.click();
    });
    await flush();

    expect(dispatchSpy).not.toHaveBeenCalled();
    const dialog = openDialog();
    expect(dialog).not.toBeNull();
    expect(dialog?.textContent).toContain("Dirty stream");

    const cancel = buttonByText("Cancel", dialog ?? document);
    act(() => {
      cancel?.click();
    });
    await flush();
    expect(openDialog()).toBeNull();
    expect(dispatchSpy).not.toHaveBeenCalled();
  } finally {
    cleanup();
  }
});

it("allows confirming force cleanup for a single dirty row while keeping hard-blocked rows disabled", async () => {
  const entries: WorktreeEntry[] = [
    makeEntry({
      path: "/worktrees/acme-widgets/dirty-stream",
      kind: "finished",
      stream: { id: "s-dirty", title: "Dirty stream", attention: "done" },
      changedPaths: 3,
      blocker: "3 uncommitted changes",
      forceCleanable: true,
    }),
    makeEntry({
      path: "/worktrees/acme-widgets/detached-stream",
      kind: "finished",
      stream: { id: "s-detached", title: "Detached stream", attention: "done" },
      blocker:
        "worktree is on detached HEAD; create a branch to preserve its history before removing it",
      forceCleanable: false,
    }),
  ];
  vi.spyOn(backend, "worktrees").mockResolvedValue({
    root: "/worktrees",
    entries,
    problems: [],
  });
  const dispatched: Action[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    return Promise.resolve({ type: "worktrees_cleaned_up", cleaned: 1 });
  });

  const { host, cleanup } = await mountPanel();
  try {
    const rows = [...host.querySelectorAll("li.worktree-row")];
    expect(rows).toHaveLength(2);
    const dirtyRow = rows[0];
    const detachedRow = rows[1];
    expect(dirtyRow).toBeDefined();
    expect(detachedRow).toBeDefined();

    const dirtyButton = buttonByText("Clean up", dirtyRow);
    const detachedButton = buttonByText("Clean up", detachedRow);
    expect(dirtyButton?.disabled).toBe(false);
    expect(detachedButton?.disabled).toBe(true);
    expect(dirtyRow?.textContent).toContain("Needs confirmation: 3 uncommitted changes.");
    expect(detachedRow?.textContent).toContain("Can't clean up yet: worktree is on detached HEAD");

    act(() => {
      dirtyButton?.click();
    });
    await flush();

    const dialog = openDialog();
    expect(dialog).not.toBeNull();
    expect(dialog?.textContent).toContain("Dirty stream");

    const confirm = buttonByText("Clean up anyway", dialog ?? document);
    act(() => {
      confirm?.click();
    });
    await flush();

    expect(dispatched).toEqual([{ type: "retire_environment", streamId: "s-dirty", force: true }]);
  } finally {
    cleanup();
  }
});

it("keeps force-cleanup modal errors isolated from the panel and resets them on reopen", async () => {
  const entries: WorktreeEntry[] = [
    makeEntry({
      path: "/worktrees/acme-widgets/clean-stream",
      kind: "finished",
      stream: { id: "s-clean", title: "Clean stream", attention: "done" },
    }),
    makeEntry({
      path: "/worktrees/acme-widgets/dirty-stream",
      kind: "finished",
      stream: { id: "s-dirty", title: "Dirty stream", attention: "done" },
      changedPaths: 2,
      blocker: "2 uncommitted changes",
      forceCleanable: true,
    }),
  ];
  vi.spyOn(backend, "worktrees").mockResolvedValue({
    root: "/worktrees",
    entries,
    problems: [],
  });
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    if (action.type === "retire_environment" && !action.force) {
      return Promise.reject(new Error("row cleanup failed"));
    }
    if (action.type === "retire_environment" && action.force) {
      return Promise.reject(new Error("force cleanup failed"));
    }
    return Promise.reject(new Error(`Unexpected action: ${action.type}`));
  });

  const { host, cleanup } = await mountPanel();
  try {
    const rows = [...host.querySelectorAll("li.worktree-row")];
    const cleanRow = rows[0];
    const dirtyRow = rows[1];
    expect(cleanRow).toBeDefined();
    expect(dirtyRow).toBeDefined();

    // Fail a normal row cleanup on the panel.
    act(() => {
      buttonByText("Clean up", cleanRow)?.click();
    });
    await flush();
    expect(host.textContent).toContain("row cleanup failed");

    // Opening the confirmation modal should not inherit the panel's stale error.
    act(() => {
      buttonByText("Clean up", dirtyRow)?.click();
    });
    await flush();

    const firstDialog = openDialog();
    expect(firstDialog).not.toBeNull();
    expect(firstDialog?.textContent).not.toContain("row cleanup failed");

    // Failing the force-cleanup shows the error only inside the modal, not behind it on the panel.
    act(() => {
      buttonByText("Clean up anyway", firstDialog ?? document)?.click();
    });
    await flush();

    expect(firstDialog?.textContent).toContain("force cleanup failed");
    expect(host.textContent).not.toContain("force cleanup failed");

    // Cancelling and reopening the confirmation modal starts without the previous modal error.
    act(() => {
      buttonByText("Cancel", firstDialog ?? document)?.click();
    });
    await flush();
    expect(openDialog()).toBeNull();

    act(() => {
      buttonByText("Clean up", dirtyRow)?.click();
    });
    await flush();

    const secondDialog = openDialog();
    expect(secondDialog).not.toBeNull();
    expect(secondDialog?.textContent).not.toContain("force cleanup failed");
    expect(secondDialog?.textContent).not.toContain("row cleanup failed");
  } finally {
    cleanup();
  }
});
