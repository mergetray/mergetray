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

  it("selects one level deeper each click, the same level beside a selection, and the deepest with ⌘", () => {
    // Frame 4 holds a pill frame, which holds a circle and a square; a loose rect beside Frame 4.
    const items = [
      { id: "f4", parent: null },
      { id: "pill", parent: "f4" },
      { id: "circle", parent: "pill" },
      { id: "square", parent: "pill" },
      { id: "loose", parent: null },
    ];
    // Clicking the circle: Frame 4, then the pill, then the circle, then it stays.
    expect(board.clickTarget(items, "circle", [])).toBe("f4");
    expect(board.clickTarget(items, "circle", ["f4"])).toBe("pill");
    expect(board.clickTarget(items, "circle", ["pill"])).toBe("circle");
    expect(board.clickTarget(items, "circle", ["circle"])).toBe("circle");
    // With the square selected, the circle beside it is at its level.
    expect(board.clickTarget(items, "circle", ["square"])).toBe("circle");
    // Something elsewhere selected: back to the top.
    expect(board.clickTarget(items, "circle", ["loose"])).toBe("f4");
    // ⌘: straight to it. Nothing under the pointer: nothing.
    expect(board.clickTarget(items, "circle", [], true)).toBe("circle");
    expect(board.clickTarget(items, null, ["f4"])).toBe(null);
    // A frame and a layer in it both selected, clicking the frame: the frame, never past the end.
    expect(board.clickTarget(items, "pill", ["pill", "circle"])).toBe("pill");
  });

  it("keeps the selection for a right-click on it, inside it, or on the frame it's all in, not on another layer", () => {
    const items = [
      { id: "f4", parent: null },
      { id: "pill", parent: "f4" },
      { id: "circle", parent: "pill" },
      { id: "square", parent: "pill" },
      { id: "loose", parent: null },
    ];
    expect(board.keepsSelection(items, null, ["circle", "square"])).toBe(true);
    expect(board.keepsSelection(items, "circle", ["circle", "square"])).toBe(true);
    expect(board.keepsSelection(items, "circle", ["pill"])).toBe(true);
    // The frame both sit in, at any depth.
    expect(board.keepsSelection(items, "pill", ["circle", "square"])).toBe(true);
    expect(board.keepsSelection(items, "f4", ["circle", "square"])).toBe(true);
    // A frame only one of them is in, or an unrelated layer in front: that's what's clicked.
    expect(board.keepsSelection(items, "f4", ["circle", "loose"])).toBe(false);
    expect(board.keepsSelection(items, "loose", ["f4"])).toBe(false);
  });

  it("draws a square with Shift, the longer side winning, toward the pointer; a line snaps to 45°", () => {
    expect(board.drawnBox({ x: 50, y: 50 }, { x: 150, y: 80 }, "rect", true)).toEqual({ x: 50, y: 50, w: 100, h: 100 });
    expect(board.drawnBox({ x: 50, y: 50 }, { x: 20, y: -30 }, "ellipse", true)).toEqual({ x: -30, y: -30, w: 80, h: 80 });
    expect(board.drawnBox({ x: 50, y: 50 }, { x: 52, y: 51 }, "frame", true)).toEqual({ x: 50, y: 50, w: 240, h: 160 });
    // A line: flat, upright, or at 45° (rising when it goes up to the right).
    expect(board.drawnBox({ x: 10, y: 50 }, { x: 110, y: 70 }, "line", true)).toEqual({ x: 10, y: 50, w: 100, h: 0, rising: false });
    expect(board.drawnBox({ x: 10, y: 50 }, { x: 20, y: 150 }, "line", true)).toEqual({ x: 10, y: 50, w: 0, h: 100, rising: false });
    expect(board.drawnBox({ x: 10, y: 100 }, { x: 110, y: 30 }, "line", true)).toEqual({ x: 10, y: 0, w: 100, h: 100, rising: true });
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

  it("pastes next to the original otherwise, just in front of it: offset in a free frame or on the board, right after it in auto layout", () => {
    // n1 holds n2 then n3: in front of n2 is index 1. The board holds n1 then n6: in front of n6, 2.
    expect(plan([copied("n2", { offset: { x: 16, y: 12 } })], ["n2"])).toEqual([
      { type: "paste", parent: "n1", index: 1, x: 32, y: 28, source: '<p data-mt-node="n2">x</p>' },
    ]);
    expect(plan([copied("n6")], [])).toEqual([{ type: "paste", parent: null, index: 2, x: 416, y: 16, source: '<p data-mt-node="n6">x</p>' }]);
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

describe("resizing from a handle", () => {
  const from = { x: 100, y: 100, w: 200, h: 100 };
  it("moves only the sides dragged, never below a pixel", () => {
    expect(board.resizedBox(from, "se", 20, 10)).toEqual({ x: 100, y: 100, w: 220, h: 110 });
    expect(board.resizedBox(from, "nw", 20, 10)).toEqual({ x: 120, y: 110, w: 180, h: 90 });
    expect(board.resizedBox(from, "e", 20, 50)).toEqual({ x: 100, y: 100, w: 220, h: 100 });
    expect(board.resizedBox(from, "w", 500, 0)).toEqual({ x: 299, y: 100, w: 1, h: 100 });
  });
  it("keeps the shape with Shift, from a corner, following the side pulled furthest", () => {
    expect(board.resizedBox(from, "se", 100, 10, true)).toEqual({ x: 100, y: 100, w: 300, h: 150 });
    expect(board.resizedBox(from, "se", 10, 100, true)).toEqual({ x: 100, y: 100, w: 400, h: 200 });
    // The opposite corner stays put.
    expect(board.resizedBox(from, "nw", -100, 0, true)).toEqual({ x: 0, y: 50, w: 300, h: 150 });
  });
  it("keeps the shape with Shift from a side, growing the other way about its middle", () => {
    expect(board.resizedBox(from, "e", 200, 0, true)).toEqual({ x: 100, y: 50, w: 400, h: 200 });
    expect(board.resizedBox(from, "s", 0, -50, true)).toEqual({ x: 150, y: 100, w: 100, h: 50 });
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

describe("dropping a row in Layers", () => {
  // Rows list the front of the stack first, as the helper sends them: n6 over
  // n1, and in n1, n3 over n2; in the row frame n3, n5 over n4.
  it("brings a layer forward when it's dragged up the list, and back when dragged down, on the board", () => {
    // n1 is at the back (first in code): above n6 is in front of it, last in code.
    expect(board.layerDrop(items, "n1", "n6", "above")).toEqual({ parent: null, index: 1 });
    expect(board.layerDrop(items, "n6", "n1", "below")).toEqual({ parent: null, index: 0 });
    // Already where it'd go: nothing to write.
    expect(board.layerDrop(items, "n6", "n1", "above")).toBe(null);
  });

  it("does the same inside a frame, counting its layers without the one moving", () => {
    expect(board.layerDrop(items, "n4", "n5", "above")).toEqual({ parent: "n3", index: 1 });
    expect(board.layerDrop(items, "n5", "n4", "below")).toEqual({ parent: "n3", index: 0 });
    expect(board.layerDrop(items, "n2", "n3", "above")).toEqual({ parent: "n1", index: 1 });
    expect(board.layerDrop(items, "n4", "n5", "below")).toBe(null);
  });

  it("goes above or below a row among its neighbours, or into a frame at the top", () => {
    expect(board.layerDrop(items, "n6", "n2", "above")).toEqual({ parent: "n1", index: 1 });
    expect(board.layerDrop(items, "n6", "n2", "below")).toEqual({ parent: "n1", index: 0 });
    expect(board.layerDrop(items, "n6", "n3", "into")).toEqual({ parent: "n3", index: 2 });
    expect(board.layerDrop(items, "n2", "n1", "above")).toEqual({ parent: null, index: 1 });
  });

  it("goes into an open frame from just below its row, and beside a closed one", () => {
    expect(board.layerDrop(items, "n6", "n1", "below", { open: true })).toEqual({ parent: "n1", index: 2 });
    expect(board.layerDrop(items, "n6", "n1", "below")).toEqual({ parent: null, index: 0 });
  });

  it("steps out of a frame below its bottom layer, pulled left, to just in front of that frame", () => {
    // Out of n1 onto the board: in front of n1 (above it in Layers), not behind it.
    expect(board.layerDrop(items, "n4", "n2", "below", { out: 1 })).toEqual({ parent: null, index: 1 });
    // Not the bottom one: it stays in the frame.
    expect(board.layerDrop(items, "n4", "n3", "below", { out: 1 })).toEqual({ parent: "n1", index: 1 });
  });

  it("steps the bottom layer out of its frame over its own row, pulled left", () => {
    expect(board.layerDrop(items, "n2", "n2", "below", { out: 1 })).toEqual({ parent: null, index: 1 });
    // Not pulled left, or not the bottom one: nothing changes.
    expect(board.layerDrop(items, "n2", "n2", "below")).toBe(null);
    expect(board.layerDrop(items, "n3", "n3", "below", { out: 1 })).toBe(null);
  });

  it("refuses a frame going inside itself, and a drop that changes nothing", () => {
    expect(board.layerDrop(items, "n1", "n3", "into")).toBe(null);
    expect(board.layerDrop(items, "n3", "n3", "above")).toBe(null);
    expect(board.layerDrop(items, "n6", "n2", "into")).toBe(null);
    expect(board.layerDrop(items, "n2", "n3", "below")).toBe(null);
  });
});

describe("the size under a selection", () => {
  it("reads as whole pixels, width by height", () => {
    expect(board.sizeLabel({ w: 81, h: 81 })).toBe("81 × 81");
    expect(board.sizeLabel({ w: 80.6, h: 120.4 })).toBe("81 × 120");
    expect(board.sizeLabel({ w: 0, h: 22 })).toBe("0 × 22");
  });
});

describe("bringing layers forward and sending them back", () => {
  // n1 holds n2 then n3 (n3 in front); the board holds n1 then n6 (n6 in front).
  it("moves each one place among the layers beside it, and nothing already at the end", () => {
    expect(board.restack(items, ["n2"], "forward")).toEqual([{ node: "n2", parent: "n1", index: 1 }]);
    expect(board.restack(items, ["n2"], "backward")).toEqual([]);
    expect(board.restack(items, ["n6"], "backward")).toEqual([{ node: "n6", parent: null, index: 0 }]);
    expect(board.restack(items, ["n4"], "forward")).toEqual([{ node: "n4", parent: "n3", index: 1 }]);
  });
  it("moves several together, the front one first, so none jumps another", () => {
    expect(board.restack(items, ["n4", "n5"], "forward")).toEqual([]);
    expect(board.restack(items, ["n1", "n2"], "forward")).toEqual([
      { node: "n1", parent: null, index: 1 },
      { node: "n2", parent: "n1", index: 1 },
    ]);
  });
});

describe("framing a selection inside a frame", () => {
  it("makes the new frame in that frame, at the index and offset given", () => {
    const ops = board.frameSelection([{ id: "n4", box: boxes.n4 }, { id: "n5", box: boxes.n5 }], "Frame 9", { parent: "n3", index: 2, at: { x: 0, y: 0 } });
    expect(ops[0]).toEqual({ type: "insert", parent: "n3", index: 2, kind: "frame", name: "Frame 9", classes: ["w-[88px]", "h-[40px]"], text: null, x: 0, y: 0 });
    expect(ops.slice(1)).toEqual([
      { type: "move", node: "n4", parent: "$0", index: null, x: 0, y: 0 },
      { type: "move", node: "n5", parent: "$0", index: null, x: 48, y: 0 },
    ]);
  });
});

describe("lines, polygons and stars", () => {
  it("draws a line corner to corner of what's dragged, flipped when it rises, and flat with a click", () => {
    expect(board.drawnBox({ x: 10, y: 50 }, { x: 110, y: 10 }, "line")).toEqual({ x: 10, y: 10, w: 100, h: 40, rising: true });
    expect(board.drawnBox({ x: 10, y: 10 }, { x: 110, y: 12 }, "line")).toEqual({ x: 10, y: 10, w: 100, h: 2, rising: false });
    expect(board.drawnBox({ x: 10, y: 10 }, { x: 12, y: 12 }, "line")).toEqual({ x: 10, y: 10, w: 100, h: 0, rising: false });
    expect(board.newClasses("line", { w: 100, h: 0 })).toEqual(["w-[100px]", "h-[0px]", "[stroke:#000000]", "[stroke-width:2px]"]);
    expect(board.newClasses("line", { w: 100, h: 40, rising: true })).toContain("[scale:1_-1]");
  });
  it("fills polygons and stars, which the inspector reads back as their fill", () => {
    expect(board.newClasses("polygon", { w: 100, h: 100 })).toEqual(["w-[100px]", "h-[100px]", "[fill:#d9d9d9]"]);
    expect(board.newClasses("star", { w: 80, h: 60 })).toEqual(["w-[80px]", "h-[60px]", "[fill:#d9d9d9]"]);
    expect(board.propOf("[fill:#d9d9d9]")).toBe("fill");
    expect(board.cssOps(["[fill:#d9d9d9]"], { fill: "#ff0000" })).toMatchObject({ add: ["[fill:#ff0000]"], remove: ["[fill:#d9d9d9]"] });
  });
  it("shows each with its own icon in Layers", () => {
    expect(["line", "polygon", "star"].map((kind) => board.layerIcon({ kind }))).toEqual(["line", "polygon", "star"]);
  });
});

describe("a shape's inspector, written as classes", () => {
  it("writes rotation, a fill's opacity and one corner's radius as the draft's classes", () => {
    expect(board.cssOps(["w-[100px]"], { rotate: "45deg" })).toMatchObject({ add: ["[rotate:45deg]"], remove: [] });
    expect(board.cssOps(["bg-[#d9d9d9]"], { "background-color": "rgba(217, 217, 217, 0.5)" })).toMatchObject({ add: ["bg-[rgba(217,217,217,0.5)]"], remove: ["bg-[#d9d9d9]"] });
    expect(board.cssOps(["rounded-[4px]"], { "border-top-left-radius": "8px" })).toMatchObject({ add: ["rounded-tl-[8px]"], remove: [] });
    expect(board.cssOps(["[fill:#d9d9d9]"], { fill: "rgba(217, 217, 217, 0.25)" })).toMatchObject({ add: ["[fill:rgba(217,217,217,0.25)]"] });
  });
});

describe("dragging rows in Layers", () => {
  // The rows as Layers lists them, front first: n6; n1 (open) holding n3 (open, holding n5 then n4) then n2.
  // `at` is each row's place in the list, `indent` where its name starts (px).
  const rows = [
    ["n6", 0, 0], ["n1", 1, 0, true], ["n3", 2, 1, true], ["n5", 3, 2], ["n4", 4, 2], ["n2", 5, 1],
  ].map(([node, at, depth, open = false]) => ({ node, at, depth, open, indent: 20 + depth * 14 }));
  const drag = (moving, gap, y, x = 200) =>
    board.rowDropAt({ rows, items, moving, dragged: board.within(items, moving), gap, y, x, step: 14 });

  it("lands below or above the row under the pointer, the gap showing where and how deep", () => {
    // n6 picked up: its gap is at the top, and the others draw one place down from where they'd close up.
    const below = drag(["n6"], { at: 0, depth: 0 }, 3.6);
    expect(below).toMatchObject({ parent: "n3", index: 1, target: "n5", zone: "below", gap: { at: 3, depth: 2 } });
    expect(below.ops).toEqual([{ node: "n6", parent: "n3", index: 1 }]);
    const above = drag(["n6"], { at: 0, depth: 0 }, 5.2);
    expect(above).toMatchObject({ parent: "n1", index: 1, target: "n2", zone: "above", gap: { at: 4, depth: 1 } });
  });

  it("goes into a frame from the middle of its row, the gap at the top of what's in it", () => {
    // n2 picked up from n1's bottom: over the middle of n1's row, it goes in at the top, just under n1.
    expect(drag(["n2"], { at: 4, depth: 1 }, 1.5)).toMatchObject({ parent: "n1", index: 1, target: "n1", zone: "into", gap: { at: 2, depth: 1 } });
  });

  it("changes depth over its own gap as the pointer goes left, and stays put otherwise", () => {
    // n6 under n4, the bottom of n3: over the gap nothing changes...
    expect(drag(["n6"], { at: 4, depth: 2 }, 4.5)).toBe("same");
    // ...until pulled left past n4's indent: out of n3, just in front of it in n1 (the gap right above n3's row).
    expect(drag(["n6"], { at: 4, depth: 2 }, 4.5, 40)).toMatchObject({ parent: "n1", index: 2, gap: { at: 1, depth: 1 } });
  });

  it("slides each row to close up behind the dragged ones and open the gap", () => {
    // n3 (with n5 and n4) picked up, its gap right after n1: n2 closes up by two rows.
    expect(board.rowOffsets(rows, board.within(items, ["n3"]), 2)).toEqual({ n6: 0, n1: 0, n2: -2 });
    // The gap moved to the top: n6 and n1 go down one; n2 still closes up behind the three.
    expect(board.rowOffsets(rows, board.within(items, ["n3"]), 0)).toEqual({ n6: 1, n1: 1, n2: -2 });
  });

  it("drags several layers as one stack, keeping their order, with a move for each", () => {
    // n2 (in n1) and n6 (on the board) dropped below n4: both into n3, at its back, n2 behind n6.
    const drop = board.layerDropMany(items, ["n6", "n2"], "n4", "below");
    expect(drop).toMatchObject({ parent: "n3", index: 0, moving: ["n2", "n6"] });
    expect(drop.ops).toEqual([
      { node: "n2", parent: "n3", index: 0 },
      { node: "n6", parent: "n3", index: 1 },
    ]);
    // Dropped where they already are together: nothing.
    expect(board.layerDropMany(items, ["n4", "n5"], "n3", "into")).toBe(null);
    // Into one of themselves: no.
    expect(board.layerDropMany(items, ["n1", "n6"], "n3", "into")).toBe(null);
  });
});

describe("a layer taken out of its frame", () => {
  // n4 is in n3, which is in n1, on the board beside n6.
  it("goes just in front of the frame it came out of, at the level it goes to", () => {
    // One level up: into n1, in front of n3 (n1 holds n2 then n3, so after n3).
    expect(board.aboveFrame(items, "n4", "n1")).toBe(2);
    // Two levels up: onto the board, in front of n1 (the board holds n1 then n6).
    expect(board.aboveFrame(items, "n4", null)).toBe(1);
    // Not a frame it's in, or where it already is: nothing to say.
    expect(board.aboveFrame(items, "n4", "n3")).toBe(null);
    expect(board.aboveFrame(items, "n6", null)).toBe(null);
    expect(board.aboveFrame(items, "n2", "n3")).toBe(null);
  });
});

describe("a stroke edited on layers where one has none", () => {
  const plain = { kind: "rect", classes: ["w-[100px]", "h-[100px]", "bg-[#d9d9d9]"] };
  const thick = { kind: "rect", classes: ["w-[100px]", "h-[100px]", "border-solid", "border-[21px]", "border-[#3b82f6]"] };
  const thin = { kind: "rect", classes: ["border-solid", "border-[4px]", "border-[#3b82f6]"] };

  it("gives the one without a stroke the rest of one: the selection's width and a solid line", () => {
    expect(board.strokeFill(plain, { "border-color": "#ff0000" }, [plain, thick, thick])).toEqual({ "border-style": "solid", "border-width": "21px" });
    // Widths that differ: 1px.
    expect(board.strokeFill(plain, { "border-color": "#ff0000" }, [plain, thick, thin])).toEqual({ "border-style": "solid", "border-width": "1px" });
  });

  it("makes it black and opaque when the color isn't what was edited", () => {
    expect(board.strokeFill(plain, { "border-style": "solid", "border-width": "5px" }, [plain, thick])).toEqual({ "border-color": "#000000" });
  });

  it("leaves a layer that has a stroke, and edits that aren't the stroke, alone", () => {
    expect(board.strokeFill(thick, { "border-color": "#ff0000" }, [plain, thick])).toEqual({});
    expect(board.strokeFill(plain, { opacity: "0.5" }, [plain, thick])).toEqual({});
  });

  it("does the same for an SVG shape's stroke", () => {
    const star = { kind: "star", classes: ["[fill:#d9d9d9]"] };
    const stroked = { kind: "star", classes: ["[fill:#d9d9d9]", "[stroke:#000000]", "[stroke-width:3px]"] };
    expect(board.strokeFill(star, { stroke: "#ff0000" }, [star, stroked])).toEqual({ "stroke-width": "3px" });
    expect(board.strokeFill(star, { "stroke-width": "2px" }, [star])).toEqual({ stroke: "#000000" });
  });
});

describe("framing layers in a Flex frame", () => {
  // The case from a real board: Frame 1, a Flex row (gap 48 across, 20 down, centered, padding 48,
  // a white fill, hugging) holding three rectangles.
  const FLEX = ["flex", "gap-x-[48px]", "gap-y-[20px]", "justify-center", "items-center", "p-[48px]", "bg-[#ffffff]", "rounded-[12px]", "opacity-[0.9]"];
  const rectangle = (id, more = []) => ({ id, name: id, kind: "rect", classes: ["w-[100px]", "h-[100px]", "bg-[#d9d9d9]", ...more], children: [] });
  const boardWith = (frameClasses, kids) => board.flatten([{ id: "f", x: 0, y: 0, root: { id: "f", name: "Frame 1", kind: "frame", classes: frameClasses, children: kids } }], {});
  const three = boardWith(FLEX, [rectangle("a"), rectangle("b"), rectangle("c")]);
  const frameOf = (items) => items.find((item) => item.id === "f");
  const pick = (items, ids) => ids.map((id) => items.find((item) => item.id === id));

  it("wraps them in a Flex frame with the frame's arrangement copied, not its looks, in the first one's slot", () => {
    expect(board.frameInFlex({ parent: frameOf(three), chosen: pick(three, ["c", "a", "b"]), name: "Frame 2" })).toEqual([
      // Direction, both gaps, justify and align: copied as its own classes. No padding, fill, radius,
      // opacity or size: it hugs the three exactly.
      { type: "insert", parent: "f", index: 0, kind: "frame", name: "Frame 2", classes: ["flex", "gap-x-[48px]", "gap-y-[20px]", "justify-center", "items-center"], text: null, x: 0, y: 0 },
      { type: "move", node: "a", parent: "$0", index: null, x: 0, y: 0 },
      { type: "move", node: "b", parent: "$0", index: null, x: 0, y: 0 },
      { type: "move", node: "c", parent: "$0", index: null, x: 0, y: 0 },
    ]);
  });

  it("takes the first one's slot for two of three, and gathers ones that weren't together in order", () => {
    const two = board.frameInFlex({ parent: frameOf(three), chosen: pick(three, ["c", "b"]), name: "Frame 2" });
    expect(two[0]).toMatchObject({ parent: "f", index: 1 });
    expect(two.slice(1).map((op) => op.node)).toEqual(["b", "c"]);
    const apart = board.frameInFlex({ parent: frameOf(three), chosen: pick(three, ["c", "a"]), name: "Frame 2" });
    expect(apart[0]).toMatchObject({ index: 0 });
    expect(apart.slice(1).map((op) => op.node)).toEqual(["a", "c"]);
  });

  it("fills along the frame's direction when what it wraps fills, the layers staying Fill inside it", () => {
    const filling = boardWith(["flex", "gap-[8px]", "items-center"], [rectangle("a", ["grow"]), rectangle("b", ["grow"]), rectangle("c")]);
    const ops = board.frameInFlex({ parent: frameOf(filling), chosen: pick(filling, ["a", "b"]), name: "Frame 2" });
    // Fill along the row, with the two shares of the room they had.
    expect(ops[0].classes).toEqual(["flex", "gap-[8px]", "items-center", "grow-[2]"]);
    // The layers keep their own classes: nothing but the moves touches them.
    expect(ops.slice(1).every((op) => op.type === "move")).toBe(true);
  });

  it("grows as much as what it wraps did, when a layer beside it grows too", () => {
    const all = boardWith(["flex", "gap-[8px]", "items-center"], [rectangle("a", ["grow"]), rectangle("b", ["grow"]), rectangle("c", ["grow"])]);
    // Two of three shares of the room: grow 2, so the one left beside it keeps its one share.
    expect(board.frameInFlex({ parent: frameOf(all), chosen: pick(all, ["a", "b"]), name: "F" })[0].classes).toEqual(["flex", "gap-[8px]", "items-center", "grow-[2]"]);
  });

  it("keeps a spread-out row where it is: the gap it had between them is the new frame's", () => {
    // Spread across 600px with justify-between: 130px between each. Framing two of them as a
    // hugging frame would pack them together; with that 130px as its gap, nothing moves.
    const spread = boardWith(["flex", "justify-between", "items-center", "p-[20px]", "w-[600px]"], [rectangle("a"), rectangle("b"), rectangle("c")]);
    const boxes = { a: { x: 20, y: 20, w: 100, h: 100 }, b: { x: 250, y: 20, w: 100, h: 100 }, c: { x: 480, y: 20, w: 100, h: 100 } };
    expect(board.frameInFlex({ parent: frameOf(spread), chosen: pick(spread, ["b", "c"]), name: "F", boxes })[0].classes).toEqual(["flex", "justify-between", "items-center", "gap-x-[130px]"]);
    // A gap for both ways keeps its cross part.
    const both = boardWith(["flex", "justify-evenly", "gap-[20px]"], [rectangle("a"), rectangle("b")]);
    expect(board.frameInFlex({ parent: frameOf(both), chosen: pick(both, ["a", "b"]), name: "F", boxes: { a: { x: 0, y: 0, w: 100, h: 100 }, b: { x: 164, y: 0, w: 100, h: 100 } } })[0].classes).toEqual([
      "flex", "justify-evenly", "gap-y-[20px]", "gap-x-[64px]", "h-fit",
    ]);
  });

  it("hugs across a frame that stretches its layers, unless they stretch too", () => {
    const stretching = boardWith(["flex", "flex-col", "gap-[8px]"], [rectangle("a"), { ...rectangle("b"), classes: ["h-[100px]"] }]);
    // Fixed widths, in a column that stretches across: it hugs across, as they did.
    expect(board.frameInFlex({ parent: frameOf(stretching), chosen: pick(stretching, ["a"]), name: "F" })[0].classes).toEqual(["flex", "flex-col", "gap-[8px]", "w-fit"]);
    // One that stretched across (no width of its own): the frame stretches too.
    expect(board.frameInFlex({ parent: frameOf(stretching), chosen: pick(stretching, ["b"]), name: "F" })[0].classes).toEqual(["flex", "flex-col", "gap-[8px]", "self-stretch"]);
  });
});

describe("removing a frame", () => {
  const rectangle = (id, more = []) => ({ id, name: id, kind: "rect", classes: ["w-[100px]", "h-[100px]", ...more], children: [] });
  const frameIn = (parentClasses, innerClasses) =>
    board.flatten(
      [
        {
          id: "f", x: 0, y: 0,
          root: { id: "f", name: "Frame 1", kind: "frame", classes: parentClasses, children: [rectangle("x"), { id: "g", name: "Frame 2", kind: "frame", classes: innerClasses, children: [rectangle("a"), rectangle("b")] }, rectangle("y")] },
        },
        { id: "z", x: 600, y: 0, root: rectangle("z") },
      ],
      {},
    );
  const boxes = { f: { x: 0, y: 0, w: 500, h: 300, inner: { x: 10, y: 10, w: 480, h: 280 } }, g: { x: 110, y: 10, w: 250, h: 100 }, a: { x: 110, y: 10, w: 100, h: 100 }, b: { x: 260, y: 10, w: 100, h: 100 } };

  it("puts its layers back in its slot, in order, in a Flex frame, to reflow", () => {
    const items = frameIn(["flex", "gap-[48px]"], ["flex", "gap-[48px]"]);
    expect(board.unframeOps({ items, boxes, frame: "g", flex: true })).toEqual([
      { type: "move", node: "a", parent: "f", index: 1, x: 0, y: 0 },
      { type: "move", node: "b", parent: "f", index: 2, x: 0, y: 0 },
      { type: "delete", node: "g" },
    ]);
  });

  it("keeps their places on screen in a free frame, and on the board", () => {
    const items = frameIn(["relative"], ["flex"]);
    expect(board.unframeOps({ items, boxes, frame: "g", flex: false }).slice(0, 2)).toEqual([
      { type: "move", node: "a", parent: "f", index: 1, x: 100, y: 0 },
      { type: "move", node: "b", parent: "f", index: 2, x: 250, y: 0 },
    ]);
    // Frame 1 itself, on the board: its layers go on the board where they are, in its place in the stack.
    const top = board.unframeOps({ items, boxes: { ...boxes, x: { x: 10, y: 10, w: 100, h: 100 }, y: { x: 380, y: 10, w: 100, h: 100 } }, frame: "f", flex: false });
    expect(top.map((op) => [op.node, op.parent ?? null, op.index ?? null])).toEqual([["x", null, 0], ["g", null, 1], ["y", null, 2], ["f", null, null]]);
    expect(top[0]).toMatchObject({ x: 10, y: 10 });
  });
});

describe("pasting onto the same thing that was copied", () => {
  // A Flex column (c) of two Flex rows, r1 and r2, each holding two rectangles.
  const rect = (id, fill = "#d9d9d9") => ({ id, name: id, kind: "rect", classes: ["w-[100px]", "h-[100px]", `bg-[${fill}]`], children: [] });
  const row = (id, a, b) => ({ id, name: id, kind: "frame", classes: ["flex", "gap-[8px]"], children: [rect(a), rect(b)] });
  const column = (rows) => [{ id: "c", x: 0, y: 0, root: { id: "c", name: "Frame 1", kind: "frame", classes: ["flex", "flex-col", "gap-[20px]"], children: rows } }];
  const at = (rows) => board.flatten(column(rows), {});
  const copyOf = (items, node) => ({ node, sketch: "s1", jsx: "<div />", box: null, offset: null, shape: board.treeShape(items, node) });
  const plan = (items, layers, selected, more = {}) => board.pastePlan({ layers, selected, items, boxes: {}, sketchId: "s1", center: { x: 0, y: 0 }, ...more });

  it("stacks a copy beside the frame copied, then beside each copy in turn, never inside one", () => {
    let items = at([row("r1", "a", "b"), row("r2", "d", "e")]);
    const clipboard = [copyOf(items, "r1")];
    // ⌘V with r1 selected: right after it in the column.
    expect(plan(items, clipboard, ["r1"])[0]).toMatchObject({ parent: "c", index: 1 });
    // The copy (p1) is selected now, and looks just like r1: the next goes after it, not in it.
    items = at([row("r1", "a", "b"), row("p1", "f", "g"), row("r2", "d", "e")]);
    expect(plan(items, clipboard, ["p1"])[0]).toMatchObject({ parent: "c", index: 2 });
    items = at([row("r1", "a", "b"), row("p1", "f", "g"), row("p2", "h", "i"), row("r2", "d", "e")]);
    expect(plan(items, clipboard, ["p2"])[0]).toMatchObject({ parent: "c", index: 3 });
  });

  it("counts a layer just like the one copied as the same thing, and one that differs as another", () => {
    const items = at([row("r1", "a", "b"), row("r2", "d", "e"), { ...row("r3", "x", "y"), children: [rect("x", "#ff0000"), rect("y")] }]);
    const clipboard = [copyOf(items, "r1")];
    // r2 is like r1 (only ids and names differ): beside it.
    expect(plan(items, clipboard, ["r2"])[0]).toMatchObject({ parent: "c", index: 2 });
    // r3 has a red rectangle: another frame, so the paste goes in it.
    expect(plan(items, clipboard, ["r3"])[0]).toMatchObject({ parent: "r3", index: 2 });
  });

  it("still pastes a rectangle into a different frame selected, and into any frame with Paste into", () => {
    const items = at([row("r1", "a", "b"), row("r2", "d", "e")]);
    expect(plan(items, [copyOf(items, "a")], ["r2"])[0]).toMatchObject({ parent: "r2", index: 2 });
    // Paste into: inside the frame selected, even the one copied.
    expect(plan(items, [copyOf(items, "r1")], ["r1"], { into: true })[0]).toMatchObject({ parent: "r1", index: 2 });
  });

  it("stacks copies in a free frame, where each carries its place as classes", () => {
    const placed = (x, y) => ["absolute", `left-[${x}px]`, `top-[${y}px]`];
    const free = (children) => board.flatten([{ id: "f", x: 0, y: 0, root: { id: "f", name: "Frame 1", kind: "frame", classes: ["relative", "w-[400px]", "h-[400px]"], children } }], {});
    const placedRect = (id, x, y) => ({ ...rect(id), classes: [...placed(x, y), ...rect(id).classes] });
    const placedFrame = (id, x, y) => ({ id, name: id, kind: "frame", classes: [...placed(x, y), "relative", "w-[120px]", "h-[120px]"], children: [placedRect(`${id}-in`, 10, 10)] });
    for (const [label, make] of [["rectangle", placedRect], ["frame", placedFrame]]) {
      let items = free([make("o", 20, 20)]);
      const clipboard = [copyOf(items, "o")];
      expect(plan(items, clipboard, ["o"], { boxes: { f: { x: 0, y: 0 }, o: { x: 20, y: 20 } } })[0], label).toMatchObject({ parent: "f", index: 1, x: 36, y: 36 });
      // The first copy (p1), nudged, is selected: the next goes in front of it, a step further on, not inside.
      items = free([make("o", 20, 20), make("p1", 36, 36)]);
      expect(plan(items, clipboard, ["p1"], { boxes: { f: { x: 0, y: 0 }, o: { x: 20, y: 20 }, p1: { x: 36, y: 36 } } })[0], label).toMatchObject({ parent: "f", index: 2, x: 52, y: 52 });
    }
  });
});
