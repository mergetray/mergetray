import { describe, expect, it } from "vitest";

import { dropRepeatedYears, niceTicks, spaceContexts, timeTicks, tooltipDate } from "./timeAxis";

const HOUR = 3_600_000;

/** Local midnights, `count` buckets of `step` days from the given date. */
function starts(year: number, month: number, day: number, count: number, step = 1): number[] {
  return Array.from({ length: count }, (_, index) =>
    new Date(year, month, day + index * step).getTime(),
  );
}

/** Firsts of the month, `count` buckets of `step` months from the given month. */
function monthStarts(year: number, month: number, count: number, step = 1): number[] {
  return Array.from({ length: count }, (_, index) =>
    new Date(year, month + index * step, 1).getTime(),
  );
}

describe("niceTicks", () => {
  it("lands on round steps", () => {
    expect(niceTicks(5400)).toEqual([0, 2000, 4000, 6000]);
    expect(niceTicks(1_200_000)).toEqual([0, 500_000, 1_000_000, 1_500_000]);
    expect(niceTicks(1)).toEqual([0, 0.25, 0.5, 0.75, 1]);
  });

  it("keeps counts whole", () => {
    expect(niceTicks(0, { integer: true })).toEqual([0, 1]);
    expect(niceTicks(1, { integer: true })).toEqual([0, 1]);
    expect(niceTicks(7, { integer: true })).toEqual([0, 2, 4, 6, 8]);
    expect(niceTicks(13, { integer: true })).toEqual([0, 5, 10, 15]);
  });

  it("still has a scale with nothing to show", () => {
    expect(niceTicks(0)).toEqual([0, 1]);
  });
});

