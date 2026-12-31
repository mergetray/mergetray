import { describe, expect, it } from "vitest";
import "./board.js";

const board = globalThis.sketchBoard;

// A board: a card frame with a title and an auto-layout row holding two chips,
// and a loose text beside it. Boxes are on the board, in pixels.
const drafts = [
  {
    id: "n1",
    x: 0,
    y: 0,
    root: {
      id: "n1",
      name: "Card",
      kind: "frame",
      classes: ["relative", "w-[300px]", "h-[200px]"],
      children: [
        { id: "n2", name: "Title", kind: "text", classes: ["absolute", "left-[16px]", "top-[12px]"], text: "Pro", children: [] },
        {
          id: "n3",
          name: "Row",
          kind: "frame",
          classes: ["absolute", "left-[16px]", "top-[100px]", "flex", "gap-[8px]"],
          children: [
            { id: "n4", name: "A", kind: "rect", classes: ["w-[40px]", "h-[40px]"], children: [] },
            { id: "n5", name: "B", kind: "rect", classes: ["w-[40px]", "h-[40px]"], children: [] },
          ],
        },
      ],
    },
  },
  { id: "n6", x: 400, y: 0, root: { id: "n6", name: "Loose", kind: "text", classes: [], text: "Hi", children: [] } },
];
const boxes = {
  n1: { x: 0, y: 0, w: 300, h: 200 },
  n2: { x: 16, y: 12, w: 40, h: 20 },
  n3: { x: 16, y: 100, w: 96, h: 40 },
  n4: { x: 16, y: 100, w: 40, h: 40 },
  n5: { x: 64, y: 100, w: 40, h: 40 },
  n6: { x: 400, y: 0, w: 30, h: 20 },
};
const items = board.flatten(drafts, boxes);

describe("the layers on a sketch's board", () => {
  it("lists every layer in paint order, with its parent and draft", () => {
    expect(items.map((item) => item.id)).toEqual(["n1", "n2", "n3", "n4", "n5", "n6"]);
    expect(items.find((item) => item.id === "n4")).toMatchObject({ parent: "n3", draft: "n1", depth: 2 });
    expect(items.find((item) => item.id === "n6")).toMatchObject({ parent: null, draft: "n6", depth: 0 });
  });

  it("picks the topmost layer under the pointer", () => {
    expect(board.hitTest(items, { x: 20, y: 105 })).toBe("n4");
    expect(board.hitTest(items, { x: 110, y: 105 })).toBe("n3");
    expect(board.hitTest(items, { x: 200, y: 50 })).toBe("n1");
    expect(board.hitTest(items, { x: 350, y: 50 })).toBe(null);
  });

  it("nests into the deepest frame under the pointer, never the moving one or inside it", () => {
    expect(board.nestTarget(items, { x: 20, y: 105 }, ["n6"])).toBe("n3");
    expect(board.nestTarget(items, { x: 200, y: 50 }, ["n6"])).toBe("n1");
    expect(board.nestTarget(items, { x: 20, y: 105 }, ["n3"])).toBe("n1");
    expect(board.nestTarget(items, { x: 20, y: 105 }, ["n1"])).toBe(null);
    expect(board.nestTarget(items, { x: 350, y: 50 }, ["n6"])).toBe(null);
  });

  it("finds where a layer slots in among an auto-layout frame's children", () => {
    const row = [boxes.n4, boxes.n5];
    expect(board.insertionIndex(row, { x: 10, y: 120 }, "row")).toBe(0);
    expect(board.insertionIndex(row, { x: 50, y: 120 }, "row")).toBe(1);
    expect(board.insertionIndex(row, { x: 100, y: 120 }, "row")).toBe(2);
    expect(board.insertionIndex([{ x: 0, y: 0, w: 40, h: 40 }, { x: 0, y: 50, w: 40, h: 40 }], { x: 0, y: 60 }, "column")).toBe(1);
    expect(board.insertionIndex([], { x: 0, y: 0 }, "row")).toBe(0);
  });

  it("frames a selection at its bounds, keeping each item where it is", () => {
    expect(board.selectionBounds([boxes.n2, boxes.n6])).toEqual({ x: 16, y: 0, w: 414, h: 32 });
    const ops = board.frameSelection([{ id: "n6", box: boxes.n6 }, { id: "n2", box: boxes.n2 }], "Frame 7");
    expect(ops[0]).toEqual({
      type: "create_draft",
      kind: "frame",
      name: "Frame 7",
      x: 16,
      y: 0,
      classes: ["w-[414px]", "h-[32px]"],
      text: null,
    });
    expect(ops.slice(1)).toEqual([
      { type: "move", node: "n6", parent: "$0", index: null, x: 384, y: 0 },
      { type: "move", node: "n2", parent: "$0", index: null, x: 0, y: 12 },
    ]);
  });

  it("keeps a nested layer inside its frame, as far as it fits", () => {
    const frame = { x: 100, y: 100, w: 200, h: 100 };
    expect(board.clampInto({ x: 80, y: 250, w: 40, h: 20 }, frame)).toEqual({ x: 0, y: 80 });
    expect(board.clampInto({ x: 150, y: 120, w: 40, h: 20 }, frame)).toEqual({ x: 50, y: 20 });
    expect(board.clampInto({ x: 150, y: 120, w: 400, h: 20 }, frame)).toEqual({ x: 0, y: 20 });
    expect(board.isOutside({ x: 350, y: 120 }, frame)).toBe(true);
    expect(board.isOutside({ x: 150, y: 120 }, frame)).toBe(false);
  });

  it("draws a box from where the pointer went down to where it is, or a default for a click", () => {
    expect(board.drawnBox({ x: 50, y: 50 }, { x: 10, y: 90 }, "rect")).toEqual({ x: 10, y: 50, w: 40, h: 40 });
    expect(board.drawnBox({ x: 50, y: 50 }, { x: 52, y: 51 }, "frame")).toEqual({ x: 50, y: 50, w: 240, h: 160 });
    expect(board.drawnBox({ x: 50, y: 50 }, { x: 52, y: 51 }, "ellipse")).toEqual({ x: 50, y: 50, w: 100, h: 100 });
  });

  it("converts between the screen and the board", () => {
    const view = { x: 100, y: 50, zoom: 2 };
    expect(board.toBoard(view, { x: 120, y: 70 })).toEqual({ x: 10, y: 10 });
    expect(board.toScreen(view, { x: 10, y: 10 })).toEqual({ x: 120, y: 70 });
  });
});

