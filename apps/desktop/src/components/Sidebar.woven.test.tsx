// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamSummary } from "../bindings/StreamSummary";
import { openDialog } from "../lib/keyboardTargets";
import { stream } from "../lib/streamFixture.test-support";
import { buildAttentionGroups } from "../lib/tree";
import { Sidebar, type Grouping } from "./Sidebar";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 60) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function repoView(id: string, owner: string, name: string): RepositoryView {
  return {
    repository: {
      id,
      clonePath: `/tmp/${id}`,
      defaultBranch: "main",
      repo: { owner, name },
      launchCommand: "",
      checksCommand: "",
      previewCommand: "",
      previewTeardownCommand: "",
      previewUrl: "",
      previewUnavailable: "",
      mergeMethod: null,
      agentConfigTrusted: null,
      excludedFiles: [],
      createdAt: 0,
    },
    health: "ok",
    codexConfigTrusted: false,
  };
}

function withDevice(summary: StreamSummary, deviceId: string, deviceName: string): StreamSummary {
  return {
    ...summary,
    deviceId,
    deviceName,
    stream: { ...summary.stream, deviceId },
  };
}

function setInputValue(input: HTMLInputElement, value: string) {
  const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  descriptor?.set?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

async function mountSidebar({
  repositories,
  streams,
  grouping,
  localDeviceId,
  remoteConnections,
}: {
  repositories: RepositoryView[];
  streams: StreamSummary[];
  grouping: Grouping;
  localDeviceId: string;
  remoteConnections: RemoteHostConnectionStatus[];
}) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <QueryClientProvider client={client}>
        <Sidebar
          repositories={repositories}
          streams={streams}
          localDeviceId={localDeviceId}
          remoteConnections={remoteConnections}
          grouping={grouping}
          attentionGroups={buildAttentionGroups(streams)}
          onOrder={() => undefined}
          onGrouping={() => undefined}
          selectedStreamId={null}
          homeSelected={false}
          metricsSelected={false}
          automationsSelected={false}
          onAutomations={() => undefined}
          automationAttention={0}
          onSelectStream={() => undefined}
          onLeaving={() => () => undefined}
          onHome={() => undefined}
          settingsSelected={false}
          onSettings={() => undefined}
          onMetrics={() => undefined}
          creatingStream={false}
          onNewStream={() => undefined}
          status={null}
          resizer={null}
        />
      </QueryClientProvider>,
    );
  });
  await settle();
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

it("weaves matching GitHub repos into one group with device labels and dimmed offline rows", async () => {
  const localRepo = repoView("repo-local", "mergetray", "mergetray");
  const studioRepo = repoView("repo-studio", "MergeTray", "MergeTray");
  const localStream = withDevice(
    stream("s-local", { repository: "repo-local" }),
    "dev-local",
    "MacBook",
  );
  localStream.lastActivityAt = 100;
  localStream.stream.title = "Local feature";
  const remoteStream = withDevice(
    stream("s-remote", { repository: "repo-studio" }),
    "dev-studio",
    "Studio",
  );
  remoteStream.lastActivityAt = 200;
  remoteStream.stream.title = "Studio feature";

  const view = await mountSidebar({
    repositories: [localRepo, studioRepo],
    streams: [localStream, remoteStream],
    grouping: "repository",
    localDeviceId: "dev-local",
    remoteConnections: [
      {
        deviceId: "dev-studio",
        name: "Studio",
        address: "100.64.0.2:47323",
        tailscaleNodeId: null,
        state: { state: "offline", reason: "asleep" },
        lastConnectedAt: 50,
        hasCachedStreams: true,
      },
    ],
  });

  try {
    const groups = [...view.host.querySelectorAll(".stream-group")];
    expect(groups).toHaveLength(1);
    expect(groups[0]?.querySelector(".stream-group-header")?.textContent).toContain("mergetray");

    const localRow = view.host.querySelector('[data-stream-id="s-local"] .tree-row');
    const remoteRow = view.host.querySelector('[data-stream-id="s-remote"] .tree-row');
    expect(localRow?.querySelector(".tree-device")).toBeNull();
    expect(localRow?.classList.contains("tree-row-offline")).toBe(false);

    expect(remoteRow?.querySelector(".tree-device")?.textContent).toBe("Studio");
    expect(remoteRow?.classList.contains("tree-row-offline")).toBe(true);
    expect(remoteRow?.textContent).toContain("Studio is offline");
  } finally {
    view.cleanup();
  }
});

