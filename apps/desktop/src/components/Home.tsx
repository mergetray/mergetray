import { Popover, PopoverButton, PopoverPanel } from "@headlessui/react";
import { SESSION_PROVIDERS } from "../lib/sessionProviders";
import {
  isAwaitingInput,
  nextMoveOf,
  placeAttentionGroups,
  attentionActivity,
  type AttentionPlacement,
  type StreamGroup,
} from "../lib/tree";
import { useMutation } from "@tanstack/react-query";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { repositoryName, repositoryWeaveKey } from "../lib/repository";
import { offlineDeviceName, remoteDeviceIdOf, streamDeviceLabel } from "../lib/devices";
import type { DeviceId } from "../bindings/DeviceId";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryId } from "../bindings/RepositoryId";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { apiErrorOf, backend } from "../api";
import { useDispatch, useSettings } from "../api/queries";
import { absoluteDate, dateInputValue, relativeTime, startOfDay } from "../lib/format";
import { timedWake, wakesText } from "../lib/snooze";
import {
  DEFAULT_OVERVIEW_FILTERS,
  DELIVERY_LABEL,
  deliveryTone,
  INBOX_GROUPS,
  overviewOrder,
  ARCHIVED_HISTORY_OPTIONS,
  archivedWindow,
  archivedWindowLabel,
  doneStreams,
  latestReadSource,
  hasPrStreams,
  activePopoverFilters,
  popoverFilterKeys,
  resetPopoverFilters,
  storeCollapsedWaiting,
  storedCollapsedWaiting,
  waitingSections,
  type OverviewFilterKey,
  type OverviewMode,
} from "../lib/overview";
import { Badge } from "./Badge";
import { Button } from "./Button";
import { Chip } from "./Chip";
import { NewStreamButton } from "./NewStreamButton";
import { Welcome } from "./Welcome";
import { useScrolledHead } from "./useScrolledHead";
import { ChevronIcon, CloseIcon, FilterIcon, NoteIcon } from "./Icons";
import { Tabs } from "./Tabs";
import { Select, type SelectOption } from "./Select";
import { TextInput } from "./TextInput";
import { StreamSection } from "./StreamSection";
import { EmptyState } from "./EmptyState";
import { ErrorNotice } from "./ErrorNotice";
import { StatusDot } from "./StatusDot";
import { Menu } from "./Menu";
import { OverviewPulls } from "./OverviewPulls";
import { createLinkedStream, LiveGraph, type LinkedStream } from "./LiveGraph";
import { snoozeItems } from "./AttentionMenu";
import { useTopLayerPopover } from "./useTopLayerPopover";

interface HomeProps {
  /** Navigation controls shown inline in the header while the sidebar is hidden. */
  chrome?: ReactNode;
  attentionGroups: StreamGroup[];
  mode: Mode;
  onModeChange: (mode: Mode) => void;
  state: OverviewState;
  onStateChange: (state: OverviewState) => void;
  repositories: RepositoryView[];
  /** Local-only repositories for the Welcome onboarding screen; defaults to `repositories`. */
  localRepositories?: RepositoryView[];
  /** This machine's device ID, for labelling non-local streams. */
  localDeviceId?: DeviceId;
  /** Live remote connection states, for dimmed offline rows. */
  remoteConnections?: readonly RemoteHostConnectionStatus[];
  streams: StreamSummary[];
  streamsLoading?: boolean;
  onSelectStream: (id: StreamId) => void;
  onOpenSource: (summary: StreamSummary, unreadOnly?: boolean) => void;
  creatingStream?: boolean;
  onNewStream: (deviceId?: DeviceId) => void;
  onQuickStream?: () => void;
  /** The sidebar's own New stream shows while it's open, so this page has one only when it's hidden. */
  sidebarOpen: boolean;
  onRegisterRepository: (initialPath?: string) => void;
}

export type Mode = OverviewMode;
export interface OverviewState {
  repository: string;
  search: string;
  signal: string;
  delivery: string;
  checks: string;
  review: string;
  prFact: string;
  author: string;
  responsible: string;
  sort: string;
  history: string;
  /** Custom range ends for the Archived tab, `YYYY-MM-DD` or empty. */
  historyFrom: string;
  historyTo: string;
  prState: string;
  lifecycle: string;
}
export const DEFAULT_OVERVIEW: OverviewState = {
  repository: "all",
  search: "",
  ...DEFAULT_OVERVIEW_FILTERS,
  sort: "priority",
  history: "30d",
  historyFrom: "",
  historyTo: "",
  prState: "open",
  lifecycle: "all",
};