describe("the inspector's Tailwind classes", () => {
  it("reads what a layer's classes set", () => {
    expect(
      board.readStyle([
        "flex",
        "flex-col",
        "gap-[8px]",
        "p-[12px]",
        "items-center",
        "justify-between",
        "bg-[#ff0000]",
        "border-[2px]",
        "border-[#333333]",
        "rounded-[6px]",
        "w-[120px]",
        "h-[40px]",
        "text-[18px]",
        "font-[600]",
        "text-[#111111]",
        "text-center",
      ]),
    ).toEqual({
      layout: "column",
      gap: 8,
      padding: 12,
      align: "center",
      justify: "between",
      fill: "#ff0000",
      stroke: "#333333",
      strokeWidth: 2,
      radius: 6,
      w: 120,
      h: 40,
      fontSize: 18,
      fontWeight: 600,
      color: "#111111",
      textAlign: "center",
    });
    expect(board.readStyle(["rounded-full", "flex"])).toMatchObject({ layout: "row", radius: "full", fill: null });
  });

  it("gives each new layer the classes it's drawn with", () => {
    expect(board.newClasses("frame", { w: 240, h: 160 })).toEqual(["w-[240px]", "h-[160px]", "bg-[#ffffff]"]);
    expect(board.newClasses("ellipse", { w: 50, h: 50 })).toEqual(["w-[50px]", "h-[50px]", "bg-[#d9d9d9]", "rounded-full"]);
    expect(board.newClasses("text", { w: 0, h: 0 })).toEqual(["text-[16px]", "text-[#111111]", "whitespace-pre"]);
    expect(board.newClasses("text", { w: 200, h: 0 })).toEqual(["w-[200px]", "text-[16px]", "text-[#111111]", "whitespace-pre-wrap"]);
  });
});

