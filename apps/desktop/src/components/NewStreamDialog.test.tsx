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
import type { StreamSummary } from "../bindings/StreamSummary";
import { stream as streamFixture } from "../lib/streamFixture.test-support";
import { NewStreamDialog } from "./NewStreamDialog";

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

function offlineHost(deviceId: string, name: string): RemoteHostConnectionStatus {
  return {
    deviceId,
    name,
    address: "100.64.0.3:47323",
    tailscaleNodeId: null,
    state: { state: "offline", reason: "Offline" },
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

it("defaults to This Mac, filters connected machines by repository, and dispatches to the chosen machine", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const localMt = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
  const studioMt = repoView("repo-studio-mt", "mergetray", "mergetray", "/Users/b/mergetray");
  const localOnly = repoView("repo-local-only", "acme", "local-only", "/Users/a/local-only");

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-local", name: "This Mac" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    connectedHost("dev-studio", "Mac Studio"),
    connectedHost("dev-mini", "Mac mini"),
    offlineHost("dev-offline", "Mac Pro"),
  ]);
  vi.spyOn(backend, "listRepositories").mockImplementation((deviceId) => {
    if (deviceId === undefined) return Promise.resolve([localMt, localOnly]);
    if (deviceId === "dev-studio") return Promise.resolve([studioMt]);
    if (deviceId === "dev-mini") return Promise.resolve([]);
    return Promise.resolve([]);
  });
  vi.spyOn(backend, "listStreams").mockResolvedValue([]);

  const dispatched: { action: Action; deviceId: DeviceId | undefined }[] = [];
  vi.spyOn(backend, "dispatch").mockImplementation((action, deviceId) => {
    dispatched.push({ action, deviceId });
    if (action.type === "create_stream") {
      const outcome: ActionOutcome = {
        type: "stream_created",
        stream: streamFixture("s-new").stream,
      };
      return Promise.resolve(outcome);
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
          <NewStreamDialog
            defaults={{ parentId: null, repositoryId: "repo-local-mt" }}
            handoff={undefined}
            onClose={vi.fn()}
            onCreated={onCreated}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    // Defaults to This Mac, and only lists connected machines that have mergetray/mergetray.
    const machineButton = buttonForField(document.body, "New stream on");
    expect(machineButton?.textContent).toContain("This Mac");
    const machineOptions = await selectOption(document.body, "New stream on", "Mac Studio");
    expect(machineOptions).toEqual(["This Mac", "Mac Studio"]);
    expect(buttonForField(document.body, "New stream on")?.textContent).toContain("Mac Studio");

    // Local checkout description reflects Mac Studio's clone path.
    expect(document.body.textContent).toContain("/Users/b/mergetray");

    // Creating dispatches to Mac Studio with Mac Studio's repository ID.
    const createBtn = [...document.body.querySelectorAll<HTMLButtonElement>("button")].find(
      (b) => b.textContent.trim() === "Create stream",
    );
    if (!createBtn) throw new Error("Expected Create stream button");
    await act(async () => {
      createBtn.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    await flush();

    expect(dispatched).toHaveLength(1);
    expect(dispatched[0]?.deviceId).toBe("dev-studio");
    expect(dispatched[0]?.action).toMatchObject({
      type: "create_stream",
      repositoryId: "repo-studio-mt",
      parentId: null,
    });
    expect(onCreated).toHaveBeenCalledWith("s-new");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});

it("locks sub-streams to their parent's machine", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const localMt = repoView("repo-local-mt", "mergetray", "mergetray", "/Users/a/mergetray");
  const studioMt = repoView("repo-studio-mt", "mergetray", "mergetray", "/Users/b/mergetray");
  const baseParent = streamFixture("s-parent", { repository: "repo-studio-mt" });
  const studioParent: StreamSummary = {
    ...baseParent,
    deviceId: "dev-studio",
    deviceName: "Mac Studio",
    stream: {
      ...baseParent.stream,
      title: "Remote parent",
      deviceId: "dev-studio",
    },
  };

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue({ id: "dev-local", name: "This Mac" });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    connectedHost("dev-studio", "Mac Studio"),
  ]);
  vi.spyOn(backend, "listRepositories").mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioMt] : [localMt]),
  );
  vi.spyOn(backend, "listStreams").mockImplementation((deviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioParent] : []),
  );

  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  try {
    act(() => {
      root.render(
        <QueryClientProvider client={client}>
          <NewStreamDialog
            defaults={{ parentId: "s-parent", repositoryId: "repo-studio-mt" }}
            handoff={undefined}
            onClose={vi.fn()}
            onCreated={vi.fn()}
          />
        </QueryClientProvider>,
      );
    });
    await flush();

    const machineButton = buttonForField(document.body, "New stream on");
    expect(machineButton?.textContent).toContain("Mac Studio");
    expect(machineButton?.disabled).toBe(true);
    expect(document.body.textContent).toContain("Sub-streams stay on their parent’s machine.");
  } finally {
    act(() => {
      root.unmount();
    });
    client.clear();
    host.remove();
  }
});
