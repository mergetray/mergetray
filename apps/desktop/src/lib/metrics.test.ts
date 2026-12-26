import { describe, expect, it } from "vitest";

import {
  countChange,
  durationChange,
  grainFor,
  grainsFor,
  insightParts,
  scaleColors,
  seriesColors,
} from "./metrics";

describe("changes", () => {
  it("compare with the previous period", () => {
    expect(countChange(5, 3)?.text).toBe("+2 vs. previous period");
    expect(countChange(3, 5)?.text).toBe("−2 vs. previous period");
    expect(countChange(4, 4)?.text).toBe("same as previous period");
    expect(countChange(0, 0)).toBeNull();
    expect(durationChange(50, 100)?.text).toBe("50% faster vs. previous period");
    expect(durationChange(150, 100)?.text).toBe("50% slower vs. previous period");
    expect(durationChange(101, 100)?.text).toBe("about the same as previous period");
  });

  it("point the way the number moved, and say whether that's good", () => {
    expect(countChange(5, 3)).toMatchObject({ direction: "up", amount: "2", good: true });
    expect(countChange(3, 5)).toMatchObject({ direction: "down", amount: "2", good: false });
    expect(countChange(4, 4)).toMatchObject({ direction: "flat", good: null });
    // Slower is up, and bad; faster is down, and good.
    expect(durationChange(150, 100)).toMatchObject({ direction: "up", amount: "50%", good: false });
    expect(durationChange(50, 100)).toMatchObject({ direction: "down", amount: "50%", good: true });
  });
});

describe("grainsFor", () => {
  it("offers coarser grains as the period grows", () => {
    expect(grainsFor(7)).toEqual(["day"]);
    expect(grainsFor(30)).toEqual(["day", "week"]);
    expect(grainsFor(90)).toEqual(["day", "week", "month"]);
    expect(grainsFor(365)).toEqual(["day", "week", "month", "quarter"]);
  });
});

describe("grainFor", () => {
  it("follows the period until the person picks", () => {
    expect(grainFor(30, null)).toBe("day");
    expect(grainFor(90, null)).toBe("week");
    expect(grainFor(365, "day")).toBe("day");
    expect(grainFor(30, "week")).toBe("week");
    expect(grainFor(365, "quarter")).toBe("quarter");
  });

  it("falls back to the period's default when it doesn't offer the pick", () => {
    expect(grainFor(7, "week")).toBe("day");
    expect(grainFor(30, "month")).toBe("day");
    expect(grainFor(90, "quarter")).toBe("week");
  });
});

describe("scaleColors", () => {
  it("spreads series evenly over the five Plasma stops", () => {
    expect(scaleColors(0)).toEqual([]);
    expect(scaleColors(1)).toEqual(["var(--plasma-1)"]);
    expect(scaleColors(2)).toEqual(["var(--plasma-1)", "var(--plasma-5)"]);
    expect(scaleColors(3)).toEqual(["var(--plasma-1)", "var(--plasma-3)", "var(--plasma-5)"]);
    expect(scaleColors(5)).toEqual([1, 2, 3, 4, 5].map((stop) => `var(--plasma-${String(stop)})`));
  });

  it("never names a stop past the fifth", () => {
    expect(scaleColors(8).every((color) => /^var\(--plasma-[1-5]\)$/.test(color))).toBe(true);
  });
});

describe("seriesColors", () => {
  it("colors named series from the scale and Other gray", () => {
    expect(seriesColors([{ slot: 6 }, { slot: 7 }, { slot: 0 }])).toEqual([
      "var(--plasma-1)",
      "var(--plasma-5)",
      "var(--series-other)",
    ]);
  });
});

describe("insightParts", () => {
  it("leads with the clause before a colon", () => {
    expect(
      insightParts("Streams are finishing faster: a median of 2.6 days, down from 3.4."),
    ).toEqual({
      lead: "Streams are finishing faster",
      rest: "a median of 2.6 days, down from 3.4.",
    });
  });

  it("leads with the first sentence when there's more", () => {
    expect(
      insightParts(
        "Checks failed 9 times on 5 pull requests. Having agents run the checks first saves round trips.",
      ),
    ).toEqual({
      lead: "Checks failed 9 times on 5 pull requests.",
      rest: "Having agents run the checks first saves round trips.",
    });
  });

  it("keeps a single sentence whole", () => {
    expect(insightParts("You finished 27 streams.")).toEqual({
      lead: "You finished 27 streams.",
      rest: "",
    });
  });

  it("doesn't split inside a number", () => {
    expect(insightParts("Streams took 2.6 days. Faster than before.")).toEqual({
      lead: "Streams took 2.6 days.",
      rest: "Faster than before.",
    });
  });
});
