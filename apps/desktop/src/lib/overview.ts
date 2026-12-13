import type { ReadSource } from "../bindings/ReadSource";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { StreamId } from "../bindings/StreamId";
import type { DeliveryPhase } from "../bindings/DeliveryPhase";
import type { BadgeTone } from "../components/Badge";
import { attentionLabel } from "./format";

export type OverviewMode = "inbox" | "pr" | "team" | "snoozed" | "done";

interface OverviewFilterValues {
  signal: string;
  delivery: string;
  review: string;
  checks: string;
  prFact: string;
  author: string;
  responsible: string;
}

export type OverviewFilterKey = keyof OverviewFilterValues;

export const DEFAULT_OVERVIEW_FILTERS: OverviewFilterValues = {
  signal: "all",
  delivery: "all",
  review: "all",
  checks: "all",
  prFact: "all",
  author: "all",
  responsible: "all",
};

const SECONDARY_FILTERS: Record<OverviewMode, readonly OverviewFilterKey[]> = {
  inbox: ["review", "checks", "prFact", "author", "responsible"],
  pr: ["signal", "review", "checks", "prFact", "author", "responsible"],
  team: ["signal", "review", "checks", "prFact", "author", "responsible"],
  snoozed: ["signal", "review", "checks", "prFact", "author", "responsible"],
  done: ["signal", "delivery", "review", "checks", "prFact", "author", "responsible"],
};

export function popoverFilterKeys(mode: OverviewMode): readonly OverviewFilterKey[] {
  return SECONDARY_FILTERS[mode];
}

export function activePopoverFilters(
  filters: OverviewFilterValues,
  mode: OverviewMode,
): { key: OverviewFilterKey; value: string }[] {
  return SECONDARY_FILTERS[mode]
    .filter((key) => filters[key] !== "all")
    .map((key) => ({ key, value: filters[key] }));
}

export function resetPopoverFilters<T extends OverviewFilterValues>(
  filters: T,
  mode: OverviewMode,
): T {
  const next = { ...filters };
  for (const key of SECONDARY_FILTERS[mode]) next[key] = "all";
  return next;
}

/** Semantic status badge for a stream in the Search streams modal. */
export function searchStreamStatus(summary: StreamSummary): { label: string; tone: BadgeTone } {
  const { status } = summary;
  if (status.lifecycle.state === "done") return { label: "Archived", tone: "muted" };
  if (status.snooze.effective !== null) return { label: "Snoozed", tone: "muted" };
  if (status.involvement === "team") return { label: "Team", tone: "neutral" };
  switch (status.group) {
    case "needs_you":
      return { label: "Needs you", tone: "warning" };
    case "working":
      return { label: "Working", tone: "accent" };
    case "waiting":
      return { label: "Waiting", tone: "neutral" };
    case "idle":
      return { label: "Idle", tone: "muted" };
    case null:
      return { label: attentionLabel[summary.effectiveAttention], tone: "neutral" };
  }
}

export const INBOX_GROUPS = [
  { value: "needs_you", label: "Needs you" },
  { value: "working", label: "Working" },
  { value: "waiting", label: "Waiting" },
  { value: "idle", label: "Idle" },
] as const;

export const DELIVERY_LABEL: Record<DeliveryPhase, string> = {
  local_work: "Local work",
  draft: "Draft",
  in_review: "In review",
  ready_to_merge: "Ready to merge",
  merged: "Merged",
  closed_without_merge: "Closed without merge",
};

export function deliveryTone(phase: DeliveryPhase | null): BadgeTone {
  return phase === "merged" ? "merged" : phase === "ready_to_merge" ? "success" : "neutral";
}

interface NeedsYouStatus {
  unreadSources: readonly unknown[];
  unreadSessions: readonly unknown[];
  pendingActions: readonly {
    priority: number;
    handledBy: string | null;
    responsible: { kind: string };
  }[];
}

/**
 * Where a stream goes in Needs you: its most urgent action, then anything
 * unread, then streams only being planned. Matches the core's `inbox_order`.
 */
function needsYouRank(status: NeedsYouStatus): number {
  const priorities = status.pendingActions
    .filter((action) => action.responsible.kind === "you" && action.handledBy === null)
    .map((action) => action.priority);
  if (priorities.length > 0) return Math.min(...priorities);
  const unread = status.unreadSources.length > 0 || status.unreadSessions.length > 0;
  return unread ? Number.MAX_SAFE_INTEGER - 1 : Number.MAX_SAFE_INTEGER;
}

export function overviewOrder(a: StreamSummary, b: StreamSummary): number {
  const rank = (s: StreamSummary) =>
    s.status.group === null
      ? INBOX_GROUPS.length
      : INBOX_GROUPS.findIndex((group) => group.value === s.status.group);
  const group = rank(a) - rank(b);
  if (group) return group;
  if (a.status.group === "needs_you" && b.status.group === "needs_you") {
    return (
      needsYouRank(a.status) - needsYouRank(b.status) ||
      a.lastActivityAt - b.lastActivityAt ||
      a.stream.id.localeCompare(b.stream.id)
    );
  }
  return b.lastActivityAt - a.lastActivityAt || a.stream.id.localeCompare(b.stream.id);
}

export interface InboxWalk<T> {
  navigation: T;
  remaining: readonly StreamId[];
}

/** Consume one global snapshot; manual navigation starts a new pass. */
export function takeInbox<T>(
  walk: InboxWalk<T> | null,
  navigation: T,
  available: readonly StreamId[],
  current: StreamId | null,
) {
  const queue = walk?.navigation === navigation ? walk.remaining : available;
  const remaining = queue.filter((id) => id !== current && available.includes(id));
  return { next: remaining.shift() ?? null, remaining };
}

/** Read sources order completed outputs oldest first, followed by PR updates. */
export function latestReadSource(sources: readonly ReadSource[]): ReadSource | undefined {
  return sources.findLast((source) => source.type === "session_output") ?? sources.at(-1);
}

export function doneStreams(
  streams: readonly StreamSummary[],
  since: number | null,
): StreamSummary[] {
  return streams.filter(
    ({ status }) =>
      status.lifecycle.state === "done" &&
      (since === null ||
        (status.lifecycle.changedAt !== null && status.lifecycle.changedAt >= since)),
  );
}

export function hasPrStreams(
  streams: readonly StreamSummary[],
  prState: string,
  lifecycle: string,
): StreamSummary[] {
  return streams.filter(
    ({ status }) =>
      status.pullRequest !== null &&
      (prState === "all" || status.pullRequest.state === prState) &&
      (lifecycle === "all" ||
        (lifecycle === "snoozed"
          ? status.lifecycle.state === "open" && status.snooze.effective !== null
          : lifecycle === "unsnoozed"
            ? status.lifecycle.state === "open" && status.snooze.effective === null
            : status.lifecycle.state === lifecycle)),
  );
}