describe("the inspector's CSS, written as a draft's Tailwind classes", () => {
  const write = (classes, changes) => board.cssOps(classes, changes);
  it("writes the usual utilities, replacing whatever set the same property", () => {
    expect(write(["w-[100px]", "bg-[#fff]"], { width: "240px", "background-color": "rgb(255, 0, 0)" })).toEqual({
      add: ["w-[240px]", "bg-[rgb(255,0,0)]"],
      remove: ["w-[100px]", "bg-[#fff]"],
      text: null,
      unsupported: [],
    });
    expect(write([], { width: "fit-content", height: "100%", display: "flex", "flex-direction": "column", "align-items": "flex-end", "justify-content": "space-between" }).add).toEqual([
      "w-fit",
      "h-full",
      "flex",
      "flex-col",
      "items-end",
      "justify-between",
    ]);
    expect(write([], { "flex-grow": "1", "flex-basis": "0%", "align-self": "stretch", "column-gap": "8px", "padding-top": "4px" }).add).toEqual([
      "grow",
      "basis-[0%]",
      "self-stretch",
      "gap-x-[8px]",
      "pt-[4px]",
    ]);
    expect(write(["text-[16px]", "text-[#111111]", "font-[600]"], { "font-size": "18px", color: "#222222", "font-weight": "700", "text-align": "center" })).toEqual({
      add: ["text-[18px]", "text-[#222222]", "font-[700]", "text-center"],
      remove: ["text-[16px]", "text-[#111111]", "font-[600]"],
      text: null,
      unsupported: [],
    });
  });
  it("takes a property out with its classes", () => {
    expect(write(["grow", "w-[1px]", "rounded-[4px]"], { "flex-grow": null, "border-top-left-radius": null, width: "" })).toEqual({
      add: [],
      remove: ["grow", "w-[1px]"],
      text: null,
      unsupported: [],
    });
  });
  it("writes any other property as an arbitrary one, spaces as underscores", () => {
    expect(write(["[box-shadow:0_1px_2px_#000]"], { "box-shadow": "0 2px 4px rgba(0, 0, 0, 0.2)", "font-family": '"Helvetica Neue", sans-serif' })).toEqual({
      add: ["shadow-[0_2px_4px_rgba(0,_0,_0,_0.2)]", "font-['Helvetica_Neue',_sans-serif]"],
      remove: ["[box-shadow:0_1px_2px_#000]"],
      text: null,
      unsupported: [],
    });
    expect(board.propOf("[mix-blend-mode:multiply]")).toBe("mix-blend-mode");
    expect(board.propOf("text-center")).toBe("text-align");
    expect(board.propOf("text-[18px]")).toBe("font-size");
    expect(board.propOf("text-[#111]")).toBe("color");
    expect(board.propOf("border-t-[2px]")).toBe("border-top-width");
    expect(board.propOf("rounded-full")).toBe("border-radius");
  });
  it("writes text as text, classes as classes, and says what a draft can't take", () => {
    expect(write(["a", "b"], { "#text": "Hello", "@class": "b c", "@id": "x", "@href": "/" })).toEqual({
      add: ["c"],
      remove: ["a"],
      text: "Hello",
      unsupported: ["id", "href"],
    });
  });
});

describe("sizing in an auto layout frame, from the draft's classes", () => {
  it("reads Fill, Hug and Fixed", () => {
    expect(board.sizeModes(["grow", "self-stretch"], "row")).toEqual({ width: "fill", height: "fill" });
    expect(board.sizeModes(["w-fit", "h-[40px]"], "row")).toEqual({ width: "hug", height: "fixed" });
    expect(board.sizeModes(["flex-1", "w-full"], "column")).toEqual({ width: "fill", height: "fill" });
    expect(board.sizeModes([], "row")).toEqual({ width: "hug", height: "fill" });
    expect(board.sizeModes([], "row", "center")).toEqual({ width: "hug", height: "hug" });
    // A grow the inspector wrote as a number is Fill too; a zero one isn't.
    expect(board.sizeModes(["grow-[2]", "h-[40px]"], "row")).toEqual({ width: "fill", height: "fixed" });
    expect(board.sizeModes(["grow-[0]", "w-fit"], "row").width).toBe("hug");
  });
  it("keeps each mode when the frame's direction changes", () => {
    // Fill across in a row is grow; in a column it's stretch, and the other way round.
    expect(board.syncSizeModes(["grow", "h-[40px]"], "row", "column")).toEqual({ add: ["self-stretch"], remove: ["grow"] });
    expect(board.syncSizeModes(["self-stretch", "w-[40px]"], "row", "column")).toEqual({ add: ["grow"], remove: ["self-stretch"] });
    expect(board.syncSizeModes(["grow", "self-stretch"], "row", "column")).toEqual({ add: [], remove: [] });
    expect(board.syncSizeModes(["w-fit", "h-[40px]"], "row", "column")).toEqual({ add: [], remove: [] });
  });
});

