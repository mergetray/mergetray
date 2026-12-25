// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { BackendError } from "../api/backend";
import type { Action } from "../bindings/Action";
import type { DeviceIdentity } from "../bindings/DeviceIdentity";
import type { RemoteAccessState } from "../bindings/RemoteAccessState";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { TailscaleDiscovery } from "../bindings/TailscaleDiscovery";
import { openDialog } from "../lib/keyboardTargets";
import { RemoteAccessSettings } from "./RemoteAccessSettings";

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

function inputByLabel(label: string, root: ParentNode = document): HTMLInputElement | undefined {
  return [...root.querySelectorAll("input")].find(
    (input) => input.getAttribute("aria-label") === label,
  );
}

function setInputValue(input: HTMLInputElement, value: string) {
  const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  act(() => {
    descriptor?.set?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

function baseDevice(): DeviceIdentity {
  return { id: "dev-local", name: "MacBook Pro" };
}

function baseAccessState(overrides: Partial<RemoteAccessState> = {}): RemoteAccessState {
  return {
    config: { enabled: false, port: 47323, updatedAt: 1000 },
    hostStatus: { state: "disabled" },
    activePairingCode: null,
    pairedDevices: [],
    remoteHosts: [],
    ...overrides,
  };
}

function baseDiscovery(): TailscaleDiscovery {
  return {
    state: "running",
    tailnetName: "example.ts.net",
    selfName: "macbook",
    selfIp: "100.64.0.1",
    health: [],
    peers: [
      {
        nodeId: "node-studio",
        name: "studio",
        hostName: "Mac-Studio",
        dnsName: "studio.example.ts.net",
        os: "macOS",
        ip: "100.64.0.2",
        online: true,
        active: true,
        lastSeen: null,
      },
      {
        nodeId: "node-mini",
        name: "mini",
        hostName: "Mac-Mini",
        dnsName: "mini.example.ts.net",
        os: "macOS",
        ip: "100.64.0.3",
        online: false,
        active: false,
        lastSeen: "2026-12-20T18:00:00Z",
      },
    ],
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
        <RemoteAccessSettings />
      </QueryClientProvider>,
    );
  });
  await flush();
  return {
    host,
    client,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
      client.clear();
    },
  };
}

it("edits and saves this computer's device name", async () => {
  let device = baseDevice();
  const dispatched: Action[] = [];
  vi.spyOn(backend, "deviceIdentity").mockImplementation(() => Promise.resolve({ ...device }));
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(baseAccessState());
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "rename_device") {
      device = { ...device, name: action.name };
      return Promise.resolve({ type: "device_renamed", device });
    }
    throw new Error(`unexpected action ${action.type}`);
  });

  const { host, cleanup } = await mountPanel();
  try {
    const input = inputByLabel("Device name", host);
    expect(input?.value).toBe("MacBook Pro");
    const save = buttonByText("Save", host);
    expect(save?.disabled).toBe(true);

    if (!input || !save) throw new Error("missing device name controls");
    setInputValue(input, "Harvey's MacBook");
    expect(save.disabled).toBe(false);

    act(() => {
      save.click();
    });
    await flush();

    expect(dispatched).toEqual([{ type: "rename_device", name: "Harvey's MacBook" }]);
    expect(input.value).toBe("Harvey's MacBook");
    expect(save.disabled).toBe(true);
  } finally {
    cleanup();
  }
});