it("keeps Sidebar Search local-only and restricts sub-stream parent candidates to the same device", async () => {
  const localRepo = repoView("repo-local", "mergetray", "mergetray");
  const studioRepo = repoView("repo-studio", "mergetray", "mergetray");
  const localA = withDevice(
    stream("s-local", { repository: "repo-local" }),
    "dev-local",
    "MacBook",
  );
  localA.stream.title = "Shared search term local";
  const studioA = withDevice(
    stream("s-studio-1", { repository: "repo-studio" }),
    "dev-studio",
    "Studio",
  );
  studioA.stream.title = "Shared search term remote";
  const studioB = withDevice(
    stream("s-studio-2", { repository: "repo-studio" }),
    "dev-studio",
    "Studio",
  );
  studioB.stream.title = "Studio parent candidate";

  const view = await mountSidebar({
    repositories: [localRepo, studioRepo],
    streams: [localA, studioA, studioB],
    grouping: "attention",
    localDeviceId: "dev-local",
    remoteConnections: [
      {
        deviceId: "dev-studio",
        name: "Studio",
        address: "100.64.0.2:47323",
        tailscaleNodeId: null,
        state: { state: "connected", address: "100.64.0.2:47323" },
        lastConnectedAt: 50,
        hasCachedStreams: true,
      },
    ],
  });

  try {
    // Search modal only returns local streams.
    const searchTrigger = [...view.host.querySelectorAll("button.nav-item")].find((b) =>
      b.textContent.includes("Search"),
    );
    if (!(searchTrigger instanceof HTMLButtonElement)) throw new Error("Expected Search button");
    act(() => {
      searchTrigger.click();
    });
    await settle();
    const dialog = openDialog();
    const input = dialog?.querySelector("input");
    if (!(input instanceof HTMLInputElement)) throw new Error("Expected search input");
    act(() => {
      setInputValue(input, "Shared search term");
    });
    await settle();
    const options = [...(dialog?.querySelectorAll("[role='option']") ?? [])];
    expect(options).toHaveLength(1);
    expect(options[0]?.textContent).toContain("Shared search term local");

    // Close Search dialog, then open context menu on remote stream -> Make a sub-stream of…
    const closeButton = [...(dialog?.querySelectorAll("[data-modal-footer] button") ?? [])].find(
      (b) => b.textContent.trim() === "Close",
    );
    if (closeButton instanceof HTMLButtonElement) {
      act(() => {
        closeButton.click();
      });
      await settle();
    }

    const remoteMore = view.host.querySelector('[data-stream-id="s-studio-1"] .tree-more-button');
    if (!(remoteMore instanceof HTMLButtonElement)) throw new Error("Expected More button");
    act(() => {
      remoteMore.click();
    });
    await settle();
    const assignItem = [...view.host.querySelectorAll('[role="menuitem"]')].find((b) =>
      b.textContent.includes("Make a sub-stream"),
    );
    if (!(assignItem instanceof HTMLButtonElement)) throw new Error("Expected assign menu item");
    act(() => {
      assignItem.click();
    });
    await settle();

    const parentDialog = openDialog();
    const parentOptions = [...(parentDialog?.querySelectorAll('[role="option"]') ?? [])].map((el) =>
      el.textContent.trim(),
    );
    expect(parentOptions).toEqual(["Studio parent candidate"]);
  } finally {
    view.cleanup();
  }
});
