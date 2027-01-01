// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { Repository } from "../bindings/Repository";
import { RepositoriesPanel } from "./RepositoriesPanel";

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
  previewUnavailable: "",
  agentConfigTrusted: null,
  postAgentReviewsToGithub: false,
};

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  // happy-dom has no Popover API; the row menu opens in the top layer.
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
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

/** A real click: mousedown, then click. */
function press(element: Element) {
  act(() => {
    element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  });
  act(() => {
    if (element instanceof HTMLElement) element.click();
  });
}

async function mountPanel(repository: Repository = REPO) {
  vi.spyOn(backend, "listRepositories").mockResolvedValue([
    { repository, health: "ok", codexConfigTrusted: false, servers: [] },
  ]);
  vi.spyOn(backend, "listStreams").mockResolvedValue([]);
  vi.spyOn(backend, "listWorkflows").mockResolvedValue([]);
  vi.spyOn(backend, "attachedWorkflows").mockResolvedValue([]);
  vi.spyOn(backend, "worktrees").mockResolvedValue({
    root: "/Users/dev/.mergetray/worktrees",
    entries: [],
    problems: [],
  });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <RepositoriesPanel onRegisterRepository={vi.fn()} onOpenStream={vi.fn()} />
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

const inDetailView = () => document.body.textContent.includes("Back to repositories");

it("removes a repository from the row's menu without opening its detail view", async () => {
  const { host, cleanup } = await mountPanel();

  const trigger = [...host.querySelectorAll(".repository-row-actions-cell button")].find((button) =>
    button.textContent.includes("Actions for acme/widgets"),
  );
  if (!trigger) throw new Error("Expected the row's actions menu");
  press(trigger);
  await flush();
  expect(inDetailView()).toBe(false);

  const item = [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].find(
    (element) => element.textContent.trim() === "Remove repository…",
  );
  if (!item) throw new Error('Expected a "Remove repository…" menu item');
  press(item);
  await flush();

  expect(inDetailView()).toBe(false);
  expect(document.body.textContent).toContain("Remove acme/widgets?");
  cleanup();
});

it("opens the detail view when the rest of the row is clicked", async () => {
  const { host, cleanup } = await mountPanel();

  const cell = host.querySelector(".repository-table tbody tr td:nth-child(5)");
  if (!(cell instanceof HTMLElement)) throw new Error("Expected the default branch cell");
  act(() => {
    cell.click();
  });
  await flush();

  expect(inDetailView()).toBe(true);
  cleanup();
});

it("toggles posting local agent reviews to GitHub from repository settings", async () => {
  const dispatch = vi.spyOn(backend, "dispatch").mockResolvedValue({
    type: "repository_post_agent_reviews_to_github_saved",
    repository: { ...REPO, postAgentReviewsToGithub: true },
  });
  const { host, cleanup } = await mountPanel();

  const cell = host.querySelector(".repository-table tbody tr td:nth-child(5)");
  if (!(cell instanceof HTMLElement)) throw new Error("Expected the default branch cell");
  act(() => {
    cell.click();
  });
  await flush();

  const findSwitch = () =>
    [...host.querySelectorAll<HTMLButtonElement>('button[role="switch"]')].find((button) => {
      const labelledBy = button.getAttribute("aria-labelledby");
      const label = labelledBy ? document.getElementById(labelledBy) : null;
      return label?.textContent.trim() === "Post local agent reviews to GitHub";
    });

  const toggle = findSwitch();
  if (!toggle) throw new Error("Expected the GitHub review posting switch");
  expect(toggle.getAttribute("aria-checked")).toBe("false");

  act(() => {
    toggle.click();
  });
  await flush();

  expect(dispatch).toHaveBeenCalledWith({
    type: "set_repository_post_agent_reviews_to_github",
    repositoryId: "repo-1",
    enabled: true,
  });
  cleanup();
});

it("hides GitHub review posting for local-only repositories", async () => {
  const { host, cleanup } = await mountPanel({ ...REPO, repo: null });

  const cell = host.querySelector(".repository-table tbody tr td:nth-child(5)");
  if (!(cell instanceof HTMLElement)) throw new Error("Expected the default branch cell");
  act(() => {
    cell.click();
  });
  await flush();

  expect(inDetailView()).toBe(true);
  expect(host.textContent).not.toContain("Post local agent reviews to GitHub");
  cleanup();
});
