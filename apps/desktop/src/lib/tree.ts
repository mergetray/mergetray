import { repositoryName, repositoryWeaveKey } from "./repository";
import { overviewOrder } from "./overview";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamId } from "../bindings/StreamId";
import type { StreamStatus } from "../bindings/StreamStatus";
import type { StreamSummary } from "../bindings/StreamSummary";

/** Counts across all descendants. Snoozed descendants are excluded from `active`. */
interface Rollup {
  descendants: number;
  active: number;
  snoozed: number;
  done: number;
}

export interface StreamNode {
  summary: StreamSummary;
  children: StreamNode[];
  rollup: Rollup;
}

export interface StreamGroup {
  key: string;
  label: string;
  repository: RepositoryView | null;
  roots: StreamNode[];
}

interface ForestOptions {
  /** When false, snoozed and done streams are hidden unless they contain visible work. */
  includeInactive: boolean;
}

const CROSS_REPOSITORY_KEY = "cross-repository";

const emptyRollup = (): Rollup => ({ descendants: 0, active: 0, snoozed: 0, done: 0 });

/** Most recently pinned first, tie-breaking by recent activity and id. */
function comparePinned(a: StreamSummary, b: StreamSummary): number {
  const pinnedA = a.stream.pinnedAt;
  const pinnedB = b.stream.pinnedAt;
  if (pinnedA !== null && pinnedB !== null) {
    return (
      pinnedB - pinnedA ||
      b.lastActivityAt - a.lastActivityAt ||
      a.stream.id.localeCompare(b.stream.id)
    );
  }
  if (pinnedA !== null) return -1;
  if (pinnedB !== null) return 1;
  return 0;
}

/** Open descendants in archive order, including those hidden from the sidebar. */
export function openDescendantsDeepestFirst(
  streams: readonly StreamSummary[],
  root: StreamId,
): StreamId[] {
  const children = new Map<StreamId, StreamSummary[]>();
  for (const summary of streams) {
    const { parentId } = summary.stream;
    if (parentId === null) continue;
    const siblings = children.get(parentId) ?? [];
    siblings.push(summary);
    children.set(parentId, siblings);
  }

  const levels: StreamSummary[][] = [];
  let level = children.get(root) ?? [];
  while (level.length > 0) {
    levels.push(level);
    level = level.flatMap(({ stream }) => children.get(stream.id) ?? []);
  }
  return levels
    .reverse()
    .flatMap((summaries) =>
      summaries
        .filter((summary) => summary.effectiveAttention !== "done")
        .map(({ stream }) => stream.id),
    );
}

