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

it("inspects initialPath immediately on mount and labels non-GitHub remotes accurately", async () => {
  const inspectRepository = vi.spyOn(backend, "inspectRepository").mockResolvedValue({
    path: "/Users/dev/code/gitlab-repo",
    repo: null,
    hasOriginRemote: true,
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
    expect(document.body.textContent).toContain("gitlab-repo");
    expect(document.body.textContent).toContain("(non-GitHub remote)");
    expect(document.body.textContent).not.toContain("Local repository");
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

it("labels repositories without an origin remote and GitHub repositories distinctly", async () => {
  vi.spyOn(backend, "inspectRepository")
    .mockResolvedValueOnce({
      path: "/Users/dev/code/scratch",
      repo: null,
      hasOriginRemote: false,
      defaultBranch: "main",
      defaultBranchSource: "local_head",
      existingRepositoryId: null,
    })
    .mockResolvedValueOnce({
      path: "/Users/dev/code/widgets",
      repo: { owner: "acme", name: "widgets" },
      hasOriginRemote: true,
      defaultBranch: "main",
      defaultBranchSource: "origin_head",
      existingRepositoryId: null,
    });

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <RegisterRepositoryDialog
            initialPath="/Users/dev/code/scratch"
            onClose={() => undefined}
            onRegistered={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    await flush();
    expect(document.body.textContent).toContain("scratch");
    expect(document.body.textContent).toContain("(no origin remote)");
    expect(document.body.textContent).not.toContain("Local repository");

    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <RegisterRepositoryDialog
            key="github"
            initialPath="/Users/dev/code/widgets"
            onClose={() => undefined}
            onRegistered={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    await flush();
    expect(document.body.textContent).toContain("acme/widgets");
    expect(document.body.textContent).not.toContain("(non-GitHub remote)");
    expect(document.body.textContent).not.toContain("(no origin remote)");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
