import { expect, it } from "vitest";

import {
  DEFAULT_PANEL_WINDOW_HEIGHT,
  DEFAULT_PANEL_WINDOW_WIDTH,
  MIN_PANEL_WINDOW_HEIGHT,
  MIN_PANEL_WINDOW_WIDTH,
  panelWindowSize,
} from "./panelWindows";

const fallback = { width: DEFAULT_PANEL_WINDOW_WIDTH, height: DEFAULT_PANEL_WINDOW_HEIGHT };

it("keeps a usable size", () => {
  expect(panelWindowSize(800, 600)).toEqual({ width: 800, height: 600 });
  expect(panelWindowSize(MIN_PANEL_WINDOW_WIDTH, MIN_PANEL_WINDOW_HEIGHT)).toEqual({
    width: MIN_PANEL_WINDOW_WIDTH,
    height: MIN_PANEL_WINDOW_HEIGHT,
  });
});

it("opens a hidden or collapsed panel's window at the default size", () => {
  expect(panelWindowSize(0, 0)).toEqual(fallback);
  expect(panelWindowSize(800, 0)).toEqual(fallback);
});

it("opens a tiny window at the default size", () => {
  expect(panelWindowSize(12, 8)).toEqual(fallback);
  expect(panelWindowSize(MIN_PANEL_WINDOW_WIDTH - 1, 600)).toEqual(fallback);
  expect(panelWindowSize(800, MIN_PANEL_WINDOW_HEIGHT - 1)).toEqual(fallback);
});

it("opens a window with no size at the default size", () => {
  expect(panelWindowSize(undefined, undefined)).toEqual(fallback);
  expect(panelWindowSize(Number.NaN, 600)).toEqual(fallback);
});
