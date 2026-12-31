import { describe, expect, it } from "vitest";

import {
  DEFAULT_OVERVIEW_FILTERS,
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
      ["Other", ["unknown"]],
    ]);
  });

  it("has no sections when nothing is waiting", () => {
    expect(waitingSections([])).toEqual([]);
  });
});