it("toggles hosting, displays listener status and errors, generates and cancels pairing codes, and revokes paired devices", async () => {
  const now = Date.now();
  let state = baseAccessState({
    pairedDevices: [
      {
        deviceId: "dev-air",
        name: "MacBook Air",
        pairedAt: now - 3600_000,
        lastSeenAt: now - 60_000,
      },
    ],
  });
  const dispatched: Action[] = [];
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockImplementation(() =>
    Promise.resolve(structuredClone(state)),
  );
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "set_remote_access_config") {
      state = {
        ...state,
        config: { enabled: action.enabled, port: action.port ?? 47323, updatedAt: now },
        hostStatus: action.enabled
          ? { state: "listening", address: "100.64.0.1:47323" }
          : { state: "disabled" },
        activePairingCode: action.enabled ? state.activePairingCode : null,
      };
      return Promise.resolve({ type: "remote_access_config_saved", config: state.config });
    }
    if (action.type === "create_pairing_code") {
      const createdAt = now;
      const expiresAt = now + 5 * 60_000;
      state = { ...state, activePairingCode: { createdAt, expiresAt } };
      return Promise.resolve({
        type: "pairing_code_created",
        code: "ABCD-EFGH",
        createdAt,
        expiresAt,
      });
    }
    if (action.type === "cancel_pairing_code") {
      state = { ...state, activePairingCode: null };
      return Promise.resolve({ type: "pairing_code_cancelled" });
    }
    if (action.type === "revoke_paired_device") {
      const revoked = state.pairedDevices.find((d) => d.deviceId === action.deviceId);
      if (!revoked) throw new Error("not found");
      state = {
        ...state,
        pairedDevices: state.pairedDevices.filter((d) => d.deviceId !== action.deviceId),
      };
      return Promise.resolve({ type: "paired_device_revoked", device: revoked });
    }
    throw new Error(`unexpected action ${action.type}`);
  });

  const { host, cleanup } = await mountPanel();
  try {
    expect(host.textContent).toContain("Off");
    const toggle = host.querySelector<HTMLButtonElement>('[role="switch"]');
    if (!toggle) throw new Error("missing hosting switch");

    act(() => {
      toggle.click();
    });
    await flush();

    expect(dispatched[0]).toEqual({
      type: "set_remote_access_config",
      enabled: true,
      port: null,
    });
    expect(host.textContent).toContain("Listening");
    expect(host.textContent).toContain("100.64.0.1:47323");

    const generate = buttonByText("Generate pairing code", host);
    if (!generate) throw new Error("missing Generate pairing code button");
    act(() => {
      generate.click();
    });
    await flush();

    expect(host.textContent).toContain("ABCD-EFGH");
    expect(host.textContent).toContain("Expires in");

    const cancel = buttonByText("Cancel code", host);
    if (!cancel) throw new Error("missing Cancel code button");
    act(() => {
      cancel.click();
    });
    await flush();

    expect(dispatched).toContainEqual({ type: "cancel_pairing_code" });
    expect(host.textContent).not.toContain("ABCD-EFGH");

    // Revoke paired device via confirmation modal
    expect(host.textContent).toContain("MacBook Air");
    const revoke = buttonByText("Revoke", host);
    if (!revoke) throw new Error("missing Revoke button");
    act(() => {
      revoke.click();
    });
    await flush();

    const dialog = openDialog();
    expect(dialog?.textContent).toContain("Revoke MacBook Air?");
    const confirmRevoke = dialog ? buttonByText("Revoke", dialog) : undefined;
    if (!confirmRevoke) throw new Error("missing confirm Revoke button");
    act(() => {
      confirmRevoke.click();
    });
    await flush();

    expect(dispatched).toContainEqual({
      type: "revoke_paired_device",
      deviceId: "dev-air",
    });
    expect(host.textContent).not.toContain("MacBook Air");
  } finally {
    cleanup();
  }
});

it("shows host listener error and active-code-hidden notice when returning with an active code", async () => {
  const now = Date.now();
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(
    baseAccessState({
      config: { enabled: true, port: 47323, updatedAt: now },
      hostStatus: {
        state: "error",
        message: "Tailscale is not installed or not on PATH.",
      },
      activePairingCode: {
        createdAt: now - 30_000,
        expiresAt: now + 270_000,
      },
    }),
  );
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue({ state: "not_installed" });

  const { host, cleanup } = await mountPanel();
  try {
    expect(host.textContent).toContain("Tailscale is not installed or not on PATH.");
    expect(host.textContent).toContain("A pairing code is active");
    expect(host.textContent).toContain("Tailscale is not installed");
  } finally {
    cleanup();
  }
});

