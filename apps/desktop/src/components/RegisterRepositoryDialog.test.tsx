// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { Repository } from "../bindings/Repository";
import { RegisterRepositoryDialog } from "./RegisterRepositoryDialog";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function flush(ms = 40) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function buttonByText(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label);
}

it("inspects initialPath immediately on mount and lets the user confirm registration", async () => {
  const inspectRepository = vi.spyOn(backend, "inspectRepository").mockResolvedValue({
    path: "/Users/dev/code/gitlab-repo",
    repo: null,
    defaultBranch: "main",
    defaultBranchSource: "origin_head",
    existingRepositoryId: null,
  });
  const registeredRepo: Repository = {
    id: "repo-gitlab",
    repo: null,
    clonePath: "/Users/dev/code/gitlab-repo",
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
  const dispatch = vi.spyOn(backend, "dispatch").mockResolvedValue({
    type: "repository_registered",
    repository: registeredRepo,
  });
  const onRegistered = vi.fn();

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <RegisterRepositoryDialog
          initialPath="/Users/dev/code/gitlab-repo"
          onClose={() => undefined}
          onRegistered={onRegistered}
        />
      </QueryClientProvider>,
    );
  });
  await flush();
  try {
    expect(inspectRepository).toHaveBeenCalledTimes(1);
    expect(inspectRepository).toHaveBeenCalledWith("/Users/dev/code/gitlab-repo");
    expect(document.body.textContent).toContain("Local repository");
    expect(document.body.textContent).toContain("from origin/HEAD");

    const add = buttonByText("Add repository");
    expect(add).toBeDefined();
    expect(add?.disabled).toBe(false);

    act(() => {
      add?.click();
    });
    await flush();

    expect(dispatch).toHaveBeenCalledWith({
      type: "register_repository",
      path: "/Users/dev/code/gitlab-repo",
    });
    expect(onRegistered).toHaveBeenCalledWith("repo-gitlab");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