describe("timeTicks", () => {
  it("puts the day under each tick and the month where it changes", () => {
    const ticks = timeTicks(starts(2026, 0, 28, 6), "day", 10);
    expect(ticks.map((tick) => tick.label)).toEqual(["28", "29", "30", "31", "1", "2"]);
    expect(ticks.map((tick) => tick.context)).toEqual([
      "Jan 2026",
      undefined,
      undefined,
      undefined,
      "Feb 2026",
      undefined,
    ]);
  });

  it("always names the month under the first tick", () => {
    const ticks = timeTicks(starts(2026, 2, 10, 7), "day", 10);
    expect(ticks[0]).toEqual({ index: 0, label: "10", context: "Mar 2026" });
    expect(ticks.slice(1).every((tick) => tick.context === undefined)).toBe(true);
  });

  it("thins daily ticks to fit, evenly", () => {
    const ticks = timeTicks(starts(2026, 10, 27, 30), "day", 8);
    expect(ticks.length).toBeLessThanOrEqual(8);
    expect(ticks.map((tick) => tick.index)).toEqual([0, 4, 8, 12, 16, 20, 24, 28]);
    expect(ticks[0]?.context).toBe("Nov 2026");
    // Nov 27 + 4 = Dec 1: the month changes on a shown tick.
    expect(ticks[1]).toEqual({ index: 4, label: "1", context: "Dec 2026" });
  });

  it("thins weekly ticks to fit", () => {
    const ticks = timeTicks(starts(2026, 8, 28, 13, 7), "week", 5);
    expect(ticks.length).toBeLessThanOrEqual(5);
    expect(ticks[0]).toEqual({ index: 0, label: "28", context: "Sep 2026" });
  });

  it("names the month on a shown tick after a thinned-out change", () => {
    // Weekly from Sep 28: Oct 5 (index 1) is skipped, Oct 12 (index 2) shows.
    const ticks = timeTicks(starts(2026, 8, 28, 13, 7), "week", 7);
    expect(ticks[1]).toEqual({ index: 2, label: "12", context: "Oct 2026" });
  });

  it("labels month starts over a year, with the year under January", () => {
    const ticks = timeTicks(starts(2025, 11, 29, 53, 7), "week", 12);
    expect(ticks.map((tick) => tick.label)).toEqual([
      "Jan",
      "Feb",
      "Mar",
      "Apr",
      "May",
      "Jun",
      "Jul",
      "Aug",
      "Sep",
      "Oct",
      "Nov",
      "Dec",
    ]);
    expect(ticks[0]).toEqual({ index: 1, label: "Jan", context: "2026" });
    expect(ticks.slice(1).every((tick) => tick.context === undefined)).toBe(true);
  });

  it("names the year under the first month and January", () => {
    const ticks = timeTicks(starts(2025, 5, 2, 53, 7), "week", 13);
    expect(ticks[0]).toEqual({ index: 0, label: "Jun", context: "2025" });
    const january = ticks.find((tick) => tick.label === "Jan");
    expect(january?.context).toBe("2026");
    expect(ticks.filter((tick) => tick.context !== undefined)).toHaveLength(2);
  });

  it("thins months to fit and keeps the year on a shown tick", () => {
    const ticks = timeTicks(starts(2025, 5, 2, 53, 7), "week", 7);
    expect(ticks.length).toBeLessThanOrEqual(7);
    expect(ticks.map((tick) => tick.label)).toEqual([
      "Jun",
      "Aug",
      "Oct",
      "Dec",
      "Feb",
      "Apr",
      "Jun",
    ]);
    expect(ticks.find((tick) => tick.label === "Feb")?.context).toBe("2026");
  });

  it("ticks every month by month, with the year under the first and January", () => {
    const ticks = timeTicks(monthStarts(2025, 10, 4), "month", 12);
    expect(ticks).toEqual([
      { index: 0, label: "Nov", context: "2025" },
      { index: 1, label: "Dec" },
      { index: 2, label: "Jan", context: "2026" },
      { index: 3, label: "Feb" },
    ]);
  });

  it("names quarters, with the year under the first and Q1", () => {
    const ticks = timeTicks(monthStarts(2025, 9, 5, 3), "quarter", 12);
    expect(ticks).toEqual([
      { index: 0, label: "Q4", context: "2025" },
      { index: 1, label: "Q1", context: "2026" },
      { index: 2, label: "Q2" },
      { index: 3, label: "Q3" },
      { index: 4, label: "Q4" },
    ]);
  });

  it("has nothing to show without buckets", () => {
    expect(timeTicks([], "day", 8)).toEqual([]);
  });

  it("reads the right day for buckets on the other side of a DST change", () => {
    // The core uses one offset for the whole period, so buckets past a DST
    // change start an hour before or after local midnight.
    const days = starts(2026, 1, 27, 4);
    const shifted = days.map((start, index) => start + (index < 2 ? -HOUR : HOUR));
    const ticks = timeTicks(shifted, "day", 10);
    expect(ticks.map((tick) => tick.label)).toEqual(["27", "28", "1", "2"]);
    expect(ticks.map((tick) => tick.context)).toEqual([
      "Feb 2026",
      undefined,
      "Mar 2026",
      undefined,
    ]);
  });

  it("finds month starts across a DST change", () => {
    const shifted = starts(2025, 9, 6, 26, 7).map((start) => start - HOUR);
    const ticks = timeTicks(shifted, "week", 12);
    expect(ticks.map((tick) => tick.label)).toEqual(["Oct", "Nov", "Dec", "Jan", "Feb", "Mar"]);
    // Nov 3, Dec 1, Jan 5, Feb 2 and Mar 2 start each month. Read an hour
    // early, Dec 1 would fall in November and December would start a week late.
    expect(ticks.map((tick) => tick.index)).toEqual([0, 4, 8, 13, 17, 21]);
  });

  it("names the right month an hour before its first", () => {
    const shifted = monthStarts(2026, 2, 2).map((start) => start - HOUR);
    expect(timeTicks(shifted, "month", 12).map((tick) => tick.label)).toEqual(["Mar", "Apr"]);
  });
});

