// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { BackendError } from "../api/backend";
import { mockBackend } from "../api/mock";
import type { Action } from "../bindings/Action";
import type { ActionOutcome } from "../bindings/ActionOutcome";
import type { DeviceId } from "../bindings/DeviceId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import { StreamParent } from "./StreamParent";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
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

async function createStream(title: string, parentId: StreamId | null): Promise<StreamDetail> {
  const created = await mockBackend.dispatch({
    type: "create_stream",
    title,
    intent: "",
    repositoryId: null,
    parentId,
    source: null,
    localCheckout: false,
    kind: "delivery",
  });
  if (created.type !== "stream_created") throw new Error("Expected a stream");
  return mockBackend.streamDetail(created.stream.id);
}

async function show(detail: StreamDetail, beforeMoveMachine?: () => Promise<void>) {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const onSelectStream = vi.fn<(id: StreamId) => void>();
  await act(async () => {
    root.render(
      <QueryClientProvider client={client}>
        <StreamParent
          detail={detail}
          onSelectStream={onSelectStream}
          {...(beforeMoveMachine === undefined ? {} : { beforeMoveMachine })}
        />
      </QueryClientProvider>,
    );
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  return {
    onSelectStream,
    button: (name: string) =>
      [...host.querySelectorAll("button")].find((button) => button.textContent === name),
    menuButton: (title: string) =>
      host.querySelector(`button[aria-haspopup="menu"][title="${title}"]`),
    close: () => {
      act(() => {
        root.unmount();
      });
      client.clear();
    },
  };
}

const menuItems = () =>
  [...document.querySelectorAll('[role="menuitem"]')].map((item) => item.textContent);

it("opens the parent from its title, and changes it from the pencil", async () => {
  const parent = await createStream("The parent", null);
  const child = await createStream("The child", parent.summary.stream.id);
  const view = await show(child);
  try {
    act(() => {
      view.button("The parent")?.click();
    });
    expect(view.onSelectStream).toHaveBeenCalledExactlyOnceWith(parent.summary.stream.id);
    expect(menuItems()).toEqual([]);

    await act(async () => {
      view.button("Change parent")?.click();
      await Promise.resolve();
    });
    expect(menuItems()).toContain("Move to the top level");
    expect(menuItems()).not.toContain("Open The parent");
    expect(view.onSelectStream).toHaveBeenCalledTimes(1);
  } finally {
    view.close();
  }
});

it("offers only the menu when there is no parent", async () => {
  const view = await show(await createStream("On its own", null));
  try {
    expect(view.button("Change parent")).toBeUndefined();
    expect(view.menuButton("Make this a sub-stream")?.textContent).toBe("None");
    expect(view.menuButton("Change computer")).toBeNull();
  } finally {
    view.close();
  }
});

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

it("moves a fresh stream to a connected remote computer and switches to it", async () => {
  const localRepo = repoView("repo-local", "mergetray", "mergetray", "/Users/laptop/mergetray");
  const studioRepo = repoView("repo-studio", "mergetray", "mergetray", "/Users/studio/mergetray");
  const created = await createStream("Build on desktop", null);
  const detail: StreamDetail = {
    ...created,
    repository: localRepo,
    summary: {
      ...created.summary,
      stream: {
        ...created.summary.stream,
        repositoryId: localRepo.repository.id,
        intent: "Do the heavy build on Mac Studio",
      },
    },
  };

  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    {
      deviceId: "dev-studio",
      name: "Mac Studio",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.2:47323" },
      hasCachedStreams: false,
      lastConnectedAt: 0,
    },
  ]);
  vi.spyOn(backend, "listRepositories").mockImplementation((deviceId?: DeviceId) =>
    Promise.resolve(deviceId === "dev-studio" ? [studioRepo] : [localRepo]),
  );
  vi.spyOn(backend, "streamDetail").mockResolvedValue(detail);

  const dispatches: { action: Action; deviceId: DeviceId | undefined }[] = [];
  let sourceIntent = detail.summary.stream.intent;
  vi.spyOn(backend, "dispatch").mockImplementation(
    (action: Action, deviceId?: DeviceId): Promise<ActionOutcome> => {
      dispatches.push({ action, deviceId });
      if (action.type === "create_stream") {
        return Promise.resolve({
          type: "stream_created",
          stream: {
            ...detail.summary.stream,
            id: "s-on-studio",
            repositoryId: action.repositoryId,
            deviceId: "dev-studio",
          },
        });
      }
      if (deviceId === undefined && action.type === "edit_context") {
        sourceIntent = action.markdown.trim();
        return Promise.resolve({
          type: "context_changed",
          stream: { ...detail.summary.stream, intent: sourceIntent },
          revision: action.baseRevision + 1,
        });
      }
      if (action.type === "discard_stream") {
        if (sourceIntent.trim() !== "") {
          return Promise.reject(
            new BackendError({
              kind: "invalid",
              message: "This stream has work in it. Archive it instead.",
              detail: null,
              existingStreamId: null,
              existingRepositoryId: null,
            }),
          );
        }
        return Promise.resolve({ type: "stream_discarded", streamId: action.streamId });
      }
      return Promise.resolve({ type: "stream_edited", stream: detail.summary.stream });
    },
  );

  const beforeMove = vi.fn<() => Promise<void>>(() => Promise.resolve());
  const view = await show(detail, beforeMove);
  try {
    const trigger = view.menuButton("Change computer");
    expect(trigger?.textContent).toContain("This Mac");

    await act(async () => {
      trigger?.dispatchEvent(new MouseEvent("click", { bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
    expect(menuItems()).toEqual(["This Mac", "Mac Studio"]);

    const studioOption = [
      ...document.querySelectorAll<HTMLButtonElement>('[role="menuitem"]'),
    ].find((item) => item.textContent === "Mac Studio");
    await act(async () => {
      studioOption?.click();
      await new Promise((resolve) => setTimeout(resolve, 0));
    });

    expect(beforeMove).toHaveBeenCalledTimes(1);
    expect(dispatches[0]).toEqual({
      deviceId: "dev-studio",
      action: {
        type: "create_stream",
        title: "Build on desktop",
        intent: "Do the heavy build on Mac Studio",
        repositoryId: "repo-studio",
        parentId: null,
        source: null,
        localCheckout: false,
        kind: "delivery",
      },
    });
    expect(dispatches[1]).toEqual({
      deviceId: undefined,
      action: {
        type: "edit_context",
        streamId: detail.summary.stream.id,
        baseRevision: detail.context.revision,
        markdown: "",
        reason: "Moved to another computer",
      },
    });
    expect(dispatches[2]).toEqual({
      deviceId: undefined,
      action: { type: "discard_stream", streamId: detail.summary.stream.id },
    });
    expect(view.onSelectStream).toHaveBeenCalledExactlyOnceWith("s-on-studio");
  } finally {
    view.close();
  }
});

it("hides Change computer on sub-streams even when remote computers are connected", async () => {
  vi.spyOn(backend, "remoteConnections").mockResolvedValue([
    {
      deviceId: "dev-studio",
      name: "Mac Studio",
      address: "100.64.0.2:47323",
      tailscaleNodeId: null,
      state: { state: "connected", address: "100.64.0.2:47323" },
      hasCachedStreams: false,
      lastConnectedAt: 0,
    },
  ]);
  const parent = await createStream("Parent", null);
  const child = await createStream("Child", parent.summary.stream.id);
  const view = await show(child);
  try {
    expect(view.menuButton("Change computer")).toBeNull();
  } finally {
    view.close();
  }
});
