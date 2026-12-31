// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { backend } from "../api";
import { mockBackend } from "../api/mock";
import type { RemoteHostConnectionStatus } from "../bindings/RemoteHostConnectionStatus";
import type { RepositoryView } from "../bindings/RepositoryView";
import type { StreamSummary } from "../bindings/StreamSummary";
import { dateInputValue } from "../lib/format";
import { archivedWindowLabel } from "../lib/overview";
import { buildAttentionGroups } from "../lib/tree";
import { stream } from "../lib/streamFixture.test-support";
import { DEFAULT_OVERVIEW, Home, type Mode, type OverviewState } from "./Home";

beforeEach(() => {
  localStorage.clear();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  for (const method of ["showPopover", "hidePopover"])
    Object.defineProperty(HTMLElement.prototype, method, {
      configurable: true,
      value: () => undefined,
    });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

async function settle(ms = 80) {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, ms));
  });
}

function mountHome(
  streams: StreamSummary[],
  repositories: RepositoryView[],
  initialMode: Mode = "inbox",
  initialState: OverviewState = DEFAULT_OVERVIEW,
  onOpenSource: (summary: StreamSummary, unreadOnly?: boolean) => void = () => undefined,
  onNewStream: () => void = () => undefined,
  streamsLoading = false,
  device?: {
    localDeviceId?: string;
    remoteConnections?: RemoteHostConnectionStatus[];
  },
) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);

  function Harness() {
    const [mode, setMode] = useState<Mode>(initialMode);
    const [state, setState] = useState<OverviewState>(initialState);
    return (
      <QueryClientProvider client={client}>
        <Home
          attentionGroups={buildAttentionGroups(streams)}
          mode={mode}
          onModeChange={setMode}
          state={state}
          onStateChange={setState}
          repositories={repositories}
          streams={streams}
          streamsLoading={streamsLoading}
          {...(device?.localDeviceId === undefined ? {} : { localDeviceId: device.localDeviceId })}
          {...(device?.remoteConnections === undefined
            ? {}
            : { remoteConnections: device.remoteConnections })}
          onSelectStream={() => undefined}
          onOpenSource={onOpenSource}
          onNewStream={onNewStream}
          sidebarOpen
          onRegisterRepository={() => undefined}
        />
      </QueryClientProvider>
    );
  }

  act(() => {
    root.render(<Harness />);
  });

  return {
    host,
    cleanup: () => {
      act(() => {
        root.unmount();
      });
      host.remove();
    },
  };
}

function makePullSummary(
  id: string,
  repositoryId: string,
  options: {
    title: string;
    nextAction: string;
    author: string;
    unread?: boolean;
    checksState?: "passing" | "failing" | "pending" | "none";
  },
): StreamSummary {
  const summary = stream(id, { repository: repositoryId, category: "needs_you" });
  summary.stream.title = options.title;
  summary.status.group = "needs_you";
  summary.status.delivery = "in_review";
  summary.readiness.nextAction = options.nextAction;
  summary.status.pendingActions = [
    {
      stableKey: `re-review:${id}`,
      rule: "pr_awaiting_re_review",
      priority: 1,
      category: "needs_you",
      label: options.nextAction,
      responsible: { kind: "you" },
      handledBy: null,
      target: {
        kind: "pull_request",
        number: 97,
        url: "https://github.com/acme/widgets/pull/97",
        canMerge: false,
        mergeQueueEnabled: false,
      },
      actions: [],
    },
  ];
  if (options.unread) {
    summary.status.unreadSources = [{ type: "session_output", sessionId: "s-1", turnId: "t-1" }];
  }
  summary.status.pullRequest = {
    number: 97,
    url: "https://github.com/acme/widgets/pull/97",
    repo: { owner: "acme", name: "widgets" },
    state: "open",
    headBranch: "feature/pr-97",
    baseBranch: "main",
    author: options.author,
    viewerIsAuthor: options.author === "you",
    mergeable: "mergeable",
    mergeState: "clean",
    canMerge: false,
    reviewDecision: "review_required",
    reviewRequestedFrom: [],
    approvedBy: [],
    changesRequestedBy: [],
    unresolvedThreads: 0,
    fixedThreads: 0,
    additions: 120,
    deletions: 18,
    checks: {
      state: options.checksState ?? "passing",
      passed: 1,
      failed: options.checksState === "failing" ? 1 : 0,
      pending: 0,
      failing: options.checksState === "failing" ? ["Lint"] : [],
      runs: [],
    },
    autoMerge: false,
    basePullRequest: null,
    basePullRequestState: null,
    fetchedAt: Date.now(),
  };
  return summary;
}

