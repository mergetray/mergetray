// @vitest-environment happy-dom
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { DeviceId } from "../bindings/DeviceId";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryView } from "../bindings/RepositoryView";
import { stream as streamFixture } from "../lib/streamFixture.test-support";
import { QuickStreamDialog } from "./QuickStreamDialog";

function repoView(id: string, owner: string, name: string, clonePath: string): RepositoryView {
  return {
    repository: {
      id,
      repo: { owner, name },
      clonePath,
      defaultBranch: "main",
      createdAt: 0,
      launchCommand: "",
      checksCommand: "",
      excludedFiles: [],
      mergeMethod: null,
      previewUnavailable: "",
      agentConfigTrusted: true,
      postAgentReviewsToGithub: false,
    },
    health: "ok",
    codexConfigTrusted: true,
    servers: [],
  };
}

function connectedHost(deviceId: string, name: string): RemoteHostConnectionStatus {
  return {
    deviceId,
    name,
    address: "100.64.0.2:47323",
    tailscaleNodeId: null,
    state: { state: "connected", address: "100.64.0.2:47323" },
    hasCachedStreams: false,
    lastConnectedAt: 0,
  };
}

async function flush() {
  for (let i = 0; i < 6; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
}

function buttonForField(container: HTMLElement, labelText: string): HTMLButtonElement | null {
  const labels = [...container.querySelectorAll("label")];
  const label = labels.find((el) => el.textContent.trim().startsWith(labelText));
  if (!label) return null;
  const field = label.parentElement;
  return field?.querySelector("button") ?? null;
}

async function selectOption(
  container: HTMLElement,
  fieldLabel: string,
  optionText: string,
): Promise<string[]> {
  const trigger = buttonForField(container, fieldLabel);
  if (!trigger) throw new Error(`Missing select trigger for ${fieldLabel}`);
  await act(async () => {
    trigger.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  const options = [...document.querySelectorAll<HTMLElement>('[role="option"]')];
  const labels = options.map((el) => el.textContent.trim());
  const match = options.find((el) => el.textContent.trim() === optionText);
  if (!match) throw new Error(`Missing option "${optionText}" in [${labels.join(", ")}]`);
  await act(async () => {
    match.click();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  return labels;
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"]) {
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
  }
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

it("defaults to This Mac, lets the user pick a connected machine with the repo, and dispatches both actions there", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const localMt = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
  const studioMt = repoView("repo-studio-mt", "mergetray", "mergetray", "/Users/b/mergetray");

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-local", name: "This Mac" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    connectedHost("dev-studio", "Mac Studio"),
    connectedHost("dev-mini", "Mac mini"),
  ]);
  vi.spyOn(backend, "listRepositories").mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localMt]);
    if (deviceId === "dev-studio") return Promise.resolve([studioMt]);
    return Promise.resolve([]);
  });
  vi.spyOn(backend, "listModels").mockResolvedValue([]);

  const dispatched: { action: Action; deviceId: DeviceId | undefined }[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action, deviceId) => {
    dispatched.push({ action, deviceId });
    if (action.type === "create_stream") {
      const outcome: ActionOutcome = {
        type: "stream_created",
        stream: streamFixture("s-quick").stream,
      };
      return Promise.resolve(outcome);
    }
    if (action.type === "start_session") {
      return Promise.resolve({
        type: "session_started",
        stream: streamFixture("s-quick").stream,
        environmentCreated: false,
        session: {
          id: "sess-quick",
          streamId: "s-quick",
          environmentId: "env-quick",
          provider: "claude_code",
          providerThreadId: "thread-quick",
          title: "Quick",
          brief: "",
          model: null,
          reasoningEffort: null,
          approvalLevel: null,
          executionPolicy: { kind: "ordinary" },
          task: null,
          state: "working",
          stateDetail: null,
          currentTurnId: null,
          reviewedTurnId: null,
          createdAt: 0,
          updatedAt: 0,
          endedAt: null,
        },
      } satisfies ActionOutcome);
    }
    return Promise.reject(new Error(`Unexpected action ${action.type}`));
  });

  const onCreated = vi.fn();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <QuickStreamDialog
            defaultRepositoryId="repo-local-mt"
            onClose={vi.fn()}
            onCreated={onCreated}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    // Machine picker defaults to This Mac and lists only machines with mergetray/mergetray.
    expect(buttonForField(document.body, "New stream on")?.textContent).toContain("This Mac");
    const machineOptions = await selectOption(document.body, "New stream on", "Mac Studio");
    expect(machineOptions).toEqual(["This Mac", "Mac Studio"]);

    const textarea = document.body.querySelector<HTMLTextAreaElement>("textarea");
    if (!textarea) throw new Error("Expected prompt textarea");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
        textarea,
        "Fix flaky test",
      );
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    const startBtn = [...document.body.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent.trim() === "Start",
    );
    if (!startBtn) throw new Error("Expected Start button");
    await act(async () => {
      startBtn.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await flush();

    expect(dispatched.map((d) => [d.deviceId, d.action.type])).toEqual([
      ["dev-studio", "create_stream"],
      ["dev-studio", "start_session"],
    ]);
    expect(dispatched[0]?.action).toMatchObject({
      type: "create_stream",
      repositoryId: "repo-studio-mt",
    });
    expect(onCreated).toHaveBeenCalledWith("s-quick");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});