export function Home({
  chrome = null,
  attentionGroups,
  mode,
  onModeChange,
  state,
  onStateChange,
  repositories,
  localRepositories,
  localDeviceId,
  remoteConnections = [],
  streams,
  streamsLoading = false,
  onSelectStream,
  onOpenSource,
  onNewStream,
  onQuickStream,
  creatingStream = false,
  sidebarOpen,
  onRegisterRepository,
}: HomeProps) {
  const head = useScrolledHead();
  const {
    repository,
    search,
    signal,
    delivery,
    checks,
    review,
    prFact,
    author,
    responsible,
    sort,
    history,
    historyFrom,
    historyTo,
    prState,
    lifecycle,
  } = state;
  const set =
    <K extends keyof OverviewState>(key: K) =>
    (value: OverviewState[K]) => {
      setRetained([]);
      onStateChange({ ...state, [key]: value });
    };
  // The clock the Archived time frame reads. It moves on at local midnight, so
  // Today follows the calendar, and whenever the time frame changes.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const midnight = new Date(startOfDay(now)).setDate(new Date(now).getDate() + 1);
    const timer = setTimeout(() => {
      setNow(Date.now());
    }, midnight - now);
    return () => {
      clearTimeout(timer);
    };
  }, [now]);
  const [retained, setRetained] = useState<AttentionPlacement[]>([]);
  /** The stream under the pointer, in the graph or the list, synced without re-rendering Home. */
  const [linked] = useState(createLinkedStream);
  useEffect(() => {
    if (mode !== "inbox") linked.set(null);
  }, [mode, linked]);
  const overviewRef = useRef<HTMLDivElement>(null);
  const liveRetained = useMemo(
    () =>
      retained.filter((placement) =>
        streams.some(
          (summary) =>
            summary.stream.id === placement.id && attentionActivity(summary) === placement.activity,
        ),
      ),
    [retained, streams],
  );
  if (liveRetained.length !== retained.length) setRetained(liveRetained);
  const repoKeyById = useMemo(
    () =>
      new Map(
        repositories.map((view) => [view.repository.id, repositoryWeaveKey(view.repository)]),
      ),
    [repositories],
  );
  const repoNameById = useMemo(
    () =>
      new Map(repositories.map((view) => [view.repository.id, repositoryName(view.repository)])),
    [repositories],
  );
  const repositoryOptions = useMemo(() => {
    const seen = new Map<string, string>();
    for (const view of repositories) {
      const key = repositoryWeaveKey(view.repository);
      if (!seen.has(key)) seen.set(key, repositoryName(view.repository));
    }
    return [...seen.entries()]
      .sort((a, b) => a[1].localeCompare(b[1]))
      .map(([value, label]) => ({ value, label }));
  }, [repositories]);
  const scoped = useMemo(
    () =>
      streams.filter((s) => {
        if (repository === "all") return true;
        const id = s.stream.repositoryId;
        if (id === null) return false;
        return id === repository || repoKeyById.get(id) === repository;
      }),
    [streams, repository, repoKeyById],
  );
  const { inbox, snoozed, done, prs, team, groups } = useMemo(() => {
    const query = search.trim().toLowerCase();
    const commonMatching = scoped.filter((s) => {
      const pr = s.status.pullRequest;
      return (
        `${s.stream.title} ${s.stream.intent} ${pr?.number ?? ""}`.toLowerCase().includes(query) &&
        (signal === "all" ||
          (signal === "unread" ? s.status.unreadSources.length > 0 : s.status.group === signal)) &&
        (checks === "all" || pr?.checks.state === checks) &&
        (author === "all" ||
          (author === "you" ? pr?.viewerIsAuthor === true : pr?.author === author)) &&
        (prFact === "all" ||
          (prFact === "conflicts"
            ? pr?.mergeable === "conflicting"
            : pr !== null && pr.basePullRequest !== null)) &&
        (review === "all" ||
          (review === "you"
            ? s.status.pendingActions.some((a) => a.rule === "pr_review_requested_from_you")
            : review.startsWith("reviewer:")
              ? pr?.reviewRequestedFrom.includes(review.slice(9))
              : review === "requested"
                ? (pr?.reviewRequestedFrom.length ?? 0) > 0
                : pr?.reviewDecision === review)) &&
        (responsible === "all" ||
          s.status.pendingActions.some((a) => a.responsible.kind === responsible))
      );
    });
    const matching = commonMatching.filter((s) =>
      delivery === "all"
        ? true
        : delivery === "no_pr"
          ? s.status.pullRequest === null
          : delivery === "has_pr"
            ? s.status.pullRequest !== null
            : s.status.delivery === delivery,
    );
    const compare = (a: StreamSummary, b: StreamSummary) =>
      (sort === "title"
        ? a.stream.title.localeCompare(b.stream.title)
        : sort === "updated"
          ? b.lastActivityAt - a.lastActivityAt
          : mode === "snoozed"
            ? timedWake(a.status.snooze) - timedWake(b.status.snooze)
            : mode === "done"
              ? (b.status.lifecycle.changedAt ?? 0) - (a.status.lifecycle.changedAt ?? 0)
              : overviewOrder(a, b)) || a.stream.id.localeCompare(b.stream.id);
    const matchingIds = new Set(matching.map((s) => s.stream.id));
    const classified = attentionGroups.map((group) => ({
      ...group,
      roots: group.roots
        .filter((node) => matchingIds.has(node.summary.stream.id))
        .sort((a, b) => compare(a.summary, b.summary)),
    }));
    const placed = liveRetained.reduce(
      (currentGroups, placement) => placeAttentionGroups(matching, currentGroups, placement),
      classified,
    );
    const inboxList = placed.flatMap((group) => group.roots.map((node) => node.summary));
    const snoozedList = matching
      .filter(
        (s) =>
          s.status.involvement === "yours" &&
          s.status.snooze.effective !== null &&
          s.status.lifecycle.state === "open",
      )
      .sort(compare);
    const archived = { history, from: historyFrom, to: historyTo };
    const doneList = doneStreams(matching, archivedWindow(archived, now)).sort(compare);
    const prsList = hasPrStreams(commonMatching, prState, lifecycle).sort(compare);
    const teamList = matching
      .filter(
        (s) =>
          s.status.involvement === "team" &&
          (s.status.lifecycle.state === "open" ||
            (s.status.recentlyFinished &&
              s.status.pullRequest !== null &&
              s.status.pullRequest.state !== "open")),
      )
      .sort(compare);
    const groupList =
      mode === "inbox"
        ? placed.map((group) => ({
            value: group.key,
            label: group.label,
            rows: group.roots.map((node) => node.summary),
          }))
        : mode === "pr"
          ? (["ready_to_merge", "in_review", "draft", "merged", "closed_without_merge"] as const)
              .map((phase) => ({
                value: phase,
                label: DELIVERY_LABEL[phase],
                rows: prsList.filter((s) => s.status.delivery === phase),
              }))
              .filter((group) => group.rows.length > 0)
          : [
              {
                value: mode,
                label:
                  mode === "team"
                    ? "Team"
                    : mode === "snoozed"
                      ? "Snoozed"
                      : `Archived · ${archivedWindowLabel(archived)}`,
                rows: mode === "team" ? teamList : mode === "snoozed" ? snoozedList : doneList,
              },
            ];
    return {
      inbox: inboxList,
      snoozed: snoozedList,
      done: doneList,
      prs: prsList,
      team: teamList,
      groups: groupList,
    };
  }, [
    scoped,
    search,
    signal,
    checks,
    author,
    prFact,
    review,
    responsible,
    delivery,
    sort,
    mode,
    attentionGroups,
    liveRetained,
    history,
    historyFrom,
    historyTo,
    now,
    prState,
    lifecycle,
  ]);
  const hasOverview = streams.length > 0 || streamsLoading;
  const nextMoveKey = useMemo(() => {
    if (!hasOverview || mode === "team") return mode;
    const labels = new Set<string>();
    for (const group of groups) {
      for (const summary of group.rows) {
        const label = nextMoveLabel(summary, mode, localDeviceId, remoteConnections);
        if (label !== "") labels.add(label);
      }
    }
    return `${mode}\0${[...labels].sort().join("\0")}`;
  }, [hasOverview, mode, groups, localDeviceId, remoteConnections]);
  const remeasureNextMoveWidth = useSharedNextMoveWidth(overviewRef, hasOverview, nextMoveKey);
  const filterMeta = useMemo<
    Record<
      OverviewFilterKey,
      { label: string; ariaLabel: string; anyLabel: string; options: readonly SelectOption[] }
    >
  >(
    () => ({
      signal: {
        label: "Attention",
        ariaLabel: "Attention filter",
        anyLabel: "Attention: Any",
        options: [{ value: "unread", label: "Unread" }, ...INBOX_GROUPS],
      },
      delivery: {
        label: "Delivery",
        ariaLabel: "Delivery filter",
        anyLabel: "Delivery: Any",
        options: [
          { value: "has_pr", label: "Has PR" },
          { value: "no_pr", label: "No PR" },
          ...Object.entries(DELIVERY_LABEL).map(([value, label]) => ({ value, label })),
        ],
      },
      review: {
        label: "Review",
        ariaLabel: "Review filter",
        anyLabel: "Review: Any",
        options: [
          { value: "requested", label: "Requested" },
          { value: "you", label: "Requested from you" },
          ...[...new Set(scoped.flatMap((s) => s.status.pullRequest?.reviewRequestedFrom ?? []))]
            .sort()
            .map((login) => ({ value: `reviewer:${login}`, label: login })),
          { value: "approved", label: "Approved" },
          { value: "changes_requested", label: "Changes requested" },
        ],
      },
      checks: {
        label: "Checks",
        ariaLabel: "Checks filter",
        anyLabel: "Checks: Any",
        options: [
          { value: "failing", label: "Failing" },
          { value: "pending", label: "Running" },
          { value: "passing", label: "Passing" },
          { value: "none", label: "None" },
        ],
      },
      prFact: {
        label: "PR facts",
        ariaLabel: "PR facts filter",
        anyLabel: "PR facts: Any",
        options: [
          { value: "conflicts", label: "Conflicts" },
          { value: "stack", label: "Stack dependency" },
        ],
      },
      author: {
        label: "Author",
        ariaLabel: "Author filter",
        anyLabel: "Author: Any",
        options: [
          { value: "you", label: "You" },
          ...[
            ...new Set(
              scoped.flatMap((s) =>
                s.status.pullRequest?.author ? [s.status.pullRequest.author] : [],
              ),
            ),
          ]
            .sort()
            .map((login) => ({ value: login, label: login })),
        ],
      },
      responsible: {
        label: "Responsible",
        ariaLabel: "Responsibility filter",
        anyLabel: "Responsible: Any",
        options: [
          { value: "you", label: "You" },
          { value: "reviewers", label: "Reviewers" },
          { value: "external", label: "External process" },
        ],
      },
    }),
    [scoped],
  );
  if (!hasOverview) {
    return (
      <>
        {chrome !== null && (
          <div className="welcome-chrome" data-tauri-drag-region>
            {chrome}
          </div>
        )}
        <Welcome
          repositories={localRepositories ?? repositories}
          onRegisterRepository={onRegisterRepository}
          onNewStream={() => {
            onNewStream();
          }}
          creatingStream={creatingStream}
        />
      </>
    );
  }
  const secondaryKeys = popoverFilterKeys(mode);
  const activeSecondary = activePopoverFilters(state, mode);

  return (
    <div className="main-content overview" ref={overviewRef}>
      {/* The title, then the scope and search filling the row, then New stream
          while the sidebar (which has its own) is hidden. */}
      <div ref={head} className="sticky-head">
        <header className="stream-header overview-header" data-tauri-drag-region>
          <div className="page-title-with-chrome">
            {chrome}
            <h1 className="stream-title">Overview</h1>
          </div>
          <div className="overview-filters">
            <Select
              size="large"
              label="Repository scope"
              value={repository}
              onChange={set("repository")}
              options={[{ value: "all", label: "All repositories" }, ...repositoryOptions]}
            />
            <TextInput
              type="search"
              label="Search streams"
              placeholder="Search streams…"
              value={search}
              onChange={set("search")}
              size="large"
              fill
            />
          </div>
          {!sidebarOpen && (
            <NewStreamButton
              creating={creatingStream}
              remoteMachines={remoteConnections
                .filter((conn) => conn.state.state === "connected")
                .map((conn) => ({ deviceId: conn.deviceId, name: conn.name }))}
              {...(onQuickStream === undefined ? {} : { onQuickStream })}
              onClick={onNewStream}
            />
          )}
        </header>
        <OverviewTabs
          mode={mode}
          onChange={(m) => {
            setRetained([]);
            onModeChange(m);
          }}
          counts={{
            inbox: inbox.filter((s) => s.status.group === "needs_you").length,
            pr: prs.length,
            team: team.length,
            snoozed: snoozed.length,
            done: done.length,
          }}
        />
      </div>
      {mode === "inbox" && (
        <LiveGraph streams={scoped} onSelectStream={onSelectStream} linked={linked} />
      )}
      <div className="overview-toolbar">
        <div className="overview-toolbar-filters">
          {mode === "pr" && (
            <>
              <Select
                label="PR state filter"
                value={prState}
                onChange={set("prState")}
                options={[
                  { value: "open", label: "Open PRs" },
                  { value: "merged", label: "Merged PRs" },
                  { value: "closed", label: "Closed without merge" },
                  { value: "all", label: "All PR states" },
                ]}
              />
              <Select
                label="Lifecycle filter"
                value={lifecycle}
                onChange={set("lifecycle")}
                options={[
                  { value: "all", label: "All streams" },
                  { value: "open", label: "Open streams" },
                  { value: "unsnoozed", label: "Open, unsnoozed" },
                  { value: "snoozed", label: "Snoozed streams" },
                  { value: "done", label: "Archived streams" },
                ]}
              />
            </>
          )}
          {mode === "inbox" && (
            <Select
              label={filterMeta.signal.ariaLabel}
              value={signal}
              onChange={set("signal")}
              options={[
                { value: "all", label: filterMeta.signal.anyLabel },
                ...filterMeta.signal.options,
              ]}
            />
          )}
          {(mode === "inbox" || mode === "team" || mode === "snoozed") && (
            <Select
              label={filterMeta.delivery.ariaLabel}
              value={delivery}
              onChange={set("delivery")}
              options={[
                { value: "all", label: filterMeta.delivery.anyLabel },
                ...filterMeta.delivery.options,
              ]}
            />
          )}
          {mode === "done" && (
            <Select
              label="Archived history"
              value={history}
              onChange={(value) => {
                setRetained([]);
                const now = Date.now();
                setNow(now);
                // A new custom range starts as the last 30 days, ready to adjust.
                const fresh = value === "custom" && historyFrom === "" && historyTo === "";
                onStateChange({
                  ...state,
                  history: value,
                  ...(fresh && {
                    historyFrom: dateInputValue(now - 30 * 86_400_000),
                    historyTo: dateInputValue(now),
                  }),
                });
              }}
              options={ARCHIVED_HISTORY_OPTIONS}
            />
          )}
          {mode === "done" && history === "custom" && (
            <div className="overview-date-range">
              <TextInput
                label="Closed from"
                type="date"
                size="standard"
                value={historyFrom}
                {...(historyTo === "" ? {} : { max: historyTo })}
                onChange={set("historyFrom")}
              />
              <span aria-hidden="true">–</span>
              <TextInput
                label="Closed to"
                type="date"
                size="standard"
                value={historyTo}
                {...(historyFrom === "" ? {} : { min: historyFrom })}
                onChange={set("historyTo")}
              />
            </div>
          )}
          <OverviewFiltersPopover
            keys={secondaryKeys}
            activeCount={activeSecondary.length}
            state={state}
            meta={filterMeta}
            onChange={(key, value) => {
              set(key)(value);
            }}
            onReset={() => {
              setRetained([]);
              onStateChange(resetPopoverFilters(state, mode));
            }}
          />
        </div>
        <div className="overview-toolbar-sort">
          <Select
            label="Sort streams"
            selectionPrefix="Sort: "
            value={sort}
            onChange={set("sort")}
            options={[
              { value: "priority", label: "Priority" },
              { value: "updated", label: "Updated" },
              { value: "title", label: "Title" },
            ]}
          />
        </div>
      </div>
      {activeSecondary.length > 0 && (
        <div className="overview-active-filters" aria-label="Active filters">
          {activeSecondary.map(({ key, value }) => {
            const facet = filterMeta[key];
            const optionLabel =
              facet.options.find((option) => option.value === value)?.label ?? value;
            return (
              <span key={key} className="overview-filter-chip">
                <span className="overview-filter-chip-label">{facet.label}:</span>
                <span>{optionLabel}</span>
                <button
                  type="button"
                  className="overview-filter-chip-remove"
                  aria-label={`Remove ${facet.label}: ${optionLabel} filter`}
                  onClick={() => {
                    set(key)("all");
                  }}
                >
                  <CloseIcon />
                </button>
              </span>
            );
          })}
          <Button
            variant="link"
            className="overview-context"
            onClick={() => {
              setRetained([]);
              onStateChange(resetPopoverFilters(state, mode));
            }}
          >
            Clear filters
          </Button>
        </div>
      )}
      {mode === "pr" && groups.length === 0 && (
        <EmptyState title="No matching streams with pull requests." />
      )}
      {mode === "team" ? (
        <OverviewPulls
          streams={team}
          teamOnly
          localDeviceId={localDeviceId}
          remoteConnections={remoteConnections}
          onSelectStream={onSelectStream}
        />
      ) : (
        groups.map((group) => (
          <div className="overview-card" key={group.value}>
            <StreamSection title={`${group.label} · ${String(group.rows.length)}`}>
              {group.rows.length === 0 ? (
                <EmptyState title="No matching streams." className="p-4" />
              ) : (
                <OverviewTable
                  mode={mode}
                  sections={
                    mode === "inbox" && group.value === "attention-waiting"
                      ? waitingSections(group.rows)
                      : [{ key: "all", label: null, rows: group.rows }]
                  }
                  streams={streams}
                  repoNameById={repoNameById}
                  localDeviceId={localDeviceId}
                  remoteConnections={remoteConnections}
                  onSelectStream={onSelectStream}
                  onOpenSource={onOpenSource}
                  linked={mode === "inbox" ? linked : undefined}
                  onLayoutChange={remeasureNextMoveWidth}
                  onRead={(summary) => {
                    if (mode !== "inbox") return;
                    const placement = {
                      id: summary.stream.id,
                      group: group.value,
                      index: group.rows.findIndex((s) => s.stream.id === summary.stream.id),
                      activity: attentionActivity(summary),
                    };
                    setRetained((current) => [
                      ...current.filter((p) => p.id !== placement.id),
                      placement,
                    ]);
                  }}
                />
              )}
            </StreamSection>
          </div>
        ))
      )}
      <p className="overview-context">⌘J next in inbox · Counts are streams</p>
    </div>
  );
}

