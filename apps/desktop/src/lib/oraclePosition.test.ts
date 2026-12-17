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
  resizeFlyout,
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
