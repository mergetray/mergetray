// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { mockBackend } from "../api/mock";
import type { PullRequest } from "../bindings/PullRequest";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamSummary } from "../bindings/StreamSummary";
import { stream } from "./streamFixture.test-support";
import {
  hasReadableStreams,
  isLocalOnlyAction,
  mergePullRequests,
  mergeStreams,
  mergeWovenRepositories,
  offlineDeviceName,
  remoteDeviceIdOf,
  streamDeviceLabel,
} from "./devices";
import { repositoryWeaveKey } from "./repository";

function connection(
  deviceId: string,
  name: string,
  state: RemoteHostConnectionStatus["state"],
  hasCachedStreams = false,
): RemoteHostConnectionStatus {
  return {
    deviceId,
    name,
    address: "100.64.0.2:47323",
    tailscaleNodeId: null,
    state,
    lastConnectedAt: 100,
    hasCachedStreams,
  };
}

function repoView(
  id: string,
  ownerName: { owner: string; name: string } | null,
  clonePath = `/tmp/${id}`,
): RepositoryView {
  return {
    repository: {
      id,
      clonePath,
      defaultBranch: "main",
      repo: ownerName,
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

function minimalStream(
  id: string,
  deviceId: string,
  deviceName: string,
  repositoryId: string | null = null,
): StreamSummary {
  const base = stream(id, repositoryId === null ? {} : { repository: repositoryId });
  return {
    ...base,
    deviceId,
    deviceName,
    stream: { ...base.stream, deviceId },
  };
}

describe("repositoryWeaveKey", () => {
  it("groups repositories with the same GitHub owner/name case-insensitively", () => {
    const local = repoView("local-1", { owner: "MergeTray", name: "MergeTray" });
    const remote = repoView("remote-1", { owner: "mergetray", name: "mergetray" });
    expect(repositoryWeaveKey(local.repository)).toBe(repositoryWeaveKey(remote.repository));
    expect(repositoryWeaveKey(local.repository)).toBe("github:mergetray/mergetray");
  });

  it("keeps repositories without a GitHub identity distinct by ID", () => {
    const a = repoView("local-only-a", null, "/tmp/app");
    const b = repoView("remote-only-b", null, "/tmp/app");
    expect(repositoryWeaveKey(a.repository)).not.toBe(repositoryWeaveKey(b.repository));
  });
});

describe("device helpers", () => {
  it("determines which remote connections can supply live or cached streams", () => {
    expect(
      hasReadableStreams(connection("d1", "Studio", { state: "connected", address: "1.2.3.4:1" })),
    ).toBe(true);
    expect(
      hasReadableStreams(
        connection("d1", "Studio", { state: "reconnecting", reason: "blip" }, true),
      ),
    ).toBe(true);
    expect(
      hasReadableStreams(connection("d1", "Studio", { state: "offline", reason: "sleep" }, true)),
    ).toBe(true);
    expect(
      hasReadableStreams(connection("d1", "Studio", { state: "offline", reason: "sleep" }, false)),
    ).toBe(false);
    expect(hasReadableStreams(connection("d1", "Studio", { state: "disconnected" }, true))).toBe(
      false,
    );
    expect(
      hasReadableStreams(
        connection("d1", "Studio", { state: "error", code: "revoked", message: "revoked" }, true),
      ),
    ).toBe(false);
  });

  it("normalizes local device IDs to undefined and preserves remote IDs", () => {
    expect(remoteDeviceIdOf(undefined, "local")).toBeUndefined();
    expect(remoteDeviceIdOf(null, "local")).toBeUndefined();
    expect(remoteDeviceIdOf("local", "local")).toBeUndefined();
    expect(remoteDeviceIdOf("studio", "local")).toBe("studio");
    expect(remoteDeviceIdOf("studio", undefined)).toBe("studio");
  });

  it("returns device labels and offline names only for non-local streams", () => {
    const local = minimalStream("s-local", "dev-local", "MacBook");
    const remote = minimalStream("s-remote", "dev-studio", "Old Studio");
    const conns = [
      connection("dev-studio", "Studio", { state: "offline", reason: "unreachable" }, true),
    ];

    expect(streamDeviceLabel(local, "dev-local", conns)).toBeNull();
    expect(streamDeviceLabel(remote, "dev-local", conns)).toBe("Studio");
    expect(offlineDeviceName(local, "dev-local", conns)).toBeNull();
    expect(offlineDeviceName(remote, "dev-local", conns)).toBe("Studio");

    const reconnecting = [
      connection("dev-studio", "Studio", { state: "reconnecting", reason: "blip" }, true),
    ];
    expect(offlineDeviceName(remote, "dev-local", reconnecting)).toBeNull();
  });

  it("merges local and remote streams and pull requests without duplicates", async () => {
    const localA = minimalStream("a", "dev-local", "MacBook");
    const remoteB = minimalStream("b", "dev-studio", "Studio");
    const dupA = minimalStream("a", "dev-studio", "Studio");
    expect(mergeStreams([localA], [[dupA, remoteB]]).map((s) => [s.stream.id, s.deviceId])).toEqual(
      [
        ["a", "dev-local"],
        ["b", "dev-studio"],
      ],
    );

    const samplePr = (await mockBackend.listPullRequests())[0];
    if (!samplePr) throw new Error("expected mock pull request");
    const pr1: PullRequest = { ...samplePr, id: "pr-1", streamId: "a" };
    const pr2: PullRequest = { ...samplePr, id: "pr-2", streamId: "b" };
    expect(mergePullRequests([pr1], [[pr1, pr2]]).map((pr) => pr.id)).toEqual(["pr-1", "pr-2"]);
  });

  it("merges woven repositories keeping all local repos plus woven or active remote repos", () => {
    const localMt = repoView("local-mt", { owner: "mergetray", name: "mergetray" });
    const localEmpty = repoView("local-empty", { owner: "acme", name: "local-empty" });
    const remoteMt = repoView("remote-mt", { owner: "mergetray", name: "mergetray" });
    const remoteActive = repoView("remote-active", { owner: "acme", name: "widgets" });
    const remoteEmpty = repoView("remote-empty", { owner: "acme", name: "unused" });
    const remoteStream = minimalStream("s-remote", "dev-studio", "Studio", "remote-active");

    const woven = mergeWovenRepositories(
      [localMt, localEmpty],
      [[remoteMt, remoteActive, remoteEmpty]],
      [remoteStream],
    );
    expect(woven.map((v) => v.repository.id)).toEqual([
      "local-mt",
      "local-empty",
      "remote-mt",
      "remote-active",
    ]);
  });

  it("distinguishes local-only actions from stream-routable actions", () => {
    expect(isLocalOnlyAction({ type: "ensure_oracle_stream" })).toBe(true);
    expect(isLocalOnlyAction({ type: "rename_device", name: "Mac" })).toBe(true);
    expect(isLocalOnlyAction({ type: "clean_up_worktrees", force: false })).toBe(true);
    expect(isLocalOnlyAction({ type: "create_attached_workflow" })).toBe(true);
    expect(isLocalOnlyAction({ type: "register_repository", path: "/tmp/repo" })).toBe(true);
    expect(
      isLocalOnlyAction({
        type: "set_attention",
        streamId: "s-1",
        change: { state: "active" },
      }),
    ).toBe(false);
    expect(isLocalOnlyAction({ type: "end_session", sessionId: "sess-1" })).toBe(false);
    expect(isLocalOnlyAction({ type: "close_terminal", terminalId: "term-1" })).toBe(false);
  });
});