function OverviewTabs({
  mode,
  onChange,
  counts,
}: {
  mode: Mode;
  onChange: (mode: Mode) => void;
  counts: Record<Mode, number>;
}) {
  return (
    <Tabs<Mode>
      className="full-bleed-line"
      label="Overview modes"
      size="page"
      value={mode}
      onChange={onChange}
      items={[
        {
          value: "inbox",
          label: "Inbox",
          badge: <Chip>{counts.inbox}</Chip>,
        },
        {
          value: "pr",
          label: "Has PR",
          badge: <Chip>{counts.pr}</Chip>,
        },
        { value: "team", label: "Team", badge: <Chip>{counts.team}</Chip> },
        { value: "snoozed", label: "Snoozed", badge: <Chip>{counts.snoozed}</Chip> },
        { value: "done", label: "Archived", badge: <Chip>{counts.done}</Chip> },
      ]}
    />
  );
}

/** Text rendered inside `.overview-next-content`, used to detect width-affecting changes. */
function nextMoveLabel(
  summary: StreamSummary,
  mode: Mode,
  localDeviceId: DeviceId | undefined,
  remoteConnections: readonly RemoteHostConnectionStatus[],
): string {
  const offlineDevice = offlineDeviceName(summary, localDeviceId, remoteConnections);
  if (offlineDevice !== null) return `${offlineDevice} is offline`;
  if (mode === "snoozed") return wakesText(summary.status.snooze, summary.stream.id);
  if (mode === "done") return "Reactivate";
  const next = nextMoveOf(summary);
  if (next !== null) return next;
  return summary.status.execution
    .filter((s) => s.state === "working" || s.state === "starting")
    .map((s) => `${SESSION_PROVIDERS[s.provider].name} is working`)
    .join(", ");
}

