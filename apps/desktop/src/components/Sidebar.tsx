import { useGlobalKeydown } from "../lib/useGlobalKeydown";
import { isEditableTarget, openDialog } from "../lib/keyboardTargets";
import { TextInput } from "./TextInput";
import { snoozeChoices } from "./AttentionMenu";
import {
  queryKeys,
  restoreChangeOf,
  useArchiveStreams,
  useAssistantName,
  useBatchDispatch,
  useDispatch,
  useSettings,
} from "../api/queries";
import { useQueryClient } from "@tanstack/react-query";
import { repositoryName } from "../lib/repository";
import type { Action } from "../bindings/Action";
import type { AttentionChange } from "../bindings/AttentionChange";
import { IconButton } from "./IconButton";
import { StreamTreeLabel } from "./StreamTreeLabel";
import { Badge } from "./Badge";
import { Chip } from "./Chip";
import { ArchiveStreamDialog } from "./ArchiveStreamDialog";
import { CustomSnoozeDialog } from "./CustomSnoozeDialog";
import { SubStreamsDialog } from "./SubStreamsDialog";
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MouseEvent,
  type ReactNode,
} from "react";
import { isNew, isUntouched, takeAppearance } from "../lib/newStream";
import { appear, slideAcross, snapshot, type Leaving } from "../lib/poof";
import { readStored, writeStored } from "../lib/storage";
import { askDingus } from "../lib/askDingus";

import { apiErrorOf } from "../api";
import type { DeviceId } from "../bindings/DeviceId";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { Involvement } from "../bindings/Involvement";
import type { StreamId } from "../bindings/StreamId";
import type { StreamSummary } from "../bindings/StreamSummary";
import { offlineDeviceName, remoteDeviceIdOf, streamDeviceLabel } from "../lib/devices";
import {
  buildSidebarAttentionGroups,
  buildForest,
  groupsInStage,
  inStage,
  stageOf,
  stageToReveal,
  needsAttention,
  stageClosure,
  toggleStageState,
  type Stage,
  placeAttentionGroups,
  attentionActivity,
  openDescendantsDeepestFirst,
  type AttentionPlacement,
  withTrains,
  type PullBranches,
  type StreamGroup,
  type TrainRow,
} from "../lib/tree";
import { EmptyState } from "./EmptyState";
import { ErrorNotice } from "./ErrorNotice";
import { overviewOrder, searchStreamStatus, waitingSectionsBy } from "../lib/overview";
import { Modal } from "./Modal";
import { NewStreamButton } from "./NewStreamButton";
import { Button } from "./Button";
import { SegmentedControl } from "./SegmentedControl";
import {
  ChartIcon,
  ChevronIcon,
  ClockIcon,
  FolderIcon,
  HomeIcon,
  LayersIcon,
  LightbulbIcon,
  PackageIcon,
  PlusIcon,
  SearchIcon,
  SettingsIcon,
  MoreIcon,
  WarningIcon,
} from "./Icons";

export type Grouping = "repository" | "attention";

const STAGES = [
  { stage: "planning", label: "Planning", icon: <LightbulbIcon /> },
  { stage: "delivery", label: "Delivery", icon: <PackageIcon /> },
] as const satisfies readonly { stage: Stage; label: string; icon: ReactNode }[];

const COLLAPSED_STAGES_KEY = "mergetray.collapsedStages";

function storedCollapsedStages(): ReadonlySet<Stage> {
  const stored = readStored(COLLAPSED_STAGES_KEY)?.split(",") ?? [];
  return new Set(STAGES.map(({ stage }) => stage).filter((stage) => stored.includes(stage)));
}

interface SidebarProps {
  repositories: RepositoryView[];
  streams: StreamSummary[];
  /** This machine's device ID, for labelling non-local streams and keeping Search local. */
  localDeviceId?: DeviceId;
  /** Live remote connection states, for dimmed offline rows. */
  remoteConnections?: readonly RemoteHostConnectionStatus[];
  grouping: Grouping;
  attentionGroups: StreamGroup[];
  onOrder: (order: StreamId[]) => void;
  onGrouping: (grouping: Grouping) => void;
  selectedStreamId: StreamId | null;
  homeSelected: boolean;
  metricsSelected: boolean;
  automationsSelected: boolean;
  onAutomations: () => void;
  /** Automation runs that need a person. */
  automationAttention: number;
  onSelectStream: (id: StreamId) => void;
  onLeaving: (
    action: Extract<Action, { type: "set_attention" }>,
    alongside?: Extract<Action, { type: "set_attention" }>[],
  ) => (error: unknown) => void;
  onHome: () => void;
  settingsSelected: boolean;
  onSettings: () => void;
  onMetrics: () => void;
  creatingStream: boolean;
  onNewStream: (deviceId?: DeviceId) => void;
  onQuickStream?: () => void;
  /** Which build this is, shown at the bottom. */
  status: ReactNode;
  /** The draggable right edge. */
  resizer: ReactNode;
}

