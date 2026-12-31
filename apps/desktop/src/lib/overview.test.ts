import { describe, expect, it } from "vitest";

import {
  DEFAULT_OVERVIEW_FILTERS,
  archivedWindow,
  archivedWindowLabel,
  doneStreams,
  activePopoverFilters,
  popoverFilterKeys,
  resetPopoverFilters,
  searchStreamStatus,
  waitingSections,
} from "./overview";
import { stream } from "./streamFixture.test-support";
import type { WaitingOn } from "../bindings/WaitingOn";

describe("searchStreamStatus", () => {
  it("reports semantic inbox groups instead of generic Active", () => {
    const needsYou = stream("needs-you");
    needsYou.status.group = "needs_you";
    expect(searchStreamStatus(needsYou)).toEqual({ label: "Needs you", tone: "warning" });

    const working = stream("working");
    working.status.group = "working";
    expect(searchStreamStatus(working)).toEqual({ label: "Working", tone: "accent" });

    const waiting = stream("waiting");
    waiting.status.group = "waiting";
    expect(searchStreamStatus(waiting)).toEqual({ label: "Waiting", tone: "neutral" });

    const idle = stream("idle");
    idle.status.group = "idle";
    expect(searchStreamStatus(idle)).toEqual({ label: "Idle", tone: "muted" });
  });

  it("reports Archived, Snoozed, and Team ahead of inbox group", () => {
    const archived = stream("archived", { attention: "done" });
    archived.status.lifecycle.state = "done";
    archived.status.group = null;
    expect(searchStreamStatus(archived)).toEqual({ label: "Archived", tone: "muted" });

    const snoozed = stream("snoozed", { attention: "snoozed" });
    snoozed.status.snooze.effective = {
      source: { id: "snoozed", title: "snoozed" },
      scope: "stream",
      snoozedAt: 10,
      wake: { kind: "activity", fallbackAt: 500 },
    };
    expect(searchStreamStatus(snoozed)).toEqual({ label: "Snoozed", tone: "muted" });

    const team = stream("team");
    team.status.involvement = "team";
    team.status.group = "waiting";
    expect(searchStreamStatus(team)).toEqual({ label: "Team", tone: "neutral" });
  });
});

describe("overview popover filter helpers", () => {
  it("keeps mode-specific secondary facets in the Filters popover", () => {
    expect(popoverFilterKeys("inbox")).toEqual([
      "review",
      "checks",
      "prFact",
      "author",
      "responsible",
    ]);
    expect(popoverFilterKeys("pr")).toEqual([
      "signal",
      "review",
      "checks",
      "prFact",
      "author",
      "responsible",
    ]);
    expect(popoverFilterKeys("done")).toEqual([
      "signal",
      "delivery",
      "review",
      "checks",
      "prFact",
      "author",
      "responsible",
    ]);
  });

  it("lists and resets only active popover filters for the current mode", () => {
    const state = {
      ...DEFAULT_OVERVIEW_FILTERS,
      signal: "needs_you",
      checks: "failing",
      author: "you",
    };

    expect(activePopoverFilters(state, "inbox")).toEqual([
      { key: "checks", value: "failing" },
      { key: "author", value: "you" },
    ]);
    expect(activePopoverFilters(state, "pr")).toEqual([
      { key: "signal", value: "needs_you" },
      { key: "checks", value: "failing" },
      { key: "author", value: "you" },
    ]);

    expect(resetPopoverFilters(state, "inbox")).toEqual({
      ...DEFAULT_OVERVIEW_FILTERS,
      signal: "needs_you",
    });
    expect(resetPopoverFilters(state, "pr")).toEqual(DEFAULT_OVERVIEW_FILTERS);
  });
});

describe("waitingSections", () => {
  const waiting = (id: string, on: WaitingOn | null) => {
    const s = stream(id);
    s.status.group = "waiting";
    s.status.waitingOn = on;
    return s;
  };

  it("splits Waiting streams by what they wait on, in a fixed order, keeping row order", () => {
    const rows = [
      waiting("checks-a", "checks"),
      waiting("build", "sub_streams"),
      waiting("coordinator", "events"),
      waiting("review", "review"),
      waiting("checks-b", "checks"),
      waiting("unknown", null),
    ];
    expect(
      waitingSections(rows).map((section) => [section.label, section.rows.map((s) => s.stream.id)]),
    ).toEqual([
      ["Waiting for review", ["review"]],
      ["CI running", ["checks-a", "checks-b"]],
      ["Being built", ["build"]],
      ["Waiting for other work", ["coordinator"]],
      ["Other", ["unknown"]],
    ]);
  });

  it("has no sections when nothing is waiting", () => {
    expect(waitingSections([])).toEqual([]);
  });
});

