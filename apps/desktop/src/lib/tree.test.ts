import { describe, expect, it } from "vitest";

import type { PendingAction } from "../bindings/PendingAction";
import {
  buildForest,
  buildAttentionGroups,
  placeAttentionGroups,
  attentionActivity,
  neighborsOf,
  sidebarOrder,
  withTrains,
  stageOf,
  inStage,
  groupsInStage,
  stageToReveal,
  withStreams,
  needsAttention,
  stageClosure,
  toggleStageState,
  buildTeamGroup,
  buildSnoozedGroup,
  buildSidebarAttentionGroups,
  activeAttentionGroups,
  type TrainRow,
} from "./tree";
import { overviewOrder } from "./overview";
import { stream } from "./streamFixture.test-support";

it("orders Inbox by group, unhandled human action priority, and each group's activity direction", () => {
  const rows = [
    "urgent",
    "older",
    "newer",
    "working-old",
    "working-new",
    "waiting-old",
    "waiting-new",
    "idle-old",
    "idle-new",
  ].map((id) => stream(id));
  const [urgent, older, newer] = rows;
  if (!urgent || !older || !newer) throw new Error("Missing fixture");
  for (const row of rows) {
    row.status.group = row.stream.id.startsWith("working")
      ? "working"
      : row.stream.id.startsWith("waiting")
        ? "waiting"
        : row.stream.id.startsWith("idle")
          ? "idle"
          : "needs_you";
  }
  const action = (
    priority: number,
    handledBy: string | null = null,
    responsible: PendingAction["responsible"] = { kind: "you" },
  ): PendingAction => ({
    stableKey: String(priority),
    category: "needs_you",
    rule: "pr_checks_failing",
    priority,
    label: "Fix checks",
    target: { kind: "nothing" },
    responsible,
    handledBy,
    actions: [],
  });
  urgent.lastActivityAt = newer.lastActivityAt + 1;
  urgent.status.pendingActions = [action(2)];
  older.status.pendingActions = [
    action(5),
    action(0, "agent"),
    action(1, null, { kind: "reviewers", logins: ["ana"] }),
  ];
  newer.status.pendingActions = [action(5)];
  const mixed = rows.toReversed();
  const expected = [
    "urgent",
    "older",
    "newer",
    "working-new",
    "working-old",
    "waiting-new",
    "waiting-old",
    "idle-new",
    "idle-old",
  ];
  expect(sidebarOrder(buildAttentionGroups(mixed))).toEqual(expected);
  expect(mixed.toSorted(overviewOrder).map((s) => s.stream.id)).toEqual(expected);
});

describe("buildForest", () => {
  it("rolls up deep descendants and hides inactive work unless it contains active work", () => {
    const streams = [
      stream("root"),
      stream("done-branch", { parent: "root", attention: "done" }),
      stream("active-leaf", { parent: "done-branch" }),
      stream("snoozed-leaf", { parent: "root", attention: "snoozed" }),
      stream("done-root", { attention: "done" }),
    ];
    const groups = buildForest(streams, [], { includeInactive: false });
    const roots = groups[0]?.roots ?? [];
    expect(roots.map((r) => r.summary.stream.id)).toEqual(["root"]);
    const root = roots[0];
    expect(root?.rollup).toEqual({ descendants: 3, active: 1, snoozed: 1, done: 1 });
    expect(root?.children.map((c) => c.summary.stream.id)).toEqual(["done-branch"]);

    const everything = buildForest(streams, [], { includeInactive: true });
    expect(everything[0]?.roots).toHaveLength(2);
  });
});

describe("withTrains", () => {
  const shape = (rows: TrainRow[]): unknown[] =>
    rows.map((row) => [
      row.node.summary.stream.id,
      `${row.trainUp ? "↑" : ""}${row.trainDown ? "↓" : ""}`,
      ...(row.children.length > 0 ? [shape(row.children)] : []),
    ]);
  const branches = new Map([
    ["a", { head: "a", base: "main" }],
    ["b", { head: "b", base: "a" }],
    ["c", { head: "c", base: "b" }],
  ]);

  it("lifts a stack nested inside itself to one level, keeping other children nested", () => {
    const groups = buildForest(
      [
        stream("p"),
        stream("a", { parent: "p" }),
        stream("b", { parent: "a" }),
        stream("note", { parent: "b" }),
        stream("c", { parent: "b" }),
      ],
      [],
      { includeInactive: true },
    );
    expect(shape(withTrains(groups[0]?.roots ?? [], branches))).toEqual([
      [
        "p",
        "",
        [
          ["a", "↓"],
          ["b", "↑↓", [["note", ""]]],
          ["c", "↑"],
        ],
      ],
    ]);
  });

  it("keeps every row once for cyclic and self-referencing branches", () => {
    const groups = buildForest([stream("a"), stream("b"), stream("c")], [], {
      includeInactive: true,
    });
    const cycles = new Map([
      ["a", { head: "a", base: "b" }],
      ["b", { head: "b", base: "a" }],
      ["c", { head: "c", base: "c" }],
    ]);
    expect(shape(withTrains(groups[0]?.roots ?? [], cycles))).toEqual([
      ["c", ""],
      ["b", "↓"],
      ["a", "↑"],
    ]);
  });
});

