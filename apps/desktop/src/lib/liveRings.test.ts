import { describe, expect, it } from "vitest";
import type { InboxGroup } from "../bindings/InboxGroup";
import { ringExtent, ringFractions, ringRadii, stageSize, HUB_INNER } from "./liveRings";

const RINGS = ["needs_you", "working", "waiting", "idle"] as const;
const counts = (needs_you: number, working: number, waiting: number, idle = 0) => ({
  needs_you,
  working,
  waiting,
  idle,
});

/** Semi-axes in pixels for a card and its counts. */
function layout(width: number, height: number, c: Record<InboxGroup, number>, detailed = false) {
  const extent = ringExtent(width, height, detailed);
  return { extent, radii: ringRadii(ringFractions(c, extent), extent) };
}

describe("ringExtent", () => {
  it("fills the card, leaving only an edge for labels", () => {
    const e = ringExtent(933, 324, false);
    expect(e.x).toBeGreaterThan(933 / 2 - 32);
    expect(e.x).toBeLessThan(933 / 2);
    expect(e.y).toBeGreaterThan(324 / 2 - 24);
    expect(e.y).toBeLessThan(324 / 2);
  });

  it("stretches to a wide card instead of capping the oval", () => {
    const e = ringExtent(1600, 300, false);
    expect(e.x).toBeGreaterThan(800 - 32);
  });

  it("keeps a usable oval in a narrow window", () => {
    const e = ringExtent(320, 260, false);
    expect(e.x).toBeGreaterThan(HUB_INNER + 40);
    expect(e.y).toBeGreaterThan(HUB_INNER + 40);
  });

  it("leaves the full view room for every label", () => {
    const band = ringExtent(1200, 800, false);
    const full = ringExtent(1200, 800, true);
    expect(full.x).toBeLessThan(band.x);
    expect(full.y).toBeLessThan(band.y);
  });
});

describe("ringFractions", () => {
  it("puts the outermost ring at the card's edge", () => {
    const extent = ringExtent(933, 324, false);
    expect(ringFractions(counts(12, 2, 1), extent).waiting).toBe(1);
    const withIdle = ringFractions(counts(12, 2, 1, 5), extent);
    expect(withIdle.idle).toBe(1);
    expect(withIdle.waiting).toBeLessThan(1);
  });

  it("orders the rings from you outward, using the bands between them", () => {
    const extent = ringExtent(933, 324, false);
    for (const c of [counts(12, 2, 1), counts(2, 1, 0), counts(1, 0, 0, 3), counts(0, 0, 0)]) {
      const f = ringFractions(c, extent);
      expect(f.needs_you).toBeGreaterThan(0);
      expect(f.needs_you).toBeLessThan(f.working);
      expect(f.working).toBeLessThan(f.waiting);
      expect(f.waiting).toBeLessThanOrEqual(f.idle);
      // No band hogs the space: the widest is at most three times the narrowest.
      const gaps = [f.working - f.needs_you, f.waiting - f.working];
      expect(Math.max(...gaps)).toBeLessThan(3 * Math.min(...gaps));
    }
  });

  it("gives a crowded Needs you ring room for its labels", () => {
    const { radii } = layout(933, 324, counts(12, 2, 1));
    // Labels stack down each side; neighbours there sit about ry · 2π/n apart.
    expect((radii.needs_you.y * 2 * Math.PI) / 12).toBeGreaterThanOrEqual(17);
    const sparse = layout(933, 324, counts(2, 2, 1));
    expect(radii.needs_you.x).toBeGreaterThan(sparse.radii.needs_you.x);
  });

  it("keeps a sparse graph compact around you", () => {
    const extent = ringExtent(933, 220, false);
    expect(ringFractions(counts(2, 1, 0), extent).needs_you).toBeLessThanOrEqual(0.4);
  });

  it("caps the inner ring, so the outer rings keep their bands", () => {
    const extent = ringExtent(600, 260, false);
    const f = ringFractions(counts(60, 4, 4), extent);
    expect(f.needs_you).toBeLessThanOrEqual(0.62);
    expect(f.waiting - f.working).toBeGreaterThan(0.1);
  });

  it("grows a ring by small steps as its count changes", () => {
    const extent = ringExtent(933, 324, false);
    for (let n = 0; n < 30; n++) {
      const a = ringFractions(counts(n, 2, 1), extent);
      const b = ringFractions(counts(n + 1, 2, 1), extent);
      for (const ring of RINGS) expect(Math.abs(b[ring] - a[ring])).toBeLessThan(0.05);
    }
  });

  it("stays inside the card in a narrow window", () => {
    const { radii } = layout(320, 260, counts(12, 2, 1, 4));
    for (const ring of RINGS) {
      expect(radii[ring].x).toBeGreaterThan(HUB_INNER);
      expect(radii[ring].x).toBeLessThan(160);
      expect(radii[ring].y).toBeLessThan(130);
    }
  });
});

describe("stageSize", () => {
  it("is short for a few streams and tall for a crowd", () => {
    expect(stageSize(counts(1, 1, 0))).toBe("compact");
    expect(stageSize(counts(2, 1, 0, 8))).toBe("compact");
    expect(stageSize(counts(4, 3, 2))).toBe("regular");
    expect(stageSize(counts(12, 2, 1))).toBe("roomy");
  });

  it("changes height only at a few thresholds", () => {
    const sizes = new Set<string>();
    let changes = 0;
    let last = stageSize(counts(0, 0, 0));
    for (let n = 0; n <= 30; n++) {
      const size = stageSize(counts(n, 2, 1));
      sizes.add(size);
      if (size !== last) changes += 1;
      last = size;
    }
    expect(changes).toBeLessThanOrEqual(2);
  });
});