it("pairs via discovered Tailscale peer and via typed host:port, showing real pairing errors", async () => {
  let connections: RemoteHostConnectionStatus[] = [];
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(baseAccessState());
  vi.spyOn(backend, "remoteConnections").mockImplementation(() =>
    Promise.resolve(structuredClone(connections)),
  );
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  const pairSpy = vi.spyOn(backend, "pairRemoteHost").mockImplementation((target, code) => {
    if (code === "BAD") {
      return Promise.reject(
        new BackendError({
          kind: "invalid",
          message: "The pairing code is invalid or has expired.",
          detail: null,
          existingStreamId: null,
          existingRepositoryId: null,
        }),
      );
    }
    const status: RemoteHostConnectionStatus =
      target.kind === "tailscale_peer"
        ? {
            deviceId: "dev-studio",
            name: "Mac-Studio",
            address: null,
            tailscaleNodeId: target.nodeId,
            state: { state: "connected", address: "100.64.0.2:47323" },
            lastConnectedAt: Date.now(),
            hasCachedStreams: false,
          }
        : {
            deviceId: "dev-tunnel",
            name: "Tunnel Box",
            address: target.address,
            tailscaleNodeId: null,
            state: { state: "connected", address: target.address },
            lastConnectedAt: Date.now(),
            hasCachedStreams: false,
          };
    connections = [...connections, status];
    return Promise.resolve(status);
  });

  const { host, cleanup } = await mountPanel();
  try {
    // Discovered peers render: studio is online, mini is offline (Pair button disabled)
    expect(host.textContent).toContain("studio");
    expect(host.textContent).toContain("mini");
    const pairButtons = [...host.querySelectorAll("button")].filter(
      (b) => b.textContent.trim() === "Pair",
    );
    expect(pairButtons).toHaveLength(2);
    expect(pairButtons[0]?.disabled).toBe(false);
    expect(pairButtons[1]?.disabled).toBe(true);

    // Pair with studio (Tailscale peer) - first fail with bad code, then succeed
    act(() => {
      pairButtons[0]?.click();
    });
    await flush();

    const dialog = openDialog();
    expect(dialog?.textContent).toContain("Pair with studio");
    const codeInput = dialog ? inputByLabel("Pairing code", dialog) : undefined;
    const submitPair = dialog ? buttonByText("Pair", dialog) : undefined;
    if (!codeInput || !submitPair) throw new Error("missing pair modal controls");

    setInputValue(codeInput, "BAD");
    act(() => {
      submitPair.click();
    });
    await flush();
    expect(dialog?.textContent).toContain("The pairing code is invalid or has expired.");

    setInputValue(codeInput, "WXYZ-2345");
    act(() => {
      submitPair.click();
    });
    await flush();

    expect(pairSpy).toHaveBeenLastCalledWith(
      { kind: "tailscale_peer", nodeId: "node-studio", port: null },
      "WXYZ-2345",
    );
    expect(openDialog()).toBeNull();
    expect(host.textContent).toContain("Mac-Studio");
    expect(host.textContent).toContain("Connected");

    // Pair by typed host:port
    const byAddress = buttonByText("Pair by address", host);
    if (!byAddress) throw new Error("missing Pair by address button");
    act(() => {
      byAddress.click();
    });
    await flush();

    const addrDialog = openDialog();
    const addrInput = addrDialog ? inputByLabel("Host address", addrDialog) : undefined;
    const addrCodeInput = addrDialog ? inputByLabel("Pairing code", addrDialog) : undefined;
    const addrSubmit = addrDialog ? buttonByText("Pair", addrDialog) : undefined;
    if (!addrInput || !addrCodeInput || !addrSubmit)
      throw new Error("missing manual pair controls");

    setInputValue(addrInput, "127.0.0.1:47323");
    setInputValue(addrCodeInput, "9876-ABCD");
    act(() => {
      addrSubmit.click();
    });
    await flush();

    expect(pairSpy).toHaveBeenLastCalledWith(
      { kind: "address", address: "127.0.0.1:47323" },
      "9876-ABCD",
    );
    expect(openDialog()).toBeNull();
    expect(host.textContent).toContain("Tunnel Box");
  } finally {
    cleanup();
  }
});