describe("buildAttentionGroups", () => {
  it("splits stacks by own core status and counts each source once, leaving unread Done out", () => {
    const parent = stream("parent");
    const child = stream("child", { parent: "parent" });
    const done = stream("done", { attention: "done" });
    parent.status.descendants.needsYouStreams = 1;
    child.status.group = "needs_you";
    // Unread only makes a Done stream bold: the core keeps it out of the inbox.
    done.status.inInbox = false;
    done.status.group = "idle";
    done.status.unreadSources = [{ type: "session_output", sessionId: "session", turnId: "turn" }];
    done.status.lifecycle.state = "done";
    const snoozed = stream("snoozed");
    snoozed.status.group = "needs_you";
    snoozed.status.snooze.effective = {
      source: { id: "parent", title: "parent" },
      scope: "branch",
      snoozedAt: 1,
      wake: { kind: "time", at: 100 },
    };
    snoozed.status.inInbox = false;
    const closed = stream("closed");
    closed.status.inInbox = false;
    closed.status.lifecycle.state = "done";
    closed.status.group = "needs_you";
    const groups = buildAttentionGroups([parent, child, done, snoozed, closed]);
    expect(groups.map((g) => [g.label, sidebarOrder([g])])).toEqual([
      ["Needs you", ["child"]],
      ["Working", []],
      ["Waiting", []],
      ["Idle", ["parent"]],
    ]);
    expect(groups.every((g) => g.roots.every((n) => n.children.length === 0))).toBe(true);
    expect(
      sidebarOrder(buildForest([parent, child, done], [], { includeInactive: false })),
    ).not.toContain("done");
  });

  it("holds the viewed row's group and position until leaving, even after reading a Done result", () => {
    const viewed = stream("viewed", { attention: "done" });
    viewed.status.lifecycle.state = "done";
    const other = stream("other");
    other.status.group = "needs_you";
    const groups = placeAttentionGroups([viewed, other], buildAttentionGroups([viewed, other]), {
      id: "viewed",
      group: "attention-needs_you",
      index: 0,
      activity: attentionActivity(viewed),
    });
    expect(sidebarOrder(groups)).toEqual(["viewed", "other"]);
    expect(neighborsOf(sidebarOrder(groups), "viewed")).toEqual(["other"]);
    expect(sidebarOrder(buildAttentionGroups([viewed, other]))).toEqual(["other"]);
  });
});

