import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import {
  HOUR,
  actionLabel,
  actionRecordLabel,
  dateInputValue,
  hourOptions,
  localWake,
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

function wakeAt(date: string, hour: number): Date {
  const wake = localWake(date, hour);
  if (wake === null) throw new Error(`Expected ${date} to be a date`);
  return new Date(wake);
}

describe("custom snooze times", () => {
  it("wakes at the chosen local hour on the chosen date", () => {
    const wake = wakeAt("2026-03-04", 9);
    expect([wake.getFullYear(), wake.getMonth(), wake.getDate()]).toEqual([2026, 2, 4]);
    expect([wake.getHours(), wake.getMinutes(), wake.getSeconds()]).toEqual([9, 0, 0]);
  });

  it("covers midnight and the last hour of the day", () => {
    expect(wakeAt("2026-12-31", 0).getHours()).toBe(0);
    const late = wakeAt("2026-12-31", 23);
    expect([late.getFullYear(), late.getMonth(), late.getDate(), late.getHours()]).toEqual([
      2026, 11, 31, 23,
    ]);
  });

  it("keeps the local hour across a daylight saving change", () => {
    for (const date of ["2026-03-08", "2026-03-29", "2026-11-01", "2026-10-25"]) {
      expect(wakeAt(date, 9).getHours()).toBe(9);
    }
  });

  it("rejects dates that aren't YYYY-MM-DD", () => {
    expect(localWake("", 9)).toBeNull();
    expect(localWake("2026-13-01", 9)).toBeNull();
    expect(localWake("2026-02-30", 9)).toBeNull();
  });

  it("formats a local date for a date input", () => {
    expect(dateInputValue(new Date(2026, 0, 5, 23, 30).getTime())).toBe("2026-01-05");
    expect(dateInputValue(new Date(2026, 11, 31, 0, 0).getTime())).toBe("2026-12-31");
  });

  it("offers every hour of the day", () => {
    expect(hourOptions).toHaveLength(24);
    expect(hourOptions.map((option) => option.value)).toEqual(
      Array.from({ length: 24 }, (_, hour) => String(hour)),
    );
    expect(hourOptions[0]?.label).toBe("12 AM");
    expect(hourOptions[1]?.label).toBe("1 AM");
    expect(hourOptions[9]?.label).toBe("9 AM");
    expect(hourOptions[12]?.label).toBe("12 PM");
    expect(hourOptions[23]?.label).toBe("11 PM");
  });
});

it("labels a sketch redo as a redo, not an undo", () => {
  expect(actionRecordLabel("undo_draft", { type: "undo_draft", redo: true })).toBe(
    "Redid a sketch change",
  );
  expect(actionRecordLabel("undo_draft", { type: "undo_draft", redo: false })).toBe(
    "Undid a sketch change",
  );
  expect(actionRecordLabel("merge_pull_request", null)).toBe(actionLabel("merge_pull_request"));
});