it("displays live connection states and supports disconnect, connect, re-pair, and remove", async () => {
  const now = Date.now();
  let connections: RemoteHostConnectionStatus[] = [
    {
      deviceId: "dev-1",
      name: "Studio",
      address: null,
      tailscaleNodeId: "node-studio",
      state: { state: "connected", address: "100.64.0.2:47323" },
      lastConnectedAt: now - 10_000,
      hasCachedStreams: true,
    },
    {
      deviceId: "dev-2",
      name: "Office Mac",
      address: "100.64.0.9:47323",
      tailscaleNodeId: null,
      state: {
        state: "error",
        code: "revoked",
        message: "This device was revoked on the host.",
      },
      lastConnectedAt: now - 3600_000,
      hasCachedStreams: false,
    },
  ];
  const dispatched: Action[] = [];
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(baseAccessState());
  vi.spyOn(backend, "remoteConnections").mockImplementation(() =>
    Promise.resolve(structuredClone(connections)),
  );
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue({
    state: "not_running",
    backendState: "Stopped",
    message: "Tailscale is stopped.",
  });
  const disconnectSpy = vi.spyOn(backend, "disconnectRemoteHost").mockImplementation((deviceId) => {
    connections = connections.map((c) =>
      c.deviceId === deviceId ? { ...c, state: { state: "disconnected" } } : c,
    );
    const updated = connections.find((c) => c.deviceId === deviceId);
    if (!updated) throw new Error("missing");
    return Promise.resolve(updated);
  });
  const connectSpy = vi.spyOn(backend, "connectRemoteHost").mockImplementation((deviceId) => {
    connections = connections.map((c) =>
      c.deviceId === deviceId
        ? { ...c, state: { state: "connected", address: "100.64.0.2:47323" } }
        : c,
    );
    const updated = connections.find((c) => c.deviceId === deviceId);
    if (!updated) throw new Error("missing");
    return Promise.resolve(updated);
  });
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    dispatched.push(action);
    if (action.type === "remove_remote_host") {
      connections = connections.filter((c) => c.deviceId !== action.deviceId);
      return Promise.resolve({ type: "remote_host_removed", deviceId: action.deviceId });
    }
    throw new Error(`unexpected action ${action.type}`);
  });

  const { host, cleanup } = await mountPanel();
  try {
    expect(host.textContent).toContain("Studio");
    expect(host.textContent).toContain("Connected");
    expect(host.textContent).toContain("Office Mac");
    expect(host.textContent).toContain("Revoked");
    expect(host.textContent).toContain("This device was revoked on the host.");
    expect(host.textContent).toContain("Tailscale is stopped.");

    // Disconnect Studio
    const disconnect = buttonByText("Disconnect", host);
    if (!disconnect) throw new Error("missing Disconnect button");
    act(() => {
      disconnect.click();
    });
    await flush();

    expect(disconnectSpy).toHaveBeenCalledWith("dev-1");
    expect(host.textContent).toContain("Disconnected");

    // Reconnect Studio
    const connect = buttonByText("Connect", host);
    if (!connect) throw new Error("missing Connect button");
    act(() => {
      connect.click();
    });
    await flush();

    expect(connectSpy).toHaveBeenCalledWith("dev-1");
    expect(host.textContent).toContain("Connected");

    // Re-pair opens modal pre-filled with Office Mac's address
    const repair = buttonByText("Re-pair", host);
    if (!repair) throw new Error("missing Re-pair button");
    act(() => {
      repair.click();
    });
    await flush();

    const repairDialog = openDialog();
    expect(repairDialog?.textContent).toContain("Re-pair Office Mac");
    const addrInput = repairDialog ? inputByLabel("Host address", repairDialog) : undefined;
    expect(addrInput?.value).toBe("100.64.0.9:47323");
    const closeRepair = repairDialog ? buttonByText("Cancel", repairDialog) : undefined;
    act(() => {
      closeRepair?.click();
    });
    await flush();

    // Remove Studio via confirmation modal
    const removeButtons = [...host.querySelectorAll("button")].filter(
      (b) => b.textContent.trim() === "Remove",
    );
    act(() => {
      removeButtons[0]?.click();
    });
    await flush();

    const removeDialog = openDialog();
    expect(removeDialog?.textContent).toContain("Remove Studio?");
    const confirmRemove = removeDialog ? buttonByText("Remove", removeDialog) : undefined;
    if (!confirmRemove) throw new Error("missing confirm Remove button");
    act(() => {
      confirmRemove.click();
    });
    await flush();

    expect(dispatched).toContainEqual({ type: "remove_remote_host", deviceId: "dev-1" });
    expect(host.textContent).not.toContain("Studio");
  } finally {
    cleanup();
  }
});

