import { describe, expect, it } from "vitest";
import { createSpin } from "./spin";

const TAU = Math.PI * 2;
/** Always picks the same way round, so angles count up. */
const forward = () => 0;

function run(spin: ReturnType<typeof createSpin>, seconds: number) {
  const angles: number[] = [];
  for (let t = 0; t < seconds; t += 1 / 60) angles.push(spin.step(1 / 60));
  return angles;
}

describe("createSpin", () => {
  it("rests facing front until asked to turn", () => {
    const spin = createSpin(forward);
    expect(spin.moving()).toBe(false);
    expect(spin.step(1)).toBe(0);
  });

  it.each([2, 3])("whirls through %i full turns and stops facing front", (turns) => {
    const spin = createSpin(forward);
    spin.whirl(turns);
    expect(spin.moving()).toBe(true);
    const angles = run(spin, 4);
    expect(Math.max(...angles)).toBeGreaterThan(TAU * turns * 0.95);
    expect(Math.max(...angles)).toBeLessThanOrEqual(TAU * turns);
    expect(angles.at(-1)).toBe(0);
    expect(spin.moving()).toBe(false);
  });

  it("picks a way round at random each time he's asked to whirl", () => {
    const spin = createSpin(() => 0.9);
    spin.whirl(2);
    const angles = run(spin, 4);
    expect(Math.min(...angles)).toBeLessThan(-TAU * 1.9);
    expect(Math.max(...angles)).toBe(0);
  });

  it("does not restart or grow a whirl already under way", () => {
    const spin = createSpin(forward);
    spin.whirl(2);
    const before = run(spin, 0.4).at(-1) ?? 0;
    spin.whirl(2);
    spin.whirl(3);
    expect(spin.step(1 / 60)).toBeGreaterThan(before);
    const angles = run(spin, 4);
    expect(Math.max(...angles)).toBeLessThanOrEqual(TAU * 2);
  });

  it("breaks into a fast whirl now and then while thinking, facing front in between", () => {
    const spin = createSpin(forward);
    spin.think(true);
    const angles = run(spin, 20);
    const starts = angles.filter((angle, i) => angle > 0 && angles[i - 1] === 0).length;
    expect(starts).toBeGreaterThanOrEqual(3);
    expect(starts).toBeLessThanOrEqual(6);
    const front = angles.filter((angle) => angle === 0).length / angles.length;
    expect(front).toBeGreaterThan(0.7);
    expect(spin.moving()).toBe(true);
  });

  it("alternates single and double whirls, with a triple now and then, in about the same time", () => {
    const spin = createSpin(forward);
    spin.think(true);
    const whirls: { turns: number; seconds: number }[] = [];
    let previous = 0;
    let frames = 0;
    for (let i = 0; i < 60 * 40; i += 1) {
      const angle = spin.step(1 / 60);
      if (angle > 0) frames += 1;
      else if (previous > 0) {
        whirls.push({ turns: Math.round(previous / TAU), seconds: frames / 60 });
        frames = 0;
      }
      previous = angle;
    }
    expect(whirls.slice(0, 6).map((whirl) => whirl.turns)).toEqual([1, 2, 1, 2, 1, 3]);
    const seconds = whirls.map((whirl) => whirl.seconds);
    expect(Math.max(...seconds) / Math.min(...seconds)).toBeLessThan(1.3);
  });

  it("picks a way round at random for each whirl", () => {
    const picks = [0.2, 0.9, 0.7, 0.1];
    const spin = createSpin(() => picks.shift() ?? 0);
    spin.think(true);
    const ways: number[] = [];
    let previous = 0;
    for (let i = 0; i < 60 * 20; i += 1) {
      const angle = spin.step(1 / 60);
      if (angle !== 0 && previous === 0) ways.push(Math.sign(angle));
      previous = angle;
    }
    expect(ways.slice(0, 4)).toEqual([1, -1, -1, 1]);
  });

  it("leaps once however many times he goes round", () => {
    const spin = createSpin(forward);
    spin.think(true);
    let peaks = 0;
    let [before, last] = [0, 0];
    for (let i = 0; i < 60 * 14; i += 1) {
      spin.step(1 / 60);
      const leap = spin.leap();
      if (last > before && last >= leap && last > 0.5) peaks += 1;
      [before, last] = [last, leap];
    }
    expect(peaks).toBe(3);
  });

  it("finishes a whirl under way when he stops thinking, then rests", () => {
    const spin = createSpin(forward);
    spin.think(true);
    let angle = 0;
    for (let i = 0; i < 600 && angle < 1; i += 1) angle = spin.step(1 / 60);
    expect(angle).toBeGreaterThanOrEqual(1);
    spin.think(false);
    expect(spin.step(1 / 60)).toBeGreaterThan(angle);
    expect(run(spin, 20).at(-1)).toBe(0);
    expect(spin.moving()).toBe(false);
  });
});
