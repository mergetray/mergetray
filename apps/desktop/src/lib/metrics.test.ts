import { describe, expect, it } from "vitest";

import { DAY, HOUR } from "./format";
import { bucketLabel, bucketWord, levelLabel, marbling } from "./metrics";

const time = (start: number) => new Date(start).toLocaleTimeString(undefined, { hour: "numeric" });
const date = (start: number) =>
  new Date(start).toLocaleDateString(undefined, { month: "short", day: "numeric" });

describe("bucketLabel", () => {
  const start = new Date(2026, 2, 4).getTime();

  it("names an hour, a day, or a week", () => {
    expect(bucketLabel(start + 14 * HOUR, 1)).toBe(time(start + 14 * HOUR));
    expect(bucketLabel(start, 24)).toBe(date(start));
    expect(bucketLabel(start, 168)).toBe(`${date(start)} – 10`);
  });

  it("names both months when a week crosses them", () => {
    const late = new Date(2026, 3, 28).getTime();
    expect(bucketLabel(late, 168)).toBe(`${date(late)} – ${date(late + 6 * DAY)}`);
  });

  it("keeps the date when a clock change moves midnight by an hour", () => {
    for (const shifted of [start - HOUR, start + HOUR]) {
      expect(bucketLabel(shifted, 24)).toBe(date(start));
      expect(bucketLabel(shifted, 168)).toBe(`${date(start)} – 10`);
    }
  });
});

it("says how a chart is divided", () => {
  expect([1, 24, 168].map(bucketWord)).toEqual(["By hour.", "By day.", "By week."]);
});

it("fills the marbling bar cut by cut", () => {
  expect(marbling(0)).toEqual([0, 0, 0, 0, 0]);
  expect(marbling(50)).toEqual([1, 1, 0.5, 0, 0]);
  expect(marbling(100)).toEqual([1, 1, 1, 1, 1]);
});

it("names a Wagyu score's BMS level", () => {
  expect(levelLabel({ level: null, a5: false })).toBeNull();
  expect(levelLabel({ level: 3, a5: false })).toBe("BMS 3");
  expect(levelLabel({ level: 12, a5: true })).toBe("A5 · BMS 12");
});