/** Builds the navigation tree: one containment tree, viewed by repository. */
export function buildForest(
  streams: readonly StreamSummary[],
  repositories: readonly RepositoryView[],
  options: ForestOptions,
): StreamGroup[] {
  const byId = new Map<StreamId, StreamSummary>(streams.map((s) => [s.stream.id, s]));
  const childrenOf = new Map<StreamId | null, StreamSummary[]>();
  for (const summary of streams) {
    const parentId = summary.stream.parentId;
    const parent = parentId === null ? undefined : byId.get(parentId);
    const key = parent ? parentId : null;
    const siblings = childrenOf.get(key) ?? [];
    siblings.push(summary);
    childrenOf.set(key, siblings);
  }

  const build = (summary: StreamSummary, seen: Set<StreamId>): StreamNode | null => {
    if (seen.has(summary.stream.id)) return null; // Defensive: containment must be a tree.
    seen.add(summary.stream.id);
    const kids = (childrenOf.get(summary.stream.id) ?? [])
      .slice()
      .sort((a, b) => comparePinned(a, b) || a.stream.createdAt - b.stream.createdAt)
      .map((child) => build(child, seen))
      .filter((node): node is StreamNode => node !== null);

    const rollup = emptyRollup();
    for (const kid of kids) {
      rollup.descendants += 1 + kid.rollup.descendants;
      rollup.active += kid.rollup.active + (kid.summary.effectiveAttention === "active" ? 1 : 0);
      rollup.snoozed += kid.rollup.snoozed + (kid.summary.effectiveAttention === "snoozed" ? 1 : 0);
      rollup.done += kid.rollup.done + (kid.summary.effectiveAttention === "done" ? 1 : 0);
    }

    const visibleKids = options.includeInactive ? kids : kids.filter(isVisible);
    return { summary, children: visibleKids, rollup };
  };

  const seen = new Set<StreamId>();
  const roots = (childrenOf.get(null) ?? [])
    .map((root) => build(root, seen))
    .filter((node): node is StreamNode => node !== null)
    .filter((node) => options.includeInactive || isVisible(node))
    .sort(
      (a, b) =>
        comparePinned(a.summary, b.summary) || b.summary.lastActivityAt - a.summary.lastActivityAt,
    );

  const repositoryById = new Map(repositories.map((view) => [view.repository.id, view]));
  const groups = new Map<string, StreamGroup>();
  const groupFor = (repositoryId: RepositoryId | null): StreamGroup => {
    const repository = repositoryId === null ? null : (repositoryById.get(repositoryId) ?? null);
    const key =
      repository !== null
        ? repositoryWeaveKey(repository.repository)
        : (repositoryId ?? CROSS_REPOSITORY_KEY);
    let group = groups.get(key);
    if (!group) {
      group = {
        key,
        label: repository ? repositoryName(repository.repository) : "Ideas & cross-repository",
        repository,
        roots: [],
      };
      groups.set(key, group);
    }
    return group;
  };

  // Every registered repository gets a group, even an empty one, so it stays navigable.
  for (const view of repositories) groupFor(view.repository.id);
  for (const root of roots) groupFor(root.summary.stream.repositoryId).roots.push(root);

  return [...groups.values()].sort((a, b) => {
    if (a.repository === null) return 1;
    if (b.repository === null) return -1;
    return a.label.localeCompare(b.label);
  });
}

function isVisible(node: StreamNode): boolean {
  return (
    node.summary.effectiveAttention === "active" ||
    (node.summary.effectiveAttention !== "done" &&
      node.summary.status.snooze.effective === null &&
      node.summary.status.unreadSources.length > 0) ||
    node.children.length > 0
  );
}

/** The viewed row keeps its place until navigation, while its signals stay live. */
export interface AttentionPlacement {
  id: StreamId;
  group: string;
  index: number;
  activity: string;
}

/** Own activity apart from read acknowledgments; placement never changes these facts. */
export function attentionActivity({ stream, status, lastActivityAt }: StreamSummary): string {
  return JSON.stringify([
    stream.pinnedAt !== null,
    status.lifecycle,
    status.snooze,
    status.execution,
    status.pendingActions,
    lastActivityAt,
  ]);
}

/** Own core groups, one row per source stream, independent of containment or PR stacks. */
/** `justMade`: streams made with New stream in this session, which go to the
 *  top of their group, newest first, so a new stream shows where you look. */
export function buildAttentionGroups(
  streams: readonly StreamSummary[],
  justMade: (id: StreamId) => boolean = () => false,
): StreamGroup[] {
  const labels = {
    needs_you: "Needs you",
    working: "Working",
    waiting: "Waiting",
    idle: "Idle",
  } as const;
  return Object.entries(labels).map(([category, label]) => ({
    key: `attention-${category}`,
    label,
    repository: null,
    roots: streams
      .filter((s) => s.status.inInbox && s.status.group === category)
      .sort((a, b) => {
        const madeA = justMade(a.stream.id);
        const madeB = justMade(b.stream.id);
        if (madeA !== madeB) return madeA ? -1 : 1;
        if (madeA) return b.stream.createdAt - a.stream.createdAt;
        return overviewOrder(a, b);
      })
      .map((summary) => ({ summary, children: [], rollup: emptyRollup() })),
  }));
}

/** Reuse the classified lists, moving only the viewed row without sorting again. */
export function placeAttentionGroups(
  streams: readonly StreamSummary[],
  groups: StreamGroup[],
  placement: AttentionPlacement | null,
): StreamGroup[] {
  const viewed = streams.find((s) => s.stream.id === placement?.id);
  if (
    !viewed ||
    placement?.group !== "attention-needs_you" ||
    viewed.status.involvement === "team" ||
    viewed.status.snooze.effective !== null ||
    viewed.status.group === "working" ||
    viewed.status.group === "waiting" ||
    attentionActivity(viewed) !== placement.activity
  )
    return groups;
  return groups.map((group) => {
    const roots = group.roots.filter((node) => node.summary.stream.id !== viewed.stream.id);
    if (group.key === placement.group) {
      roots.splice(placement.index, 0, { summary: viewed, children: [], rollup: emptyRollup() });
    }
    return { ...group, roots };
  });
}

