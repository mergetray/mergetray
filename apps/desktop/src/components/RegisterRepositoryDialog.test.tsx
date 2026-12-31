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
  // happy-dom has no top layer for Select's listbox menu.
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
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
    previewUnavailable: "",
    agentConfigTrusted: null,
    postAgentReviewsToGithub: false,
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

it("routes inspectRepository and register_repository to a selected connected remote host via typed path", async () => {
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-laptop", name: "Laptop" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    {
      deviceId: "dev-studio",
      name: "Studio",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.2:47323" },
      lastConnectedAt: 100,
      hasCachedStreams: true,
    },
    {
      deviceId: "dev-offline",
      name: "Offline Box",
      address: "100.64.0.3:47323",
      tailscaleNodeId: null,
      state: { state: "offline", reason: "unreachable" },
      lastConnectedAt: 50,
      hasCachedStreams: false,
    },
  ]);
  const inspectRepository = vi.spyOn(backend, "inspectRepository").mockResolvedValue({
    path: "/Users/studio/code/widgets",
    repo: { owner: "acme", name: "widgets" },
    hasOriginRemote: true,
    defaultBranch: "main",
    defaultBranchSource: "origin_head",
    existingRepositoryId: null,
  });
  const registeredRepo: Repository = {
    id: "repo-remote",
    repo: { owner: "acme", name: "widgets" },
    clonePath: "/Users/studio/code/widgets",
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
  const dispatch = vi.spyOn(backend, "dispatch").mockResolvedValue({
    type: "repository_registered",
    repository: registeredRepo,
  });
  const onRegistered = vi.fn();

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <RegisterRepositoryDialog onClose={() => undefined} onRegistered={onRegistered} />
        </QueryClientProvider>,
      );
    });
    await flush();

    // Local is selected by default, so Choose… is shown.
    expect(buttonByText("Choose…")).toBeDefined();
    const picker = document.querySelector<HTMLButtonElement>('button[aria-haspopup="listbox"]');
    expect(picker).not.toBeNull();

    // Open the Computer picker and select Studio (connected); offline hosts are omitted.
    act(() => {
      picker?.click();
    });
    await flush();
    const options = [...document.querySelectorAll<HTMLElement>('[role="option"]')];
    expect(options.map((el) => el.textContent.trim())).toEqual([
      "Laptop (this computer)",
      "Studio",
    ]);
    act(() => {
      options[1]?.click();
    });
    await flush();

    // Targeting a remote host hides the local folder picker.
    expect(buttonByText("Choose…")).toBeUndefined();
    expect(document.body.textContent).toContain("Studio");

    // Type a path on Studio and click Check.
    const input = document.querySelector<HTMLInputElement>('input[aria-label="Repository folder"]');
    expect(input).not.toBeNull();
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(
        input,
        "/Users/studio/code/widgets",
      );
      input?.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await flush();
    act(() => {
      buttonByText("Check")?.click();
    });
    await flush();

    expect(inspectRepository).toHaveBeenCalledWith("/Users/studio/code/widgets", "dev-studio");
    expect(document.body.textContent).toContain("acme/widgets");

    act(() => {
      buttonByText("Add repository")?.click();
    });
    await flush();

    expect(dispatch).toHaveBeenCalledWith(
      { type: "register_repository", path: "/Users/studio/code/widgets" },
      "dev-studio",
    );
    expect(onRegistered).toHaveBeenCalledWith("repo-remote");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});

it("locks to a remote deviceId prop without showing Choose… or the computer picker", async () => {
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-laptop", name: "Laptop" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    {
      deviceId: "dev-studio",
      name: "Studio",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.2:47323" },
      lastConnectedAt: 100,
      hasCachedStreams: true,
    },
  ]);
  const inspectRepository = vi.spyOn(backend, "inspectRepository").mockResolvedValue({
    path: "/Users/studio/code/app",
    repo: { owner: "acme", name: "app" },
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
            deviceId="dev-studio"
            onClose={() => undefined}
            onRegistered={() => undefined}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    expect(document.querySelector('button[aria-haspopup="listbox"]')).toBeNull();
    expect(buttonByText("Choose…")).toBeUndefined();
    expect(document.body.textContent).toContain("Studio");

    const input = document.querySelector<HTMLInputElement>('input[aria-label="Repository folder"]');
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(
        input,
        "/Users/studio/code/app",
      );
      input?.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await flush();
    act(() => {
      buttonByText("Check")?.click();
    });
    await flush();
    expect(inspectRepository).toHaveBeenCalledWith("/Users/studio/code/app", "dev-studio");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
