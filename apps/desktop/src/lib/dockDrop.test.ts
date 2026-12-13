import { expect, it } from "vitest";

import { dropZone } from "./dockDrop";

const group = { left: 100, top: 50, width: 600, height: 200 };

it("has no drop in a group's middle: a tab joins a group through its tab bar", () => {
  expect(dropZone(group, 400, 100)).toBeNull();
});

it("makes a column within the gap's width of a side, or a row below from halfway down", () => {
  expect(dropZone(group, 160, 100)).toBe("left");
  expect(dropZone(group, 640, 100)).toBe("right");
  expect(dropZone(group, 220, 100)).toBeNull();
  // Never a row above.
  expect(dropZone(group, 400, 55)).toBeNull();
  expect(dropZone(group, 400, 160)).toBe("bottom");
  // The side wins in a lower corner.
  expect(dropZone(group, 120, 240)).toBe("left");
});

it("gives the box a drop beside a group takes", async () => {
  const { zoneBox } = await import("./dockDrop");
  expect(zoneBox(group, "within")).toEqual(group);
  expect(zoneBox(group, "left")).toEqual({ left: 100, top: 50, width: 300, height: 200 });
  expect(zoneBox(group, "bottom")).toEqual({ left: 100, top: 150, width: 600, height: 100 });
});

it("opens a gap of at most 100px, smaller in a narrow group", async () => {
  const { gapSize } = await import("./dockDrop");
  expect(gapSize(900)).toBe(100);
  expect(gapSize(240)).toBe(80);
});

it("reads which edge Dockview's drop overlay is on", async () => {
  const { overlayEdge } = await import("./dockDrop");
  expect(overlayEdge("dv-drop-target-selection dv-drop-target-left")).toBe("left");
  expect(
    overlayEdge("dv-drop-target-selection dv-drop-target-bottom dv-drop-target-small-vertical"),
  ).toBe("bottom");
  expect(overlayEdge("dv-drop-target-selection dv-drop-target-center")).toBeNull();
});

it("resolves Dockview's drops the same way, with nothing in the middle", async () => {
  const { columnFirst } = await import("./dockDrop");
  const all = new Set(["left", "right", "top", "bottom", "center"] as const);
  const at = (x: number, y: number) =>
    columnFirst({ x, y, width: 600, height: 800, zones: all })?.position ?? null;
  expect(at(60, 30)).toBe("left");
  expect(at(560, 30)).toBe("right");
  expect(at(140, 380)).toBeNull();
  expect(at(300, 100)).toBeNull();
  expect(at(300, 420)).toBe("bottom");
  expect(columnFirst({ x: 70, y: 400, width: 240, height: 800, zones: all })?.position).toBe(
    "left",
  );
  expect(
    columnFirst({ x: 300, y: 600, width: 600, height: 800, zones: new Set(["center"]) }),
  ).toBeNull();
});

const dock = { left: 0, top: 0, width: 1000, height: 800 };
// Two columns of two rows.
const four = [
  { left: 0, top: 0, width: 500, height: 400 },
  { left: 0, top: 400, width: 500, height: 400 },
  { left: 500, top: 0, width: 500, height: 400 },
  { left: 500, top: 400, width: 500, height: 400 },
];

it("spans the whole dock in the outer part of a gap at the dock's edge", async () => {
  const { spanAt } = await import("./dockDrop");
  const left = spanAt(dock, four, 0, "left", 20, 100, 100);
  expect(left).toEqual({
    edge: "left",
    outer: true,
    along: [0, 1],
    rect: { left: 0, top: 0, width: 100, height: 800 },
    stays: false,
  });
  expect(spanAt(dock, four, 0, "left", 70, 100, 100)).toBeNull();
  expect(spanAt(dock, four, 2, "right", 985, 100, 100)?.rect).toEqual({
    left: 900,
    top: 0,
    width: 100,
    height: 800,
  });
  expect(spanAt(dock, four, 3, "bottom", 700, 785, 100)).toMatchObject({
    outer: true,
    along: [1, 3],
    rect: { left: 0, top: 700, width: 1000, height: 100 },
  });
});