/** The stream's own next step from the unified readiness/status engine. */
export function nextMove(
  summary: StreamSummary,
): { label: string; target: StreamSummary["readiness"]["target"] } | null {
  if (summary.status.involvement === "team") return null;

  const own =
    summary.readiness.explanation.rollup.find((candidate) => candidate.fromStream === null) ??
    (summary.readiness.fromStream === null ? summary.readiness : null);
  if (own) return { label: own.nextAction, target: own.target };
  const action = summary.status.pendingActions.find(
    (a) => a.responsible.kind === "you" && a.handledBy === null,
  );
  return action ? { label: action.label, target: action.target } : null;
}

export function nextMoveOf(summary: StreamSummary): string | null {
  return nextMove(summary)?.label ?? null;
}

/** Whether a stream has a session blocked on a person's approval or answer. */
export function isAwaitingInput(status: StreamStatus): boolean {
  return (
    status.pendingActions.some(
      (action) => action.rule === "approval_pending" || action.rule === "session_needs_input",
    ) ||
    status.execution.some(
      ({ state }) => state === "waiting_for_approval" || state === "waiting_for_input",
    )
  );
}

/** Streams in the order the sidebar lists them, children after their parent. */
export function sidebarOrder(groups: readonly StreamGroup[]): StreamId[] {
  const order: StreamId[] = [];
  const visit = (node: StreamNode) => {
    order.push(node.summary.stream.id);
    node.children.forEach(visit);
  };
  for (const group of groups) group.roots.forEach(visit);
  return order;
}

/**
 * Where to go if `id` leaves the sidebar: the streams below it, nearest first,
 * then the ones above it.
 */
export function neighborsOf(order: readonly StreamId[], id: StreamId): StreamId[] {
  const index = order.indexOf(id);
  if (index === -1) return [];
  return [...order.slice(index + 1), ...order.slice(0, index).reverse()];
}

/** Select the next stream after archiving or snoozing the viewed stream. */
export function nextStreamAfterLeaving(
  remaining: readonly StreamId[],
  neighbors: readonly StreamId[],
  summaries: readonly StreamSummary[],
): StreamId | undefined {
  const byId = new Map(summaries.map((summary) => [summary.stream.id, summary]));
  const needsYou = remaining.filter((id) => {
    const status = byId.get(id)?.status;
    return status?.inInbox && status.group === "needs_you";
  });
  return (
    needsYou.find((id) => (byId.get(id)?.status.unreadSources.length ?? 0) > 0) ??
    needsYou.at(0) ??
    neighbors.find((id) => remaining.includes(id))
  );
}

/** A pull request's branches, for telling which streams' pull requests stack. */
export interface PullBranches {
  head: string;
  base: string;
}

/** A tree row as the sidebar shows it, with stacked pull requests drawn as a
 *  train: in stack order, side by side, joined to the rows above and below. */
export interface TrainRow {
  node: StreamNode;
  children: TrainRow[];
  /** Its pull request builds on the row just above. */
  trainUp: boolean;
  /** The row just below builds on its pull request. */
  trainDown: boolean;
}

/** Lays out `nodes` with stacked pull requests as trains. A stream whose pull
 *  request is based on another's head branch follows it at the same depth,
 *  whether it's nested under it or beside it; other nesting is kept. */
