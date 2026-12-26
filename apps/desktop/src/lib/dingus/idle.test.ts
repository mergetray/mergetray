import { describe, expect, it } from "vitest";
import {
  blendPose,
  CALL_SECONDS,
  callFlare,
  callPose,
  IDLE_SECONDS,
  idlePose,
  THINK_SECONDS,
  thinkPose,
} from "./idle";

const samples = Array.from({ length: 600 }, (_, i) => idlePose((i / 600) * IDLE_SECONDS));

describe("idlePose", () => {
  it("loops without a jump", () => {
    const start = Object.values(idlePose(0));
    const end = Object.values(idlePose(IDLE_SECONDS));
    start.forEach((value, i) => {
      expect(end[i]).toBeCloseTo(value, 6);
    });
  });

  it("stays subtle", () => {
    for (const { blink, ...rest } of samples) {
      expect(blink).toBeGreaterThanOrEqual(0);
      expect(blink).toBeLessThanOrEqual(1);
      for (const value of Object.values(rest)) expect(Math.abs(value)).toBeLessThan(0.3);
    }
  });

  it("moves his brows, nose, and moustache, and blinks", () => {
    const range = (pick: (pose: ReturnType<typeof idlePose>) => number) =>
      Math.max(...samples.map(pick)) - Math.min(...samples.map(pick));
    expect(range((p) => p.leftBrowLift)).toBeGreaterThan(0.02);
    expect(range((p) => p.rightBrowLift)).toBeGreaterThan(0.02);
    expect(range((p) => p.noseLift)).toBeGreaterThan(0.01);
    expect(range((p) => p.mouthLift)).toBeGreaterThan(0.01);
    expect(range((p) => p.blink)).toBeGreaterThan(0.9);
  });
  it("breathes and sways on the spot, barely", () => {
    const range = (pick: (pose: ReturnType<typeof idlePose>) => number) =>
      Math.max(...samples.map(pick)) - Math.min(...samples.map(pick));
    expect(range((p) => p.squash)).toBeGreaterThan(0.006);
    expect(range((p) => p.lean)).toBeGreaterThan(0.015);
    for (const { squash, lean } of samples) {
      expect(Math.abs(squash)).toBeLessThan(0.015);
      expect(Math.abs(lean)).toBeLessThan(0.035);
    }
  });
});

describe("thinkPose", () => {
  const thinking = Array.from({ length: 600 }, (_, i) => thinkPose((i / 600) * THINK_SECONDS));

  it("loops without a jump", () => {
    const end = Object.values(thinkPose(THINK_SECONDS));
    Object.values(thinkPose(0)).forEach((value, i) => {
      expect(end[i]).toBeCloseTo(value, 6);
    });
  });

  it("bounces him, where waiting keeps him on the spot", () => {
    expect(Math.max(...thinking.map((p) => p.hop))).toBeGreaterThan(0.1);
    expect(Math.min(...thinking.map((p) => p.hop))).toBeGreaterThanOrEqual(0);
    expect(samples.every((p) => p.hop === 0)).toBe(true);
  });

  it("blends from waiting to thinking", () => {
    const [from, to] = [idlePose(5), thinkPose(5)];
    expect(blendPose(from, to, 0)).toEqual(from);
    expect(blendPose(from, to, 1)).toEqual(to);
    expect(blendPose(from, to, 0.5).hop).toBeCloseTo(to.hop / 2);
  });
});

describe("callPose", () => {
  const calling = Array.from({ length: 1300 }, (_, i) => callPose((i / 1300) * CALL_SECONDS));

  it("loops without a jump", () => {
    const end = Object.values(callPose(CALL_SECONDS));
    Object.values(callPose(0)).forEach((value, i) => {
      expect(end[i]).toBeCloseTo(value, 6);
    });
    expect(callFlare(CALL_SECONDS)).toBeCloseTo(callFlare(0), 6);
  });

  it("hops for attention with raised brows, resting in between", () => {
    expect(Math.max(...calling.map((p) => p.hop))).toBeGreaterThan(0.08);
    const resting = calling.filter((p) => p.hop === 0).length / calling.length;
    expect(resting).toBeGreaterThan(0.5);
    expect(Math.min(...calling.map((p) => p.leftBrowLift))).toBeGreaterThan(0);
  });

  it("hops at uneven moments, so it never feels timed", () => {
    const starts = calling.flatMap((p, i) =>
      p.hop > 0 && calling[i - 1]?.hop === 0 ? [(i / 1300) * CALL_SECONDS] : [],
    );
    const gaps = starts.slice(1).map((start, i) => start - (starts[i] ?? 0));
    expect(gaps.length).toBeGreaterThanOrEqual(3);
    expect(Math.max(...gaps) / Math.min(...gaps)).toBeGreaterThan(1.5);
  });

  it("flares his glow with each hop", () => {
    calling.forEach((pose, i) => {
      if (pose.hop > 0.05) expect(callFlare((i / 1300) * CALL_SECONDS)).toBeGreaterThan(0.05);
    });
  });
});
