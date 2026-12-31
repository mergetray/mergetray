import type { Attention } from "../bindings/Attention";
import type { StreamSummary } from "../bindings/StreamSummary";

let clock = 0;

export function stream(
  id: string,
  options: {
    parent?: string;
    repository?: string;
    attention?: Attention;
    category?: StreamSummary["readiness"]["category"];
    planning?: boolean;
    pinnedAt?: number | null;
  } = {},
): StreamSummary {
  clock += 1;
  const attention = options.attention ?? "active";
  return {
    stream: {
      id,
      repositoryId: options.repository ?? null,
      parentId: options.parent ?? null,
      title: id,
      intent: "",
      origin: "user",
      attention,
      snoozedUntil: null,
      snoozedAt: null,
      snoozeScope: null,
      wokenAt: null,
      parentRelation: "work",
      closure: null,
      note: null,
      workType: null,
      kind: "delivery",
      pinnedAt: options.pinnedAt ?? null,
      deviceId: "mock-device",
      createdAt: clock,
      updatedAt: clock,
    },
    deviceId: "mock-device",
    deviceName: "This Mac",
    unreadSources: [],
    effectiveAttention: attention,
    originReference: null,
    sourceLabel: "Created by you",
    lastActivityAt: clock,
    workingSessions: 0,
    pendingApprovals: 0,
    readiness: {
      category: options.category ?? "quiet",
      nextAction: "No next step yet",
      rule: "nothing",
      target: { kind: "nothing" },
      fromStream: null,
      explanation: { facts: [], candidates: [], rollup: [] },
      actions: [],
    },
    status: {
      lifecycle: { state: "open", reason: null, changedAt: null, closedBy: null },
      recentlyFinished: false,
      inInbox: attention !== "done",
      completion: [],
      involvement: "yours",
      involvementOverride: null,
      group: "idle",
      waitingOn: null,
      planning: options.planning ?? false,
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
  };
}
