// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { mockBackend } from "../api/mock";
import type { StreamSummary } from "../bindings/StreamSummary";
import { StreamTreeLabel } from "./StreamTreeLabel";

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
});

afterEach(() => {
  document.body.innerHTML = "";
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function baseSummary(): Promise<StreamSummary> {
  const streams = await mockBackend.listStreams();
  const template = streams[0];
  if (!template) throw new Error("expected mock stream");
  return {
    ...template,
    status: {
      ...template.status,
      involvement: "yours",
      group: "needs_you",
      snooze: { effective: null, own: null, inherited: [] },
      unreadSources: [],
      unreadSessions: [],
      execution: [],
      pendingActions: [],
    },
  };
}

function mount(
  summary: StreamSummary,
  props?: {
    deviceLabel?: string | null;
    offlineDevice?: string | null;
    showNextAction?: boolean;
    showPin?: boolean;
  },
): HTMLElement {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  act(() => {
    root.render(
      <StreamTreeLabel
        summary={summary}
        showNextAction={props?.showNextAction ?? true}
        {...(props?.showPin === undefined ? {} : { showPin: props.showPin })}
        {...(props?.deviceLabel === undefined ? {} : { deviceLabel: props.deviceLabel })}
        {...(props?.offlineDevice === undefined ? {} : { offlineDevice: props.offlineDevice })}
        onClick={() => undefined}
      />,
    );
  });
  return host;
}

it("pulses the warning dot when an agent is waiting for an answer even if another session works", async () => {
  const summary = await baseSummary();
  summary.status.execution = [
    {
      sessionId: "sess-working",
      provider: "claude_code",
      state: "working",
      purpose: null,
      pullRequest: null,
    },
    {
      sessionId: "sess-asking",
      provider: "codex",
      state: "waiting_for_input",
      purpose: null,
      pullRequest: null,
    },
  ];
  summary.status.pendingActions = [
    {
      stableKey: "session_needs_input:sess-asking",
      category: "needs_you",
      rule: "session_needs_input",
      priority: 4,
      label: "Answer Codex",
      target: { kind: "session", sessionId: "sess-asking", reviewOf: null, reviewUrl: null },
      responsible: { kind: "you" },
      handledBy: null,
      actions: [],
    },
  ];

  const host = mount(summary);
  expect(host.querySelector(".tree-dot .status-dot-pulse")).not.toBeNull();
  expect(host.querySelector(".tree-dot svg")).toBeNull();
});

it("pulses the warning dot when an agent is waiting for approval", async () => {
  const summary = await baseSummary();
  summary.status.execution = [
    {
      sessionId: "sess-approval",
      provider: "antigravity",
      state: "waiting_for_approval",
      purpose: null,
      pullRequest: null,
    },
  ];
  summary.status.pendingActions = [
    {
      stableKey: "approval_pending:sess-approval",
      category: "needs_you",
      rule: "approval_pending",
      priority: 3,
      label: "Approve Antigravity's request",
      target: { kind: "session", sessionId: "sess-approval", reviewOf: null, reviewUrl: null },
      responsible: { kind: "you" },
      handledBy: null,
      actions: [],
    },
  ];

  const host = mount(summary);
  expect(host.querySelector(".tree-dot .status-dot-pulse")).not.toBeNull();
});

it("shows a steady warning dot for ordinary needs-you streams", async () => {
  const summary = await baseSummary();
  summary.status.pendingActions = [
    {
      stableKey: "pr_ready_to_merge:1",
      category: "needs_you",
      rule: "pr_ready_to_merge",
      priority: 15,
      label: "Merge #1",
      target: {
        kind: "pull_request",
        number: 1,
        url: "https://github.com/acme/widgets/pull/1",
        canMerge: true,
        mergeQueueEnabled: false,
      },
      responsible: { kind: "you" },
      handledBy: null,
      actions: [],
    },
  ];

  const host = mount(summary);
  expect(host.querySelector(".tree-dot span")).not.toBeNull();
  expect(host.querySelector(".tree-dot .status-dot-pulse")).toBeNull();
});

it("holds the marker column with a grey outline circle when a stream has no status", async () => {
  const summary = await baseSummary();
  summary.status.group = "idle";
  summary.status.delivery = null;

  const host = mount(summary);
  expect(host.querySelector(".tree-dot .tree-dot-empty")).not.toBeNull();
  expect(host.querySelector(".tree-dot svg")).toBeNull();
});

it("shows no outline circle when the stream has a status marker", async () => {
  const summary = await baseSummary();

  const host = mount(summary);
  expect(host.querySelector(".tree-dot-empty")).toBeNull();
});

it("shows a small device label on non-local streams and omits it on local streams", async () => {
  const summary = await baseSummary();

  const localHost = mount(summary, { deviceLabel: null });
  expect(localHost.querySelector(".tree-device")).toBeNull();

  const remoteHost = mount(summary, { deviceLabel: "Studio" });
  expect(remoteHost.querySelector(".tree-device")?.textContent).toBe("Studio");
});

it("renders offline streams with '<device> is offline' and suppresses live status spinners/pulses", async () => {
  const summary = await baseSummary();
  summary.status.execution = [
    {
      sessionId: "sess-working",
      provider: "codex",
      state: "working",
      purpose: null,
      pullRequest: null,
    },
  ];

  const host = mount(summary, {
    deviceLabel: "Studio",
    offlineDevice: "Studio",
    showNextAction: false,
  });
  expect(host.querySelector(".tree-offline")?.textContent).toBe("Studio is offline");
  expect(host.querySelector(".tree-dot .status-dot-pulse")).toBeNull();
  expect(host.querySelector(".tree-dot .status-spinner")).toBeNull();
});

it("shows a pin indicator on pinned streams unless suppressed by the Pinned section", async () => {
  const summary = await baseSummary();
  const unpinnedHost = mount(summary);
  expect(unpinnedHost.querySelector(".tree-pin")).toBeNull();

  const pinned = { ...summary, stream: { ...summary.stream, pinnedAt: 1000 } };
  const pinnedHost = mount(pinned);
  expect(pinnedHost.querySelector(".tree-pin")).not.toBeNull();

  const suppressedHost = mount(pinned, { showPin: false });
  expect(suppressedHost.querySelector(".tree-pin")).toBeNull();
});