it("keeps every Overview cell to at most two single-line rows", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const summary = makePullSummary("polish", repoId, {
    title: "Polish checkout wording",
    nextAction: "Re-review #97 to resolve 2 fixed comments on GitHub",
    author: "alexandra-very-long-handle",
    unread: true,
    checksState: "failing",
  });

  const view = mountHome([summary], repositories);
  await settle();
  try {
    const row = view.host.querySelector(".overview-table tbody tr");
    if (!row) throw new Error("Expected an Overview table row");

    // 1. Stream: title, then where it lives. Unread shows as a marker, not a second link.
    expect(row.querySelector("td:first-child .overview-context")?.textContent).toBe("widgets");
    // Each truncated line shows in full on hover.
    expect(row.querySelector("td:first-child .overview-context")?.getAttribute("title")).toBe(
      "widgets",
    );
    expect(row.querySelector("td:first-child .overview-marker > *")).not.toBeNull();
    // The warning dot takes the marker in Needs you, so unread is also spoken as text.
    expect(row.querySelector("td:first-child .sr-only")?.textContent).toBe("Unread");

    // 2. Next move: one truncated line with the full text on hover.
    const nextMoveButton = row.querySelector("td:nth-child(2) button");
    expect(nextMoveButton?.textContent).toBe("Re-review #97 to resolve 2 fixed comments on GitHub");
    expect(nextMoveButton?.getAttribute("title")).toBe(
      "Re-review #97 to resolve 2 fixed comments on GitHub",
    );

    // 3. Delivery: state, PR number, and size on one line; PR facts only on hover.
    const delivery = row.querySelector("td:nth-child(3)");
    const prLink = delivery?.querySelector(".overview-delivery button");
    expect(prLink?.textContent).toBe("#97");
    expect(delivery?.querySelector(".overview-delivery > :first-child")).toBe(prLink);
    expect(delivery?.querySelector(".overview-delivery .diff-stat")?.textContent).toBe("+120 −18");
    expect(delivery?.querySelector(".overview-delivery")?.getAttribute("title")).toBe("+120 −18");
    expect(prLink?.getAttribute("title")).toContain("+120 −18");
    // The state badge can truncate in a narrow column, so its label is also on hover.
    expect(delivery?.querySelector('.overview-delivery [title="In review"]')?.textContent).toBe(
      "In review",
    );
    expect(delivery?.querySelectorAll(":scope > *")).toHaveLength(1);
    expect(delivery?.textContent).not.toContain("1 check failing");
    expect(prLink?.getAttribute("title")).toContain("1 check failing");
    expect(prLink?.getAttribute("title")).toContain("Review not requested");
    expect(delivery?.textContent).not.toContain("alexandra-very-long-handle");
    expect(delivery?.querySelector("details")).toBeNull();
  } finally {
    view.cleanup();
  }
});