describe("copy, paste and duplicate on a board", () => {
  const copied = (node, more = {}) => ({ node, sketch: "s1", jsx: `<p data-mt-node="${node}">x</p>`, box: boxes[node], offset: null, ...more });
  const plan = (layers, selected, more = {}) =>
    board.pastePlan({ layers, selected, items, boxes, sketchId: "s1", center: { x: 1000, y: 500 }, ...more });

  it("pastes into a selected frame: at the end of an auto layout frame, at its place in a free one", () => {
    expect(plan([copied("n6")], ["n3"])).toEqual([{ type: "paste", parent: "n3", index: 2, x: 0, y: 0, source: '<p data-mt-node="n6">x</p>' }]);
    expect(plan([copied("n2", { offset: { x: 16, y: 12 } })], ["n1"])).toEqual([
      { type: "paste", parent: "n1", index: null, x: 16, y: 12, source: '<p data-mt-node="n2">x</p>' },
    ]);
  });

  it("keeps the order of several layers pasted into an auto layout frame", () => {
    // n3 holds n4 and n5: three more go after them, in the order they were copied.
    expect(plan([copied("n6"), copied("n7"), copied("n8")], ["n3"]).map((op) => op.index)).toEqual([2, 3, 4]);
  });

  it("pastes next to the original otherwise: offset in a free frame or on the board, right after it in auto layout", () => {
    expect(plan([copied("n2", { offset: { x: 16, y: 12 } })], ["n2"])).toEqual([
      { type: "paste", parent: "n1", index: null, x: 32, y: 28, source: '<p data-mt-node="n2">x</p>' },
    ]);
    expect(plan([copied("n6")], [])).toEqual([{ type: "paste", parent: null, index: null, x: 416, y: 16, source: '<p data-mt-node="n6">x</p>' }]);
    // Two from the same row: each right after its own original.
    expect(plan([copied("n4"), copied("n5")], ["n4", "n5"]).map((op) => [op.parent, op.index])).toEqual([
      ["n3", 1],
      ["n3", 3],
    ]);
  });

  it("never pastes a frame into itself, and duplicates next to the original", () => {
    expect(plan([copied("n1")], ["n1"])[0]).toMatchObject({ parent: null, x: 16, y: 16 });
    expect(plan([copied("n4")], ["n3"], { duplicate: true })[0]).toMatchObject({ parent: "n3", index: 1 });
  });

  it("pastes a layer from another sketch in the middle of the view", () => {
    expect(plan([copied("n9", { sketch: "s2", box: { x: 0, y: 0, w: 100, h: 40 } })], [])).toEqual([
      { type: "paste", parent: null, index: null, x: 950, y: 480, source: '<p data-mt-node="n9">x</p>' },
    ]);
  });
});

describe("the insertion slot while dragging in an auto layout frame", () => {
  const row = [boxes.n4, boxes.n5]; // centers at 36 and 84
  it("only moves to the next slot once the pointer is well past the middle", () => {
    expect(board.stableIndex(row, { x: 34, y: 0 }, "row", 1, 6)).toBe(1);
    expect(board.stableIndex(row, { x: 28, y: 0 }, "row", 1, 6)).toBe(0);
    expect(board.stableIndex(row, { x: 38, y: 0 }, "row", 0, 6)).toBe(0);
    expect(board.stableIndex(row, { x: 43, y: 0 }, "row", 0, 6)).toBe(1);
    expect(board.stableIndex(row, { x: 100, y: 0 }, "row", null, 6)).toBe(2);
  });
});

describe("the icon each layer gets in Layers", () => {
  it("shows its kind, and an auto layout frame's direction", () => {
    expect(board.layerIcon({ kind: "rect" })).toBe("rect");
    expect(board.layerIcon({ kind: "ellipse" })).toBe("ellipse");
    expect(board.layerIcon({ kind: "text" })).toBe("text");
    expect(board.layerIcon({ kind: "instance" })).toBe("component");
    expect(board.layerIcon({ kind: "frame" })).toBe("frame");
    expect(board.layerIcon({ kind: "frame", layout: "row" })).toBe("frame-row");
    expect(board.layerIcon({ kind: "frame", layout: "column" })).toBe("frame-column");
    expect(board.layerIcon({ kind: "unknown" })).toBe("frame");
  });
});

