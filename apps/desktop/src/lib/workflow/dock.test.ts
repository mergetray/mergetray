import { describe, expect, it } from "vitest";

import {
  MIN_DOCK_HEIGHT,
  MIN_DOCK_WIDTH,
  autoDockPlacement,
  clampDockSize,
  cycleDockPreference,
  dockAxis,
  maxDockSize,
  nextDockPlacement,
  parseDockPreference,
  parseDockSize,
  shownDockSize,
} from "./dock";

describe("dock placement", () => {
  it("cycles top, right, bottom, left, and back to top", () => {
    expect(nextDockPlacement("top")).toBe("right");
    expect(nextDockPlacement("right")).toBe("bottom");
    expect(nextDockPlacement("bottom")).toBe("left");
    expect(nextDockPlacement("left")).toBe("top");
  });

  it("picks right when the pane is wide and top when it's narrow", () => {
    expect(autoDockPlacement(1200)).toBe("right");
    expect(autoDockPlacement(500)).toBe("top");
  });

  it("cycles from what's shown, and returns to adaptive when it lands on the automatic choice", () => {
    // Wide: auto shows right, so the next is bottom.
    expect(cycleDockPreference("auto", 1200)).toBe("bottom");
    expect(cycleDockPreference("bottom", 1200)).toBe("left");
    expect(cycleDockPreference("left", 1200)).toBe("top");
    expect(cycleDockPreference("top", 1200)).toBe("auto");
    // Narrow: auto shows top, so the next is right.
    expect(cycleDockPreference("auto", 500)).toBe("right");
    expect(cycleDockPreference("left", 500)).toBe("auto");
  });

  it("reads the stored placement, mapping the old side value to right", () => {
    expect(parseDockPreference("side")).toBe("right");
    expect(parseDockPreference("left")).toBe("left");
    expect(parseDockPreference("right")).toBe("right");
    expect(parseDockPreference("top")).toBe("top");
    expect(parseDockPreference("bottom")).toBe("bottom");
    expect(parseDockPreference("")).toBe("auto");
    expect(parseDockPreference(null)).toBe("auto");
    expect(parseDockPreference("middle")).toBe("auto");
  });

  it("resizes width on the sides and height on the top and bottom", () => {
    expect(dockAxis("left")).toBe("width");
    expect(dockAxis("right")).toBe("width");
    expect(dockAxis("top")).toBe("height");
    expect(dockAxis("bottom")).toBe("height");
  });
});

describe("dock size", () => {
  it("keeps the size within its minimum and leaves the canvas room", () => {
    expect(clampDockSize(100, "width", 1200)).toBe(MIN_DOCK_WIDTH);
    expect(clampDockSize(400, "width", 1200)).toBe(400);
    expect(clampDockSize(1100, "width", 1200)).toBeLessThan(1200);
    expect(clampDockSize(40, "height", 800)).toBe(MIN_DOCK_HEIGHT);
    expect(clampDockSize(300, "height", 800)).toBe(300);
    expect(clampDockSize(790, "height", 800)).toBeLessThan(800);
  });

  it("never goes below its minimum, even in a small pane", () => {
    expect(clampDockSize(500, "width", 200)).toBe(MIN_DOCK_WIDTH);
    expect(clampDockSize(500, "height", 100)).toBe(MIN_DOCK_HEIGHT);
  });

  it("allows up to the pane less the canvas's room, but never under the minimum", () => {
    expect(maxDockSize("width", 1200)).toBe(880);
    expect(maxDockSize("height", 800)).toBe(640);
    expect(maxDockSize("width", 200)).toBe(MIN_DOCK_WIDTH);
  });

  it("fits a stored size to a smaller pane when shown", () => {
    // Saved at 900px in a wide pane, then shown in a narrower one.
    expect(shownDockSize(900, "width", 1000)).toBe(680);
    expect(shownDockSize(500, "height", 400)).toBe(240);
    expect(shownDockSize(400, "width", 1200)).toBe(400);
  });

  it("shows the default size when none is stored, and the stored size before the pane is measured", () => {
    expect(shownDockSize(null, "width", 1200)).toBeNull();
    expect(shownDockSize(900, "width", 0)).toBe(900);
  });

  it("rounds to whole pixels", () => {
    expect(clampDockSize(333.6, "width", 1200)).toBe(334);
  });

  it("reads a stored size, or nothing when it isn't a positive number", () => {
    expect(parseDockSize("320")).toBe(320);
    expect(parseDockSize(null)).toBeNull();
    expect(parseDockSize("")).toBeNull();
    expect(parseDockSize("wide")).toBeNull();
    expect(parseDockSize("-4")).toBeNull();
  });
});