it("simplifies Overview filters into primary controls plus a Filters popover with removable chips", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const passing = makePullSummary("passing", repoId, {
    title: "Passing stream",
    nextAction: "Review #1",
    author: "ana",
    checksState: "passing",
  });
  const failing = makePullSummary("failing", repoId, {
    title: "Failing stream",
    nextAction: "Fix checks",
    author: "bo",
    checksState: "failing",
  });

  const view = mountHome([passing, failing], repositories, "inbox", {
    ...DEFAULT_OVERVIEW,
    checks: "failing",
  });
  await settle();
  try {
    // Primary toolbar has concise primary selects + Filters popover trigger + Sort (not the 8-select wall).
    const toolbar = view.host.querySelector(".overview-toolbar");
    if (!toolbar) throw new Error("Expected simplified .overview-toolbar");
    const directSelectButtons = toolbar.querySelectorAll(
      ":scope > .overview-toolbar-filters > button[aria-haspopup='listbox']",
    );
    expect(directSelectButtons.length).toBeLessThanOrEqual(2);

    // Filters trigger reports the active secondary filter count.
    const filtersButton = [...toolbar.querySelectorAll("button")].find((button) =>
      button.textContent.includes("Filters"),
    );
    if (!(filtersButton instanceof HTMLButtonElement)) throw new Error("Expected Filters button");
    expect(filtersButton.textContent).toContain("1");

    // Only the failing stream is shown while checks=failing is active.
    const titles = [
      ...view.host.querySelectorAll(".overview-table tbody .overview-title button"),
    ].map((el) => el.textContent);
    expect(titles).toEqual(["Failing stream"]);

    // Active secondary filter appears as a removable chip; removing it restores both rows.
    const removeChecks = view.host.querySelector(
      "button[aria-label='Remove Checks: Failing filter']",
    );
    if (!(removeChecks instanceof HTMLButtonElement))
      throw new Error("Expected removable Checks filter chip");
    act(() => {
      removeChecks.click();
    });
    await settle();

    const restoredTitles = [
      ...view.host.querySelectorAll(".overview-table tbody .overview-title button"),
    ].map((el) => el.textContent);
    expect(restoredTitles).toContain("Passing stream");
    expect(restoredTitles).toContain("Failing stream");
  } finally {
    view.cleanup();
  }
});

/** A real click: mousedown, then click. */
function press(element: Element) {
  act(() => {
    element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true }));
  });
  act(() => {
    if (element instanceof HTMLElement) element.click();
  });
}

function openRowMenu(host: HTMLElement, title: string) {
  const buttons = host.querySelectorAll(".overview-table tbody td:last-child button");
  const label = `Actions for ${title}`;
  const trigger = [...buttons].find((button) => button.textContent.includes(label));
  if (!trigger) throw new Error(`Expected an actions menu for ${title}`);
  press(trigger);
}

function menuItem(label: string): HTMLElement {
  const item = [...document.querySelectorAll('[role="menu"] [role="menuitem"]')].find(
    (element) => element.textContent.trim() === label,
  );
  if (!(item instanceof HTMLElement)) throw new Error(`Expected a "${label}" menu item`);
  return item;
}

function closeMenu() {
  act(() => {
    document.body.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  });
}

it("wakes a snoozed stream, or the ancestor it inherits its snooze from, from the row menu", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const snoozedAt = Date.now() - 60_000;
  const wake = { kind: "time" as const, at: Date.now() + 3_600_000 };
  const solo = stream("solo", { repository: repoId });
  solo.stream.title = "Solo stream";
  solo.status.snooze.effective = {
    source: { id: "solo", title: "Solo stream" },
    scope: "stream",
    snoozedAt,
    wake,
  };
  const child = stream("child", { repository: repoId });
  child.stream.title = "Child stream";
  child.status.snooze.effective = {
    source: { id: "parent", title: "Parent stream" },
    scope: "branch",
    snoozedAt,
    wake,
  };
  const dispatch = vi
    .spyOn(backend, "dispatch")
    .mockResolvedValue({ type: "attention_set", stream: solo.stream });

  const view = mountHome([solo, child], repositories, "snoozed");
  await settle();
  try {
    // The Wakes cell shows its own text in full on hover, including where an inherited snooze comes from.
    const wakesCells = [...view.host.querySelectorAll(".overview-table tbody td:nth-child(2) div")];
    expect(wakesCells.map((cell) => cell.getAttribute("title"))).toEqual(
      wakesCells.map((cell) => cell.textContent),
    );
    expect(wakesCells.some((cell) => cell.textContent.endsWith(", with Parent stream"))).toBe(true);

    openRowMenu(view.host, "Solo stream");
    act(() => {
      menuItem("Wake now").click();
    });
    await settle();
    closeMenu();

    openRowMenu(view.host, "Child stream");
    act(() => {
      menuItem("Wake Parent stream").click();
    });
    await settle();

    expect(dispatch.mock.calls.map(([action]) => action)).toEqual([
      { type: "set_attention", streamId: "solo", change: { state: "active" } },
      { type: "set_attention", streamId: "parent", change: { state: "active" } },
    ]);
  } finally {
    view.cleanup();
  }
});

