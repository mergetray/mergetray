// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vitest";

import {
  DEFAULT_DOCK_WIDTH,
  MIN_DOCK_WIDTH,
  loadDock,
  maxDockWidth,
  maxSidebarWidth,
  saveDockOpen,
  saveDockSide,
  saveDockWidth,
} from "./oracleDock";

describe("oracleDock", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("floats until docked", () => {
    expect(loadDock()).toEqual({ side: null, width: DEFAULT_DOCK_WIDTH, open: false });
  });

  it("remembers the side, the width and whether it was open", () => {
    saveDockSide("right");
    saveDockWidth(512);
    expect(loadDock()).toEqual({ side: "right", width: 512, open: true });
    saveDockOpen(false);
    expect(loadDock().open).toBe(false);
    saveDockSide(null);
    expect(loadDock()).toEqual({ side: null, width: 512, open: false });
  });

  it("ignores saved values it can't use", () => {
    localStorage.setItem("mergetray.oracleDock", "top");
    localStorage.setItem("mergetray.oracleDockWidth", "wide");
    expect(loadDock()).toEqual({ side: null, width: DEFAULT_DOCK_WIDTH, open: false });
  });

  it("leaves room for the app beside it and the sidebar", () => {
    expect(maxDockWidth(1280, 264)).toBe(616);
    expect(maxDockWidth(2400, 264)).toBe(720);
    expect(maxDockWidth(960, 560)).toBe(MIN_DOCK_WIDTH);
  });

  it("narrows the sidebar before the view gets too narrow to use", () => {
    for (const windowWidth of [960, 1100, 1280, 1600]) {
      for (const sidebar of [0, 208, 264, 400, 560]) {
        const dock = maxDockWidth(windowWidth, sidebar);
        const shown = Math.min(sidebar, maxSidebarWidth(windowWidth, dock));
        expect(windowWidth - dock - shown).toBeGreaterThanOrEqual(320);
      }
    }
    // With room to spare, the sidebar keeps its width.
    expect(maxSidebarWidth(1600, 400)).toBe(560);
    // Zoomed far in, it stops at its own minimum.
    expect(maxSidebarWidth(700, 360)).toBe(208);
  });
});