describe("spaceContexts", () => {
  it("drops the first month when the next one would overlap it", () => {
    // 90 days from Sep 28: ticks every 7 days put Oct 5 right after Sep 28.
    const ticks = timeTicks(starts(2026, 8, 28, 90), "day", 13);
    expect(ticks[0]?.context).toBe("Sep 2026");
    expect(ticks[1]).toEqual({ index: 7, label: "5", context: "Oct 2026" });

    // Two "Mmm YYYY" lines need (8 + 8 / 2) × 6.5 = 78px; these are 45.5px apart.
    const spaced = spaceContexts(ticks, 6.5, 6.5);
    expect(spaced[0]).toEqual({ index: 0, label: "28" });
    expect(spaced[1]).toEqual({ index: 7, label: "5", context: "Oct 2026" });
    const months = spaced.flatMap((tick) => (tick.context === undefined ? [] : [tick.context]));
    expect(months).toEqual(["Oct 2026", "Nov 2026", "Dec 2026"]);
  });

  it("keeps months that have room", () => {
    const ticks = timeTicks(starts(2026, 8, 28, 90), "day", 13);
    expect(spaceContexts(ticks, 12, 6.5)).toEqual(ticks);
  });

  it("gives a year line the room a year needs", () => {
    // A Year range from Dec 10: Dec at index 0, Jan at index 4 (Jan 7).
    const ticks = timeTicks(starts(2025, 11, 10, 53, 7), "week", 13);
    expect(ticks[0]).toEqual({ index: 0, label: "Dec", context: "2025" });
    expect(ticks[1]).toEqual({ index: 4, label: "Jan", context: "2026" });
    // Two years need (4 + 4 / 2) × 6.5 = 39px: 44px apart is enough.
    expect(spaceContexts(ticks, 11, 6.5)).toEqual(ticks);
    // 32px apart isn't.
    expect(spaceContexts(ticks, 8, 6.5)[0]).toEqual({ index: 0, label: "Dec" });
  });
});

describe("dropRepeatedYears", () => {
  function contexts(ticks: readonly { context?: string }[]): (string | undefined)[] {
    return ticks.map((tick) => tick.context);
  }

  it("names the year under the first month only", () => {
    const ticks = dropRepeatedYears(timeTicks(starts(2026, 0, 28, 6), "day", 10));
    expect(contexts(ticks)).toEqual([
      "Jan 2026",
      undefined,
      undefined,
      undefined,
      "Feb",
      undefined,
    ]);
  });

  it("names it again where the year rolls over", () => {
    const ticks = dropRepeatedYears(timeTicks(starts(2026, 10, 29, 36), "day", 36));
    const shown = contexts(ticks).filter((context) => context !== undefined);
    expect(shown).toEqual(["Nov 2026", "Dec", "Jan 2027"]);
  });

  it("moves the year to the first month left after spacing", () => {
    // 90 days from Sep 28: spacing drops "Sep 2026", so Oct carries the year.
    const ticks = dropRepeatedYears(
      spaceContexts(timeTicks(starts(2026, 8, 28, 90), "day", 13), 6.5, 6.5),
    );
    const shown = contexts(ticks).filter((context) => context !== undefined);
    expect(shown).toEqual(["Oct 2026", "Nov", "Dec"]);
  });

  it("leaves month ticks' years alone", () => {
    const ticks = timeTicks(starts(2025, 5, 2, 53, 7), "week", 13);
    expect(dropRepeatedYears(ticks)).toEqual(ticks);
  });
});

describe("tooltipDate", () => {
  it("names the day", () => {
    expect(tooltipDate(new Date(2026, 6, 10).getTime(), "day")).toBe("Fri, Jul 10, 2026");
  });

  it("spans a week", () => {
    expect(tooltipDate(new Date(2026, 6, 6).getTime(), "week")).toBe("Jul 6 – 12, 2026");
    expect(tooltipDate(new Date(2026, 5, 29).getTime(), "week")).toBe("Jun 29 – Jul 5, 2026");
    expect(tooltipDate(new Date(2026, 11, 28).getTime(), "week")).toBe(
      "Dec 28, 2026 – Jan 3, 2027",
    );
  });

  it("names the month or quarter", () => {
    expect(tooltipDate(new Date(2026, 6, 1).getTime(), "month")).toBe("Jul 2026");
    expect(tooltipDate(new Date(2026, 6, 1).getTime(), "quarter")).toBe("Q3 2026 (Jul – Sep)");
    expect(tooltipDate(new Date(2026, 9, 1).getTime(), "quarter")).toBe("Q4 2026 (Oct – Dec)");
  });

  it("names the right day an hour either side of midnight", () => {
    const midnight = new Date(2026, 2, 1).getTime();
    expect(tooltipDate(midnight - HOUR, "day")).toBe("Sun, Mar 1, 2026");
    expect(tooltipDate(midnight + HOUR, "day")).toBe("Sun, Mar 1, 2026");
    expect(tooltipDate(midnight - HOUR, "week")).toBe("Mar 1 – 7, 2026");
  });
});