describe("Planning and Delivery", () => {
  it("puts a stream in Planning until it's built", () => {
    const planned = stream("planned", { planning: true });
    const built = stream("built");
    expect(stageOf(planned)).toBe("planning");
    expect(stageOf(built)).toBe("delivery");
    expect(inStage([planned, built], "planning")).toEqual([planned]);
    expect(inStage([planned, built], "delivery")).toEqual([built]);
  });

  it("shows a sub-stream at the top of its own bucket when its parent is in the other", () => {
    const parent = stream("parent", { repository: "r", planning: true });
    const child = stream("child", { repository: "r", parent: "parent" });
    const planning = buildForest(inStage([parent, child], "planning"), [], {
      includeInactive: false,
    });
    const delivery = buildForest(inStage([parent, child], "delivery"), [], {
      includeInactive: false,
    });
    expect(planning.flatMap((g) => g.roots.map((n) => n.summary.stream.id))).toEqual(["parent"]);
    expect(planning.flatMap((g) => g.roots.flatMap((n) => n.children))).toEqual([]);
    expect(delivery.flatMap((g) => g.roots.map((n) => n.summary.stream.id))).toEqual(["child"]);
  });

  it("keeps each Attention group, with only that bucket's streams", () => {
    const planned = stream("planned", { planning: true });
    const built = stream("built");
    const groups = buildAttentionGroups([planned, built]);
    const planning = groupsInStage(groups, "planning");
    expect(planning.map((g) => g.key)).toEqual(groups.map((g) => g.key));
    expect(planning.flatMap((g) => g.roots.map((n) => n.summary.stream.id))).toEqual(["planned"]);
    expect(
      groupsInStage(groups, "delivery").flatMap((g) => g.roots.map((n) => n.summary.stream.id)),
    ).toEqual(["built"]);
  });

  it("leaves out Attention groups with no streams in the bucket", () => {
    const planned = stream("planned", { planning: true });
    const built = stream("built");
    const groups = buildAttentionGroups([planned, built]);
    const planning = withStreams(groupsInStage(groups, "planning"));
    expect(planning.length).toBeGreaterThan(0);
    expect(planning.every((g) => g.roots.length > 0)).toBe(true);
    expect(planning.flatMap((g) => g.roots.map((n) => n.summary.stream.id))).toEqual(["planned"]);
    const emptied = groups.map((g) => ({ ...g, roots: [] }));
    expect(withStreams(emptied)).toEqual([]);
  });

  it("knows when nothing in a bucket needs your attention", () => {
    const planned = stream("planned", { planning: true });
    const built = stream("built");
    const groups = buildAttentionGroups([planned, built]);
    expect(needsAttention(groupsInStage(groups, "planning"))).toBe(true);
    const emptied = groups.map((g) => ({ ...g, roots: [] }));
    expect(needsAttention(emptied)).toBe(false);
    // Team streams are reference, not attention.
    const team = { ...buildTeamGroup([]), roots: groups.flatMap((g) => g.roots) };
    expect(team.roots.length).toBeGreaterThan(0);
    expect(needsAttention([...emptied, team])).toBe(false);
  });

  it("closes a bucket when nothing in it needs you, until it's opened", () => {
    const base = { collapsed: false, quiet: false, opened: false, holdsSelected: false };
    expect(stageClosure(base)).toBe("open");
    expect(stageClosure({ ...base, quiet: true })).toBe("quiet");
    // Opened by hand, or holding the stream you're viewing, it stays open.
    expect(stageClosure({ ...base, quiet: true, opened: true })).toBe("open");
    expect(stageClosure({ ...base, quiet: true, holdsSelected: true })).toBe("open");
    // Collapsing by hand wins over everything.
    expect(stageClosure({ ...base, collapsed: true, opened: true })).toBe("collapsed");
  });

  it("reveals the collapsed bucket that holds the selected stream", () => {
    const planned = stream("planned", { planning: true });
    const built = stream("built");
    const streams = [planned, built];
    const both = new Set(["planning", "delivery"] as const);
    expect(stageToReveal(streams, "planned", both)).toBe("planning");
    expect(stageToReveal(streams, "built", both)).toBe("delivery");
    // Already open, nothing selected, or a stream the sidebar doesn't list.
    expect(stageToReveal(streams, "built", new Set(["planning"] as const))).toBeNull();
    expect(stageToReveal(streams, null, both)).toBeNull();
    expect(stageToReveal(streams, "missing", both)).toBeNull();
  });
});

it("puts streams just made with New stream at the top of their Attention group, newest first", () => {
  const rows = ["old", "newer", "newest", "other"].map((id) => stream(id));
  for (const row of rows) row.status.group = "needs_you";
  const made = new Set(["newer", "newest"]);
  const [group] = buildAttentionGroups(rows, (id) => made.has(id));
  expect(group?.roots.map((n) => n.summary.stream.id)).toEqual(["newest", "newer", "old", "other"]);
});

it("lists your snoozed streams in their own group, which doesn't count as needing you", () => {
  const snoozed = stream("snoozed");
  const snooze = {
    source: { id: "snoozed", title: "snoozed" },
    scope: "stream" as const,
    snoozedAt: 0,
    wake: { kind: "time" as const, at: 100 },
  };
  snoozed.status.snooze = { effective: snooze, own: snooze, inherited: [] };
  const awake = stream("awake");
  const teams = stream("teams");
  teams.status.involvement = "team";
  teams.status.snooze = snoozed.status.snooze;
  const group = buildSnoozedGroup([snoozed, awake, teams]);
  expect(group.label).toBe("Snoozed");
  expect(group.roots.map((n) => n.summary.stream.id)).toEqual(["snoozed"]);
  expect(needsAttention([group])).toBe(false);
});

