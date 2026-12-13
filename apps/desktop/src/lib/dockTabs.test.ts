import { expect, it } from "vitest";
import { clippedTabIndices, snapTabScrollLeft, type TabBox } from "./dockTabs";

const tabs: TabBox[] = [
  { left: 0, width: 90, active: false },
  { left: 90, width: 130, active: false },
  { left: 220, width: 80, active: false },
  { left: 300, width: 140, active: false },
  { left: 440, width: 90, active: false },
  { left: 530, width: 90, active: false },
];

const activate = (index: number): TabBox[] =>
  tabs.map((tab, i) => ({ ...tab, active: i === index }));

it("marks partially clipped trailing and leading tabs as clipped", () => {
  // Viewport [0, 390]: tabs 0..2 fit completely (0..300); tab 3 (300..440) is sliced.
  expect([...clippedTabIndices(activate(0), 0, 390)]).toEqual([3, 4, 5]);

  // Viewport [140, 580]: tab 1 (90..220) is sliced on the left, tab 5 (530..620) on the right.
  expect([...clippedTabIndices(activate(3), 140, 440)]).toEqual([0, 1, 5]);
});

it("keeps a sole overflowing active tab visible when narrower than the tab itself", () => {
  const wide: TabBox[] = [{ left: 0, width: 200, active: true }];
  expect([...clippedTabIndices(wide, 0, 120)]).toEqual([]);
});

it("snaps scrollLeft to a whole-tab boundary when a leading tab would be sliced", () => {
  // Viewport width 440, total width 620, tab 3 (300..440) is active, scrolled to 140
  // which slices tab 1 (90..220). Snapping back to 90 keeps tab 3 in view without slicing tab 1.
  expect(snapTabScrollLeft(activate(3), 140, 440)).toBe(90);

  // When all tabs fit, scrollLeft resets to 0.
  expect(snapTabScrollLeft(activate(3), 40, 640)).toBe(0);

  // When tab 4 (440..530) is active at width 320 (maxScroll = 300), scrolled to 250
  // slices tab 2 (220..300); snapping forward to tab 3 (300) keeps tab 4 in [300, 620].
  expect(snapTabScrollLeft(activate(4), 250, 320)).toBe(300);
});