function measureNextMoveWidth(root: HTMLElement | null) {
  if (root === null) return;
  let widest = 0;
  for (const element of root.querySelectorAll(".overview-table .overview-next-content")) {
    widest = Math.max(widest, element.scrollWidth);
  }
  const tableWidth = root.querySelector(".overview-table")?.clientWidth ?? 0;
  const fitted = Math.ceil(widest) + 28;
  const capped = tableWidth > 0 ? Math.min(fitted, Math.floor(tableWidth * 0.4)) : fitted;
  const value = widest > 0 ? `${String(capped)}px` : "";
  if (root.style.getPropertyValue("--overview-next-width") !== value)
    root.style.setProperty("--overview-next-width", value);
}

/**
 * Sizes the Next move column to its widest entry across every group table, so
 * the columns line up from table to table, capped at 40% so Stream keeps room.
 * The cap is applied here because a fixed-layout table ignores a CSS width
 * that mixes pixels and percentages.
 */
function useSharedNextMoveWidth(
  ref: RefObject<HTMLElement | null>,
  active: boolean,
  contentKey: string,
): () => void {
  const remeasure = useCallback(() => {
    measureNextMoveWidth(ref.current);
  }, [ref]);

  useLayoutEffect(() => {
    if (!active) return;
    measureNextMoveWidth(ref.current);
  }, [ref, active, contentKey]);

  useEffect(() => {
    if (!active) return;
    const root = ref.current;
    if (root === null) return;
    let cancelled = false;
    let lastWidth = root.clientWidth;
    // Re-measure once web fonts load; jsdom has no FontFaceSet.
    if ("fonts" in document) {
      void document.fonts.ready.then(() => {
        if (!cancelled) measureNextMoveWidth(ref.current);
      });
    }
    // The cap follows the table's width, which also changes when the sidebar or
    // Oracle dock opens, closes, or is dragged. jsdom has no ResizeObserver.
    if (typeof ResizeObserver === "undefined") {
      return () => {
        cancelled = true;
      };
    }
    const observer = new ResizeObserver((entries) => {
      const entry = entries[entries.length - 1];
      const width =
        entry !== undefined && entry.contentRect.width > 0
          ? Math.round(entry.contentRect.width)
          : root.clientWidth;
      if (width === lastWidth) return;
      lastWidth = width;
      measureNextMoveWidth(root);
    });
    observer.observe(root);
    return () => {
      cancelled = true;
      observer.disconnect();
    };
  }, [ref, active]);

  return remeasure;
}