export function withTrains(
  nodes: readonly StreamNode[],
  branches: ReadonlyMap<StreamId, PullBranches>,
): TrainRow[] {
  const branchOf = (node: StreamNode) => branches.get(node.summary.stream.id);
  const buildsOn = (later: StreamNode, earlier: StreamNode) => {
    const a = branchOf(earlier);
    const b = branchOf(later);
    return (
      earlier.summary.stream.repositoryId === later.summary.stream.repositoryId &&
      a !== undefined &&
      b?.base === a.head
    );
  };

  // Lift each node's stacked descendants up beside it.
  const lifted = new Set<StreamId>();
  const items: StreamNode[] = [];
  for (const node of nodes) {
    let current: StreamNode | undefined = node;
    while (current !== undefined) {
      items.push(current);
      const parent: StreamNode = current;
      current = parent.children.find((child) => buildsOn(child, parent));
      if (current !== undefined) lifted.add(current.summary.stream.id);
    }
  }

  const branchKey = (node: StreamNode, branch: string) =>
    JSON.stringify([node.summary.stream.repositoryId, branch]);
  // Order the level so each stack runs top to bottom.
  const byHead = new Map<string, StreamNode[]>();
  const byBase = new Map<string, StreamNode[]>();
  for (const item of items) {
    const branch = branchOf(item);
    if (branch === undefined) continue;
    const heads = byHead.get(branchKey(item, branch.head)) ?? [];
    heads.push(item);
    byHead.set(branchKey(item, branch.head), heads);
    const followers = byBase.get(branchKey(item, branch.base)) ?? [];
    followers.push(item);
    byBase.set(branchKey(item, branch.base), followers);
  }
  // Pop followers in source order without rescanning those already used.
  for (const followers of byBase.values()) followers.reverse();
  const used = new Set<StreamId>();
  const ordered: StreamNode[] = [];
  const isStart = (item: StreamNode) => {
    const branch = branchOf(item);
    const parents = branch === undefined ? undefined : byHead.get(branchKey(item, branch.base));
    return parents === undefined || (parents.length === 1 && parents[0] === item);
  };
  const follow = (start: StreamNode) => {
    let current: StreamNode | undefined = start;
    while (current !== undefined && !used.has(current.summary.stream.id)) {
      used.add(current.summary.stream.id);
      ordered.push(current);
      const head: string | undefined = branchOf(current)?.head;
      const followers: StreamNode[] | undefined =
        head === undefined ? undefined : byBase.get(branchKey(current, head));
      do {
        current = followers?.pop();
      } while (current !== undefined && used.has(current.summary.stream.id));
    }
  };
  items.filter(isStart).forEach(follow);
  items.forEach(follow); // Anything left, such as a cycle, in its own order.

  return ordered.map((node, index) => {
    const above = ordered[index - 1];
    const below = ordered[index + 1];
    return {
      node,
      children: withTrains(
        node.children.filter((child) => !lifted.has(child.summary.stream.id)),
        branches,
      ),
      trainUp: above !== undefined && buildsOn(node, above),
      trainDown: below !== undefined && buildsOn(below, node),
    };
  });
}

/** Open, unsnoozed pinned streams, anchored at the top of Attention. */
export function buildPinnedGroup(streams: readonly StreamSummary[]): StreamGroup {
  return {
    key: "attention-pinned",
    label: "Pinned",
    repository: null,
    roots: streams
      .filter(
        (s) =>
          s.stream.pinnedAt !== null &&
          s.status.lifecycle.state === "open" &&
          s.status.snooze.effective === null,
      )
      .sort(comparePinned)
      .map((summary) => ({ summary, children: [], rollup: emptyRollup() })),
  };
}

/** Attention sidebar groups: Pinned at top, then inbox groups, Team, and Snoozed,
 *  without duplicating pinned streams in the groups below. */
export function buildSidebarAttentionGroups(
  streams: readonly StreamSummary[],
  placed: readonly StreamGroup[],
): StreamGroup[] {
  const pinned = buildPinnedGroup(streams);
  const pinnedIds = new Set(pinned.roots.map((node) => node.summary.stream.id));
  const withoutPinned = (group: StreamGroup): StreamGroup => ({
    ...group,
    roots: group.roots.filter((node) => !pinnedIds.has(node.summary.stream.id)),
  });
  return withStreams([
    pinned,
    ...placed.map(withoutPinned),
    withoutPinned(buildTeamGroup(streams)),
    buildSnoozedGroup(streams),
  ]);
}

/** Reference streams, separate from the Inbox and its badges. */
export function buildTeamGroup(streams: readonly StreamSummary[]): StreamGroup {
  return {
    key: "attention-team",
    label: "Team",
    repository: null,
    roots: streams
      .filter((s) => s.status.involvement === "team" && s.status.lifecycle.state === "open")
      .sort((a, b) => b.lastActivityAt - a.lastActivityAt)
      .map((summary) => ({ summary, children: [], rollup: emptyRollup() })),
  };
}

