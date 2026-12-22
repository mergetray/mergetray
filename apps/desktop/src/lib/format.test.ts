import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  HOUR,
  actionLabel,
  reviewCountLabel,
  shortDate,
  startOfDay,
  startsNewSitting,
} from "./format";

it("formats action kinds in consistent sentence-cased past tense", () => {
  for (const kind of [
    "set_settings",
    "start_stream_work",
    "edit_context",
    "continue_stream_run",
    "merge_pull_request",
    "clean_up_worktrees",
    "approve_workflow",
    "attach_workflow",
    "run_workflow_now",
  ]) {
    const label = actionLabel(kind);
    expect(label[0]).toBe(label[0]?.toUpperCase());
    expect(label).not.toContain("_");
    expect(label).not.toBe(kind.replaceAll("_", " "));
  }
  expect(actionLabel("some_future_action")).toBe("Some future action");
});

it("pluralizes review counts grammatically", () => {
  expect(reviewCountLabel(1)).toBe("1 needs review");
  expect(reviewCountLabel(2)).toBe("2 need review");
});

describe("shortDate", () => {
  const now = new Date(2026, 11, 21, 22, 0);
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(now);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("shows only the time for today", () => {
    const today = new Date(2026, 11, 21, 9, 5).getTime();
    expect(shortDate(today)).toBe(
      new Date(today).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }),
    );
  });

  it("drops the year within this year", () => {
    const earlier = shortDate(new Date(2026, 2, 4, 9, 5).getTime());
    expect(earlier).not.toContain("2026");
    expect(earlier).toContain("4");
    expect(shortDate(new Date(2026, 11, 20, 23, 59).getTime())).toContain("20");
  });

  it("shows the full date for another year", () => {
    expect(shortDate(new Date(2025, 11, 21, 9, 5).getTime())).toContain("2025");
  });

  it("compares against a given reference instead of now", () => {
    const start = new Date(2026, 2, 4, 9, 0).getTime();
    const finish = new Date(2026, 2, 4, 9, 55).getTime();
    expect(shortDate(finish, start)).toBe(
      new Date(finish).toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" }),
    );
    const pastMidnight = shortDate(new Date(2026, 2, 5, 0, 10).getTime(), start);
    expect(pastMidnight).toContain("5");
    expect(pastMidnight).not.toContain("2026");
    expect(shortDate(new Date(2027, 0, 1, 0, 10).getTime(), start)).toContain("2027");
  });
});

describe("startOfDay", () => {
  it("is local midnight of the given time's day", () => {
    expect(startOfDay(new Date(2026, 11, 21, 22, 0).getTime())).toBe(
      new Date(2026, 11, 21).getTime(),
    );
  });
});

describe("startsNewSitting", () => {
  const start = new Date(2026, 11, 21, 21, 0).getTime();

  it("is true for the first turn", () => {
    expect(startsNewSitting(null, start)).toBe(true);
  });

  it("is false for a turn soon after the previous one", () => {
    expect(startsNewSitting(start - 5 * 60_000, start)).toBe(false);
    expect(startsNewSitting(start - HOUR, start)).toBe(false);
  });

  it("is true after more than an hour", () => {
    expect(startsNewSitting(start - HOUR - 1, start)).toBe(true);
  });

  it("is true on a new day, however close", () => {
    const midnight = new Date(2026, 11, 22, 0, 1).getTime();
    expect(startsNewSitting(new Date(2026, 11, 21, 23, 58).getTime(), midnight)).toBe(true);
  });
});