it("keeps the saved device name visible while deviceIdentity refetch is still pending", async () => {
  let resolveRefresh: ((device: DeviceIdentity) => void) | undefined;
  let identityCalls = 0;
  vi.spyOn(backend, "deviceIdentity").mockImplementation(() => {
    identityCalls += 1;
    if (identityCalls === 1) return Promise.resolve(baseDevice());
    return new Promise<DeviceIdentity>((resolve) => {
      resolveRefresh = resolve;
    });
  });
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(baseAccessState());
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    if (action.type === "rename_device") {
      return Promise.resolve({
        type: "device_renamed",
        device: { id: "dev-local", name: action.name },
      });
    }
    throw new Error(`unexpected action ${action.type}`);
  });

  const { host, cleanup } = await mountPanel();
  try {
    const input = inputByLabel("Device name", host);
    const save = buttonByText("Save", host);
    if (!input || !save) throw new Error("missing device name controls");

    setInputValue(input, "Studio Mac");
    act(() => {
      save.click();
    });
    await flush();

    // Even before the invalidated deviceIdentity() refetch resolves, the input keeps the saved name.
    expect(resolveRefresh).toBeDefined();
    expect(input.value).toBe("Studio Mac");
    expect(save.disabled).toBe(true);

    resolveRefresh?.({ id: "dev-local", name: "Studio Mac" });
    await flush();
    expect(input.value).toBe("Studio Mac");
  } finally {
    cleanup();
  }
});

it("preserves pending state on one host when starting an operation on another host", async () => {
  const now = Date.now();
  let connections: RemoteHostConnectionStatus[] = [
    {
      deviceId: "dev-a",
      name: "Host A",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "disconnected" },
      lastConnectedAt: now - 60_000,
      hasCachedStreams: false,
    },
    {
      deviceId: "dev-b",
      name: "Host B",
      address: "100.64.0.3:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.3:47323" },
      lastConnectedAt: now - 10_000,
      hasCachedStreams: false,
    },
  ];
  let resolveConnectA: ((status: RemoteHostConnectionStatus) => void) | undefined;
  let resolveDisconnectB: ((status: RemoteHostConnectionStatus) => void) | undefined;

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(baseAccessState());
  vi.spyOn(backend, "remoteConnections").mockImplementation(() =>
    Promise.resolve(structuredClone(connections)),
  );
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "connectRemoteHost").mockImplementation(
    (deviceId) =>
      new Promise<RemoteHostConnectionStatus>((resolve) => {
        if (deviceId !== "dev-a") throw new Error(`unexpected connect ${deviceId}`);
        resolveConnectA = resolve;
      }),
  );
  vi.spyOn(backend, "disconnectRemoteHost").mockImplementation(
    (deviceId) =>
      new Promise<RemoteHostConnectionStatus>((resolve) => {
        if (deviceId !== "dev-b") throw new Error(`unexpected disconnect ${deviceId}`);
        resolveDisconnectB = resolve;
      }),
  );

  const { host, cleanup } = await mountPanel();
  try {
    const connectA = buttonByText("Connect", host);
    const disconnectB = buttonByText("Disconnect", host);
    if (!connectA || !disconnectB) throw new Error("missing host action buttons");

    // Start connecting Host A
    act(() => {
      connectA.click();
    });
    await flush();
    expect(connectA.disabled).toBe(true);
    expect(connectA.getAttribute("aria-busy")).toBe("true");
    expect(disconnectB.disabled).toBe(false);

    // Start disconnecting Host B while Host A is still connecting
    act(() => {
      disconnectB.click();
    });
    await flush();

    // Both Host A and Host B remain busy and disabled independently
    expect(connectA.disabled).toBe(true);
    expect(connectA.getAttribute("aria-busy")).toBe("true");
    expect(disconnectB.disabled).toBe(true);
    expect(disconnectB.getAttribute("aria-busy")).toBe("true");

    // Resolve Host B first; Host A must stay busy until its own promise resolves
    const hostBDisconnected: RemoteHostConnectionStatus = {
      deviceId: "dev-b",
      name: "Host B",
      address: "100.64.0.3:47323",
      tailscaleNodeId: null,
      state: { state: "disconnected" },
      lastConnectedAt: now - 10_000,
      hasCachedStreams: false,
    };
    connections = connections.map((c) => (c.deviceId === "dev-b" ? hostBDisconnected : c));
    resolveDisconnectB?.(hostBDisconnected);
    await flush();

    expect(connectA.disabled).toBe(true);
    expect(connectA.getAttribute("aria-busy")).toBe("true");

    // Resolve Host A
    const hostAConnected: RemoteHostConnectionStatus = {
      deviceId: "dev-a",
      name: "Host A",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.2:47323" },
      lastConnectedAt: now,
      hasCachedStreams: false,
    };
    connections = connections.map((c) => (c.deviceId === "dev-a" ? hostAConnected : c));
    resolveConnectA?.(hostAConnected);
    await flush();
  } finally {
    cleanup();
  }
});

