import { expect, it } from "vitest";
import type { StreamSummary } from "../bindings/StreamSummary";
import { optimisticSummary, optimisticStreams } from "./optimistic";

const summary: StreamSummary = {
  stream: {
    id: "a",
    title: "Before",
    intent: "",
    repositoryId: null,
    parentId: null,
    origin: "user",
    attention: "active",
    snoozedUntil: null,
    snoozedAt: null,
    snoozeScope: null,
    wokenAt: null,
    parentRelation: "work",
    closure: null,
    note: null,
    workType: null,
    kind: "delivery",
    pinnedAt: null,
    deviceId: "mock-device",
    createdAt: 0,
    updatedAt: 0,
  },
  deviceId: "mock-device",
  deviceName: "This Mac",
  unreadSources: [],
  effectiveAttention: "active",
  originReference: null,
  sourceLabel: "Created by you",
  lastActivityAt: 0,
  workingSessions: 0,
  pendingApprovals: 0,
  status: {
    lifecycle: { state: "open", reason: null, changedAt: null, closedBy: null },
    recentlyFinished: false,
    inInbox: true,
    completion: [],
    involvement: "yours",
    involvementOverride: null,
    group: "idle",
    waitingOn: null,
    planning: false,
    snooze: { effective: null, own: null, inherited: [] },
    execution: [],
    unreadSources: [],
    unreadSessions: [],
    pendingActions: [],
    delivery: null,
    pullRequest: null,
    descendants: {
      needsYouStreams: 0,
      actionableStreams: 0,
      unreadStreams: 0,
      workingStreams: 0,
      waitingStreams: 0,
      primarySource: null,
      work: { done: 0, total: 0 },
      stackedPullRequests: { done: 0, total: 0 },
      delivery: { done: 0, total: 0 },
    },
  },
  descendantCounts: { needsYou: 0, working: 0, waiting: 0 },
  commentWakesAt: null,
  readiness: {
    category: "quiet",
    rule: "nothing",
    nextAction: "No next step yet",
    target: { kind: "nothing" },
    fromStream: null,
    actions: [],
    explanation: { facts: [], candidates: [], rollup: [] },
  },
};

it("snoozes a whole subtree, including children of done streams, while done affects only the parent", () => {
  const child = { ...summary, stream: { ...summary.stream, id: "child", parentId: "a" } };
  const done = {
    ...summary,
    effectiveAttention: "done" as const,
    stream: { ...summary.stream, id: "done", parentId: "child", attention: "done" as const },
  };
  const grandchild = {
    ...summary,
    stream: { ...summary.stream, id: "grandchild", parentId: "done" },
  };
  const streams = [grandchild, done, child, summary];
  const snoozed = optimisticStreams(streams, [
    {
      type: "set_attention",
      streamId: "a",
      change: { state: "snoozed", until: null, scope: null },
    },
  ]);
  expect(snoozed.map((entry) => entry.effectiveAttention)).toEqual([
    "snoozed",
    "done",
    "snoozed",
    "snoozed",
  ]);
  const completed = optimisticStreams(streams, [
    { type: "set_attention", streamId: "a", change: { state: "done" } },
  ]);
  expect(completed.find((entry) => entry.stream.id === "a")?.status.lifecycle.state).toBe("done");
  expect(completed.map((entry) => entry.effectiveAttention)).toEqual([
    "active",
    "done",
    "active",
    "done",
  ]);
});

it("keeps the snooze status in step: a snooze names itself, and waking a source frees what inherited it", () => {
  const snoozed = optimisticSummary(summary, [
    {
      type: "set_attention",
      streamId: "a",
      change: { state: "snoozed", until: 5000, scope: null },
    },
  ]);
  expect(snoozed.status.snooze.effective?.source.id).toBe("a");
  expect(snoozed.status.snooze.effective?.wake).toEqual({ kind: "time", at: 5000 });

  const parentSnooze = {
    source: { id: "a", title: "Parent" },
    scope: "branch" as const,
    snoozedAt: 1,
    wake: { kind: "time" as const, at: 9000 },
  };
  const parent = {
    ...summary,
    effectiveAttention: "snoozed" as const,
    stream: { ...summary.stream, attention: "snoozed" as const, snoozeScope: "branch" as const },
    status: {
      ...summary.status,
      snooze: { effective: parentSnooze, own: parentSnooze, inherited: [] },
    },
  };
  const child = {
    ...summary,
    effectiveAttention: "snoozed" as const,
    stream: { ...summary.stream, id: "child", parentId: "a" },
    status: {
      ...summary.status,
      snooze: { effective: parentSnooze, own: null, inherited: [parentSnooze] },
    },
  };
  const woken = optimisticStreams(
    [child, parent],
    [{ type: "set_attention", streamId: "a", change: { state: "active" } }],
  );
  expect(woken.map((entry) => entry.effectiveAttention)).toEqual(["active", "active"]);
  expect(woken.map((entry) => entry.status.snooze.effective)).toEqual([null, null]);
  expect(woken.at(0)?.status.snooze.inherited).toEqual([]);
});

it("shows a new Type at once, so the composer and the header agree while it saves", () => {
  const issue = optimisticSummary(summary, [
    { type: "set_stream_kind", streamId: "a", kind: "issue" },
  ]);
  expect(issue.stream.kind).toBe("issue");
  const other = optimisticSummary(summary, [
    { type: "set_stream_kind", streamId: "b", kind: "issue" },
  ]);
  expect(other.stream.kind).toBe("delivery");
});

it("archiving takes a stream with unread news out of the inbox, keeping it unread", () => {
  const unread = {
    ...summary,
    status: {
      ...summary.status,
      inInbox: true,
      unreadSources: [{ type: "pull_request_update" as const, eventId: "merged" }],
    },
  };
  const archived = optimisticSummary(unread, [
    { type: "set_attention", streamId: "a", change: { state: "done" } },
  ]);
  expect(archived.status.inInbox).toBe(false);
  expect(archived.status.unreadSources).toHaveLength(1);
});

it("applies pin and unpin optimistically for only the named stream", () => {
  const pinned = optimisticSummary(summary, [
    { type: "set_stream_pinned", streamId: "a", pinned: true },
  ]);
  expect(pinned.stream.pinnedAt).not.toBeNull();
  const unpinned = optimisticSummary(pinned, [
    { type: "set_stream_pinned", streamId: "a", pinned: false },
  ]);
  expect(unpinned.stream.pinnedAt).toBeNull();
  const untouched = optimisticSummary(summary, [
    { type: "set_stream_pinned", streamId: "b", pinned: true },
  ]);
  expect(untouched.stream.pinnedAt).toBeNull();
});
