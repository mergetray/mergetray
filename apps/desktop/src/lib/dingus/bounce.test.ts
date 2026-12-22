import { describe, expect, it } from "vitest";
import { BOUNCE_SECONDS, createBounce } from "./bounce";

function run(bounce: ReturnType<typeof createBounce>, seconds: number) {
  const frames: { hop: number; squash: number }[] = [];
  for (let t = 0; t < seconds; t += 1 / 60) {
    bounce.step(1 / 60);
    frames.push(bounce.now());
  }
  return frames;
}

describe("createBounce", () => {
  it("rests on the spot until clicked", () => {
    const bounce = createBounce();
    expect(bounce.moving()).toBe(false);
    expect(run(bounce, 1).every((f) => f.hop === 0 && f.squash === 0)).toBe(true);
  });

  it("crouches, hops high, then hops again a little, and lands back at rest", () => {
    const bounce = createBounce();
    bounce.start();
    expect(bounce.moving()).toBe(true);
    const frames = run(bounce, BOUNCE_SECONDS + 0.1);
    const hops = frames.map((f) => f.hop);
    // He crouches before leaving the ground.
    const lift = hops.findIndex((hop) => hop > 0);
    expect(Math.max(...frames.slice(0, lift).map((f) => f.squash))).toBeGreaterThan(0.5);
    // Two hops, the second smaller.
    const peaks = hops.filter(
      (hop, i) => hop > 0 && hop >= (hops[i - 1] ?? 0) && hop > (hops[i + 1] ?? 0),
    );
    expect(peaks).toHaveLength(2);
    expect(peaks[0]).toBeGreaterThan(0.95);
    expect(peaks[1]).toBeLessThan(0.4);
    expect(Math.min(...hops)).toBeGreaterThanOrEqual(0);
    expect(Math.max(...frames.map((f) => Math.abs(f.squash)))).toBeLessThanOrEqual(1);
    expect(frames.at(-1)).toEqual({ hop: 0, squash: 0 });
    expect(bounce.moving()).toBe(false);
  });

  it("stretches up as he rises and falls, but not at the top of his hop", () => {
    const bounce = createBounce();
    bounce.start();
    const frames = run(bounce, BOUNCE_SECONDS + 0.1);
    expect(Math.min(...frames.map((f) => f.squash))).toBeLessThan(-0.9);
    const top = frames.reduce((best, f) => (f.hop > best.hop ? f : best));
    expect(Math.abs(top.squash)).toBeLessThan(0.1);
  });

  it("moves smoothly, without jumps from frame to frame", () => {
    const bounce = createBounce();
    bounce.start();
    const frames = run(bounce, BOUNCE_SECONDS + 0.1);
    frames.slice(1).forEach((frame, i) => {
      const before = frames[i] ?? frame;
      expect(Math.abs(frame.hop - before.hop)).toBeLessThan(0.2);
      expect(Math.abs(frame.squash - before.squash)).toBeLessThan(0.5);
    });
  });

  it("does not start again when clicked mid-bounce", () => {
    const bounce = createBounce();
    bounce.start();
    run(bounce, 0.3);
    const before = bounce.now();
    bounce.start();
    expect(bounce.now()).toEqual(before);
    run(bounce, BOUNCE_SECONDS - 0.3 + 0.05);
    expect(bounce.moving()).toBe(false);
  });
});