it("opens a row's unread output from its menu when the next move points elsewhere", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const summary = makePullSummary("polish", repoId, {
    title: "Polish checkout wording",
    nextAction: "Re-review #97",
    author: "ana",
    unread: true,
  });
  const opened: [string, boolean | undefined][] = [];
  const onOpenSource = (s: StreamSummary, unreadOnly?: boolean) => {
    opened.push([s.stream.id, unreadOnly]);
  };
  const view = mountHome([summary], repositories, "inbox", DEFAULT_OVERVIEW, onOpenSource);
  await settle();
  try {
    openRowMenu(view.host, "Polish checkout wording");
    act(() => {
      menuItem("Open unread output").click();
    });
    expect(opened).toEqual([["polish", true]]);
  } finally {
    view.cleanup();
  }
});

it("leaves the Next move cell empty when there is no move and nothing is working", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const quiet = stream("quiet", { repository: repoId });
  quiet.stream.title = "Quiet stream";
  // Readiness that comes from a sub-stream gives this row no next move of its own.
  quiet.readiness.fromStream = { id: "child", title: "Child" };

  const view = mountHome([quiet], repositories);
  await settle();
  try {
    const cell = view.host.querySelector(".overview-table tbody tr td:nth-child(2)");
    if (!cell) throw new Error("Expected a Next move cell");
    // An empty block would be measured at the column's own width and pin it there.
    expect(cell.querySelector(".overview-next-content")).toBeNull();
  } finally {
    view.cleanup();
  }
});

it("shows the full working line on hover when there is no next move", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");

  const busy = stream("busy", { repository: repoId });
  busy.stream.title = "Busy stream";
  busy.readiness.fromStream = { id: "child", title: "Child" };
  busy.status.execution = [
    {
      sessionId: "s-1",
      provider: "claude_code",
      state: "working",
      purpose: null,
      pullRequest: null,
    },
    { sessionId: "s-2", provider: "codex", state: "starting", purpose: null, pullRequest: null },
  ];

  const view = mountHome([busy], repositories);
  await settle();
  try {
    const line = view.host.querySelector(
      ".overview-table tbody tr td:nth-child(2) .overview-next-content",
    );
    expect(line?.textContent).toContain("is working");
    expect(line?.getAttribute("title")).toBe(line?.textContent);
  } finally {
    view.cleanup();
  }
});

it("keeps showing the Welcome screen after adding a repository until the first stream exists", async () => {
  const repositories = await mockBackend.listRepositories();
  const firstRepo = repositories[0];
  if (!firstRepo) throw new Error("Expected a preview repository");

  const onNewStream = vi.fn();
  const view = mountHome([], [firstRepo], "inbox", DEFAULT_OVERVIEW, () => undefined, onNewStream);
  await settle(250);
  try {
    expect(view.host.querySelector(".welcome")).not.toBeNull();
    expect(view.host.querySelector(".overview")).toBeNull();

    const repoStep = view.host.querySelector('section[aria-labelledby="welcome-repository"]');
    expect(repoStep?.getAttribute("data-state")).toBe("done");
    expect(repoStep?.textContent).toContain(firstRepo.repository.clonePath);
    expect(repoStep?.textContent).toContain("Add another");

    const streamStep = view.host.querySelector('section[aria-labelledby="welcome-stream"]');
    expect(streamStep?.getAttribute("data-state")).toBe("active");
    const startButton = streamStep?.querySelector("button");
    if (!(startButton instanceof HTMLButtonElement)) {
      throw new Error("Expected the Step 3 button");
    }
    expect(startButton.disabled).toBe(false);
    act(() => {
      startButton.click();
    });
    expect(onNewStream).toHaveBeenCalledTimes(1);
  } finally {
    view.cleanup();
  }
});