it("shows a generated pairing code immediately even if remoteAccessState refetch fails, then hides it once consumed", async () => {
  const now = Date.now();
  let accessStateCalls = 0;
  let nextState: RemoteAccessState = baseAccessState({
    config: { enabled: true, port: 47323, updatedAt: now },
    hostStatus: { state: "listening", address: "100.64.0.1:47323" },
  });
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockImplementation(() => {
    accessStateCalls += 1;
    // Second call (the post-dispatch refetch) fails so the cache must hold the created code directly.
    if (accessStateCalls === 2) {
      return Promise.reject(
        new BackendError({
          kind: "tool",
          message: "Temporary read error",
          detail: null,
          existingStreamId: null,
          existingRepositoryId: null,
        }),
      );
    }
    return Promise.resolve(structuredClone(nextState));
  });
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    if (action.type === "create_pairing_code") {
      return Promise.resolve({
        type: "pairing_code_created",
        code: "FAST-CODE",
        createdAt: now,
        expiresAt: now + 5 * 60_000,
      });
    }
    throw new Error(`unexpected action ${action.type}`);
  });

  const { host, client, cleanup } = await mountPanel();
  try {
    const generate = buttonByText("Generate pairing code", host);
    if (!generate) throw new Error("missing Generate pairing code button");

    act(() => {
      generate.click();
    });
    await flush();

    expect(host.textContent).toContain("FAST-CODE");
    expect(host.textContent).toContain("Expires in");

    // A later authoritative refresh reporting the code was consumed hides it again.
    nextState = { ...nextState, activePairingCode: null };
    await act(async () => {
      await client.invalidateQueries({ queryKey: ["remote-access-state"] });
    });
    await flush();
    expect(host.textContent).not.toContain("FAST-CODE");
  } finally {
    cleanup();
  }
});

it("clears a stale Connect error when the host recovers to connected", async () => {
  const now = Date.now();
  let connections: RemoteHostConnectionStatus[] = [
    {
      deviceId: "dev-studio",
      name: "Studio",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "offline", reason: "Connection refused" },
      lastConnectedAt: now - 60_000,
      hasCachedStreams: false,
    },
  ];
  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockResolvedValue(baseAccessState());
  vi.spyOn(backend, "remoteConnections").mockImplementation(() =>
    Promise.resolve(structuredClone(connections)),
  );
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "connectRemoteHost").mockRejectedValueOnce(
    new BackendError({
      kind: "tool",
      message: "Studio is unreachable right now.",
      detail: null,
      existingStreamId: null,
      existingRepositoryId: null,
    }),
  );

  const { host, client, cleanup } = await mountPanel();
  try {
    const connect = buttonByText("Connect", host);
    if (!connect) throw new Error("missing Connect button");

    act(() => {
      connect.click();
    });
    await flush();

    // Error stays visible while the host is still offline.
    expect(host.textContent).toContain("Studio is unreachable right now.");

    // Background reconnect succeeds: error disappears once state is connected.
    connections = [
      {
        deviceId: "dev-studio",
        name: "Studio",
        address: "100.64.0.2:47323",
        tailscaleNodeId: null,
        state: { state: "connected", address: "100.64.0.2:47323" },
        lastConnectedAt: Date.now(),
        hasCachedStreams: false,
      },
    ];
    await act(async () => {
      await client.invalidateQueries({ queryKey: ["remote-connections"] });
    });
    await flush();

    expect(host.textContent).toContain("Connected");
    expect(host.textContent).not.toContain("Studio is unreachable right now.");

    // If it later disconnects again, the cleared error does not reappear.
    connections = [
      {
        deviceId: "dev-studio",
        name: "Studio",
        address: "100.64.0.2:47323",
        tailscaleNodeId: null,
        state: { state: "disconnected" },
        lastConnectedAt: Date.now(),
        hasCachedStreams: false,
      },
    ];
    await act(async () => {
      await client.invalidateQueries({ queryKey: ["remote-connections"] });
    });
    await flush();

    expect(host.textContent).toContain("Disconnected");
    expect(host.textContent).not.toContain("Studio is unreachable right now.");
  } finally {
    cleanup();
  }
});