describe("clicking Planning or Delivery", () => {
  const base = { collapsed: false, quiet: false, opened: false, holdsSelected: false };
  const click = (stage: typeof base) => ({ ...stage, ...toggleStageState(stage) });

  it("opens a stage collapsed by hand in one click, even when it's quiet", () => {
    expect(stageClosure(click({ ...base, collapsed: true, quiet: true }))).toBe("open");
    expect(stageClosure(click({ ...base, collapsed: true }))).toBe("open");
  });

  it("opens a stage that closed itself, and lets it close itself again", () => {
    const opened = click({ ...base, quiet: true });
    expect(stageClosure(opened)).toBe("open");
    expect(stageClosure(click(opened))).toBe("quiet");
  });

  it("collapses an open stage by hand", () => {
    expect(stageClosure(click(base))).toBe("collapsed");
    // Opened by hand while quiet, then holding the stream you're viewing:
    // letting it close itself wouldn't close it, so collapse it.
    expect(stageClosure(click({ ...base, quiet: true, opened: true, holdsSelected: true }))).toBe(
      "collapsed",
    );
  });

  it("never leaves an open stage open after one click", () => {
    for (const quiet of [false, true])
      for (const opened of [false, true])
        for (const holdsSelected of [false, true]) {
          const stage = { collapsed: false, quiet, opened, holdsSelected };
          if (stageClosure(stage) === "open") expect(stageClosure(click(stage))).not.toBe("open");
        }
  });
});

describe("repository weaving", () => {
  const repoView = (
    id: string,
    ownerName: { owner: string; name: string } | null,
    clonePath = `/tmp/${id}`,
  ) => ({
    repository: {
      id,
      clonePath,
      defaultBranch: "main",
      repo: ownerName,
      launchCommand: "",
      checksCommand: "",
      previewUnavailable: "",
      mergeMethod: null,
      agentConfigTrusted: null,
      postAgentReviewsToGithub: false,
      excludedFiles: [],
      createdAt: 0,
    },
    servers: [],
    health: "ok" as const,
    codexConfigTrusted: false,
  });

  it("weaves local and remote repositories with the same GitHub owner/name into one group", () => {
    const localRepo = repoView("repo-local", { owner: "MergeTray", name: "MergeTray" });
    const remoteRepo = repoView("repo-remote", { owner: "mergetray", name: "mergetray" });
    const remoteOnlyRepo = repoView("repo-widgets", { owner: "acme", name: "widgets" });
    const localStream = stream("local-s", { repository: "repo-local" });
    localStream.lastActivityAt = 20;
    const remoteStream = stream("remote-s", { repository: "repo-remote" });
    remoteStream.lastActivityAt = 30;
    const widgetsStream = stream("widgets-s", { repository: "repo-widgets" });
    widgetsStream.lastActivityAt = 10;

    const groups = buildForest(
      [localStream, remoteStream, widgetsStream],
      [localRepo, remoteRepo, remoteOnlyRepo],
      { includeInactive: false },
    );

    expect(groups.map((g) => g.label)).toEqual(["MergeTray", "widgets"]);
    const merged = groups.find((g) => g.label === "MergeTray");
    expect(merged?.repository?.repository.id).toBe("repo-local");
    expect(merged?.roots.map((n) => n.summary.stream.id)).toEqual(["remote-s", "local-s"]);
    const widgets = groups.find((g) => g.label === "widgets");
    expect(widgets?.roots.map((n) => n.summary.stream.id)).toEqual(["widgets-s"]);
  });

  it("keeps repositories without a GitHub owner/name separate", () => {
    const localBare = repoView("repo-bare-local", null, "/tmp/app");
    const remoteBare = repoView("repo-bare-remote", null, "/tmp/app");
    const a = stream("a", { repository: "repo-bare-local" });
    const b = stream("b", { repository: "repo-bare-remote" });

    const groups = buildForest([a, b], [localBare, remoteBare], { includeInactive: false });
    expect(groups).toHaveLength(2);
    expect(groups.map((g) => g.roots.map((n) => n.summary.stream.id))).toEqual([["a"], ["b"]]);
  });
});

