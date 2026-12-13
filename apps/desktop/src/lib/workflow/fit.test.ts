import { expect, it } from "vitest";

import { frameStep, stepFrameBounds } from "./dock";
import { cardInsets, fitOpenViewport, fitViewport, workflowRowTops, type Rect } from "./fit";

const canvas: Rect = { x: 100, y: 50, width: 1200, height: 900 };
const beside: Rect = { x: 964, y: 66, width: 320, height: 500 };
const limits = { min: 0.1, max: 1.25 };

const tops = (cards: { row: number; height: number }[]) =>
  workflowRowTops(cards).map(({ top }) => top);

it("places every card in a workflow with skipped or fractional rows", () => {
  // A skipped row still takes the minimum height.
  expect(
    tops([
      { row: 2, height: 54 },
      { row: 0, height: 54 },
    ]),
  ).toEqual([228, 0]);
  // A fractional row sits below the row before it, clear of its labels.
  expect(
    tops([
      { row: 0, height: 54 },
      { row: 1, height: 96 },
      { row: 1.5, height: 54 },
      { row: 2, height: 54 },
    ]),
  ).toEqual([0, 114, 250, 364]);
});

/** Where `bounds`, and the loops drawn round it, land on the canvas. */
function drawn(bounds: Rect, view: { x: number; y: number; zoom: number }) {
  return {
    left: (bounds.x - 40) * view.zoom + view.x,
    right: (bounds.x + bounds.width + 40) * view.zoom + view.x,
    top: (bounds.y - 24) * view.zoom + view.y,
    bottom: (bounds.y + bounds.height + 24) * view.zoom + view.y,
  };
}

it("fits everything, loops included, in the space the card leaves", () => {
  for (const bounds of [
    { x: 0, y: 0, width: 600, height: 2000 },
    { x: -300, y: 80, width: 3000, height: 500 },
  ]) {
    const insets = cardInsets(canvas, beside);
    const at = drawn(bounds, fitViewport(bounds, canvas, insets, limits));
    expect(at.left).toBeGreaterThanOrEqual(0);
    expect(at.top).toBeGreaterThanOrEqual(0);
    expect(at.right).toBeLessThanOrEqual(canvas.width - insets.right);
    expect(at.bottom).toBeLessThanOrEqual(canvas.height);
  }
});

it("keeps tall and wide workflows at a readable zoom from the top-left on initial open", () => {
  const tall: Rect = { x: 0, y: 0, width: 584, height: 1500 };
  const insets = { left: 268, right: 340, bottom: 0 };
  const view = fitOpenViewport(tall, { width: 1200, height: 760 }, insets, limits);
  expect(view.zoom).toBeGreaterThanOrEqual(0.7);
  const top = tall.y * view.zoom + view.y;
  expect(top).toBeGreaterThanOrEqual(16);
  expect(top).toBeLessThanOrEqual(80);

  // Multi-subgraph workflows (like Manual) are both wide and tall: keep labels
  // readable and start the left edge clear of the palette instead of shrinking to ~0.35.
  const wideAndTall: Rect = { x: 0, y: 0, width: 1400, height: 1200 };
  const wideView = fitOpenViewport(wideAndTall, { width: 1176, height: 844 }, insets, limits);
  expect(wideView.zoom).toBeGreaterThanOrEqual(0.7);
  const left = wideAndTall.x * wideView.zoom + wideView.x;
  expect(left).toBeGreaterThanOrEqual(insets.left);
});

it("frames a branching step and its outgoing targets without clipping the side branch", () => {
  // Planning (x: 0..260) branches to Build (x: 0..260) and Finish with findings (x: 324..584).
  const planning: Rect = { x: 0, y: 24, width: 260, height: 106 };
  const build: Rect = { x: 0, y: 202, width: 260, height: 84 };
  const findings: Rect = { x: 324, y: 202, width: 260, height: 64 };
  const neighborhood = stepFrameBounds(planning, [build, findings]);
  const view = frameStep(neighborhood, { width: 460, height: 520 }, true);
  const leftEdge = (planning.x - view.x) * view.zoom + 460 / 2;
  const rightEdge = (findings.x + findings.width - view.x) * view.zoom + 460 / 2;
  expect(leftEdge).toBeGreaterThanOrEqual(16);
  expect(rightEdge).toBeLessThanOrEqual(460 - 16);
});