it("does not flash the Welcome screen while streams are still loading", async () => {
  const repositories = await mockBackend.listRepositories();
  const view = mountHome(
    [],
    repositories,
    "inbox",
    DEFAULT_OVERVIEW,
    () => undefined,
    () => undefined,
    true,
  );
  await settle();
  try {
    expect(view.host.querySelector(".welcome")).toBeNull();
    expect(view.host.querySelector(".overview")).not.toBeNull();
  } finally {
    view.cleanup();
  }
});

it("weaves matching GitHub repositories, labels remote streams, and dims offline rows in Overview", async () => {
  const localRepo: RepositoryView = {
    repository: {
      id: "repo-local",
      clonePath: "/tmp/local/mergetray",
      defaultBranch: "main",
      repo: { owner: "mergetray", name: "mergetray" },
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
    health: "ok",
    codexConfigTrusted: false,
  };
  const studioRepo: RepositoryView = {
    ...localRepo,
    repository: {
      ...localRepo.repository,
      id: "repo-studio",
      clonePath: "/tmp/studio/mergetray",
      repo: { owner: "MergeTray", name: "MergeTray" },
    },
  };
  const localStream: StreamSummary = {
    ...stream("s-local", { repository: "repo-local", category: "needs_you" }),
    deviceId: "dev-local",
    deviceName: "MacBook",
  };
  localStream.stream.title = "Local work";
  localStream.stream.deviceId = "dev-local";
  const remoteStream: StreamSummary = {
    ...stream("s-remote", { repository: "repo-studio", category: "needs_you" }),
    deviceId: "dev-studio",
    deviceName: "Studio",
  };
  remoteStream.stream.title = "Studio work";
  remoteStream.stream.deviceId = "dev-studio";

  const view = mountHome(
    [localStream, remoteStream],
    [localRepo, studioRepo],
    "inbox",
    { ...DEFAULT_OVERVIEW, repository: "github:mergetray/mergetray" },
    () => undefined,
    () => undefined,
    false,
    {
      localDeviceId: "dev-local",
      remoteConnections: [
        {
          deviceId: "dev-studio",
          name: "Studio",
          address: "100.64.0.2:47323",
          tailscaleNodeId: null,
          state: { state: "offline", reason: "asleep" },
          lastConnectedAt: 50,
          hasCachedStreams: true,
        },
      ],
    },
  );
  await settle();
  try {
    const rows = [...view.host.querySelectorAll(".overview-table tbody tr")];
    expect(rows).toHaveLength(2);
    const localRow = rows.find((row) => row.textContent.includes("Local work"));
    const remoteRow = rows.find((row) => row.textContent.includes("Studio work"));
    expect(localRow?.querySelector(".overview-device")).toBeNull();
    expect(localRow?.classList.contains("overview-offline")).toBe(false);

    expect(remoteRow?.querySelector(".overview-device")?.textContent).toBe("Studio");
    expect(remoteRow?.classList.contains("overview-offline")).toBe(true);
    expect(remoteRow?.textContent).toContain("Studio is offline");
  } finally {
    view.cleanup();
  }
});

it("folds and unfolds each Waiting section from its heading, and remembers it", async () => {
  const repositories = await mockBackend.listRepositories();
  const repoId = repositories[0]?.repository.id;
  if (!repoId) throw new Error("Expected a preview repository");
  const waiting = (id: string, on: "review" | "checks") => {
    const summary = stream(id, { repository: repoId });
    summary.stream.title = id;
    summary.status.group = "waiting";
    summary.status.waitingOn = on;
    return summary;
  };
  const streams = [
    waiting("review-a", "review"),
    waiting("ci-a", "checks"),
    waiting("ci-b", "checks"),
  ];
  const headings = (host: HTMLElement) => [
    ...host.querySelectorAll<HTMLButtonElement>(".overview-subsection button"),
  ];
  const ci = (host: HTMLElement) => {
    const button = headings(host).find((b) => b.textContent.includes("CI running"));
    if (!button) throw new Error("Expected a CI running heading");
    return button;
  };
  const shown = (host: HTMLElement, title: string) =>
    [
      ...host.querySelectorAll(".overview-table tbody tr:not(.overview-subsection) td:first-child"),
    ].some((cell) => cell.textContent.includes(title));

  const view = mountHome(streams, repositories);
  await settle();
  try {
    // Sections start open; each heading is a button that says so.
    expect(headings(view.host).map((b) => b.getAttribute("aria-expanded"))).toEqual([
      "true",
      "true",
    ]);
    expect(view.host.querySelector(".overview-subsection .stream-group-chevron")).not.toBeNull();
    act(() => {
      ci(view.host).click();
    });
    await settle(0);
    expect(ci(view.host).getAttribute("aria-expanded")).toBe("false");
    // Its rows go; its count stays.
    expect(ci(view.host).textContent).toContain("CI running · 2");
    expect(shown(view.host, "ci-a")).toBe(false);
    expect(shown(view.host, "review-a")).toBe(true);
  } finally {
    view.cleanup();
  }

  // Opening Overview again keeps it folded, until it's opened.
  const again = mountHome(streams, repositories);
  await settle();
  try {
    expect(ci(again.host).getAttribute("aria-expanded")).toBe("false");
    act(() => {
      ci(again.host).click();
    });
    await settle(0);
    expect(ci(again.host).getAttribute("aria-expanded")).toBe("true");
    expect(shown(again.host, "ci-b")).toBe(true);
  } finally {
    again.cleanup();
  }
});

function archivedStream(id: string, title: string, closedAt: number): StreamSummary {
  const summary = stream(id, { category: "done" });
  summary.stream.title = title;
  summary.status.lifecycle = { state: "done", reason: null, changedAt: closedAt, closedBy: null };
  return summary;
}

function archivedTitles(host: HTMLElement): string[] {
  return [...host.querySelectorAll(".overview-table tbody .overview-title button")].map(
    (element) => element.textContent,
  );
}

async function chooseHistory(host: HTMLElement, label: string) {
  const trigger = host.querySelector<HTMLButtonElement>("button[aria-label='Archived history']");
  if (trigger === null) throw new Error("Expected the Archived history select");
  await act(async () => {
    trigger.click();
    await Promise.resolve();
  });
  const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (element) => element.textContent.trim() === label,
  );
  if (option === undefined) throw new Error(`Expected a "${label}" option`);
  await act(async () => {
    option.click();
    await Promise.resolve();
  });
}