it("hides the machine picker when no remote machines are connected", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const localMt = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-local", name: "This Mac" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "listRepositories").mockResolvedValue([localMt]);
  vi.spyOn(backend, "listModels").mockResolvedValue([]);

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <QuickStreamDialog
            defaultRepositoryId="repo-local-mt"
            onClose={vi.fn()}
            onCreated={vi.fn()}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    expect(buttonForField(document.body, "New stream on")).toBeNull();
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});

it("keeps Retry start pinned to the created stream's machine even if that machine drops from inventory", async () => {
  const localMt = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
  const studioMt = repoView("repo-studio-mt", "mergetray", "mergetray", "/Users/b/mergetray");
  const miniMt = repoView("repo-mini-mt", "mergetray", "mergetray", "/Users/c/mergetray");
  let studioAvailable = true;
  let sessionAttempts = 0;

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-local", name: "This Mac" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    connectedHost("dev-studio", "Mac Studio"),
    connectedHost("dev-mini", "Mac mini"),
  ]);
  vi.spyOn(backend, "listRepositories").mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localMt]);
    if (deviceId === "dev-studio") {
      return studioAvailable
        ? Promise.resolve([studioMt])
        : Promise.reject(new Error("Mac Studio unreachable"));
    }
    if (deviceId === "dev-mini") return Promise.resolve([miniMt]);
    return Promise.resolve([]);
  });
  vi.spyOn(backend, "listModels").mockResolvedValue([]);

  const dispatched: { action: Action; deviceId: DeviceId | undefined }[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action, deviceId) => {
    dispatched.push({ action, deviceId });
    if (action.type === "create_stream") {
      studioAvailable = false;
      return Promise.resolve({
        type: "stream_created",
        stream: streamFixture("s-pinned").stream,
      } satisfies ActionOutcome);
    }
    if (action.type === "start_session") {
      sessionAttempts += 1;
      if (sessionAttempts === 1) return Promise.reject(new Error("Temporary start error"));
      return Promise.resolve({
        type: "session_started",
        stream: streamFixture("s-pinned").stream,
        environmentCreated: false,
        session: {
          id: "sess-pinned",
          streamId: "s-pinned",
          environmentId: "env-pinned",
          provider: "claude_code",
          providerThreadId: "thread-pinned",
          title: "Quick",
          brief: "",
          model: null,
          reasoningEffort: null,
          approvalLevel: null,
          executionPolicy: { kind: "ordinary" },
          task: null,
          state: "working",
          stateDetail: null,
          currentTurnId: null,
          reviewedTurnId: null,
          createdAt: 0,
          updatedAt: 0,
          endedAt: null,
        },
      } satisfies ActionOutcome);
    }
    return Promise.reject(new Error(`Unexpected action ${action.type}`));
  });

  const onCreated = vi.fn();
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <QuickStreamDialog
            defaultRepositoryId="repo-local-mt"
            onClose={vi.fn()}
            onCreated={onCreated}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    await selectOption(document.body, "New stream on", "Mac Studio");
    const textarea = document.body.querySelector<HTMLTextAreaElement>("textarea");
    if (!textarea) throw new Error("Expected prompt textarea");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
        textarea,
        "Retry on same host",
      );
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    const startBtn = [...document.body.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent.trim() === "Start",
    );
    if (!startBtn) throw new Error("Expected Start button");
    await act(async () => {
      startBtn.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await flush();

    // After creation on Mac Studio, Mac Studio disappeared from inventory, yet Retry start stays pinned to Mac Studio.
    const retryBtn = [...document.body.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent.trim() === "Retry start",
    );
    if (!retryBtn) throw new Error("Expected Retry start button");
    expect(retryBtn.disabled).toBe(false);
    expect(buttonForField(document.body, "New stream on")?.textContent).toContain("Mac Studio");

    await act(async () => {
      retryBtn.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await flush();

    expect(dispatched.map((d) => [d.deviceId, d.action.type])).toEqual([
      ["dev-studio", "create_stream"],
      ["dev-studio", "start_session"],
      ["dev-studio", "start_session"],
    ]);
    expect(onCreated).toHaveBeenCalledWith("s-pinned");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});

it("blocks submission instead of silently falling back when the chosen machine disconnects", async () => {
  const localMt = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
  const studioMt = repoView("repo-studio-mt", "mergetray", "mergetray", "/Users/b/mergetray");
  let connections: RemoteHostConnectionStatus[] = [connectedHost("dev-studio", "Mac Studio")];

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-local", name: "This Mac" });
  vi.spyOn(backend, "remoteConnections").mockImplementation(() => Promise.resolve(connections));
  vi.spyOn(backend, "listRepositories").mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioMt] : [localMt]),
  );
  vi.spyOn(backend, "listModels").mockResolvedValue([]);

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <QuickStreamDialog
            defaultRepositoryId="repo-local-mt"
            onClose={vi.fn()}
            onCreated={vi.fn()}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    await selectOption(document.body, "New stream on", "Mac Studio");
    const textarea = document.body.querySelector<HTMLTextAreaElement>("textarea");
    if (!textarea) throw new Error("Expected prompt textarea");
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(
        textarea,
        "Run on studio",
      );
      textarea.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    // Mac Studio disconnects before submission.
    connections = [];
    await act(async () => {
      await client.invalidateQueries();
    });
    await flush();

    // Picker stays visible showing Mac Studio with an error, and Start is disabled.
    const machineButton = buttonForField(document.body, "New stream on");
    expect(machineButton?.textContent).toContain("Mac Studio");
    expect(document.body.textContent).toContain("Mac Studio is no longer available");
    const startBtn = [...document.body.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent.trim() === "Start",
    );
    expect(startBtn?.disabled).toBe(true);
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
