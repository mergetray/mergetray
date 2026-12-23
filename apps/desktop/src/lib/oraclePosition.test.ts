import { describe, expect, it } from "vitest";
import {
  DEFAULT_FLYOUT_SIZE,
  FAB_SIZE,
  FLYOUT_GAP,
  MIN_FLYOUT_SIZE,
  VIEWPORT_MARGIN,
  clampFabPosition,
  defaultFabPosition,
  flyoutGeometry,
  moveFlyout,
  resizeFlyout,
  type Point,
  type Size,
} from "./oraclePosition";

describe("oraclePosition", () => {
  const viewport = { width: 1280, height: 900 };

  it("places the FAB in the bottom-left corner by default", () => {
    expect(defaultFabPosition(viewport)).toEqual({
      x: VIEWPORT_MARGIN,
      y: viewport.height - FAB_SIZE - VIEWPORT_MARGIN,
    });
  });

  it("clamps dragged FAB coordinates inside the viewport margin", () => {
    expect(clampFabPosition({ x: -100, y: 9999 }, viewport)).toEqual({
      x: VIEWPORT_MARGIN,
      y: viewport.height - FAB_SIZE - VIEWPORT_MARGIN,
    });
    expect(clampFabPosition({ x: 9999, y: -50 }, viewport)).toEqual({
      x: viewport.width - FAB_SIZE - VIEWPORT_MARGIN,
      y: VIEWPORT_MARGIN,
    });
  });

  it("opens the flyout above and left-aligned when the FAB is in the bottom-left", () => {
    const fab = defaultFabPosition(viewport);
    const box = flyoutGeometry(fab, viewport, DEFAULT_FLYOUT_SIZE);
    expect(box.placement).toBe("above");
    expect(box.horizontalAlign).toBe("left");
    expect(box.left).toBe(fab.x);
    expect(box.top + box.height + FLYOUT_GAP).toBe(fab.y);
    expect(box.height).toBeGreaterThanOrEqual(680);
  });

  it("opens the flyout below and right-aligned when the FAB is in the top-right", () => {
    const fab = { x: viewport.width - FAB_SIZE - VIEWPORT_MARGIN, y: VIEWPORT_MARGIN };
    const box = flyoutGeometry(fab, viewport, { width: 460, height: 600 });
    expect(box.placement).toBe("below");
    expect(box.horizontalAlign).toBe("right");
    expect(box.left + box.width).toBe(fab.x + FAB_SIZE);
    expect(box.top).toBe(fab.y + FAB_SIZE + FLYOUT_GAP);
  });

  it("clamps flyout dimensions on small viewports without overflowing", () => {
    const small = { width: 360, height: 420 };
    const fab = defaultFabPosition(small);
    const box = flyoutGeometry(fab, small, DEFAULT_FLYOUT_SIZE);
    expect(box.left).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
    expect(box.top).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
    expect(box.left + box.width).toBeLessThanOrEqual(small.width - VIEWPORT_MARGIN);
    expect(box.top + box.height).toBeLessThanOrEqual(small.height - VIEWPORT_MARGIN);
  });

  it("resizes flyout width and height cleanly from free edges and clamps to bounds", () => {
    const start = { width: 460, height: 700 };
    expect(resizeFlyout(start, "ne", { x: 80, y: -60 }, viewport)).toEqual({
      width: 540,
      height: 760,
    });
    expect(resizeFlyout(start, "nw", { x: -100, y: -40 }, viewport)).toEqual({
      width: 560,
      height: 740,
    });
    expect(resizeFlyout(start, "se", { x: -500, y: -900 }, viewport)).toEqual(MIN_FLYOUT_SIZE);
    const huge = resizeFlyout(start, "ne", { x: 5000, y: -5000 }, viewport);
    expect(huge.width).toBeLessThanOrEqual(viewport.width - VIEWPORT_MARGIN * 2);
    expect(huge.height).toBeLessThanOrEqual(viewport.height - VIEWPORT_MARGIN * 2);
  });
});