/** Shared row anatomy for attention and delivery phase groups. */
function OverviewTable({
  mode,
  sections,
  streams,
  repoNameById,
  localDeviceId,
  remoteConnections,
  onSelectStream,
  onOpenSource,
  linked,
  onLayoutChange,
  onRead,
}: Pick<HomeProps, "streams" | "onSelectStream" | "onOpenSource"> & {
  mode: Mode;
  /** Row groups sharing one header and column layout; a labelled group gets a heading row. */
  sections: readonly { key: string; label: string | null; rows: readonly StreamSummary[] }[];
  repoNameById: ReadonlyMap<RepositoryId, string>;
  /** Shared hover link with Happening now, updated directly on rows without re-rendering. */
  linked?: LinkedStream | undefined;
  /** Called synchronously when folding changes the visible Next move entries. */
  onLayoutChange?: (() => void) | undefined;
  localDeviceId: DeviceId | undefined;
  remoteConnections: readonly RemoteHostConnectionStatus[];
  onRead: (summary: StreamSummary) => void;
}) {
  const dispatch = useDispatch();
  const settings = useSettings();
  const tableRef = useRef<HTMLTableElement>(null);
  const rowsByIdRef = useRef<Map<string, HTMLTableRowElement>>(new Map());
  const markedRowRef = useRef<HTMLTableRowElement | null>(null);
  // Waiting sections folded from their heading, remembered across visits.
  const [folded, setFolded] = useState(storedCollapsedWaiting);
  const didMountFoldRef = useRef(false);
  useEffect(() => {
    storeCollapsedWaiting(folded);
  }, [folded]);
  useLayoutEffect(() => {
    if (!didMountFoldRef.current) {
      didMountFoldRef.current = true;
      return;
    }
    onLayoutChange?.();
  }, [folded, onLayoutChange]);
  const applyLinked = useCallback((id: string | null) => {
    const previous = markedRowRef.current;
    const next = id === null ? null : (rowsByIdRef.current.get(id) ?? null);
    if (previous !== null && previous !== next) previous.classList.remove("overview-linked");
    if (next !== null) next.classList.add("overview-linked");
    markedRowRef.current = next;
  }, []);
  useLayoutEffect(() => {
    const map = rowsByIdRef.current;
    map.clear();
    const table = tableRef.current;
    if (table !== null) {
      for (const row of table.querySelectorAll<HTMLTableRowElement>("tr[data-stream-id]")) {
        const id = row.dataset["streamId"];
        if (id !== undefined) map.set(id, row);
      }
    }
    applyLinked(linked?.get() ?? null);
  });
  useEffect(() => {
    if (linked === undefined) {
      applyLinked(null);
      return;
    }
    applyLinked(linked.get());
    const unsubscribe = linked.subscribe(applyLinked);
    return () => {
      unsubscribe();
      applyLinked(null);
    };
  }, [linked, applyLinked]);
  const toggleFolded = (key: string) => {
    setFolded((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };
  const streamsById = useMemo(
    () => new Map(streams.map((summary) => [summary.stream.id, summary])),
    [streams],
  );
  const changeAttention = (id: StreamId) => {
    dispatch.mutate({ type: "set_attention", streamId: id, change: { state: "active" } });
  };
  const markRead = useMutation({
    mutationFn: async (summary: StreamSummary) => {
      const unread = summary.status.unreadSources;
      if (unread.length > 0 && summary.status.group === "needs_you") onRead(summary);
      const remoteDeviceId = remoteDeviceIdOf(summary.deviceId, localDeviceId);
      const latest =
        unread.length === 0
          ? latestReadSource(
              (
                await (remoteDeviceId === undefined
                  ? backend.streamDetail(summary.stream.id)
                  : backend.streamDetail(summary.stream.id, remoteDeviceId))
              ).readSources,
            )
          : undefined;
      const sources = unread.length > 0 ? unread : latest ? [latest] : [];
      if (sources.length === 0)
        throw new Error("This stream has no output or updates to mark unread.");
      await dispatch.mutateAsync({
        type: "set_sources_read",
        streamId: summary.stream.id,
        sources,
        read: unread.length > 0,
      });
    },
  });

  return (
    <>
      {(dispatch.isError || markRead.isError) && (
        <ErrorNotice error={apiErrorOf(markRead.error ?? dispatch.error)} />
      )}
      <div className="overview-table-wrap">
        <table className="overview-table" ref={tableRef}>
          <thead>
            <tr>
              <th>Stream</th>
              <th>{mode === "snoozed" ? "Wakes" : mode === "done" ? "Closed as" : "Next move"}</th>
              <th>Delivery</th>
              <th className="overview-updated">
                {mode === "done" ? "Closed" : mode === "snoozed" ? "Snoozed" : "Updated"}
              </th>
              <th>
                <span className="sr-only">Actions</span>
              </th>
            </tr>
          </thead>
          {sections.map((section) => {
            const isFolded = section.label !== null && folded.has(section.key);
            return (
              <tbody key={section.key}>
                {section.label !== null && (
                  <tr className="overview-subsection">
                    <th colSpan={5} scope="rowgroup">
                      <button
                        type="button"
                        className="overview-subsection-toggle"
                        aria-expanded={!isFolded}
                        onClick={() => {
                          toggleFolded(section.key);
                        }}
                      >
                        <ChevronIcon
                          className={
                            isFolded
                              ? "stream-group-chevron"
                              : "stream-group-chevron stream-group-chevron-open"
                          }
                        />
                        {/* Set like the group's own title above it. */}
                        <span className="detail-section-title">
                          {section.label} · {section.rows.length}
                        </span>
                      </button>
                    </th>
                  </tr>
                )}
                {(isFolded ? [] : section.rows).map((summary) => {
                  const { stream, status } = summary;
                  const deviceLabel = streamDeviceLabel(summary, localDeviceId, remoteConnections);
                  const offlineDevice = offlineDeviceName(
                    summary,
                    localDeviceId,
                    remoteConnections,
                  );
                  const offline = offlineDevice !== null;
                  const offlineLabel = offline ? `${offlineDevice} is offline` : null;
                  const unread = !offline && status.unreadSources.length > 0;
                  const snooze = status.snooze.effective;
                  const parent =
                    stream.parentId === null ? undefined : streamsById.get(stream.parentId);
                  const repoLabel =
                    stream.repositoryId === null
                      ? "No repository"
                      : (repoNameById.get(stream.repositoryId) ?? "No repository");
                  const place = `${parent ? `${parent.stream.title} › ` : ""}${repoLabel}`;
                  const next = offline ? null : nextMoveOf(summary);
                  const wakes = mode === "snoozed" ? wakesText(status.snooze, stream.id) : "";
                  const working = offline
                    ? ""
                    : status.execution
                        .filter((s) => s.state === "working" || s.state === "starting")
                        .map((s) => `${SESSION_PROVIDERS[s.provider].name} is working`)
                        .join(", ");
                  const timestamp =
                    mode === "done"
                      ? status.lifecycle.changedAt
                      : mode === "snoozed"
                        ? (snooze?.snoozedAt ?? null)
                        : summary.lastActivityAt;
                  return (
                    <tr
                      key={stream.id}
                      data-stream-id={stream.id}
                      onMouseEnter={
                        linked &&
                        (() => {
                          linked.set(stream.id);
                        })
                      }
                      onMouseLeave={
                        linked &&
                        (() => {
                          linked.clear(stream.id);
                        })
                      }
                      className={[
                        unread ? "overview-unread" : "overview-read",
                        offline && "overview-offline",
                      ]
                        .filter(Boolean)
                        .join(" ")}
                    >
                      <td>
                        <div className="overview-title">
                          <span className="overview-marker">
                            {!offline && mode === "inbox" && status.group === "needs_you" ? (
                              <StatusDot tone="warning" pulse={isAwaitingInput(status)} />
                            ) : (
                              unread && <span className="overview-unread-dot" aria-hidden="true" />
                            )}
                            {/* Spoken on every unread row, including Needs you, where the warning dot takes the marker. */}
                            {unread && <span className="sr-only">Unread</span>}
                          </span>
                          <button
                            type="button"
                            title={
                              stream.note === null
                                ? stream.title
                                : `${stream.title}\n${stream.note.text}`
                            }
                            onClick={() => {
                              onSelectStream(stream.id);
                            }}
                          >
                            <span className="overview-line">{stream.title}</span>
                          </button>
                          {deviceLabel !== null && (
                            <Chip
                              className="overview-device"
                              title={offlineLabel ?? `On ${deviceLabel}`}
                            >
                              {deviceLabel}
                            </Chip>
                          )}
                          {stream.note !== null && <NoteIcon />}
                          {status.lifecycle.state === "done" && <Badge>Archived</Badge>}
                          {mode === "pr" &&
                            status.lifecycle.state === "open" &&
                            snooze !== null && <Badge>Snoozed</Badge>}
                        </div>
                        <div className="overview-context overview-line" title={place}>
                          {place}
                        </div>
                      </td>
                      <td>
                        {offlineLabel !== null ? (
                          <div
                            className="overview-context overview-line overview-next-content overview-offline-note"
                            title={offlineLabel}
                          >
                            {offlineLabel}
                          </div>
                        ) : mode === "snoozed" ? (
                          <div className="overview-line overview-next-content" title={wakes}>
                            {wakes}
                          </div>
                        ) : mode === "done" ? (
                          <Button
                            variant="link"
                            className="overview-next-content"
                            onClick={() => {
                              changeAttention(stream.id);
                            }}
                          >
                            Reactivate
                          </Button>
                        ) : next !== null ? (
                          <Button
                            variant="link"
                            title={next}
                            onClick={() => {
                              onOpenSource(summary);
                            }}
                          >
                            <span className="overview-line overview-next-content">{next}</span>
                          </Button>
                        ) : working !== "" ? (
                          <div
                            className="overview-context overview-line overview-next-content"
                            title={working}
                          >
                            {working}
                          </div>
                        ) : null}
                      </td>
                      <td>
                        <OverviewDelivery summary={summary} />
                      </td>
                      <td
                        className="overview-context overview-updated"
                        title={timestamp === null ? "Time not recorded" : absoluteDate(timestamp)}
                      >
                        {timestamp === null ? "Unknown" : relativeTime(timestamp)}
                      </td>
                      <td>
                        <Menu
                          label={`Actions for ${stream.title}`}
                          icon={<span>…</span>}
                          variant="ghost"
                          align="end"
                          disabled={dispatch.isPending || markRead.isPending}
                          loading={markRead.isPending && markRead.variables.stream.id === stream.id}
                          items={[
                            ...(snooze === null
                              ? []
                              : [
                                  {
                                    label:
                                      snooze.source.id === stream.id
                                        ? "Wake now"
                                        : `Wake ${snooze.source.title}`,
                                    onSelect: () => {
                                      changeAttention(snooze.source.id);
                                    },
                                  },
                                ]),
                            ...(unread
                              ? [
                                  {
                                    label: "Open unread output",
                                    onSelect: () => {
                                      onOpenSource(summary, true);
                                    },
                                  },
                                ]
                              : []),
                            {
                              label: unread ? "Mark read" : "Mark unread",
                              onSelect: () => {
                                markRead.mutate(summary);
                              },
                            },
                            {
                              label:
                                status.involvement === "team" ? "Move to Inbox" : "Move to Team",
                              onSelect: () => {
                                dispatch.mutate({
                                  type: "set_involvement",
                                  streamId: stream.id,
                                  involvement: status.involvement === "team" ? "yours" : "team",
                                });
                              },
                            },
                            ...(status.involvementOverride === null
                              ? []
                              : [
                                  {
                                    label: "Use automatic involvement",
                                    onSelect: () => {
                                      dispatch.mutate({
                                        type: "set_involvement",
                                        streamId: stream.id,
                                        involvement: null,
                                      });
                                    },
                                  },
                                ]),
                            ...(status.lifecycle.state === "open"
                              ? [
                                  { type: "heading" as const, label: "Snooze" },
                                  ...snoozeItems(
                                    settings.data?.snoozeMorningHour ?? 8,
                                    (until) => {
                                      dispatch.mutate({
                                        type: "set_attention",
                                        streamId: stream.id,
                                        change: { state: "snoozed", until, scope: null },
                                      });
                                    },
                                    "Until new activity",
                                  ),
                                ]
                              : []),
                          ]}
                        />
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            );
          })}
        </table>
      </div>
    </>
  );
}

/** Shared delivery cell for Overview modes. */
function OverviewDelivery({ summary }: { summary: StreamSummary }) {
  const { pullRequest: pr, delivery, descendants } = summary.status;
  const state =
    delivery === null ? null : (
      <Badge
        tone={pr === null ? "neutral" : deliveryTone(delivery)}
        title={DELIVERY_LABEL[delivery]}
        className="overview-delivery-state"
      >
        <span className="truncate">{DELIVERY_LABEL[delivery]}</span>
      </Badge>
    );
  if (pr === null) {
    if (state !== null) return <div className="overview-delivery">{state}</div>;
    if (descendants.work.total === 0) return null;
    const progress = `${String(descendants.work.done)}/${String(descendants.work.total)} sub-streams done`;
    return (
      <div className="overview-line" title={progress}>
        {progress}
      </div>
    );
  }
  const additions = pr.additions > 0 || pr.deletions === 0 ? `+${String(pr.additions)}` : "";
  const deletions = pr.deletions > 0 ? `−${String(pr.deletions)}` : "";
  const diff = `${additions} ${deletions}`.trim();
  const facts = [
    diff,
    pr.checks.failed > 0
      ? `${String(pr.checks.failed)} ${pr.checks.failed === 1 ? "check" : "checks"} failing`
      : null,
    pr.mergeable === "conflicting" ? "Conflicts" : null,
    pr.basePullRequest !== null
      ? `Builds on #${String(pr.basePullRequest)}${pr.basePullRequestState === "closed" ? " · Base PR closed without merge" : ""}`
      : null,
    pr.unresolvedThreads > pr.fixedThreads
      ? `${String(pr.unresolvedThreads - pr.fixedThreads)} open comments`
      : null,
    pr.fixedThreads > 0 ? `${String(pr.fixedThreads)} fixed, awaiting re-review` : null,
    pr.reviewDecision === "changes_requested"
      ? `Changes requested${pr.changesRequestedBy.length > 0 ? ` by ${pr.changesRequestedBy.join(", ")}` : ""}`
      : null,
    summary.status.pendingActions.some((a) => a.rule === "pr_review_requested_from_you")
      ? "Your review requested"
      : null,
    pr.reviewRequestedFrom.length > 0
      ? `Review: ${pr.reviewRequestedFrom.join(", ")}`
      : pr.state === "open" &&
          delivery !== "draft" &&
          (pr.reviewDecision === null || pr.reviewDecision === "review_required")
        ? "Review not requested"
        : null,
    pr.reviewDecision === "approved"
      ? `Approved${pr.approvedBy.length > 0 ? ` by ${pr.approvedBy.join(", ")}` : ""}`
      : null,
    pr.checks.pending > 0
      ? "Checks running"
      : pr.checks.state === "passing"
        ? "Checks passing"
        : pr.checks.state === "none"
          ? "No checks"
          : null,
    pr.autoMerge ? "Auto-merge on" : null,
  ].filter((fact) => fact !== null);
  const title = [
    `${pr.repo.owner}/${pr.repo.name} #${String(pr.number)} by ${pr.viewerIsAuthor ? "you" : (pr.author ?? "unknown author")}`,
    ...facts,
    `Checked ${relativeTime(pr.fetchedAt)}`,
  ].join("\n");
  return (
    <div className="overview-delivery" title={diff}>
      <Button variant="link" title={title} onClick={() => void backend.openUrl(pr.url)}>
        #{pr.number}
      </Button>
      {state}
      <span className="diff-stat">
        {additions && <span className="diff-add">{additions}</span>}
        {additions && deletions && " "}
        {deletions && <span className="diff-delete">{deletions}</span>}
      </span>
    </div>
  );
}

interface FilterFacetMeta {
  label: string;
  ariaLabel: string;
  anyLabel: string;
  options: readonly SelectOption[];
}

function OverviewFiltersPopover({
  keys,
  activeCount,
  state,
  meta,
  onChange,
  onReset,
}: {
  keys: readonly OverviewFilterKey[];
  activeCount: number;
  state: OverviewState;
  meta: Record<OverviewFilterKey, FilterFacetMeta>;
  onChange: (key: OverviewFilterKey, value: string) => void;
  onReset: () => void;
}) {
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  return (
    <Popover>
      {({ open }) => (
        <>
          <PopoverButton
            as={Button}
            ref={buttonRef}
            variant="outline"
            iconLeft={<FilterIcon />}
            className={activeCount > 0 ? "overview-filters-trigger-active" : ""}
          >
            Filters
            {activeCount > 0 && <Chip tone="accent">{activeCount}</Chip>}
          </PopoverButton>
          <OverviewFiltersPopoverPanel
            buttonRef={buttonRef}
            panelRef={panelRef}
            open={open}
            keys={keys}
            activeCount={activeCount}
            state={state}
            meta={meta}
            onChange={onChange}
            onReset={onReset}
          />
        </>
      )}
    </Popover>
  );
}

function OverviewFiltersPopoverPanel({
  buttonRef,
  panelRef,
  open,
  keys,
  activeCount,
  state,
  meta,
  onChange,
  onReset,
}: {
  buttonRef: RefObject<HTMLButtonElement | null>;
  panelRef: RefObject<HTMLDivElement | null>;
  open: boolean;
  keys: readonly OverviewFilterKey[];
  activeCount: number;
  state: OverviewState;
  meta: Record<OverviewFilterKey, FilterFacetMeta>;
  onChange: (key: OverviewFilterKey, value: string) => void;
  onReset: () => void;
}) {
  useTopLayerPopover(buttonRef, panelRef, open, "start", 280);

  return (
    <PopoverPanel
      ref={panelRef}
      popover="manual"
      className="overview-filters-popover"
      style={{
        position: "fixed",
        margin: 0,
        maxWidth: "min(320px, calc(100vw - 16px))",
        maxHeight: "min(480px, calc(100vh - 16px))",
      }}
    >
      <div className="overview-filters-popover-head">
        <span>More filters</span>
        {activeCount > 0 && (
          <Button variant="link" className="overview-context" onClick={onReset}>
            Clear
          </Button>
        )}
      </div>
      <div className="overview-filters-popover-fields">
        {keys.map((key) => {
          const facet = meta[key];
          return (
            <div key={key} className="overview-filters-popover-row">
              <span className="overview-filters-popover-label">{facet.label}</span>
              <Select
                label={facet.ariaLabel}
                value={state[key]}
                onChange={(value) => {
                  onChange(key, value);
                }}
                options={[{ value: "all", label: "Any" }, ...facet.options]}
                fill
              />
            </div>
          );
        })}
      </div>
    </PopoverPanel>
  );
}
