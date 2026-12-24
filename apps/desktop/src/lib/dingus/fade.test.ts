import { describe, expect, it } from "vitest";

import { createFade, FADE_SECONDS } from "./fade";

const STEP = 1 / 60;
const run = (fade: ReturnType<typeof createFade>, on: boolean, seconds: number) =>
  Array.from({ length: Math.round(seconds / STEP) }, () => fade.step(on, STEP));

describe("createFade", () => {
  it("goes all the way in and all the way out", () => {
    const fade = createFade();
    expect(run(fade, true, FADE_SECONDS + 0.1).at(-1)).toBe(1);
    expect(fade.fading()).toBe(false);
    expect(run(fade, false, FADE_SECONDS + 0.1).at(-1)).toBe(0);
  });

  it("starts and lands gently", () => {
    const values = [0, ...run(createFade(), true, FADE_SECONDS)];
    const steps = values.slice(1).map((value, i) => value - (values[i] ?? 0));
    const fastest = Math.max(...steps);
    expect(steps[0]).toBeLessThan(fastest / 5);
    expect(steps.at(-1)).toBeLessThan(fastest / 5);
  });

  it("turns back from where it is when the state changes midway", () => {
    const fade = createFade();
    const before = run(fade, true, FADE_SECONDS / 2).at(-1) ?? 0;
    expect(fade.fading()).toBe(true);
    expect(Math.abs(fade.step(false, STEP) - before)).toBeLessThan(0.05);
  });

  it("can be set at once, without fading", () => {
    const fade = createFade();
    fade.set(true);
    expect(fade.value()).toBe(1);
  });
});