/** Your snoozed streams, to open in place; like Team, they don't need you. */
export function buildSnoozedGroup(streams: readonly StreamSummary[]): StreamGroup {
  return {
    key: "attention-snoozed",
    label: "Snoozed",
    repository: null,
    roots: streams
      .filter(
        (s) =>
          s.status.involvement === "yours" &&
          s.status.snooze.effective !== null &&
          s.status.lifecycle.state === "open",
      )
      .sort((a, b) => b.lastActivityAt - a.lastActivityAt)
      .map((summary) => ({ summary, children: [], rollup: emptyRollup() })),
  };
}

/** Groups that list streams for reference rather than for your attention. */
const REFERENCE_GROUPS = new Set(["attention-team", "attention-snoozed"]);

/** Planning lasts until someone builds the stream; after that it's Delivery. */
export type Stage = "planning" | "delivery";

export function stageOf(summary: StreamSummary): Stage {
  return summary.status.planning ? "planning" : "delivery";
}

export function inStage(streams: readonly StreamSummary[], stage: Stage): StreamSummary[] {
  return streams.filter((summary) => stageOf(summary) === stage);
}

/** The collapsed stage that holds the selected stream, which has to open so the
 *  stream stays in view (after Build it, New stream, or picking it elsewhere). */
export function stageToReveal(
  streams: readonly StreamSummary[],
  selectedId: StreamId | null,
  collapsed: ReadonlySet<Stage>,
): Stage | null {
  const selected = streams.find((summary) => summary.stream.id === selectedId);
  if (selected === undefined) return null;
  const stage = stageOf(selected);
  return collapsed.has(stage) ? stage : null;
}

/** Why a stage is closed: the person collapsed it, it closed itself because
 *  nothing in it needs you, or it's open. */
export function stageClosure(stage: {
  collapsed: boolean;
  /** Attention view, and nothing in the stage needs you. */
  quiet: boolean;
  /** Opened by the person since it went quiet. */
  opened: boolean;
  /** It holds the stream being viewed, which never hides. */
  holdsSelected: boolean;
}): "collapsed" | "quiet" | "open" {
  if (stage.collapsed) return "collapsed";
  if (stage.quiet && !stage.opened && !stage.holdsSelected) return "quiet";
  return "open";
}

/** What one click on Planning or Delivery does: whether the stage is then
 *  collapsed by hand, and whether it's opened while quiet. One click always
 *  opens a closed stage, even one both collapsed by hand and quiet. */
export function toggleStageState(stage: Parameters<typeof stageClosure>[0]): {
  collapsed: boolean;
  opened: boolean;
} {
  switch (stageClosure(stage)) {
    case "collapsed":
      return { collapsed: false, opened: stage.opened || stage.quiet };
    case "quiet":
      return { collapsed: false, opened: true };
    case "open":
      // Opened by hand while quiet: let it close itself again, unless it holds
      // the stream you're viewing and wouldn't close. Otherwise collapse it.
      return stage.quiet && stage.opened && !stage.holdsSelected
        ? { collapsed: false, opened: false }
        : { collapsed: true, opened: false };
  }
}

/** Your active Attention groups (Pinned and inbox groups, excluding Team and Snoozed). */
export function activeAttentionGroups(groups: readonly StreamGroup[]): StreamGroup[] {
  return groups.filter((group) => !REFERENCE_GROUPS.has(group.key));
}

/** Whether any of your Attention groups (not Team or Snoozed) lists a stream. */
export function needsAttention(groups: readonly StreamGroup[]): boolean {
  return activeAttentionGroups(groups).some((group) => group.roots.length > 0);
}

/** Only the groups that list a stream, so a stage hides empty Attention groups. */
export function withStreams(groups: readonly StreamGroup[]): StreamGroup[] {
  return groups.filter((group) => group.roots.length > 0);
}

/** The same groups, keeping only the streams in one stage. */
export function groupsInStage(groups: readonly StreamGroup[], stage: Stage): StreamGroup[] {
  return groups.map((group) => ({
    ...group,
    roots: group.roots.filter((node) => stageOf(node.summary) === stage),
  }));
}