it("spans the whole dock beside a line that runs its full length", async () => {
  const { spanAt } = await import("./dockDrop");
  // Near the line between the columns, from either side: one slot, before the line.
  const slot = {
    edge: "right",
    outer: false,
    along: [0, 1],
    rect: { left: 400, top: 0, width: 100, height: 800 },
    stays: false,
  };
  expect(spanAt(dock, four, 0, "right", 480, 100, 100)).toEqual(slot);
  expect(spanAt(dock, four, 2, "left", 520, 100, 100)).toEqual(slot);
  // Further from the line, just the group.
  expect(spanAt(dock, four, 0, "right", 430, 100, 100)).toBeNull();
  // The line between the rows runs the full width too.
  expect(spanAt(dock, four, 0, "bottom", 250, 390, 100)).toMatchObject({
    outer: false,
    along: [0, 2],
  });
});

it("doesn't span a line that stops partway", async () => {
  const { spanAt } = await import("./dockDrop");
  // The right column has one full-height group; the rows only split the left.
  const groups = [
    { left: 0, top: 0, width: 500, height: 400 },
    { left: 0, top: 400, width: 500, height: 400 },
    { left: 500, top: 0, width: 500, height: 800 },
  ];
  expect(spanAt(dock, groups, 0, "bottom", 250, 390, 100)).toBeNull();
  expect(spanAt(dock, groups, 0, "right", 490, 100, 100)?.along).toEqual([0, 1]);
});

// Three full-height columns.
const columns = [
  { left: 0, top: 0, width: 300, height: 800 },
  { left: 300, top: 0, width: 400, height: 800 },
  { left: 700, top: 0, width: 300, height: 800 },
];

it("marks a span beside the dragged column as leaving it where it is", async () => {
  const { spanAt } = await import("./dockDrop");
  // Either line of the middle column, from either side.
  expect(spanAt(dock, columns, 0, "right", 290, 100, 100, 1)?.stays).toBe(true);
  expect(spanAt(dock, columns, 1, "left", 310, 100, 100, 1)?.stays).toBe(true);
  expect(spanAt(dock, columns, 2, "left", 710, 100, 100, 1)?.stays).toBe(true);
  // One column further moves it.
  expect(spanAt(dock, columns, 0, "left", 10, 100, 100, 1)?.stays).toBe(false);
  expect(spanAt(dock, columns, 2, "right", 990, 100, 100, 1)?.stays).toBe(false);
  // The leftmost column at the dock's left edge stays too.
  expect(spanAt(dock, columns, 0, "left", 10, 100, 100, 0)?.stays).toBe(true);
  // A group that's only part of a column moves into a column of its own.
  expect(spanAt(dock, four, 0, "right", 480, 100, 100, 2)?.stays).toBe(false);
});

it("gives the line between two groups one slot, before the line", async () => {
  const { slotAt } = await import("./dockDrop");
  expect(slotAt(columns, 1, "left")).toEqual({ index: 0, edge: "right" });
  expect(slotAt(columns, 0, "right")).toEqual({ index: 0, edge: "right" });
  expect(slotAt(columns, 0, "left")).toEqual({ index: 0, edge: "left" });
  expect(slotAt(columns, 2, "right")).toEqual({ index: 2, edge: "right" });
  // Rows the same way.
  expect(slotAt(four, 1, "top")).toEqual({ index: 0, edge: "bottom" });
  // A neighbor of another height is a different slot.
  const split = [
    { left: 0, top: 0, width: 500, height: 800 },
    { left: 500, top: 0, width: 500, height: 400 },
    { left: 500, top: 400, width: 500, height: 400 },
  ];
  expect(slotAt(split, 1, "left")).toEqual({ index: 1, edge: "left" });
});

it("has no slot beside the dragged group: dropping there leaves it where it is", async () => {
  const { slotAt } = await import("./dockDrop");
  expect(slotAt(columns, 0, "right", 1)).toBeNull();
  expect(slotAt(columns, 1, "left", 1)).toBeNull();
  expect(slotAt(columns, 1, "right", 1)).toBeNull();
  expect(slotAt(columns, 2, "left", 1)).toBeNull();
  // One further along moves it.
  expect(slotAt(columns, 0, "left", 1)).toEqual({ index: 0, edge: "left" });
  expect(slotAt(columns, 2, "right", 1)).toEqual({ index: 2, edge: "right" });
  expect(slotAt(four, 0, "bottom", 1)).toBeNull();
});