describe("pinned streams", () => {
  it("pins root streams to the top of their repository group and pinned sub-streams above unpinned siblings", () => {
    const recent = stream("recent", { repository: "r" });
    recent.lastActivityAt = 500;
    const pinnedOld = stream("pinned-old", { repository: "r", pinnedAt: 100 });
    pinnedOld.lastActivityAt = 10;
    const pinnedNew = stream("pinned-new", { repository: "r", pinnedAt: 200 });
    pinnedNew.lastActivityAt = 5;
    const firstChild = stream("child-1", { repository: "r", parent: "pinned-old" });
    const pinnedChild = stream("child-pinned", {
      repository: "r",
      parent: "pinned-old",
      pinnedAt: 150,
    });
    const lastChild = stream("child-2", { repository: "r", parent: "pinned-old" });

    const groups = buildForest(
      [recent, pinnedOld, pinnedNew, firstChild, pinnedChild, lastChild],
      [],
      { includeInactive: false },
    );
    const roots = groups[0]?.roots ?? [];
    expect(roots.map((r) => r.summary.stream.id)).toEqual(["pinned-new", "pinned-old", "recent"]);
    const pinnedOldNode = roots.find((r) => r.summary.stream.id === "pinned-old");
    expect(pinnedOldNode?.children.map((c) => c.summary.stream.id)).toEqual([
      "child-pinned",
      "child-1",
      "child-2",
    ]);
  });

  it("places open unsnoozed pinned streams in a Pinned group at the top of Attention without duplicating them", () => {
    const needsYou = stream("needs-you");
    needsYou.status.group = "needs_you";
    const pinnedIdle = stream("pinned-idle", { pinnedAt: 100 });
    pinnedIdle.status.group = "idle";
    const pinnedUrgent = stream("pinned-urgent", { pinnedAt: 200 });
    pinnedUrgent.status.group = "needs_you";
    const pinnedTeam = stream("pinned-team", { pinnedAt: 150 });
    pinnedTeam.status.involvement = "team";
    pinnedTeam.status.inInbox = false;
    const pinnedSnoozed = stream("pinned-snoozed", { attention: "snoozed", pinnedAt: 300 });
    pinnedSnoozed.status.inInbox = false;
    const snooze = {
      source: { id: "pinned-snoozed", title: "pinned-snoozed" },
      scope: "stream" as const,
      snoozedAt: 0,
      wake: { kind: "time" as const, at: 1000 },
    };
    pinnedSnoozed.status.snooze = { effective: snooze, own: snooze, inherited: [] };
    const pinnedDone = stream("pinned-done", { attention: "done", pinnedAt: 400 });
    pinnedDone.status.inInbox = false;
    pinnedDone.status.lifecycle.state = "done";

    const all = [needsYou, pinnedIdle, pinnedUrgent, pinnedTeam, pinnedSnoozed, pinnedDone];
    const groups = buildSidebarAttentionGroups(all, buildAttentionGroups(all));
    expect(groups.map((g) => [g.label, sidebarOrder([g])])).toEqual([
      ["Pinned", ["pinned-urgent", "pinned-team", "pinned-idle"]],
      ["Needs you", ["needs-you"]],
      ["Snoozed", ["pinned-snoozed"]],
    ]);
    // A Pinned group counts as attention so a phase section with pinned work stays open.
    const onlyPinned = groups.filter((g) => g.key === "attention-pinned");
    expect(needsAttention(onlyPinned)).toBe(true);
  });

  it("changes attentionActivity when a stream is pinned or unpinned so viewed placement updates immediately", () => {
    const unpinned = stream("a");
    const pinned = { ...unpinned, stream: { ...unpinned.stream, pinnedAt: 123 } };
    expect(attentionActivity(pinned)).not.toBe(attentionActivity(unpinned));
  });

  it("excludes Team and Snoozed reference groups from activeAttentionGroups while keeping Pinned and inbox groups", () => {
    const pinned = stream("pinned", { pinnedAt: 200 });
    const needsYou = stream("needs-you");
    needsYou.status.group = "needs_you";
    const team = stream("team");
    team.status.involvement = "team";
    team.status.inInbox = false;
    const snoozed = stream("snoozed", { attention: "snoozed", pinnedAt: 300 });
    snoozed.status.inInbox = false;
    const snooze = {
      source: { id: "snoozed", title: "snoozed" },
      scope: "stream" as const,
      snoozedAt: 0,
      wake: { kind: "time" as const, at: 1000 },
    };
    snoozed.status.snooze = { effective: snooze, own: snooze, inherited: [] };

    const all = [pinned, needsYou, team, snoozed];
    const groups = buildSidebarAttentionGroups(all, buildAttentionGroups(all));
    expect(sidebarOrder(groups)).toEqual(["pinned", "needs-you", "team", "snoozed"]);
    expect(sidebarOrder(activeAttentionGroups(groups))).toEqual(["pinned", "needs-you"]);
  });
});