export function Sidebar(props: SidebarProps) {
  const { repositories, streams, onOrder, localDeviceId, remoteConnections = [] } = props;
  const dispatch = useDispatch();
  const queryClient = useQueryClient();
  const settings = useSettings().data;
  const assistantName = useAssistantName();
  const splitByPhase = settings?.alphaFeatures.includes("split_attention_by_phase") === true;
  const [collapsed, setCollapsed] = useState<ReadonlySet<StreamId>>(new Set());
  const [collapsedGroups, setCollapsedGroups] = useState<ReadonlySet<string>>(
    new Set([
      "attention-team",
      "attention-snoozed",
      ...STAGES.flatMap(({ stage }) => [`${stage}:attention-team`, `${stage}:attention-snoozed`]),
    ]),
  );
  const [collapsedStages, setCollapsedStages] = useState<ReadonlySet<Stage>>(storedCollapsedStages);
  // Stages opened by hand while nothing in them needs you. Not remembered.
  const [openedQuiet, setOpenedQuiet] = useState<ReadonlySet<Stage>>(new Set());
  const toggleStage = (stage: Stage, quiet: boolean, holdsSelected: boolean) => {
    const now = {
      collapsed: collapsedStages.has(stage),
      quiet,
      opened: openedQuiet.has(stage),
      holdsSelected,
    };
    const next = toggleStageState(now);
    if (next.opened !== now.opened)
      setOpenedQuiet(
        new Set(
          next.opened ? [...openedQuiet, stage] : [...openedQuiet].filter((s) => s !== stage),
        ),
      );
    if (next.collapsed !== now.collapsed) {
      const stages = new Set(collapsedStages);
      if (next.collapsed) stages.add(stage);
      else stages.delete(stage);
      writeStored(COLLAPSED_STAGES_KEY, [...stages].join(","));
      setCollapsedStages(stages);
    }
  };
  // The selected stream never hides in a collapsed stage: a new stream, one
  // just built, or one opened from Search or Overview opens its stage. This
  // isn't remembered, and only happens once per stream and stage, so the stage
  // can be collapsed again.
  const selectedSummary = streams.find((s) => s.stream.id === props.selectedStreamId);
  const selectedPlace =
    !splitByPhase || selectedSummary === undefined
      ? null
      : `${selectedSummary.stream.id}:${stageOf(selectedSummary)}`;
  const [revealedPlace, setRevealedPlace] = useState<string | null>(null);
  if (selectedPlace !== revealedPlace) {
    setRevealedPlace(selectedPlace);
    const reveal = stageToReveal(streams, props.selectedStreamId, collapsedStages);
    if (reveal !== null)
      setCollapsedStages(new Set([...collapsedStages].filter((stage) => stage !== reveal)));
  }

  const byAttention = props.grouping === "attention";
  const branches = useMemo(() => {
    const result = new Map<StreamId, PullBranches>();
    if (byAttention) return result;
    for (const summary of streams) {
      const pr = summary.status.pullRequest;
      if (pr === null || pr.state === "closed") continue;
      result.set(summary.stream.id, { head: pr.headBranch, base: pr.baseBranch });
    }
    return result;
  }, [byAttention, streams]);
  const { attentionGroups } = props;
  const [viewed, setViewed] = useState<{
    id: StreamId | null;
    placement: AttentionPlacement | null;
  }>({ id: null, placement: null });
  const selectedGroup = attentionGroups.find((g) =>
    g.roots.some((n) => n.summary.stream.id === props.selectedStreamId),
  );
  const selected = selectedGroup?.roots.find((n) => n.summary.stream.id === props.selectedStreamId);
  if (
    viewed.id !== props.selectedStreamId ||
    (selected &&
      (viewed.placement?.activity !== attentionActivity(selected.summary) ||
        (selectedGroup?.key === "attention-needs_you" &&
          viewed.placement.group !== selectedGroup.key)))
  ) {
    const group = selectedGroup;
    setViewed({
      id: props.selectedStreamId,
      placement:
        group && selected
          ? {
              id: selected.summary.stream.id,
              group: group.key,
              index: group.roots.findIndex((n) => n.summary.stream.id === props.selectedStreamId),
              activity: attentionActivity(selected.summary),
            }
          : null,
    });
  }
  const placed = useMemo(
    () => (byAttention ? placeAttentionGroups(streams, attentionGroups, viewed.placement) : []),
    [byAttention, streams, attentionGroups, viewed.placement],
  );
  const pinnedIds = useMemo(
    () =>
      new Set(
        streams
          .filter(
            (s) =>
              s.stream.pinnedAt !== null &&
              s.status.lifecycle.state === "open" &&
              s.status.snooze.effective === null,
          )
          .map((s) => s.stream.id),
      ),
    [streams],
  );
  const flatGroups = useMemo(() => {
    if (splitByPhase) return [];
    const groups = byAttention
      ? buildSidebarAttentionGroups(streams, placed)
      : buildForest(streams, repositories, { includeInactive: false });
    return groups.map((group) => {
      const rows = byAttention
        ? group.roots.map((node) => ({ node, children: [], trainUp: false, trainDown: false }))
        : withTrains(group.roots, branches);
      return { key: group.key, group, rows, sections: waitingFolders(group, rows) };
    });
  }, [splitByPhase, byAttention, placed, streams, repositories, branches]);
  // Planning and Delivery each list their own streams, the same two ways.
  const stages = useMemo(() => {
    if (!splitByPhase) return [];
    return STAGES.map(({ stage, label, icon }) => {
      const stageStreams = inStage(streams, stage);
      // Attention groups with nothing in this stage are left out.
      const groups = byAttention
        ? buildSidebarAttentionGroups(stageStreams, groupsInStage(placed, stage))
        : buildForest(stageStreams, repositories, { includeInactive: false });
      return {
        stage,
        label,
        icon,
        // Attention view, and nothing here needs you: it closes itself.
        quiet: byAttention && !needsAttention(groups),
        streams: stageStreams,
        attentionGroups: groupsInStage(attentionGroups, stage),
        groups: groups.map((group) => {
          const rows = byAttention
            ? group.roots.map((node) => ({ node, children: [], trainUp: false, trainDown: false }))
            : withTrains(group.roots, branches);
          return {
            key: `${stage}:${group.key}`,
            group,
            rows,
            sections: waitingFolders(group, rows),
          };
        }),
      };
    });
  }, [splitByPhase, byAttention, placed, streams, attentionGroups, repositories, branches]);
  const selectedStage = selectedSummary === undefined ? null : stageOf(selectedSummary);
  // Once something in a stage needs you again, forget that it was opened by
  // hand, so the next time it goes quiet it closes itself again.
  if (splitByPhase) {
    const stillQuiet = [...openedQuiet].filter((stage) =>
      stages.some((s) => s.stage === stage && s.quiet),
    );
    if (stillQuiet.length !== openedQuiet.size) setOpenedQuiet(new Set(stillQuiet));
  }
  const closures = useMemo(
    () =>
      new Map(
        stages.map(({ stage, quiet }) => [
          stage,
          stageClosure({
            collapsed: collapsedStages.has(stage),
            quiet,
            opened: openedQuiet.has(stage),
            holdsSelected: selectedStage === stage,
          }),
        ]),
      ),
    [stages, collapsedStages, openedQuiet, selectedStage],
  );
  const needsYouCount =
    attentionGroups.find((g) => g.key === "attention-needs_you")?.roots.length ?? 0;

  // Changing the grouping slides everything below the switch sideways,
  // Planning and Delivery included: toward Repository moves left, back to
  // Attention moves right, like the switch.
  const stagesTrack = useRef<HTMLDivElement>(null);
  const slide = useRef<{ direction: 1 | -1; leaving: Leaving | null } | null>(null);
  const changeGrouping = (next: Grouping) => {
    if (next === props.grouping) return;
    const track = stagesTrack.current;
    slide.current = {
      direction: next === "repository" ? 1 : -1,
      leaving: track && snapshot(track),
    };
    props.onGrouping(next);
  };
  useLayoutEffect(() => {
    const pending = slide.current;
    slide.current = null;
    const track = stagesTrack.current;
    const scroller = track?.parentElement;
    if (!pending || !track || !scroller) return;
    // The scroller already clips sideways; clipping it again would reset its scroll.
    slideAcross(scroller, track, pending.leaving, pending.direction, { clip: false });
  }, [props.grouping]);

  // Several streams picked with Shift- or ⌘-click, to act on together from
  // the Control-click menu.
  const [picked, setPicked] = useState<ReadonlySet<StreamId>>(new Set());
  const [anchor, setAnchor] = useState<StreamId | null>(null);
  // At the pointer for Control-click; under its button, right-aligned, for
  // a row's ⋮ button.
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    alignEnd: boolean;
    streamId: StreamId;
  } | null>(null);
  const [assigning, setAssigning] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [searchIndex, setSearchIndex] = useState(0);
  const searchInput = useRef<HTMLInputElement>(null);
  const searchResults = useRef<HTMLDivElement>(null);
  const repositoryNames = useMemo(
    () =>
      new Map(repositories.map(({ repository }) => [repository.id, repositoryName(repository)])),
    [repositories],
  );
  const term = query.trim().toLocaleLowerCase();
  // Search is local-only: remote streams are excluded when localDeviceId is known.
  const searchableStreams =
    localDeviceId === undefined
      ? streams
      : streams.filter((summary) => summary.deviceId === localDeviceId);
  const matches = term
    ? searchableStreams
        .filter(({ stream }) =>
          [stream.title, stream.intent].some((value) => value.toLocaleLowerCase().includes(term)),
        )
        .sort(
          (a, b) =>
            ["active", "snoozed", "done"].indexOf(a.effectiveAttention) -
              ["active", "snoozed", "done"].indexOf(b.effectiveAttention) || overviewOrder(a, b),
        )
    : [];
  const activeSearchIndex = matches.length === 0 ? -1 : Math.min(searchIndex, matches.length - 1);
  const activeMatch = activeSearchIndex >= 0 ? matches[activeSearchIndex] : undefined;
  useEffect(() => {
    if (!searchOpen || activeSearchIndex < 0) return;
    searchResults.current
      ?.querySelector<HTMLElement>("[aria-selected='true']")
      ?.scrollIntoView({ block: "nearest" });
  }, [searchOpen, activeSearchIndex, term]);
  useGlobalKeydown((event) => {
    if (event.key !== "/" || event.metaKey || event.ctrlKey || event.altKey) return;
    if (event.defaultPrevented || openDialog() || isEditableTarget(event.target)) return;
    event.preventDefault();
    setSearchOpen(true);
  });
  // The rows on screen, top to bottom, one list per group.
  const visibleGroups = useMemo(() => {
    const lists: StreamId[][] = [];
    const groups = splitByPhase
      ? stages.flatMap(({ stage, groups }) => (closures.get(stage) === "open" ? groups : []))
      : flatGroups;
    const listOf = (rows: readonly TrainRow[]) => {
      const order: StreamId[] = [];
      const walk = (row: TrainRow) => {
        order.push(row.node.summary.stream.id);
        if (!collapsed.has(row.node.summary.stream.id)) row.children.forEach(walk);
      };
      rows.forEach(walk);
      return order;
    };
    for (const { key, rows, sections } of groups) {
      if (collapsedGroups.has(key)) continue;
      // Each Waiting folder is its own list, as it's drawn.
      if (sections === null) lists.push(listOf(rows));
      else
        for (const section of sections)
          if (!collapsedGroups.has(`${key}:${section.key}`)) lists.push(listOf(section.rows));
    }
    return lists;
  }, [splitByPhase, stages, flatGroups, collapsed, collapsedGroups, closures]);
  const visibleOrder = useMemo(() => visibleGroups.flat(), [visibleGroups]);
  // Picked rows directly above or below another picked row in the same group,
  // so a run of them reads as one block, whatever their nesting.
  const pickedJoins = useMemo(() => {
    const joins = new Map<StreamId, { up: boolean; down: boolean }>();
    for (const order of visibleGroups) {
      order.forEach((id, index) => {
        if (!picked.has(id)) return;
        const above = order[index - 1];
        const below = order[index + 1];
        joins.set(id, {
          up: above !== undefined && picked.has(above),
          down: below !== undefined && picked.has(below),
        });
      });
    }
    return joins;
  }, [visibleGroups, picked]);
  useLayoutEffect(() => {
    onOrder(visibleOrder);
  }, [onOrder, visibleOrder]);
  const pick = (id: StreamId, event: MouseEvent) => {
    // On macOS, Control-click also sends a click; it's the menu, not a pick.
    if (event.ctrlKey || event.button !== 0) return;
    if (event.shiftKey && anchor !== null) {
      const from = visibleOrder.indexOf(anchor);
      const to = visibleOrder.indexOf(id);
      if (from !== -1 && to !== -1) {
        setPicked(new Set(visibleOrder.slice(Math.min(from, to), Math.max(from, to) + 1)));
        return;
      }
    }
    if (event.metaKey) {
      const next = new Set(picked);
      if (next.size === 0 && props.selectedStreamId !== null) next.add(props.selectedStreamId);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      setPicked(next);
      setAnchor(id);
      return;
    }
    setPicked(new Set());
    setAnchor(id);
    props.onSelectStream(id);
  };
  const openMenu = (id: StreamId, event: MouseEvent) => {
    event.preventDefault();
    if (!picked.has(id)) setPicked(new Set([id]));
    setMenu({ x: event.clientX, y: event.clientY, alignEnd: false, streamId: id });
  };
  const openMenuFrom = (id: StreamId, button: HTMLElement) => {
    if (!picked.has(id)) setPicked(new Set([id]));
    const rect = button.getBoundingClientRect();
    setMenu({ x: rect.right, y: rect.bottom + 4, alignEnd: true, streamId: id });
  };
  const pickedStream = picked.size === 1 ? streams.find((s) => picked.has(s.stream.id)) : undefined;
  const pickedStreamRemoteDevice =
    pickedStream === undefined ? undefined : remoteDeviceIdOf(pickedStream.deviceId, localDeviceId);
  const newStreamDetail =
    pickedStream !== undefined && isNew(pickedStream.stream.id)
      ? queryClient.getQueryData<StreamDetail>(
          queryKeys.stream(pickedStream.stream.id, pickedStreamRemoteDevice),
        )
      : null;
  const pickedSummaries = streams.filter((s) => picked.has(s.stream.id));
  const pickedDevices = new Set(pickedSummaries.map((s) => s.deviceId));
  const canAssignParent = pickedDevices.size <= 1;
  const pickedOpen = streams.filter(
    (s) => picked.has(s.stream.id) && s.stream.attention !== "done",
  );
  const pickedSnoozed = streams.filter(
    (s) => picked.has(s.stream.id) && s.status.snooze.effective !== null,
  );
  const pickedHaveParent = streams.some(
    (s) => picked.has(s.stream.id) && s.stream.parentId !== null,
  );
  const pickedUnpinned = pickedSummaries.filter((s) => s.stream.pinnedAt === null);
  const pickedPinned = pickedSummaries.filter((s) => s.stream.pinnedAt !== null);

  const toggle = (id: StreamId) => {
    setCollapsed((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };
  const toggleGroup = (key: string) => {
    setCollapsedGroups((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const [confirmingArchiveId, setConfirmingArchiveId] = useState<StreamId | null>(null);
  const confirmingArchive = useMemo(() => {
    if (confirmingArchiveId === null) return null;
    const byId = new Map(streams.map((s) => [s.stream.id, s]));
    const target = byId.get(confirmingArchiveId);
    const subStreams = openDescendantsDeepestFirst(streams, confirmingArchiveId)
      .slice()
      .reverse()
      .map((subId) => ({ id: subId, title: byId.get(subId)?.stream.title ?? subId }));
    return {
      id: confirmingArchiveId,
      title: target?.stream.title ?? "this stream",
      subStreams,
    };
  }, [confirmingArchiveId, streams]);
  const closeSearch = () => {
    setSearchOpen(false);
    setQuery("");
    setSearchIndex(0);
  };
  const { archive: archiveStreams } = useArchiveStreams();
  const applyAttention = async (id: StreamId, change: AttentionChange) => {
    const action = { type: "set_attention", streamId: id, change } as const;
    const branch =
      change.state === "done"
        ? openDescendantsDeepestFirst(streams, id).map(
            (streamId) => ({ type: "set_attention", streamId, change }) as const,
          )
        : [];
    const left = props.onLeaving(action, branch);
    try {
      if (change.state === "done") {
        const byId = new Map(streams.map((summary) => [summary.stream.id, summary.stream]));
        const targets = [...branch.map((item) => item.streamId), id].map((streamId) => {
          const found = byId.get(streamId);
          return {
            streamId,
            restore: found !== undefined ? restoreChangeOf(found) : ({ state: "active" } as const),
          };
        });
        await archiveStreams(targets);
      } else {
        for (const child of branch) await dispatch.mutateAsync(child);
        await dispatch.mutateAsync(action);
      }
    } catch (error: unknown) {
      dispatch.reset();
      left(error);
    }
  };
  /** Snoozes or archives several streams as one move. Archiving takes each
   *  stream's open sub-streams with it, once, however the picks overlap. */
  const batch = useBatchDispatch();
  const applyAttentionMany = async (ids: readonly StreamId[], change: AttentionChange) => {
    const byId = new Map(streams.map((s) => [s.stream.id, s.stream]));
    const chosen = new Set(ids);
    const underChosen = (id: StreamId) => {
      for (let parent = byId.get(id)?.parentId ?? null; parent !== null;) {
        if (chosen.has(parent)) return true;
        parent = byId.get(parent)?.parentId ?? null;
      }
      return false;
    };
    const roots = change.state === "done" ? ids.filter((id) => !underChosen(id)) : ids;
    const seen = new Set<StreamId>();
    const orderedIds = roots
      .flatMap((id) => [
        ...(change.state === "done" ? openDescendantsDeepestFirst(streams, id) : []),
        id,
      ])
      .filter((id) => !seen.has(id) && Boolean(seen.add(id)));
    const actions = orderedIds.map(
      (streamId) => ({ type: "set_attention", streamId, change }) as const,
    );
    const [first, ...others] = actions;
    if (first === undefined) return;
    const left = props.onLeaving(first, others);
    try {
      if (change.state === "done") {
        await archiveStreams(
          orderedIds.map((streamId) => {
            const found = byId.get(streamId);
            return {
              streamId,
              restore:
                found !== undefined ? restoreChangeOf(found) : ({ state: "active" } as const),
            };
          }),
        );
      } else {
        const done = ids.length === 1 ? "Stream snoozed" : `Snoozed ${String(ids.length)} streams`;
        await batch.run(countLabel("Snooze", ids.length), actions, done);
      }
    } catch (error: unknown) {
      left(error);
    }
  };
  const [confirmingArchiveMany, setConfirmingArchiveMany] = useState<readonly StreamId[] | null>(
    null,
  );
  const changeAttention = async (id: StreamId, change: AttentionChange) => {
    if (change.state === "done" && openDescendantsDeepestFirst(streams, id).length > 0) {
      setConfirmingArchiveId(id);
      return;
    }
    await applyAttention(id, change);
  };
  /** One stream goes through `changeAttention`; several archive after a confirmation. */
  const changeAttentionOf = (ids: readonly StreamId[], change: AttentionChange) => {
    const [only] = ids;
    if (ids.length === 1 && only !== undefined) void changeAttention(only, change);
    else if (change.state === "done") setConfirmingArchiveMany(ids);
    else void applyAttentionMany(ids, change);
  };
  /** The streams the Custom… snooze dialog is open for. */
  const [customSnooze, setCustomSnooze] = useState<readonly StreamId[] | null>(null);

  const renderGroup = (
    {
      key,
      group,
      rows,
      sections,
    }: { key: string; group: StreamGroup; rows: TrainRow[]; sections: WaitingFolder[] | null },
    sourceAttentionGroups: readonly StreamGroup[],
  ) => (
    <GroupSection
      key={key}
      group={group}
      sections={sections}
      sectionCollapsed={(section) => collapsedGroups.has(`${key}:${section}`)}
      onToggleSection={(section) => {
        toggleGroup(`${key}:${section}`);
      }}
      count={
        byAttention &&
        group.key !== "attention-pinned" &&
        group.key !== "attention-team" &&
        group.key !== "attention-snoozed"
          ? (sourceAttentionGroups
              .find((g) => g.key === group.key)
              ?.roots.filter((node) => !pinnedIds.has(node.summary.stream.id)).length ?? 0)
          : group.roots.length
      }
      rows={rows}
      showNextAction={byAttention}
      showPin={group.key !== "attention-pinned"}
      collapsed={collapsed}
      groupCollapsed={collapsedGroups.has(key)}
      onToggleGroup={() => {
        toggleGroup(key);
      }}
      onToggle={toggle}
      selectedStreamId={props.selectedStreamId}
      picked={picked}
      pickedJoins={pickedJoins}
      onPick={pick}
      onMenu={openMenu}
      onMenuButton={openMenuFrom}
      onMenuClose={() => {
        setMenu(null);
      }}
      menuStreamId={menu?.streamId ?? null}
      localDeviceId={localDeviceId}
      remoteConnections={remoteConnections}
    />
  );

  const connectedRemoteMachines = useMemo(
    () =>
      remoteConnections
        .filter((conn) => conn.state.state === "connected")
        .map((conn) => ({ deviceId: conn.deviceId, name: conn.name })),
    [remoteConnections],
  );

  return (
    <nav className="sidebar" aria-label="Streams">
      {/* Room for the app's navigation controls, pinned over this corner. */}
      <div className="sidebar-chrome" data-tauri-drag-region />
      <NewStreamButton
        className="sidebar-new-stream"
        creating={props.creatingStream}
        remoteMachines={connectedRemoteMachines}
        {...(props.onQuickStream === undefined ? {} : { onQuickStream: props.onQuickStream })}
        onClick={props.onNewStream}
      />

      <Modal
        open={searchOpen}
        onClose={closeSearch}
        title="Search streams"
        initialFocus={searchInput}
        footer={
          <div className="stream-search-footer">
            <span className="stream-search-hint">
              {matches.length > 0 ? "↑↓ navigate · ↩ open · Esc close" : "Esc close"}
            </span>
            <Button variant="outline" onClick={closeSearch}>
              Close
            </Button>
          </div>
        }
      >
        <TextInput
          ref={searchInput}
          value={query}
          iconLeft={<SearchIcon />}
          placeholder="Search by title or intent"
          label="Search streams"
          onChange={(value) => {
            setQuery(value);
            setSearchIndex(0);
          }}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown" && matches.length > 0) {
              event.preventDefault();
              setSearchIndex((current) => (current + 1) % matches.length);
            } else if (event.key === "ArrowUp" && matches.length > 0) {
              event.preventDefault();
              setSearchIndex((current) => (current - 1 + matches.length) % matches.length);
            } else if (event.key === "Enter" && activeMatch) {
              event.preventDefault();
              props.onSelectStream(activeMatch.stream.id);
              closeSearch();
            }
          }}
        />
        {term && (
          <div
            ref={searchResults}
            className="stream-search-results"
            role="listbox"
            aria-label="Matching streams"
          >
            {matches.length === 0 ? (
              <p className="stream-search-empty">No streams found.</p>
            ) : (
              matches.map((match, index) => {
                const repo =
                  match.stream.repositoryId === null
                    ? "No repository"
                    : (repositoryNames.get(match.stream.repositoryId) ?? "No repository");
                const status = searchStreamStatus(match);
                const isActive = index === activeSearchIndex;
                return (
                  <button
                    key={match.stream.id}
                    type="button"
                    role="option"
                    aria-selected={isActive}
                    onMouseEnter={() => {
                      setSearchIndex(index);
                    }}
                    onClick={() => {
                      props.onSelectStream(match.stream.id);
                      closeSearch();
                    }}
                  >
                    <span className="stream-search-main">
                      <span className="stream-search-title">{match.stream.title}</span>
                      <small className="stream-search-repo">{repo}</small>
                    </span>
                    <span className="stream-search-meta">
                      <Badge tone={status.tone}>{status.label}</Badge>
                      {isActive && (
                        <kbd className="stream-search-enter" aria-hidden="true">
                          ↩
                        </kbd>
                      )}
                    </span>
                  </button>
                );
              })
            )}
          </div>
        )}
      </Modal>

      <NavItem
        label="Overview"
        icon={<HomeIcon />}
        selected={props.homeSelected}
        onClick={props.onHome}
      >
        {needsYouCount > 0 && (
          <span className="ml-auto">
            <Badge tone="warning" title="Streams that need you">
              {needsYouCount}
            </Badge>
          </span>
        )}
      </NavItem>
      {/* Opens the search dialog. */}
      <NavItem
        label="Search"
        icon={<SearchIcon />}
        title="Search MergeTray (/)"
        selected={false}
        onClick={() => {
          setSearchOpen(true);
        }}
      >
        <kbd className="nav-shortcut" aria-hidden="true">
          /
        </kbd>
      </NavItem>
      <NavItem
        label="Automate"
        icon={<ClockIcon />}
        selected={props.automationsSelected}
        onClick={props.onAutomations}
      >
        {props.automationAttention > 0 && (
          <span className="ml-auto">
            <Badge tone="warning" title="Automation runs that need you">
              {props.automationAttention}
            </Badge>
          </span>
        )}
      </NavItem>
      <NavItem
        label="Metrics"
        icon={<ChartIcon />}
        selected={props.metricsSelected}
        onClick={props.onMetrics}
      />
      <NavItem
        label="Settings"
        icon={<SettingsIcon />}
        selected={props.settingsSelected}
        onClick={props.onSettings}
      />

      {/* Edge to edge, between the nav and the streams. */}
      <hr className="sidebar-rule" />

      {/* How Planning and Delivery group their streams, just above them: the
          same height and width as the nav rows, and the same 4px apart. */}
      <SegmentedControl
        label="Group streams"
        size="large"
        variant="outline"
        fill
        className="mb-1"
        value={props.grouping}
        onChange={changeGrouping}
        options={[
          { value: "attention", label: "Attention" },
          { value: "repository", label: "Repository" },
        ]}
      />

      {/* Streams fill the rest of the sidebar and scroll. */}
      <div className="sidebar-stages">
        <div ref={stagesTrack} className="sidebar-stages-track">
          {dispatch.isError && <ErrorNotice error={apiErrorOf(dispatch.error)} />}
          {splitByPhase ? (
            stages.map((stage) => {
              const closure = closures.get(stage.stage) ?? "open";
              const open = closure === "open";
              return (
                <section key={stage.stage} className="sidebar-stage" aria-label={stage.label}>
                  <div className="nav-stage-row">
                    <button
                      type="button"
                      // Planning and Delivery always show highlighted, as the
                      // sidebar's two homes for streams (see .nav-stage).
                      className="nav-item nav-stage"
                      aria-expanded={open}
                      title={
                        open
                          ? `Collapse ${stage.label}`
                          : closure === "quiet"
                            ? `Nothing in ${stage.label} needs you. Expand it`
                            : `Expand ${stage.label}`
                      }
                      onClick={() => {
                        toggleStage(stage.stage, stage.quiet, selectedStage === stage.stage);
                      }}
                    >
                      <span className="nav-stage-marker">
                        <span className="nav-stage-icon">{stage.icon}</span>
                        <ChevronIcon
                          className={
                            open ? "nav-stage-chevron nav-stage-chevron-open" : "nav-stage-chevron"
                          }
                        />
                      </span>
                      {stage.label}
                    </button>
                    {/* New streams start in Planning, so only Planning makes one. */}
                    {stage.stage === "planning" && (
                      <IconButton
                        size="compact"
                        className="nav-stage-action"
                        loading={props.creatingStream}
                        onClick={() => {
                          props.onNewStream();
                        }}
                        label="New stream"
                        title="New stream (⌘N)"
                      >
                        <PlusIcon />
                      </IconButton>
                    )}
                  </div>
                  {open && (
                    <div className="stream-groups">
                      {/* Streams here, but none listed at all, not even Team or
                        Snoozed: say so rather than leave a gap. */}
                      {byAttention && stage.streams.length > 0 && stage.groups.length === 0 && (
                        <EmptyState
                          title="Nothing needs your attention."
                          className="min-h-[32px] justify-center pr-2 pl-[34px] text-[var(--text-muted)]"
                        />
                      )}
                      {(byAttention && stage.streams.length === 0 ? [] : stage.groups).map(
                        (entry) => renderGroup(entry, stage.attentionGroups),
                      )}
                      {stage.streams.length === 0 && (
                        <EmptyState
                          title={`No streams in ${stage.label}.`}
                          className="min-h-[32px] justify-center pr-2 pl-[34px] text-[var(--text-muted)]"
                        />
                      )}
                    </div>
                  )}
                </section>
              );
            })
          ) : (
            <div className="stream-groups">
              {byAttention && streams.length > 0 && flatGroups.length === 0 && (
                <EmptyState
                  title="Nothing needs your attention."
                  className="min-h-[32px] justify-center pr-2 pl-[34px] text-[var(--text-muted)]"
                />
              )}
              {(byAttention && streams.length === 0 ? [] : flatGroups).map((entry) =>
                renderGroup(entry, attentionGroups),
              )}
              {streams.length === 0 && (byAttention || flatGroups.length === 0) && (
                <EmptyState
                  title="No streams yet."
                  className="min-h-[32px] justify-center pr-2 pl-[34px] text-[var(--text-muted)]"
                />
              )}
            </div>
          )}
        </div>
      </div>

      {menu !== null && (
        <StreamMenu
          x={menu.x}
          y={menu.y}
          alignEnd={menu.alignEnd}
          count={picked.size}
          askLabel={`Ask ${assistantName}`}
          onAsk={
            pickedSummaries.length !== 1 || pickedSummaries[0] === undefined
              ? null
              : (() => {
                  const { id, title } = pickedSummaries[0].stream;
                  return () => {
                    setMenu(null);
                    setPicked(new Set());
                    askDingus({ id, title });
                  };
                })()
          }
          pinMode={pickedUnpinned.length > 0 ? "pin" : "unpin"}
          onPin={
            pickedSummaries.length === 0 || dispatch.isPending
              ? null
              : () => {
                  const pinning = pickedUnpinned.length > 0;
                  const targets = pinning ? pickedUnpinned : pickedPinned;
                  setMenu(null);
                  setPicked(new Set());
                  const actions: Action[] = targets.map((summary) => ({
                    type: "set_stream_pinned",
                    streamId: summary.stream.id,
                    pinned: pinning,
                  }));
                  if (actions.length === 1 && actions[0] !== undefined) {
                    dispatch.mutate(actions[0]);
                  } else if (actions.length > 1) {
                    void batch
                      .run(countLabel(pinning ? "Pin" : "Unpin", targets.length), actions)
                      .catch(() => undefined);
                  }
                }
          }
          canMoveToTop={pickedHaveParent}
          onUnsnooze={
            pickedSnoozed.length === 0 || dispatch.isPending
              ? null
              : () => {
                  setMenu(null);
                  setPicked(new Set());
                  void batch
                    .run(
                      countLabel("Unsnooze", pickedSnoozed.length),
                      pickedSnoozed.map((s) => ({
                        type: "set_attention",
                        streamId: s.stream.id,
                        change: { state: "active" },
                      })),
                    )
                    .catch(() => undefined);
                }
          }
          canArchive={
            pickedOpen.length > 1 ||
            (newStreamDetail !== undefined &&
              (newStreamDetail === null || !isUntouched(newStreamDetail)))
          }
          onAttention={
            pickedOpen.length === 0 || dispatch.isPending
              ? null
              : (change) => {
                  setMenu(null);
                  setPicked(new Set());
                  changeAttentionOf(
                    pickedOpen.map((s) => s.stream.id),
                    change,
                  );
                }
          }
          onCustomSnooze={
            pickedOpen.length === 0 || dispatch.isPending
              ? null
              : () => {
                  setMenu(null);
                  setCustomSnooze(pickedOpen.map((s) => s.stream.id));
                  setPicked(new Set());
                }
          }
          involvement={
            streams
              .filter((s) => picked.has(s.stream.id))
              .every((s) => s.status.involvement === "team")
              ? "team"
              : streams
                    .filter((s) => picked.has(s.stream.id))
                    .every((s) => s.status.involvement === "yours")
                ? "yours"
                : null
          }
          onInvolvement={(involvement) => {
            setMenu(null);
            for (const s of streams.filter(
              (s) => picked.has(s.stream.id) && s.status.involvement !== involvement,
            ))
              dispatch.mutate({ type: "set_involvement", streamId: s.stream.id, involvement });
          }}
          onAssign={
            canAssignParent
              ? () => {
                  setMenu(null);
                  setAssigning(true);
                }
              : null
          }
          onMoveToTop={() => {
            setMenu(null);
            const byDevice = new Map<DeviceId, StreamId[]>();
            for (const summary of pickedSummaries) {
              const ids = byDevice.get(summary.deviceId) ?? [];
              ids.push(summary.stream.id);
              byDevice.set(summary.deviceId, ids);
            }
            const actions: Action[] = [...byDevice.values()].map((streamIds) => ({
              type: "set_parent",
              streamIds,
              parentId: null,
            }));
            if (actions.length === 1 && actions[0] !== undefined) {
              dispatch.mutate(actions[0], {
                onSuccess: () => {
                  setPicked(new Set());
                },
              });
            } else if (actions.length > 1) {
              void batch
                .run(countLabel("Move", pickedSummaries.length), actions)
                .then(() => {
                  setPicked(new Set());
                })
                .catch(() => undefined);
            }
          }}
          onClose={() => {
            setMenu(null);
          }}
        />
      )}
      {confirmingArchive !== null && (
        <ArchiveStreamDialog
          open
          streamTitle={confirmingArchive.title}
          subStreams={confirmingArchive.subStreams}
          onCancel={() => {
            setConfirmingArchiveId(null);
          }}
          onConfirm={() => {
            const { id } = confirmingArchive;
            setConfirmingArchiveId(null);
            void applyAttention(id, { state: "done" });
          }}
        />
      )}
      {customSnooze !== null && (
        <CustomSnoozeDialog
          onClose={() => {
            setCustomSnooze(null);
          }}
          onSnooze={(until) => {
            setCustomSnooze(null);
            changeAttentionOf(customSnooze, { state: "snoozed", until, scope: null });
          }}
        />
      )}
      {confirmingArchiveMany !== null && (
        <Modal
          open
          onClose={() => {
            setConfirmingArchiveMany(null);
          }}
          title={`Archive ${String(confirmingArchiveMany.length)} streams?`}
          footer={
            <>
              <Button
                variant="outline"
                onClick={() => {
                  setConfirmingArchiveMany(null);
                }}
              >
                Cancel
              </Button>
              <Button
                variant="solid"
                onClick={() => {
                  const ids = confirmingArchiveMany;
                  setConfirmingArchiveMany(null);
                  void applyAttentionMany(ids, { state: "done" });
                }}
              >
                Archive
              </Button>
            </>
          }
        >
          <p className="m-0 text-[13px] text-[var(--text-muted)]">
            Are you sure you want to archive {confirmingArchiveMany.length} streams?
            {(() => {
              const chosen = new Set(confirmingArchiveMany);
              const extra = new Set(
                confirmingArchiveMany.flatMap((id) =>
                  openDescendantsDeepestFirst(streams, id).filter((sub) => !chosen.has(sub)),
                ),
              ).size;
              return extra === 0
                ? null
                : ` Their ${String(extra)} open ${extra === 1 ? "sub-stream is" : "sub-streams are"} archived too.`;
            })()}
          </p>
        </Modal>
      )}
      {assigning && (
        <SubStreamsDialog
          streams={streams}
          moving={picked}
          onClose={() => {
            setAssigning(false);
            setPicked(new Set());
          }}
        />
      )}

      <div className="sidebar-status">{props.status}</div>
      {props.resizer}
    </nav>
  );
}

function NavItem({
  label,
  icon,
  title,
  selected,
  onClick,
  children,
}: {
  label: string;
  icon: ReactNode;
  title?: string;
  selected: boolean;
  onClick: () => void;
  children?: ReactNode;
}) {
  return (
    <button
      type="button"
      className={selected ? "nav-item nav-item-selected" : "nav-item"}
      aria-current={selected ? "page" : undefined}
      title={title}
      onClick={onClick}
    >
      {icon} {label}
      {children}
    </button>
  );
}

/** One of the Waiting group's folders: Waiting for review, CI running, and so on. */
interface WaitingFolder {
  key: string;
  label: string;
  rows: TrainRow[];
}

/** The Attention view's Waiting group, split by what each stream waits on. */
function waitingFolders(group: StreamGroup, rows: TrainRow[]): WaitingFolder[] | null {
  return group.key === "attention-waiting"
    ? waitingSectionsBy(rows, (row) => row.node.summary)
    : null;
}

interface GroupSectionProps {
  group: StreamGroup;
  /** Waiting's folders, drawn in place of one flat list; null elsewhere. */
  sections: WaitingFolder[] | null;
  sectionCollapsed: (section: string) => boolean;
  onToggleSection: (section: string) => void;
  count: number;
  rows: TrainRow[];
  showNextAction: boolean;
  showPin: boolean;
  collapsed: ReadonlySet<StreamId>;
  groupCollapsed: boolean;
  onToggleGroup: () => void;
  onToggle: (id: StreamId) => void;
  selectedStreamId: StreamId | null;
  picked: ReadonlySet<StreamId>;
  /** For picked rows: whether the row above or below is picked too. */
  pickedJoins: ReadonlyMap<StreamId, { up: boolean; down: boolean }>;
  onPick: (id: StreamId, event: MouseEvent) => void;
  onMenu: (id: StreamId, event: MouseEvent) => void;
  /** Opens the same menu from a row's ⋮ button. */
  onMenuButton: (id: StreamId, button: HTMLElement) => void;
  /** Closes the menu, when a row's ⋮ is clicked again. */
  onMenuClose: () => void;
  /** The row whose menu is open, so its ⋮ stays in view. */
  menuStreamId: StreamId | null;
  localDeviceId: DeviceId | undefined;
  remoteConnections: readonly RemoteHostConnectionStatus[];
}

/** How far each level of sub-streams indents, so a level's chevron and lines
 *  sit one column in from its parent's. */
const TREE_INDENT = 18;

/** Where a top-level stream's status marker centres: under the
 *  repository's folder icon, a column in from the nav icons. */
const DOT_CENTER = 40;

/** "Snooze stream", or "Snooze 3 streams": one toast for a batch. */
function countLabel(verb: string, count: number): string {
  return count === 1 ? `${verb} stream` : `${verb} ${String(count)} streams`;
}

/** A level's line hangs from the centre of its stream's status marker. */
function guideLeft(level: number): string {
  return `${String(DOT_CENTER - 1 + level * TREE_INDENT)}px`;
}

/** The Control-click menu for the picked streams. */
function StreamMenu({
  x,
  y,
  alignEnd,
  count,
  askLabel,
  onAsk,
  pinMode,
  onPin,
  canMoveToTop,
  canArchive,
  onUnsnooze,
  onAttention,
  onCustomSnooze,
  involvement,
  onInvolvement,
  onAssign,
  onMoveToTop,
  onClose,
}: {
  x: number;
  y: number;
  /** x is the menu's right edge rather than its left. */
  alignEnd: boolean;
  count: number;
  askLabel: string;
  /** Opens Dingus's chat about the one picked stream; null when several are picked. */
  onAsk: (() => void) | null;
  pinMode: "pin" | "unpin";
  onPin: (() => void) | null;
  canMoveToTop: boolean;
  canArchive: boolean;
  /** Wakes the picked streams that are snoozed; null when none are. */
  onUnsnooze: (() => void) | null;
  onAttention: ((change: AttentionChange) => void) | null;
  /** Opens the date-and-hour snooze dialog; null when snoozing isn't possible. */
  onCustomSnooze: (() => void) | null;
  involvement: Involvement | null;
  onInvolvement: (involvement: Involvement) => void;
  onAssign: (() => void) | null;
  onMoveToTop: () => void;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const settings = useSettings();
  useLayoutEffect(() => {
    const panel = ref.current;
    if (panel === null) return;
    const left = alignEnd ? x - panel.offsetWidth : x;
    panel.style.left = `${Math.max(0, Math.min(left, window.innerWidth - panel.offsetWidth))}px`;
    panel.style.top = `${Math.max(0, Math.min(y, window.innerHeight - panel.offsetHeight))}px`;
    panel.querySelector("button")?.focus({ preventScroll: true });
  }, [x, y, alignEnd, onAttention]);
  useEffect(() => {
    const close = (event: Event) => {
      if (
        event.type === "mousedown" &&
        event.target instanceof Node &&
        ref.current?.contains(event.target)
      )
        return;
      onClose();
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("blur", close);
    };
  }, [onClose]);
  useGlobalKeydown((event) => {
    if (event.key === "Escape") onClose();
  });
  const streams = count === 1 ? "stream" : `${String(count)} streams`;
  return (
    <div ref={ref} className="stream-menu" role="menu">
      {onAsk !== null && (
        <>
          <button type="button" role="menuitem" className="stream-menu-item" onClick={onAsk}>
            {askLabel}
          </button>
          <hr role="separator" className="my-1 w-full border-0 border-t border-[var(--border)]" />
        </>
      )}
      {onPin !== null && (
        <>
          <button type="button" role="menuitem" className="stream-menu-item" onClick={onPin}>
            {pinMode === "pin"
              ? count === 1
                ? "Pin"
                : `Pin ${streams}`
              : count === 1
                ? "Unpin"
                : `Unpin ${streams}`}
          </button>
          <hr role="separator" className="my-1 w-full border-0 border-t border-[var(--border)]" />
        </>
      )}
      {onUnsnooze !== null && (
        <>
          <button type="button" role="menuitem" className="stream-menu-item" onClick={onUnsnooze}>
            Unsnooze
          </button>
          <hr role="separator" className="my-1 w-full border-0 border-t border-[var(--border)]" />
        </>
      )}
      {onAttention !== null && (
        <>
          <div
            role="presentation"
            className="px-2.5 pt-1.5 text-[11px] font-semibold text-[var(--text-muted)]"
          >
            Snooze
          </div>
          {snoozeChoices(settings.data?.snoozeMorningHour ?? 8, "Until new activity").map(
            ({ label, until }) => (
              <button
                key={label}
                type="button"
                role="menuitem"
                className="stream-menu-item"
                onClick={() => {
                  onAttention({ state: "snoozed", until: until(), scope: null });
                }}
              >
                {label}
              </button>
            ),
          )}
          {onCustomSnooze !== null && (
            <button
              type="button"
              role="menuitem"
              className="stream-menu-item"
              onClick={onCustomSnooze}
            >
              Custom…
            </button>
          )}
          <hr role="separator" className="my-1 w-full border-0 border-t border-[var(--border)]" />
        </>
      )}
      {(["yours", "team"] as const)
        .filter((target) => target !== involvement)
        .map((target) => (
          <button
            key={target}
            type="button"
            role="menuitem"
            className="stream-menu-item"
            onClick={() => {
              onInvolvement(target);
            }}
          >
            Move to {target === "yours" ? "Inbox" : "Team"}
          </button>
        ))}
      {onAssign !== null && (
        <button type="button" role="menuitem" className="stream-menu-item" onClick={onAssign}>
          Make {count === 1 ? "a sub-stream" : `${streams} sub-streams`} of…
        </button>
      )}
      {canMoveToTop && (
        <button type="button" role="menuitem" className="stream-menu-item" onClick={onMoveToTop}>
          Move {streams} to the top level
        </button>
      )}
      {onAttention !== null && canArchive && (
        <>
          <hr role="separator" className="my-1 w-full border-0 border-t border-[var(--border)]" />
          <button
            type="button"
            role="menuitem"
            className="stream-menu-item stream-menu-item-danger"
            onClick={() => {
              onAttention({ state: "done" });
            }}
          >
            {count === 1 ? "Archive" : `Archive ${streams}`}
          </button>
        </>
      )}
    </div>
  );
}

function GroupSection({
  group,
  count,
  rows,
  groupCollapsed,
  onToggleGroup,
  sections,
  sectionCollapsed,
  onToggleSection,
  ...rest
}: GroupSectionProps) {
  const attentionGroup = group.key.startsWith("attention-");
  return (
    <section className="stream-group">
      <h3 className="stream-group-header">
        <button
          type="button"
          className="stream-group-toggle"
          aria-expanded={!groupCollapsed}
          onClick={onToggleGroup}
        >
          <ChevronIcon
            className={
              groupCollapsed
                ? "stream-group-chevron"
                : "stream-group-chevron stream-group-chevron-open"
            }
          />
          {attentionGroup ? null : group.repository ? (
            <FolderIcon className="stream-group-icon" />
          ) : (
            <LayersIcon className="stream-group-icon" />
          )}
          <span className="truncate">{group.label}</span>
        </button>
        {group.repository && group.repository.health !== "ok" && (
          <WarningIcon className="text-[var(--danger)]" aria-label="Repository folder missing" />
        )}
        <Chip className="ml-auto">{count}</Chip>
      </h3>
      {groupCollapsed ? null : group.roots.length === 0 ? (
        <EmptyState
          title={attentionGroup ? "No streams." : "No streams in this repository yet."}
          className={`group-empty py-0.5 pr-2 ${attentionGroup ? "pl-[34px]" : "pl-[54px]"}`}
        />
      ) : sections !== null ? (
        sections.map((section) => {
          const folded = sectionCollapsed(section.key);
          return (
            <section className="stream-subgroup" key={section.key}>
              <h4 className="stream-group-header stream-subgroup-header">
                <button
                  type="button"
                  className="stream-group-toggle"
                  aria-expanded={!folded}
                  onClick={() => {
                    onToggleSection(section.key);
                  }}
                >
                  <ChevronIcon
                    className={
                      folded
                        ? "stream-group-chevron"
                        : "stream-group-chevron stream-group-chevron-open"
                    }
                  />
                  <span className="truncate">{section.label}</span>
                </button>
                <Chip className="ml-auto">{section.rows.length}</Chip>
              </h4>
              {folded ? null : (
                <ul className="tree" role="tree" aria-multiselectable="true">
                  {section.rows.map((row) => (
                    <TreeItem key={row.node.summary.stream.id} row={row} depth={1} flat {...rest} />
                  ))}
                </ul>
              )}
            </section>
          );
        })
      ) : (
        <ul className="tree" role="tree" aria-multiselectable="true">
          {rows.map((row) => (
            <TreeItem
              key={row.node.summary.stream.id}
              row={row}
              depth={0}
              flat={attentionGroup}
              {...rest}
            />
          ))}
        </ul>
      )}
    </section>
  );
}

interface TreeItemProps {
  row: TrainRow;
  /** For each level above the parent, whether that ancestor's line passes this row. */
  guides?: boolean[];
  /** Joined to its parent by a line that curves in (false for a train's later cars). */
  elbow?: boolean;
  /** The parent's line goes on past this row, to a later sub-stream. */
  trunkContinues?: boolean;
  depth: number;
  /** A list without nesting (Attention): the status marker takes the chevrons' column. */
  flat?: boolean;
  showNextAction: boolean;
  showPin: boolean;
  collapsed: ReadonlySet<StreamId>;
  onToggle: (id: StreamId) => void;
  selectedStreamId: StreamId | null;
  picked: ReadonlySet<StreamId>;
  /** For picked rows: whether the row above or below is picked too. */
  pickedJoins: ReadonlyMap<StreamId, { up: boolean; down: boolean }>;
  onPick: (id: StreamId, event: MouseEvent) => void;
  onMenu: (id: StreamId, event: MouseEvent) => void;
  /** Opens the same menu from a row's ⋮ button. */
  onMenuButton: (id: StreamId, button: HTMLElement) => void;
  /** Closes the menu, when a row's ⋮ is clicked again. */
  onMenuClose: () => void;
  /** The row whose menu is open, so its ⋮ stays in view. */
  menuStreamId: StreamId | null;
  localDeviceId: DeviceId | undefined;
  remoteConnections: readonly RemoteHostConnectionStatus[];
}

function TreeItem({
  row,
  depth,
  guides = [],
  elbow = false,
  trunkContinues = false,
  flat = false,
  ...rest
}: TreeItemProps) {
  const node = row.node;
  const { stream, status } = node.summary;
  const deviceLabel = streamDeviceLabel(node.summary, rest.localDeviceId, rest.remoteConnections);
  const offlineDevice = offlineDeviceName(node.summary, rest.localDeviceId, rest.remoteConnections);
  const offline = offlineDevice !== null;
  const unread = !offline && status.unreadSources.length > 0;
  const hasChildren = row.children.length > 0;
  const isCollapsed = rest.collapsed.has(stream.id);
  const stem = hasChildren && !isCollapsed;
  const lined = depth > 0 || row.trainUp || row.trainDown || stem;
  const selected = rest.selectedStreamId === stream.id;
  const menuOpen = rest.menuStreamId === stream.id;
  const isPicked = rest.picked.has(stream.id);
  const joins = rest.pickedJoins.get(stream.id);
  // A stream just made with New stream slides into place.
  const item = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    if (item.current && takeAppearance(stream.id)) appear(item.current);
  }, [stream.id]);
  return (
    <li
      ref={item}
      role="treeitem"
      data-stream-id={stream.id}
      aria-expanded={hasChildren ? !isCollapsed : undefined}
      aria-selected={selected || isPicked}
    >
      <div
        className={[
          "tree-row",
          unread ? "tree-row-unread" : "tree-row-read",
          offline && "tree-row-offline",
          selected && "tree-row-selected",
          isPicked && "tree-row-picked",
          joins?.up === true && "tree-row-joined-up",
          joins?.down === true && "tree-row-joined-down",
          lined && "tree-row-lined",
          flat && "tree-row-flat",
        ]
          .filter(Boolean)
          .join(" ")}
        // The marker sits where a 16px chevron column used to end, so
        // markers and titles keep their columns.
        style={{ paddingLeft: `${String((flat ? 8 : 24) + depth * TREE_INDENT)}px` }}
      >
        {guides.map(
          (passes, level) =>
            passes && (
              <span
                key={level}
                className="tree-guide tree-guide-through"
                style={{ left: guideLeft(level) }}
              />
            ),
        )}
        {stem && <span className="tree-guide tree-guide-stem" style={{ left: guideLeft(depth) }} />}
        {/* The parent's line curves into each sub-stream; past all but the
            last, it also runs straight on, so the line never breaks. */}
        {depth > 0 && trunkContinues && (
          <span className="tree-guide tree-guide-through" style={{ left: guideLeft(depth - 1) }} />
        )}
        {depth > 0 && elbow && (
          <span className="tree-guide tree-guide-elbow" style={{ left: guideLeft(depth - 1) }} />
        )}
        {/* A stream with sub-streams shows a chevron over its marker on hover,
            like Planning and Delivery's icons. */}
        {!flat && hasChildren && (
          <button
            type="button"
            className={isCollapsed ? "tree-chevron" : "tree-chevron tree-chevron-open"}
            style={{ left: `${String(DOT_CENTER - 8 + depth * TREE_INDENT)}px` }}
            onClick={() => {
              rest.onToggle(stream.id);
            }}
            aria-label={isCollapsed ? "Expand" : "Collapse"}
          >
            <ChevronIcon />
          </button>
        )}
        <StreamTreeLabel
          summary={node.summary}
          showNextAction={rest.showNextAction}
          showPin={rest.showPin}
          trainUp={row.trainUp}
          trainDown={row.trainDown}
          deviceLabel={deviceLabel}
          offlineDevice={offlineDevice}
          onClick={(event) => {
            rest.onPick(stream.id, event);
          }}
          onContextMenu={(event) => {
            rest.onMenu(stream.id, event);
          }}
        >
          {isCollapsed && node.rollup.descendants > 0 && <Chip>{node.rollup.descendants}</Chip>}
        </StreamTreeLabel>
        <span className={menuOpen ? "tree-more tree-more-open" : "tree-more"}>
          <button
            type="button"
            className="tree-more-button"
            aria-label="More"
            title="More"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onMouseDown={(event) => {
              // The menu closes on any mousedown outside it; keep that from
              // closing it here so the click below toggles it instead.
              if (menuOpen) event.stopPropagation();
            }}
            onClick={(event) => {
              if (menuOpen) rest.onMenuClose();
              else rest.onMenuButton(stream.id, event.currentTarget);
            }}
          >
            <MoreIcon className="rotate-90" />
          </button>
        </span>
      </div>
      {hasChildren && !isCollapsed && (
        <ul role="group" className="tree">
          {row.children.map((child, index) => {
            // The line goes on while a later sub-stream still needs one branching in.
            const later = row.children.slice(index + 1).some((next) => !next.trainUp);
            return (
              <TreeItem
                key={child.node.summary.stream.id}
                row={child}
                depth={depth + 1}
                guides={depth > 0 ? [...guides, trunkContinues] : []}
                elbow={!child.trainUp}
                trunkContinues={later}
                {...rest}
              />
            );
          })}
        </ul>
      )}
    </li>
  );
}
