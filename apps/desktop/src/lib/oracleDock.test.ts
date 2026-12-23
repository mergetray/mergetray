// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vitest";

import {
  DEFAULT_DOCK_WIDTH,
  MIN_DOCK_WIDTH,
  loadDock,
  maxDockWidth,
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
});
