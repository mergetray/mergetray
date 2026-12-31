import type { ReadSource } from "../bindings/ReadSource";
import type { StreamSummary } from "../bindings/StreamSummary";
import type { StreamId } from "../bindings/StreamId";
import type { DeliveryPhase } from "../bindings/DeliveryPhase";
import type { WaitingOn } from "../bindings/WaitingOn";
import type { BadgeTone } from "../components/Badge";
import { attentionLabel, localWake, startOfDay } from "./format";
import { readStored, writeStored } from "./storage";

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

/** What Waiting streams wait on, in the order the inbox lists them. */
const WAITING_ON: readonly { key: WaitingOn | null; label: string }[] = [
  { key: "review", label: "Waiting for review" },
  { key: "checks", label: "CI running" },
  { key: "merge", label: "Merging" },
  { key: "base_pull_request", label: "Waiting on the PR below" },
  { key: "sub_streams", label: "Being built" },
  { key: "events", label: "Waiting for other work" },
  { key: "author", label: "Waiting on the author" },
  { key: "github", label: "Blocked on GitHub" },
  { key: null, label: "Other" },
];

/** Waiting streams split by the core's `waitingOn`, keeping their order. */
export function waitingSections(
  rows: readonly StreamSummary[],
): { key: string; label: string; rows: StreamSummary[] }[] {
  return waitingSectionsBy(rows, (row) => row);
}

/** `waitingSections` for rows that carry a stream, like the sidebar's tree rows.
 *  Empty folders are left out. */
export function waitingSectionsBy<T>(
  rows: readonly T[],
  summaryOf: (row: T) => StreamSummary,
): { key: string; label: string; rows: T[] }[] {
  return WAITING_ON.flatMap(({ key, label }) => {
    const matching = rows.filter((row) => summaryOf(row).status.waitingOn === key);
    return matching.length === 0 ? [] : [{ key: key ?? "other", label, rows: matching }];
  });
}

const COLLAPSED_WAITING_KEY = "mergetray.collapsedWaitingSections";

/** The Overview's folded Waiting sections, by `waitingSections` key. */
export function storedCollapsedWaiting(): ReadonlySet<string> {
  const stored = readStored(COLLAPSED_WAITING_KEY);
  return new Set(stored === null || stored === "" ? [] : stored.split(","));
}

export function storeCollapsedWaiting(keys: ReadonlySet<string>): void {
  writeStored(COLLAPSED_WAITING_KEY, [...keys].join(","));
}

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
  pendingActions: readonly {
    priority: number;
    handledBy: string | null;
    responsible: { kind: string };
  }[];
}

/**
 * Where a stream goes in Needs you: its most urgent action, then streams only
 * being planned. Unread never ranks a stream; it only makes it bold.
 */
function needsYouRank(status: NeedsYouStatus): number {
  const priorities = status.pendingActions
    .filter((action) => action.responsible.kind === "you" && action.handledBy === null)
    .map((action) => action.priority);
  return priorities.length > 0 ? Math.min(...priorities) : Number.MAX_SAFE_INTEGER;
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

/** The Archived tab's time frame: a preset, or a custom range of local dates (`YYYY-MM-DD`, either end optional). */
export interface ArchivedHistory {
  history: string;
  from: string;
  to: string;
}

/** A closed-at window in milliseconds: `since` inclusive, `until` exclusive, `null` unbounded. */
export interface ArchivedWindow {
  since: number | null;
  until: number | null;
}

export const ARCHIVED_HISTORY_OPTIONS: readonly { value: string; label: string }[] = [
  { value: "today", label: "Today" },
  { value: "7d", label: "Last 7 days" },
  { value: "30d", label: "Last 30 days" },
  { value: "90d", label: "Last 90 days" },
  { value: "365d", label: "Last 365 days" },
  { value: "all", label: "All history" },
  { value: "custom", label: "Custom range" },
];

const DAY_MS = 86_400_000;
const PRESET_DAYS: Readonly<Record<string, number>> = {
  "7d": 7,
  "30d": 30,
  "90d": 90,
  "365d": 365,
};

/** A custom range's ends in date order (ISO dates sort as strings), so a backwards entry still reads. */
function ordered(from: string, to: string): [string, string] {
  return from !== "" && to !== "" && from > to ? [to, from] : [from, to];
}

export function archivedWindow(
  { history, ...range }: ArchivedHistory,
  now: number,
): ArchivedWindow {
  if (history === "all") return { since: null, until: null };
  if (history === "today") return { since: startOfDay(now), until: null };
  if (history === "custom") {
    const [from, to] = ordered(range.from, range.to);
    const end = localWake(to, 0);
    const until = end === null ? null : new Date(end).setDate(new Date(end).getDate() + 1);
    return { since: localWake(from, 0), until };
  }
  return { since: now - (PRESET_DAYS[history] ?? 30) * DAY_MS, until: null };
}

function dateLabel(date: string): string | null {
  const at = localWake(date, 0);
  return at === null
    ? null
    : new Date(at).toLocaleDateString(undefined, {
        month: "short",
        day: "numeric",
        year: "numeric",
      });
}

export function archivedWindowLabel({ history, ...range }: ArchivedHistory): string {
  if (history === "custom") {
    const [from, to] = ordered(range.from, range.to);
    const start = dateLabel(from);
    const end = dateLabel(to);
    if (start !== null && end !== null) return `${start} – ${end}`;
    if (start !== null) return `Since ${start}`;
    if (end !== null) return `Until ${end}`;
  }
  return (
    ARCHIVED_HISTORY_OPTIONS.find((option) => option.value === history)?.label ?? "Last 30 days"
  );
}

export function doneStreams(
  streams: readonly StreamSummary[],
  { since, until }: ArchivedWindow,
): StreamSummary[] {
  return streams.filter(({ status }) => {
    if (status.lifecycle.state !== "done") return false;
    if (since === null && until === null) return true;
    const at = status.lifecycle.changedAt;
    return at !== null && (since === null || at >= since) && (until === null || at < until);
  });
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