describe("a frame's inside, inside its border", () => {
  it("keeps a nested layer within the frame's inner edge", () => {
    // A 200 × 100 frame with a 4px border: its inside starts 4px in and is 192 × 92.
    const frame = { x: 100, y: 100, w: 200, h: 100, inner: { x: 104, y: 104, w: 192, h: 92 } };
    expect(board.clampInto({ x: 100, y: 100, w: 40, h: 20 }, frame)).toEqual({ x: 0, y: 0 });
    expect(board.clampInto({ x: 400, y: 400, w: 40, h: 20 }, frame)).toEqual({ x: 152, y: 72 });
    expect(board.clampInto({ x: 150, y: 120, w: 40, h: 20 }, frame)).toEqual({ x: 46, y: 16 });
  });
});

describe("moving a frame with a layer inside it", () => {
  it("moves only the outermost selected layers", () => {
    expect(board.outermost(items, ["n2", "n1", "n6"])).toEqual(["n1", "n6"]);
    expect(board.outermost(items, ["n4", "n3"])).toEqual(["n3"]);
  });
});

describe("making room in an auto layout frame", () => {
  // Three 40px layers in a row 8px apart, from x 0.
  const row = [
    { id: "a", box: { x: 0, y: 10, w: 40, h: 20 } },
    { id: "b", box: { x: 48, y: 10, w: 40, h: 20 } },
    { id: "c", box: { x: 96, y: 10, w: 40, h: 20 } },
  ];
  it("slides the others aside to open the slot, and says where the dragged layer lands", () => {
    // Dragging a to the end: b and c close up, a lands after them.
    const end = board.gapShifts({ siblings: row.slice(1), dragged: row[0], slot: 2, direction: "row", gap: 8 });
    expect(end.shifts).toEqual({ b: [-48, 0], c: [-48, 0] });
    expect(end.dest).toEqual({ x: 96, y: 10 });
    // Dragging c to the front: a and b move along.
    const front = board.gapShifts({ siblings: row.slice(0, 2), dragged: row[2], slot: 0, direction: "row", gap: 8 });
    expect(front.shifts).toEqual({ a: [48, 0], b: [48, 0] });
    expect(front.dest).toEqual({ x: 0, y: 10 });
  });
  it("closes the gap it leaves when it goes to another frame, and opens one there", () => {
    expect(board.gapShifts({ siblings: row.slice(1), dragged: null, slot: null, direction: "row", gap: 8, start: { x: 0, y: 10 } }).shifts).toEqual({ b: [-48, 0], c: [-48, 0] });
    const column = [{ id: "x", box: { x: 300, y: 0, w: 30, h: 30 } }];
    const into = board.gapShifts({ siblings: column, dragged: { id: "a", box: { x: 0, y: 0, w: 40, h: 20 } }, slot: 0, direction: "column", gap: 4, start: { x: 300, y: 0 } });
    expect(into.shifts).toEqual({ x: [0, 24] });
    expect(into.dest).toEqual({ x: 300, y: 0 });
  });
});

describe("snapping and smart guides in a free frame", () => {
  const parent = { x: 0, y: 0, w: 400, h: 300 };
  const others = [{ x: 200, y: 50, w: 100, h: 40 }];
  it("snaps an edge or middle to a sibling's or the frame's, and draws the line", () => {
    const snapped = board.snap({ box: { x: 197, y: 120, w: 50, h: 30 }, others, parent, threshold: 5 });
    expect(snapped.x).toBe(200);
    expect(snapped.guides).toContainEqual({ axis: "x", at: 200, from: 50, to: 150 });
    // The frame's middle, across.
    const middle = board.snap({ box: { x: 10, y: 133, w: 50, h: 30 }, others: [], parent, threshold: 5 });
    expect(middle.y).toBe(135);
    expect(middle.guides).toContainEqual({ axis: "y", at: 150, from: 0, to: 400 });
  });
  it("leaves it where it is with nothing near, and says how far the nearest layers are", () => {
    const free = board.snap({ box: { x: 120, y: 63, w: 50, h: 20 }, others, parent, threshold: 1 });
    expect([free.x, free.y]).toEqual([120, 63]);
    expect(free.guides).toEqual([]);
    expect(free.gaps).toContainEqual({ axis: "x", from: 170, to: 200, at: 73, label: "30" });
  });
});