describe("archived history", () => {
  // Wednesday, 30 December 2026, 15:00 local time.
  const now = new Date(2026, 11, 30, 15, 0, 0).getTime();
  const day = 86_400_000;

  it("reaches back a fixed number of days for the preset windows", () => {
    expect(archivedWindow({ history: "7d", from: "", to: "" }, now)).toEqual({
      since: now - 7 * day,
      until: null,
    });
    expect(archivedWindow({ history: "30d", from: "", to: "" }, now)).toEqual({
      since: now - 30 * day,
      until: null,
    });
    expect(archivedWindow({ history: "90d", from: "", to: "" }, now)).toEqual({
      since: now - 90 * day,
      until: null,
    });
    expect(archivedWindow({ history: "365d", from: "", to: "" }, now)).toEqual({
      since: now - 365 * day,
      until: null,
    });
  });

  it("starts today at local midnight", () => {
    expect(archivedWindow({ history: "today", from: "", to: "" }, now)).toEqual({
      since: new Date(2026, 11, 30).getTime(),
      until: null,
    });
  });

  it("has no bounds for all history", () => {
    expect(archivedWindow({ history: "all", from: "", to: "" }, now)).toEqual({
      since: null,
      until: null,
    });
  });

  it("covers whole local days for a custom range, either end optional", () => {
    expect(
      archivedWindow({ history: "custom", from: "2026-12-01", to: "2026-12-15" }, now),
    ).toEqual({
      since: new Date(2026, 11, 1).getTime(),
      until: new Date(2026, 11, 16).getTime(),
    });
    expect(archivedWindow({ history: "custom", from: "", to: "2026-12-15" }, now)).toEqual({
      since: null,
      until: new Date(2026, 11, 16).getTime(),
    });
    expect(archivedWindow({ history: "custom", from: "2026-12-01", to: "" }, now)).toEqual({
      since: new Date(2026, 11, 1).getTime(),
      until: null,
    });
  });

  it("reads a custom range entered backwards in date order", () => {
    const backwards = { history: "custom", from: "2026-12-15", to: "2026-12-01" };
    expect(archivedWindow(backwards, now)).toEqual({
      since: new Date(2026, 11, 1).getTime(),
      until: new Date(2026, 11, 16).getTime(),
    });
    expect(archivedWindowLabel(backwards)).toBe("Dec 1, 2026 – Dec 15, 2026");
  });

  it("labels each window, naming the dates of a custom range", () => {
    expect(archivedWindowLabel({ history: "30d", from: "", to: "" })).toBe("Last 30 days");
    expect(archivedWindowLabel({ history: "all", from: "", to: "" })).toBe("All history");
    expect(archivedWindowLabel({ history: "custom", from: "2026-12-01", to: "2026-12-15" })).toBe(
      "Dec 1, 2026 – Dec 15, 2026",
    );
    expect(archivedWindowLabel({ history: "custom", from: "2026-12-01", to: "" })).toBe(
      "Since Dec 1, 2026",
    );
    expect(archivedWindowLabel({ history: "custom", from: "", to: "2026-12-15" })).toBe(
      "Until Dec 15, 2026",
    );
    expect(archivedWindowLabel({ history: "custom", from: "", to: "" })).toBe("Custom range");
  });

  it("keeps archived streams inside the window", () => {
    const at = (id: string, changedAt: number | null) => {
      const summary = stream(id);
      summary.status.lifecycle = { ...summary.status.lifecycle, state: "done", changedAt };
      return summary;
    };
    const early = at("early", new Date(2026, 10, 30, 23).getTime());
    const inside = at("inside", new Date(2026, 11, 15, 23).getTime());
    const late = at("late", new Date(2026, 11, 16, 0).getTime());
    const unknown = at("unknown", null);
    const open = stream("open");
    const all = [early, inside, late, unknown, open];
    const ids = (window: { since: number | null; until: number | null }) =>
      doneStreams(all, window).map((s) => s.stream.id);

    expect(ids({ since: null, until: null })).toEqual(["early", "inside", "late", "unknown"]);
    expect(
      ids({ since: new Date(2026, 11, 1).getTime(), until: new Date(2026, 11, 16).getTime() }),
    ).toEqual(["inside"]);
    expect(ids({ since: null, until: new Date(2026, 11, 16).getTime() })).toEqual([
      "early",
      "inside",
    ]);
  });
});
