import { describe, expect, it } from "vitest";

import { createFrameBudget, createHangWatch } from "./watchdog";

describe("createFrameBudget", () => {
  it("lets a skin that leaves the thread mostly free keep drawing", () => {
    const budget = createFrameBudget({ windowMs: 1000, share: 0.5 });
    // 30 frames a second, 10 ms each: a third of the time.
    for (let now = 0; now < 5000; now += 33) expect(budget.record(now, 10)).toBe(false);
  });

  it("stops a skin that keeps the thread busy for a whole window", () => {
    const budget = createFrameBudget({ windowMs: 1000, share: 0.5 });
    const tripped: number[] = [];
    for (let now = 0; now < 3000; now += 40) if (budget.record(now, 30)) tripped.push(now);
    expect(tripped.length).toBeGreaterThan(0);
    // Not before a full window has been seen.
    expect(tripped[0]).toBeGreaterThanOrEqual(1000);
  });

  it("forgives a burst of slow frames", () => {
    const budget = createFrameBudget({ windowMs: 1000, share: 0.5 });
    let now = 0;
    for (; now < 2000; now += 33) expect(budget.record(now, 4)).toBe(false);
    // A quarter of a second fully busy, then calm again.
    for (const end = now + 250; now < end; now += 50) expect(budget.record(now, 50)).toBe(false);
    for (const end = now + 2000; now < end; now += 33) expect(budget.record(now, 4)).toBe(false);
  });

  it("starts over after a pause in drawing", () => {
    const budget = createFrameBudget({ windowMs: 1000, share: 0.5 });
    for (let now = 0; now < 900; now += 40) budget.record(now, 30);
    // Drawing stopped for a while, then one slow frame: the old ones have aged out.
    expect(budget.record(10_000, 30)).toBe(false);
  });
});

describe("createHangWatch", () => {
  it("is fine while the skin keeps answering", () => {
    const watch = createHangWatch({ intervalMs: 1000, limitMs: 3000 });
    for (let now = 0; now < 10_000; now += 1000) {
      watch.heard(now);
      expect(watch.check(now + 1000)).toBe(false);
    }
  });

  it("calls a skin hung once it hasn't answered for the limit", () => {
    const watch = createHangWatch({ intervalMs: 1000, limitMs: 3000 });
    watch.heard(0);
    expect(watch.check(1000)).toBe(false);
    expect(watch.check(2000)).toBe(false);
    expect(watch.check(3000)).toBe(false);
    expect(watch.check(4000)).toBe(true);
  });

  it("doesn't blame the skin when the app itself was asleep", () => {
    const watch = createHangWatch({ intervalMs: 1000, limitMs: 3000 });
    watch.heard(0);
    expect(watch.check(1000)).toBe(false);
    // The app's own timer was held back for a minute: its checks didn't run, so neither did the skin.
    expect(watch.check(61_000)).toBe(false);
    expect(watch.check(62_000)).toBe(false);
    watch.heard(62_500);
    expect(watch.check(63_000)).toBe(false);
  });
});