it("disables pairing code generate and cancel buttons while either operation is pending", async () => {
  const now = Date.now();
  let state: RemoteAccessState = baseAccessState({
    config: { enabled: true, port: 47323, updatedAt: now },
    hostStatus: { state: "listening", address: "100.64.0.1:47323" },
    activePairingCode: { createdAt: now - 10_000, expiresAt: now + 290_000 },
  });
  let resolveCancel: (() => void) | undefined;
  let resolveCreate: (() => void) | undefined;

  vi.spyOn(backend, "deviceIdentity").mockResolvedValue(baseDevice());
  vi.spyOn(backend, "remoteAccessState").mockImplementation(() =>
    Promise.resolve(structuredClone(state)),
  );
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([]);
  vi.spyOn(backend, "tailscaleDiscovery").mockResolvedValue(baseDiscovery());
  vi.spyOn(backend, "dispatch").mockImplementation((action) => {
    if (action.type === "cancel_pairing_code") {
      return new Promise((resolve) => {
        resolveCancel = () => {
          state = { ...state, activePairingCode: null };
          resolve({ type: "pairing_code_cancelled" });
        };
      });
    }
    if (action.type === "create_pairing_code") {
      return new Promise((resolve) => {
        resolveCreate = () => {
          const createdAt = Date.now();
          const expiresAt = createdAt + 5 * 60_000;
          state = { ...state, activePairingCode: { createdAt, expiresAt } };
          resolve({
            type: "pairing_code_created",
            code: "NEXT-CODE",
            createdAt,
            expiresAt,
          });
        };
      });
    }
    throw new Error(`unexpected action ${action.type}`);
  });

  const { host, cleanup } = await mountPanel();
  try {
    // Hidden active code: cancelling disables "Generate new code" too.
    const hiddenGenerate = buttonByText("Generate new code", host);
    const hiddenCancel = buttonByText("Cancel code", host);
    if (!hiddenGenerate || !hiddenCancel) throw new Error("missing hidden pairing code controls");

    act(() => {
      hiddenCancel.click();
    });
    await flush();
    expect(hiddenCancel.disabled).toBe(true);
    expect(hiddenGenerate.disabled).toBe(true);

    resolveCancel?.();
    await flush();

    // Generate a visible code.
    const generate = buttonByText("Generate pairing code", host);
    if (!generate) throw new Error("missing Generate pairing code button");
    act(() => {
      generate.click();
    });
    await flush();
    resolveCreate?.();
    await flush();

    // Visible active code: starting "New code" disables "Cancel code" too.
    const newCode = buttonByText("New code", host);
    const cancelVisible = buttonByText("Cancel code", host);
    if (!newCode || !cancelVisible) throw new Error("missing visible pairing code controls");

    act(() => {
      newCode.click();
    });
    await flush();
    expect(newCode.disabled).toBe(true);
    expect(cancelVisible.disabled).toBe(true);

    resolveCreate?.();
    await flush();

    // Starting "Cancel code" disables "New code" too.
    const newCodeAfter = buttonByText("New code", host);
    const cancelAfter = buttonByText("Cancel code", host);
    if (!newCodeAfter || !cancelAfter) throw new Error("missing visible pairing code controls");

    act(() => {
      cancelAfter.click();
    });
    await flush();
    expect(cancelAfter.disabled).toBe(true);
    expect(newCodeAfter.disabled).toBe(true);

    resolveCancel?.();
    await flush();
  } finally {
    cleanup();
  }
});
