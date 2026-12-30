import { describe, expect, it } from "vitest";
import { angleDelta, moveGesture, pointerAngle, pressGesture, releaseGesture } from "./liveGesture";

describe("pointerAngle", () => {
  it("reads the angle around you on the oval rings", () => {
    expect(pointerAngle(200, 0, 200, 50)).toBeCloseTo(0, 10);
    expect(pointerAngle(0, 50, 200, 50)).toBeCloseTo(Math.PI / 2, 10);
    // Halfway out along both axes of the oval is 45°, not the screen angle.
    expect(pointerAngle(100, 25, 200, 50)).toBeCloseTo(Math.PI / 4, 10);
  });
});

describe("angleDelta", () => {
  it("takes the short way round, across the seam", () => {
    expect(angleDelta(0.2, 0.5)).toBeCloseTo(0.3, 10);
    expect(angleDelta(3, -3)).toBeCloseTo(2 * Math.PI - 6, 10);
    expect(angleDelta(-3, 3)).toBeCloseTo(6 - 2 * Math.PI, 10);
  });
});

describe("drag to spin", () => {
  it("turns the system with the pointer, from where the press began", () => {
    let gesture = pressGesture(null, { x: 300, y: 100 }, 0);
    let total = 0;
    // Round past the seam at π, in small and large steps.
    for (const angle of [0.01, 0.4, 1.5, 3, -3, -2.5]) {
      const moved = moveGesture(gesture, { x: 300 + angle * 40, y: 100 + angle * 40 }, angle);
      gesture = moved.gesture;
      total += moved.rotate;
    }
    expect(gesture.kind).toBe("spin");
    expect(total).toBeCloseTo(2 * Math.PI - 2.5, 10);
    expect(releaseGesture(gesture)).toEqual({ select: null, dragged: true });
  });

  it("doesn't spin on a jitter: a press that barely moves is a click", () => {
    const gesture = pressGesture(null, { x: 300, y: 100 }, 0);
    const moved = moveGesture(gesture, { x: 302, y: 101 }, 0.01);
    expect(moved.rotate).toBe(0);
    expect(moved.gesture.kind).toBe("press");
    expect(releaseGesture(moved.gesture)).toEqual({ select: null, dragged: false });
  });

  it("selects an orb on a click", () => {
    const gesture = pressGesture("stream-1", { x: 300, y: 100 }, 0);
    const moved = moveGesture(gesture, { x: 301, y: 101 }, 0.01);
    expect(releaseGesture(moved.gesture)).toEqual({ select: "stream-1", dragged: false });
  });

  it("neither selects nor spins on a drag that starts on an orb", () => {
    let gesture = pressGesture("stream-1", { x: 300, y: 100 }, 0);
    let total = 0;
    for (const [x, angle] of [
      [320, 0.2],
      [360, 0.6],
    ] as const) {
      const moved = moveGesture(gesture, { x, y: 100 }, angle);
      gesture = moved.gesture;
      total += moved.rotate;
    }
    expect(total).toBe(0);
    expect(releaseGesture(gesture)).toEqual({ select: null, dragged: true });
  });

  it("does nothing on a move with no press", () => {
    const moved = moveGesture({ kind: "idle" }, { x: 10, y: 10 }, 1);
    expect(moved).toEqual({ gesture: { kind: "idle" }, rotate: 0 });
    expect(releaseGesture({ kind: "idle" })).toEqual({ select: null, dragged: false });
  });
});