describe("moveFlyout", () => {
  const viewport = { width: 1320, height: 860 };
  const small = { width: 400, height: 400 };

  /** Drags a window from a starting Dingus position through each delta, as the overlay does. */
  function drag(fab: Point, size: Size, deltas: Point[], view: Size = viewport) {
    const start = flyoutGeometry(fab, view, size);
    const held = { width: start.width, height: start.height };
    let box = start;
    const steps = deltas.map((delta) => {
      const next = moveFlyout(start, delta, box, view);
      box = flyoutGeometry(next, view, held);
      return { fab: next, box };
    });
    return { start, steps };
  }

  it("moves the window by the pointer's distance and keeps its size", () => {
    const { start, steps } = drag(defaultFabPosition(viewport), small, [
      { x: 0, y: 0 },
      { x: 120, y: -90 },
      { x: 300, y: -250 },
    ]);
    expect(steps.map(({ box }) => box)).toEqual([
      start,
      { ...start, left: start.left + 120, top: start.top - 90 },
      { ...start, left: start.left + 300, top: start.top - 250 },
    ]);
  });

  it("moves Dingus to another corner past mid-screen while the window stays on target", () => {
    const deltas = Array.from({ length: 800 }, (_, x) => ({ x, y: 0 }));
    const { start, steps } = drag(defaultFabPosition(viewport), small, deltas);
    steps.forEach(({ box }, x) => {
      expect(box.left).toBe(start.left + x);
      expect(box.top).toBe(start.top);
    });
    const sides = steps.map(({ box }) => box.horizontalAlign);
    expect(sides[0]).toBe("left");
    expect(sides.at(-1)).toBe("right");
    expect(sides.filter((side, index) => index > 0 && side !== sides[index - 1])).toHaveLength(1);
  });

  it.each([
    ["small", small, viewport],
    ["default", DEFAULT_FLYOUT_SIZE, viewport],
    ["nearly full width", { width: 1280, height: 500 }, viewport],
    ["odd viewport", small, { width: 1321, height: 861 }],
    ["cramped viewport", DEFAULT_FLYOUT_SIZE, { width: 360, height: 420 }],
  ])("keeps the window and Dingus on screen past every edge (%s)", (_name, size, view) => {
    const far = [-5000, -200, 0, 200, 5000];
    const deltas = far.flatMap((x) => far.map((y) => ({ x, y })));
    for (const fab of [
      defaultFabPosition(view),
      { x: view.width - FAB_SIZE - VIEWPORT_MARGIN, y: VIEWPORT_MARGIN },
    ]) {
      const { start, steps } = drag(fab, size, deltas, view);
      for (const step of steps) {
        expect(step.fab).toEqual(clampFabPosition(step.fab, view));
        expect(step.box.width).toBe(start.width);
        expect(step.box.height).toBe(start.height);
        expect(step.box.left).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
        expect(step.box.top).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
        expect(step.box.left + step.box.width).toBeLessThanOrEqual(view.width - VIEWPORT_MARGIN);
        expect(step.box.top + step.box.height).toBeLessThanOrEqual(view.height - VIEWPORT_MARGIN);
      }
    }
  });

  it("lets a tall window hop between above and below", () => {
    const { steps } = drag(defaultFabPosition(viewport), DEFAULT_FLYOUT_SIZE, [
      { x: 0, y: 200 },
      { x: 0, y: -200 },
    ]);
    expect(steps.map(({ box }) => box.placement)).toEqual(["below", "above"]);
  });

  it.each([
    ["with a gap between above and below", 700],
    ["where above and below just meet", 685],
    ["where above and below barely overlap", 682],
  ])("doesn't flip Dingus when the pointer jitters at a hop point, %s", (_name, height) => {
    const size = { width: 460, height };
    // Approach every possible hop point slowly, then wobble there.
    for (let y = 0; y < 60; y += 1) {
      const path = Array.from({ length: y + 1 }, (_, step) => ({ x: 0, y: step }));
      const wobble = [-1, 1, -2, 2, -1, 1].map((offset) => ({ x: 0, y: y + offset }));
      const { steps } = drag(defaultFabPosition(viewport), size, [...path, ...wobble]);
      const placements = steps.slice(y).map(({ box }) => box.placement);
      const flips = placements.filter((side, i) => i > 0 && side !== placements[i - 1]);
      expect(flips.length).toBeLessThanOrEqual(1);
    }
  });
});