describe("nudging with the arrow keys", () => {
  it("moves 1px, or 10px with Shift, in a free frame or on the board", () => {
    expect(board.nudge({ key: "ArrowRight", shiftKey: false })).toEqual({ dx: 1, dy: 0 });
    expect(board.nudge({ key: "ArrowUp", shiftKey: true })).toEqual({ dx: 0, dy: -10 });
    expect(board.nudge({ key: "Enter", shiftKey: false })).toBe(null);
  });
  it("moves a slot along an auto layout frame, and nothing across it", () => {
    expect(board.nudgeSlot(["a", "b", "c"], "b", "ArrowRight", "row")).toBe(2);
    expect(board.nudgeSlot(["a", "b", "c"], "b", "ArrowLeft", "row")).toBe(0);
    expect(board.nudgeSlot(["a", "b", "c"], "a", "ArrowLeft", "row")).toBe(null);
    expect(board.nudgeSlot(["a", "b", "c"], "b", "ArrowDown", "row")).toBe(null);
    expect(board.nudgeSlot(["a", "b", "c"], "b", "ArrowDown", "column")).toBe(2);
  });
});

describe("the board frame's size", () => {
  it("grows with a layer being resized or moved past what the page last said", () => {
    const origin = { x: -400, y: -400 };
    expect(board.boardFrameSize({ reported: { w: 1000, h: 1200 }, origin, boxes: [{ x: 0, y: 0, w: 200, h: 200 }], margin: 400 })).toEqual({ w: 1000, h: 1200 });
    // Pulled down to 900 tall: the frame has to reach 400 past the origin, 900 down and the margin.
    expect(board.boardFrameSize({ reported: { w: 1000, h: 1200 }, origin, boxes: [{ x: 0, y: 0, w: 200, h: 900 }], margin: 400 })).toEqual({ w: 1000, h: 1700 });
  });
});

describe("the board's background", () => {
  it("keeps the dots showing on a light or a dark color", () => {
    expect(board.dotColor("#ffffff")).toBe("rgb(0 0 0 / 0.16)");
    expect(board.dotColor("#1e1e24")).toBe("rgb(255 255 255 / 0.16)");
    expect(board.dotColor("rgb(250, 240, 200)")).toBe("rgb(0 0 0 / 0.16)");
    expect(board.dotColor(null)).toBe(null);
  });
});

describe("selecting several layers", () => {
  it("selects the layers on the board a marquee touches", () => {
    expect(board.marqueeHits(items, { x: 200, y: -10, w: 220, h: 30 })).toEqual(["n1", "n6"]);
    expect(board.marqueeHits(items, { x: 300, y: 300, w: 10, h: 10 })).toEqual([]);
  });
  it("scales each layer with the box around them all", () => {
    const from = { x: 0, y: 0, w: 100, h: 100 };
    const to = { x: 0, y: 0, w: 200, h: 50 };
    expect(board.scaleBoxes([{ x: 0, y: 0, w: 50, h: 50 }, { x: 50, y: 50, w: 50, h: 50 }], from, to)).toEqual([
      { x: 0, y: 0, w: 100, h: 25 },
      { x: 100, y: 25, w: 100, h: 25 },
    ]);
  });
});

describe("a frame leaving auto layout", () => {
  it("places each of its layers where it is now, inside the frame's border", () => {
    const frameBox = { x: 100, y: 100, w: 300, h: 200, inner: { x: 104, y: 104, w: 292, h: 192 } };
    expect(
      board.outOfFlow({ frame: { id: "f", classes: ["flex", "flex-col", "w-[300px]"] }, children: [{ id: "a", box: { x: 124, y: 120, w: 40, h: 20 } }, { id: "b", box: { x: 124, y: 148, w: 40, h: 20 } }], frameBox }),
    ).toEqual([
      { type: "set_classes", node: "f", add: ["relative"], remove: [] },
      { type: "set_classes", node: "a", add: ["absolute", "left-[20px]", "top-[16px]"], remove: [] },
      { type: "set_classes", node: "b", add: ["absolute", "left-[20px]", "top-[44px]"], remove: [] },
    ]);
  });
});

describe("a layer shown before the dev server renders it", () => {
  it("looks the way its classes will make it look", () => {
    expect(board.standInStyle(["w-[240px]", "h-[160px]", "bg-[#ffffff]"])).toEqual({ "background-color": "#ffffff" });
    expect(board.standInStyle(["w-[50px]", "h-[50px]", "bg-[#d9d9d9]", "rounded-full"])).toEqual({ "background-color": "#d9d9d9", "border-radius": "9999px" });
    expect(board.standInStyle(["text-[16px]", "text-[#111111]", "font-[600]", "whitespace-pre", "rounded-[6px]", "border-[2px]", "border-[#333333]"])).toEqual({
      "font-size": "16px",
      color: "#111111",
      "font-weight": "600",
      "white-space": "pre",
      "border-radius": "6px",
      "border-width": "2px",
      "border-style": "solid",
      "border-color": "#333333",
    });
  });
});