function dateInput(host: HTMLElement, label: string): HTMLInputElement {
  const input = host.querySelector(`input[aria-label='${label}']`);
  if (!(input instanceof HTMLInputElement)) throw new Error(`Expected a "${label}" input`);
  return input;
}

it("filters Archived by a custom range that starts as the last 30 days", async () => {
  const now = Date.now();
  const recent = archivedStream("recent", "Closed yesterday", now - 86_400_000);
  const older = archivedStream("older", "Closed ten days ago", now - 10 * 86_400_000);
  const view = mountHome([recent, older], [], "done");
  await settle();
  try {
    await chooseHistory(view.host, "Custom range");

    const from = dateInput(view.host, "Closed from");
    const to = dateInput(view.host, "Closed to");
    expect(from.value).toBe(dateInputValue(now - 30 * 86_400_000));
    expect(to.value).toBe(dateInputValue(now));
    expect(view.host.textContent).toContain(
      `Archived · ${archivedWindowLabel({ history: "custom", from: from.value, to: to.value })}`,
    );
    expect(archivedTitles(view.host)).toHaveLength(2);

    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(
        from,
        dateInputValue(now - 5 * 86_400_000),
      );
      from.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await settle();
    expect(archivedTitles(view.host)).toEqual(["Closed yesterday"]);
    expect(dateInput(view.host, "Closed to").min).toBe(dateInputValue(now - 5 * 86_400_000));
  } finally {
    view.cleanup();
  }
});

it("reads Today from the current day, not the day Overview opened", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  try {
    vi.setSystemTime(new Date(2026, 11, 30, 23, 50));
    const lateYesterday = archivedStream("late", "Closed before midnight", Date.now() - 60_000);
    const view = mountHome([lateYesterday], [], "done");
    await settle();
    try {
      vi.setSystemTime(new Date(2026, 11, 31, 0, 10));
      await chooseHistory(view.host, "Today");
      await settle();
      expect(archivedTitles(view.host)).toEqual([]);
    } finally {
      view.cleanup();
    }
  } finally {
    vi.useRealTimers();
  }
});
