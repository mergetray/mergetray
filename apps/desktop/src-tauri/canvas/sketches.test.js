// @vitest-environment happy-dom
import { beforeAll, describe, expect, it } from "vitest";
import "./board.js";

// The canvas's left panel, as canvas.html has it, and what the app answers.
const STREAM = "01a2c110-906e-7627-9d3d-8c87627d2e81";
const SKETCH = { id: "s1", repositoryId: "r1", key: "ideas", name: "Ideas", position: 0, madeInStreamId: STREAM, madeIn: "Pricing", openInStreamId: STREAM, openIn: "Pricing", shared: false };
const card = (x = 0) => ({
  id: "n1",
  x,
  y: 0,
  root: {
    id: "n1",
    name: "Card",
    kind: "frame",
    tag: "div",
    classes: ["relative", "w-[240px]", "h-[160px]"],
    text: null,
    component: null,
    children: [{ id: "n2", name: "Title", kind: "text", tag: "p", classes: ["absolute", "left-[16px]", "top-[12px]"], text: "Pro", component: null, children: [] }],
  },
});
const loose = { id: "n3", x: 400, y: 0, root: { id: "n3", name: "Loose", kind: "text", tag: "p", classes: [], text: "Hi", component: null, children: [] } };
const boardOf = (drafts) => ({ sketch: SKETCH, route: "/mergetray/drafts/ideas", renderable: true, drafts });
const asked = [];
let canvasColor = null;
const boards = [];
const sent = [];
const log = []; // what went where, in order: the board frame's messages and the app's edits
let changed = null; // the board an edit comes back with, when it changes it
let current = boardOf([card(), loose]);

beforeAll(async () => {
  document.body.innerHTML = `
    <div id="space"></div>
    <aside id="layers"><section aria-label="Screens"><div id="pages"></div></section><div id="tree"><div id="rows"></div></div></aside>
    <aside id="properties"><header><h2 id="what"></h2></header><div id="sections"></div></aside>`;
  // canvas.html's side: the normal inspector and Layers, switched to the board.
  window.mergetrayCanvas = {
    useBoard: (frame) => boards.push(frame),
    // canvas.html checks a step against the inspector's request (edits.test.js); here, all of it goes.
    checkStep: (edit, changes) => changes,
    // The inspector's color control, as canvas.html lends it.
    colorSection: (title, name, get, put) => {
      const element = document.createElement("details");
      element.className = "canvas-section";
      element.dataset.title = title;
      canvasColor = { get, put };
      return { element, show() {} };
    },
  };
  location.hash = `#page=${encodeURIComponent("http://localhost:3000/")}&stream=${STREAM}`;
  Object.defineProperty(window, "mergetrayCanvasKey", { value: "key" });
  globalThis.fetch = async (url, options = {}) => {
    const body = options.body ? JSON.parse(options.body) : null;
    const answer = (value, status = 200) => new Response(typeof value === "string" ? value : JSON.stringify(value), { status });
    if (String(url).startsWith("/open")) return answer("");
    if (String(url).startsWith("/library")) return answer("", 404);
    asked.push(body);
    if (body.ask === "edit") log.push("edit");
    switch (body.ask) {
      case "list":
        return answer([SKETCH]);
      case "board":
        return answer(current);
      case "edit": {
        const created = body.ops.filter((op) => op.type === "paste" || op.type === "create_draft").map((_, index) => `n${70 + index}`);
        return answer({ type: "draft_edited", streamId: STREAM, board: changed ?? current, created });
      }
      case "copy":
        return answer(body.nodes.map((node) => `<p data-mt-node="${node}">copied</p>`));
      default:
        return answer("No.", 422);
    }
  };
  await import("./sketches.js");
  // happy-dom doesn't load frames: the board frame's window is a stand-in.
  Object.defineProperty(document.getElementById("board-page"), "contentWindow", {
    value: {
      postMessage: (message) => {
        sent.push(message);
        log.push(message.type);
      },
    },
  });
  await new Promise((resolve) => setTimeout(resolve, 0));
});

const frame = () => document.getElementById("board-page");
const helperSays = (data) =>
  window.dispatchEvent(new MessageEvent("message", { source: frame().contentWindow, data: { canvas: true, board: true, key: "key", ...data } }));
const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
const pointerAt = (type, x, y, more = {}) =>
  document.getElementById("board").dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: x, clientY: y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1, ...more }));

describe("Sketches in the canvas", () => {
  it("lists the repository's sketches under Screens", () => {
    const section = document.getElementById("sketches-section");
    expect(section.previousElementSibling.getAttribute("aria-label")).toBe("Screens");
    expect([...section.querySelectorAll(".sketch-row .open")].map((row) => row.textContent)).toEqual(["Ideas"]);
  });

  it("opens a sketch as a board, with its layers and the dev server's route", async () => {
    section().querySelector(".sketch-row .open").click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(document.body.classList.contains("sketching")).toBe(true);
    expect(frame().getAttribute("src")).toBe("http://localhost:3000/mergetray/drafts/ideas");
    // The normal inspector and Layers show the board, with the sketch's own actions on top.
    expect(boards.at(-1)).toBe(frame());
    expect(document.querySelector("#properties > header").nextElementSibling.id).toBe("sketch-actions");
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    await frames();
  });

  it("drags with one preview a frame and one write when let go, moving the same marks", async () => {
    const marks = document.getElementById("board-marks");
    const before = marks.children.length;
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    sent.length = 0;
    asked.length = 0;
    // The loose text, at (400, 0) on the board.
    pointerAt("pointerdown", view.x + 405, view.y + 5);
    for (let step = 1; step <= 5; step += 1) pointerAt("pointermove", view.x + 405 + step * 10, view.y + 5 + step * 4);
    await frames();
    pointerAt("pointerup", view.x + 455, view.y + 25);
    await new Promise((resolve) => setTimeout(resolve, 0));
    const previews = sent.filter((message) => message.type === "board-preview");
    expect(previews.length).toBeGreaterThan(0);
    expect(previews.length).toBeLessThan(5);
    // Picked up with a lift, and settled where it was let go.
    // One preview a frame, however many moves: the first already where the pointer is.
    expect(previews[0].layers).toEqual([{ id: "n3", translate: [50, 20], lift: true }]);
    expect(previews.at(-1).layers).toEqual([{ id: "n3", translate: [50, 20], ease: 220, lift: false }]);
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "place", node: "n3", x: 450, y: 20 }]]);
    // No new elements were drawn for the drag: the same ones moved.
    expect(marks.children.length).toBe(before);
  });

  it("keeps a nested layer inside its frame without ⌥, and nests with it", async () => {
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    asked.length = 0;
    // The title, dragged far out of its card, stays inside it.
    pointerAt("pointerdown", view.x + 20, view.y + 15);
    pointerAt("pointermove", view.x + 520, view.y + 315);
    await frames();
    expect(document.querySelector("#board-marks .tip").textContent).toBe("Hold ⌥ to take it out of Card");
    pointerAt("pointerup", view.x + 520, view.y + 315);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(asked.at(-1).ops).toEqual([{ type: "set_classes", node: "n2", add: ["left-[210px]", "top-[140px]"], remove: [] }]);

    // The loose text, with ⌥ over the card: into it.
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    await frames();
    pointerAt("pointerdown", view.x + 405, view.y + 5);
    pointerAt("pointermove", view.x + 105, view.y + 85, { altKey: true });
    await frames();
    expect(document.querySelector("#board-marks .label.chip").textContent).toBe("Into Card");
    pointerAt("pointerup", view.x + 105, view.y + 85, { altKey: true });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(asked.at(-1).ops).toEqual([{ type: "move", node: "n3", parent: "n1", index: null, x: 100, y: 80 }]);
  });
});



const section = () => document.getElementById("sketches-section");

describe("the normal inspector, on a sketch", () => {
  const rest = () => new Promise((resolve) => setTimeout(resolve, 350));
  it("follows a layer selected on the board, and the board follows Layers", async () => {
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    sent.length = 0;
    pointerAt("pointerdown", view.x + 200, view.y + 150);
    pointerAt("pointerup", view.x + 200, view.y + 150);
    expect(sent).toContainEqual({ canvas: true, type: "board-select", node: "n1", nodes: ["n1"] });
    // A row clicked in Layers: the helper says which layer it is.
    sent.length = 0;
    helperSays({ type: "board-selected", node: "n3" });
    expect(sent.filter((message) => message.type === "board-select")).toEqual([]);
    // Convert is for frames: not for a text.
    expect(document.querySelector("#sketch-actions .buttons")).toBe(null);
    helperSays({ type: "board-selected", node: "n1" });
    expect(document.querySelector("#sketch-actions .buttons").textContent).toBe("Convert to component");
  });

  it("writes the inspector's CSS as the draft's classes, once it rests", async () => {
    asked.length = 0;
    helperSays({ type: "step", changes: [{ node: "n1", name: "background-color", after: "#ff0000" }] });
    helperSays({ type: "step", changes: [{ node: "n1", name: "background-color", after: "#00ff00" }, { node: "n1", name: "width", after: "300px" }] });
    await rest();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
      [{ type: "set_classes", node: "n1", add: ["bg-[#00ff00]", "w-[300px]"], remove: ["w-[240px]"] }],
    ]);
  });

  it("says what a draft can't take, and writes its text", async () => {
    asked.length = 0;
    helperSays({ type: "step", changes: [{ node: "n2", name: "#text", after: "Max" }, { node: "n2", name: "@id", after: "price" }] });
    await rest();
    expect(asked.at(-1).ops).toEqual([{ type: "set_text", node: "n2", text: "Max" }]);
    expect(document.querySelector("#sketch-actions [role=status]").textContent).toContain("id");
  });

  it("keeps the layers' Fill when their auto layout frame turns", async () => {
    current = boardOf([
      {
        ...card(),
        root: {
          ...card().root,
          classes: ["flex", "w-[240px]", "h-[160px]"],
          children: [{ id: "n2", name: "Title", kind: "text", tag: "p", classes: ["grow", "h-[20px]"], text: "Pro", component: null, children: [] }],
        },
      },
      loose,
    ]);
    helperSays({ type: "board-selected", node: null });
    // The board comes back from the core with each write.
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "0.5" }] });
    await rest();
    asked.length = 0;
    helperSays({ type: "step", changes: [{ node: "n1", name: "flex-direction", after: "column" }] });
    await rest();
    expect(asked.at(-1).ops).toEqual([
      { type: "set_classes", node: "n1", add: ["flex-col"], remove: [] },
      { type: "set_classes", node: "n2", add: ["self-stretch"], remove: ["grow"] },
    ]);
  });
});

describe("copy, cut, paste and duplicate on the board", () => {
  const key = (letter, more = {}) => window.dispatchEvent(new KeyboardEvent("keydown", { key: letter, metaKey: true, bubbles: true, ...more }));
  const settle = (ms = 150) => new Promise((resolve) => setTimeout(resolve, ms));
  const edits = () => asked.filter((body) => body.ask === "edit").map((body) => body.ops);

  it("copies a layer with what's in it, and pastes it next to the original as one edit", async () => {
    current = boardOf([card(), loose]);
    changed = null;
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    key("c");
    await settle();
    expect(asked[0]).toMatchObject({ ask: "copy", nodes: ["n3"] });
    expect(JSON.parse(localStorage.getItem("mergetray-sketch-clipboard")).layers[0]).toMatchObject({ node: "n3", jsx: '<p data-mt-node="n3">copied</p>' });
    key("v");
    await settle();
    expect(edits()).toEqual([[{ type: "paste", parent: null, index: null, x: 416, y: 16, source: '<p data-mt-node="n3">copied</p>' }]]);
    // The pasted layer is selected, on the board and in the inspector.
    expect(sent.at(-1)).toEqual({ canvas: true, type: "board-select", node: "n70", nodes: ["n70"] });
  });

  it("pastes into a selected frame, and from another sketch's copy", async () => {
    helperSays({ type: "board-selected", node: "n1" });
    asked.length = 0;
    const record = { kind: "mergetray-sketch-layers", layers: [{ node: "n9", sketch: "s2", jsx: "<p>elsewhere</p>", box: { x: 0, y: 0, w: 10, h: 10 }, offset: { x: 4, y: 5 } }] };
    const event = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(event, "clipboardData", { value: { getData: () => JSON.stringify(record) } });
    document.dispatchEvent(event);
    await settle();
    expect(edits()).toEqual([[{ type: "paste", parent: "n1", index: null, x: 4, y: 5, source: "<p>elsewhere</p>" }]]);
  });

  it("cuts and duplicates", async () => {
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    key("d");
    await settle();
    expect(edits().at(-1)).toEqual([{ type: "paste", parent: null, index: null, x: 416, y: 16, source: '<p data-mt-node="n3">copied</p>' }]);
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    key("x");
    await settle();
    expect(edits()).toEqual([[{ type: "delete", node: "n3" }]]);
  });

  it("leaves the keys alone while a field has them", async () => {
    helperSays({ type: "board-selected", node: "n3" });
    const field = document.createElement("input");
    document.getElementById("properties").append(field);
    field.focus();
    asked.length = 0;
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "c", metaKey: true, bubbles: true }));
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "v", metaKey: true, bubbles: true }));
    document.dispatchEvent(new Event("copy", { bubbles: true }));
    await settle();
    expect(asked).toEqual([]);
    field.remove();
  });
});

describe("a step from the board's helper", () => {
  it("writes only what canvas.html says the inspector asked for", async () => {
    const real = window.mergetrayCanvas.checkStep;
    window.mergetrayCanvas.checkStep = () => [];
    asked.length = 0;
    helperSays({ type: "step", edit: 1, changes: [{ node: "n1", name: "opacity", after: "0" }] });
    await new Promise((resolve) => setTimeout(resolve, 400));
    window.mergetrayCanvas.checkStep = real;
    expect(asked.filter((body) => body.ask === "edit")).toEqual([]);
    expect(window.mergetraySketchSelection()).toEqual(expect.any(Array));
  });
});

describe("a write's preview, until the board renders it", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const view = () => ({ x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 });
  it("tells the board a write is coming before it's made, and keeps the preview when it changes something", async () => {
    current = boardOf([card(), loose]);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    changed = boardOf([card(), { ...loose, x: 450 }]);
    log.length = 0;
    const at = view();
    document.getElementById("board").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: at.x + 405, clientY: at.y + 5, button: 0, buttons: 1, pointerId: 1 }));
    document.getElementById("board").dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: at.x + 455, clientY: at.y + 5, buttons: 1, pointerId: 1 }));
    await new Promise((resolve) => requestAnimationFrame(resolve));
    document.getElementById("board").dispatchEvent(new PointerEvent("pointerup", { bubbles: true, clientX: at.x + 455, clientY: at.y + 5, pointerId: 1 }));
    await settle();
    const order = log.filter((each) => ["board-settle", "edit", "board-clear"].includes(each));
    expect(order).toEqual(["board-settle", "edit"]);
  });

  it("takes the preview off at once when the write changed nothing", async () => {
    // The board as the last write left it, and this one leaves it the same.
    current = boardOf([card(), { ...loose, x: 450 }]);
    changed = null;
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    log.length = 0;
    const at = view();
    document.getElementById("board").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: at.x + 405, clientY: at.y + 5, button: 0, buttons: 1, pointerId: 1 }));
    document.getElementById("board").dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: at.x + 455, clientY: at.y + 5, buttons: 1, pointerId: 1 }));
    await new Promise((resolve) => requestAnimationFrame(resolve));
    document.getElementById("board").dispatchEvent(new PointerEvent("pointerup", { bubbles: true, clientX: at.x + 455, clientY: at.y + 5, pointerId: 1 }));
    await settle();
    expect(log.filter((each) => ["board-settle", "edit", "board-clear"].includes(each))).toEqual(["board-settle", "edit", "board-clear"]);
  });
});

describe("motion on the board", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const view = () => ({ x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 });
  const press = (key, more = {}) => window.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...more }));
  const at = (type, x, y, more = {}) =>
    document.getElementById("board").dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: view().x + x, clientY: view().y + y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1, ...more }));
  const chip = (id) => ({ id, name: id, kind: "rect", tag: "div", classes: ["w-[40px]", "h-[20px]"], text: null, component: null, children: [] });
  const rowBoard = () =>
    boardOf([
      { id: "r", x: 0, y: 0, root: { id: "r", name: "Row", kind: "frame", tag: "div", classes: ["flex", "gap-[8px]"], text: null, component: null, children: [chip("a"), chip("b"), chip("c")] } },
      loose,
    ]);
  const rowBoxes = {
    r: { x: 0, y: 0, w: 136, h: 20, inner: { x: 0, y: 0, w: 136, h: 20 }, layout: "row", gap: 8 },
    a: { x: 0, y: 0, w: 40, h: 20 },
    b: { x: 48, y: 0, w: 40, h: 20 },
    c: { x: 96, y: 0, w: 40, h: 20 },
    n3: { x: 400, y: 0, w: 20, h: 20 },
  };
  async function load(next, nodes) {
    current = next;
    changed = null;
    // A write brings the board back from the core.
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
    await frames();
  }

  it("slides the others aside in auto layout, and settles the dragged layer into its slot", async () => {
    await load(rowBoard(), rowBoxes);
    helperSays({ type: "board-selected", node: "a" });
    sent.length = 0;
    asked.length = 0;
    at("pointerdown", 20, 10);
    at("pointermove", 120, 10);
    await frames();
    const sliding = sent.filter((message) => message.type === "board-preview").flatMap((message) => message.layers);
    expect(sliding).toContainEqual({ id: "b", translate: [-48, 0], ease: 200 });
    expect(sliding).toContainEqual({ id: "c", translate: [-48, 0], ease: 200 });
    expect(sliding).toContainEqual({ id: "a", translate: [100, 0], lift: true });
    at("pointerup", 120, 10);
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "move", node: "a", parent: "r", index: 2, x: 0, y: 0 }]]);
    // It lands where the others made room: after c, which slid to 48.
    const landing = sent.filter((message) => message.type === "board-preview").at(-1).layers;
    expect(landing).toEqual([{ id: "a", translate: [96, 0], ease: 220, lift: false }]);
  });

  it("writes nothing when let go in its own slot, and glides it home", async () => {
    await load(rowBoard(), rowBoxes);
    helperSays({ type: "board-selected", node: "b" });
    asked.length = 0;
    at("pointerdown", 60, 10);
    at("pointermove", 66, 12);
    await frames();
    at("pointerup", 66, 12);
    await settle(300);
    expect(asked.filter((body) => body.ask === "edit")).toEqual([]);
  });

  it("moves a slot with the arrows along an auto layout frame, and not across it", async () => {
    await load(rowBoard(), rowBoxes);
    helperSays({ type: "board-selected", node: "b" });
    asked.length = 0;
    sent.length = 0;
    press("ArrowDown");
    press("ArrowRight");
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "move", node: "b", parent: "r", index: 2, x: 0, y: 0 }]]);
    expect(sent.filter((message) => message.type === "board-preview").at(-1).layers).toEqual([
      { id: "a", translate: [0, 0], ease: 200 },
      { id: "c", translate: [-48, 0], ease: 200 },
      { id: "b", translate: [48, 0], ease: 200 },
    ]);
  });

  it("nudges 1px, or 10px with Shift, as one write once the keys stop", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    sent.length = 0;
    press("ArrowRight");
    press("ArrowRight");
    press("ArrowDown", { shiftKey: true });
    // Shown at once, eased…
    expect(sent.filter((message) => message.type === "board-preview").at(-1).layers).toEqual([{ id: "n3", translate: [2, 10], ease: 90 }]);
    await settle(100);
    expect(asked.filter((body) => body.ask === "edit")).toEqual([]);
    // …and written once.
    await settle(300);
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "place", node: "n3", x: 402, y: 10 }]]);
  });

  it("starts a second burst of nudges from where the first asked to go, before it's answered", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n3" });
    const real = globalThis.fetch;
    // The app is slow to answer: both bursts are written before the first comes back.
    globalThis.fetch = async (url, options = {}) => {
      const answer = real(url, options);
      if (options.body && JSON.parse(options.body).ask === "edit") await settle(500);
      return answer;
    };
    asked.length = 0;
    press("ArrowRight");
    await settle(350);
    press("ArrowRight");
    await settle(350);
    globalThis.fetch = real;
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
      [{ type: "place", node: "n3", x: 401, y: 0 }],
      [{ type: "place", node: "n3", x: 402, y: 0 }],
    ]);
    await settle(600);
  });

  it("writes a resting nudge before undo, so undo takes back that one", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    press("ArrowRight");
    press("z", { metaKey: true });
    await settle(100);
    expect(asked.map((body) => body.ask).filter((ask) => ask === "edit" || ask === "undo")).toEqual(["edit", "undo"]);
  });

  it("tells the board a write failed, so the inspector's changes come off with the preview", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n3" });
    const real = globalThis.fetch;
    globalThis.fetch = async (url, options = {}) => {
      if (options.body && JSON.parse(options.body).ask === "edit") return new Response("The sketch can't be written.", { status: 422 });
      return real(url, options);
    };
    sent.length = 0;
    press("ArrowRight");
    await settle(350);
    globalThis.fetch = real;
    expect(sent.filter((message) => message.type === "board-clear")).toEqual([{ canvas: true, type: "board-clear", failed: true }]);
  });

  it("leaves the arrows to a field that has them", async () => {
    helperSays({ type: "board-selected", node: "n3" });
    const field = document.createElement("input");
    document.getElementById("properties").append(field);
    field.focus();
    sent.length = 0;
    field.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await settle(350);
    expect(sent.filter((message) => message.type === "board-preview")).toEqual([]);
    field.remove();
  });

  it("snaps to a neighbour's edge with a guide, and not with ⌘", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 300, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    at("pointerdown", 405, 305);
    at("pointermove", 248, 305);
    await frames();
    expect([...document.querySelectorAll("#board-marks .guide")].some((guide) => !guide.hidden)).toBe(true);
    at("pointerup", 248, 305);
    await settle();
    // On the board, by its draft's own place (y 0), moved only across.
    expect(asked.at(-1).ops).toEqual([{ type: "place", node: "n3", x: 240, y: 0 }]);

    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 300, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n3" });
    asked.length = 0;
    at("pointerdown", 405, 305, { metaKey: true });
    at("pointermove", 248, 305, { metaKey: true });
    await frames();
    at("pointerup", 248, 305, { metaKey: true });
    await settle();
    expect(asked.at(-1).ops).toEqual([{ type: "place", node: "n3", x: 243, y: 0 }]);
  });

  it("resizes only the side dragged, and grows the board frame to keep it in view", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n1" });
    await frames();
    asked.length = 0;
    sent.length = 0;
    const bottom = [...document.querySelectorAll("#board-marks .handle")].find((handle) => handle.dataset.side === "s");
    bottom.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: view().x + 120, clientY: view().y + 160, button: 0, buttons: 1, pointerId: 1 }));
    at("pointermove", 120, 1260);
    await frames();
    expect(sent.filter((message) => message.type === "board-preview").at(-1).layers).toEqual([{ id: "n1", translate: [0, 0], width: null, height: 1260 }]);
    // 1260 tall from the board's top, the board frame starting 400 above it, and room below.
    expect(Number.parseFloat(frame().style.height)).toBeGreaterThanOrEqual(1260 + 400 + 400);
    at("pointerup", 120, 1260);
    await settle();
    expect(asked.at(-1).ops).toEqual([{ type: "set_classes", node: "n1", add: ["h-[1260px]"], remove: [] }]);
  });

  it("sets the board's color with nothing selected, as board chrome", async () => {
    helperSays({ type: "board-selected", node: null });
    await frames();
    expect(document.querySelector("#sketch-actions .canvas-section").dataset.title).toBe("Canvas");
    asked.length = 0;
    canvasColor.put("#1e1e24");
    expect(document.getElementById("board").style.getPropertyValue("--board-ground")).toBe("#1e1e24");
    expect(document.getElementById("board").style.getPropertyValue("--board-dot")).toBe("rgb(255 255 255 / 0.16)");
    await settle(350);
    expect(asked.at(-1).ops).toEqual([{ type: "set_background", color: "#1e1e24" }]);
  });

  it("goes back to the saved board color when its write fails", async () => {
    const real = globalThis.fetch;
    globalThis.fetch = async (url, options = {}) => {
      const body = options.body ? JSON.parse(options.body) : null;
      if (body?.ask === "edit") return new Response("The sketch can't be written.", { status: 422 });
      return real(url, options);
    };
    canvasColor.put("#abcdef");
    expect(document.getElementById("board").style.getPropertyValue("--board-ground")).toBe("#abcdef");
    await settle(350);
    globalThis.fetch = real;
    // The saved board has no color of its own.
    expect(document.getElementById("board").style.getPropertyValue("--board-ground")).toBe("");
    expect(canvasColor.get()).toBe("transparent");
    expect(document.querySelector("#sketch-actions .error").textContent).toBe("The sketch can't be written.");
  });
});

describe("several layers at once", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const view = () => ({ x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 });
  const at = (type, x, y, more = {}) =>
    document.getElementById("board").dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: view().x + x, clientY: view().y + y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1, ...more }));
  const nodes = { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } };
  async function fresh() {
    current = boardOf([card(), loose]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
    await frames();
  }

  it("adds and takes out layers with Shift or ⌘ in Layers, and tells the inspector all of them", async () => {
    await fresh();
    helperSays({ type: "board-selected", node: "n1" });
    const rows = document.getElementById("rows");
    const row = document.createElement("div");
    row.className = "row";
    row.dataset.node = "n3";
    rows.append(row);
    sent.length = 0;
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
    expect(sent.at(-1)).toEqual({ canvas: true, type: "board-select", node: "n1", nodes: ["n1", "n3"] });
    await frames();
    expect(row.classList.contains("also")).toBe(true);
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, shiftKey: true }));
    expect(sent.at(-1).nodes).toEqual(["n1"]);
    row.remove();
  });

  it("selects what a marquee on the empty board touches, and Esc lets go", async () => {
    await fresh();
    helperSays({ type: "board-selected", node: null });
    sent.length = 0;
    at("pointerdown", 230, -30);
    at("pointermove", 410, 10);
    await frames();
    at("pointerup", 410, 10);
    await settle();
    expect(sent.filter((message) => message.type === "board-select").at(-1)).toEqual({ canvas: true, type: "board-select", node: "n1", nodes: ["n1", "n3"] });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(sent.at(-1)).toEqual({ canvas: true, type: "board-select", node: null, nodes: [] });
  });

  it("writes a field set for several layers to every one, as one gesture", async () => {
    asked.length = 0;
    // What the helper reports after the inspector set a fill on both.
    helperSays({ type: "step", changes: [{ node: "n1", name: "background-color", after: "#ff0000" }, { node: "n3", name: "background-color", after: "#ff0000" }] });
    await settle(350);
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
      [
        { type: "set_classes", node: "n1", add: ["bg-[#ff0000]"], remove: [] },
        { type: "set_classes", node: "n3", add: ["bg-[#ff0000]"], remove: [] },
      ],
    ]);
  });

  it("moves a frame and a layer inside it once, with the frame", async () => {
    await fresh();
    helperSays({ type: "board-selected", node: "n1" });
    const rows = document.getElementById("rows");
    const row = document.createElement("div");
    row.className = "row";
    row.dataset.node = "n2";
    rows.append(row);
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, shiftKey: true }));
    row.remove();
    sent.length = 0;
    asked.length = 0;
    at("pointerdown", 200, 100);
    at("pointermove", 230, 100, { metaKey: true });
    await frames();
    at("pointerup", 230, 100, { metaKey: true });
    await settle();
    const moved = new Set(sent.filter((message) => message.type === "board-preview").flatMap((message) => message.layers.map((layer) => layer.id)));
    expect([...moved]).toEqual(["n1"]);
    expect(asked.at(-1).ops).toEqual([{ type: "place", node: "n1", x: 30, y: 0 }]);
  });

  it("nudges every selected layer", async () => {
    await fresh();
    helperSays({ type: "board-selected", node: "n1" });
    const rows = document.getElementById("rows");
    const row = document.createElement("div");
    row.className = "row";
    row.dataset.node = "n3";
    rows.append(row);
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
    row.remove();
    asked.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowLeft", bubbles: true }));
    await settle(350);
    expect(asked.at(-1).ops).toEqual([
      { type: "place", node: "n1", x: -1, y: 0 },
      { type: "place", node: "n3", x: 399, y: 0 },
    ]);
  });
});

describe("drawing shows at once", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const view = () => ({ x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 });
  const at = (type, x, y) =>
    document.getElementById("board").dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: view().x + x, clientY: view().y + y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1 }));
  const nodes = { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } };
  async function fresh() {
    current = boardOf([card(), loose]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
    helperSays({ type: "board-selected", node: null });
    await frames();
  }

  it("shows a new frame with its real fill as it's drawn, and selects it as the pointer comes up", async () => {
    await fresh();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "f", bubbles: true }));
    sent.length = 0;
    at("pointerdown", 600, 300);
    at("pointermove", 700, 380);
    await frames();
    const live = sent.filter((message) => message.type === "board-standin").at(-1);
    expect(live).toMatchObject({ box: { x: 600, y: 300, w: 100, h: 80 }, tag: "div", style: { "background-color": "#ffffff" } });
    // Outlined while it's drawn.
    expect([...document.querySelectorAll("#board-marks .box")].some((box) => !box.hidden && !box.classList.contains("hover"))).toBe(true);
    at("pointerup", 700, 380);
    // Selected before the write lands: box and handles showing on the next frame.
    await new Promise((resolve) => requestAnimationFrame(resolve));
    expect([...document.querySelectorAll("#board-marks .handle")].filter((handle) => !handle.hidden).length).toBe(8);
    await settle();
    // The write's id goes to the stand-in, which leaves once the real one renders.
    expect(sent).toContainEqual({ canvas: true, type: "board-standin-id", key: live.key, id: "n70" });
    expect(sent.filter((message) => message.type === "board-select").at(-1)).toMatchObject({ node: "n70" });
  });

  it("takes a drawing back when its write fails, and says why", async () => {
    await fresh();
    const real = globalThis.fetch;
    globalThis.fetch = async (url, options = {}) => {
      const body = options.body ? JSON.parse(options.body) : null;
      if (body?.ask === "edit") return new Response("The sketch can't be written.", { status: 422 });
      return real(url, options);
    };
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "r", bubbles: true }));
    sent.length = 0;
    at("pointerdown", 600, 300);
    at("pointermove", 650, 350);
    await frames();
    at("pointerup", 650, 350);
    await settle();
    globalThis.fetch = real;
    const key = sent.find((message) => message.type === "board-standin").key;
    expect(sent).toContainEqual({ canvas: true, type: "board-standin-drop", keys: [key] });
    expect(document.querySelector("#sketch-actions .error").textContent).toBe("The sketch can't be written.");
    expect([...document.querySelectorAll("#board-marks .handle")].filter((handle) => !handle.hidden).length).toBe(0);
  });

  it("shows the Canvas section, not Convert, with nothing selected", async () => {
    await fresh();
    expect(document.querySelector("#sketch-actions .canvas-section")).not.toBe(null);
    expect(document.querySelector("#sketch-actions .buttons")).toBe(null);
  });
});

describe("a size mode set on several layers", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const rect = (id, width) => ({ id, name: id, kind: "rect", tag: "div", classes: [width, "h-[40px]", "bg-[#ff0000]"], text: null, component: null, children: [] });
  it("gives every one of them the same Fill classes, whatever fixed width each had, in one write", async () => {
    current = boardOf([
      { id: "f", x: 0, y: 0, root: { id: "f", name: "Frame 1", kind: "frame", tag: "div", classes: ["flex", "w-[600px]"], text: null, component: null, children: [rect("y", "w-[120px]"), rect("b", "w-[80px]"), rect("r", "w-[200px]")] } },
    ]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    asked.length = 0;
    // The inspector's Fill, set with all three selected: the helper reports it for each.
    const fill = (node) => [
      { node, name: "flex-grow", after: "1" },
      { node, name: "flex-basis", after: "0%" },
      { node, name: "width", after: null },
    ];
    helperSays({ type: "step", changes: [...fill("y"), ...fill("b"), ...fill("r")] });
    await settle(350);
    const [ops] = asked.filter((body) => body.ask === "edit").map((body) => body.ops);
    expect(ops).toEqual([
      { type: "set_classes", node: "y", add: ["grow", "basis-[0%]"], remove: ["w-[120px]"] },
      { type: "set_classes", node: "b", add: ["grow", "basis-[0%]"], remove: ["w-[80px]"] },
      { type: "set_classes", node: "r", add: ["grow", "basis-[0%]"], remove: ["w-[200px]"] },
    ]);
    // So all three end up sized alike.
    const sized = (op, was) => [...was.filter((name) => !op.remove.includes(name)), ...op.add].filter((name) => /^(w-|grow|basis-)/.test(name)).sort();
    expect(new Set([sized(ops[0], ["w-[120px]"]), sized(ops[1], ["w-[80px]"]), sized(ops[2], ["w-[200px]"])].map(String)).size).toBe(1);
    await frames();
  });

  it("makes Fill layers Fixed when several are resized together", async () => {
    const filled = (id) => ({ id, name: id, kind: "rect", tag: "div", classes: ["grow", "basis-[0%]", "h-[40px]"], text: null, component: null, children: [] });
    current = boardOf([{ id: "f", x: 0, y: 0, root: { id: "f", name: "Frame 1", kind: "frame", tag: "div", classes: ["flex", "w-[600px]"], text: null, component: null, children: [filled("y"), filled("b")] } }]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "f", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({
      type: "board",
      sketch: "ideas",
      origin: { x: -400, y: -400 },
      size: { w: 1200, h: 900 },
      nodes: { f: { x: 0, y: 0, w: 600, h: 40, inner: { x: 0, y: 0, w: 600, h: 40 }, layout: "row", gap: 0 }, y: { x: 0, y: 0, w: 300, h: 40 }, b: { x: 300, y: 0, w: 300, h: 40 } },
    });
    await frames();
    helperSays({ type: "board-selected", node: "y" });
    const row = document.createElement("div");
    row.className = "row";
    row.dataset.node = "b";
    document.getElementById("rows").append(row);
    row.dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
    row.remove();
    await frames();
    asked.length = 0;
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    const east = [...document.querySelectorAll("#board-marks .handle")].find((handle) => handle.dataset.side === "e");
    const pointerAt = (type, x, y) => new PointerEvent(type, { bubbles: true, clientX: view.x + x, clientY: view.y + y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1 });
    east.dispatchEvent(pointerAt("pointerdown", 600, 20));
    document.getElementById("board").dispatchEvent(pointerAt("pointermove", 660, 20));
    await frames();
    document.getElementById("board").dispatchEvent(pointerAt("pointerup", 660, 20));
    await settle();
    const ops = asked.filter((body) => body.ask === "edit").at(-1).ops;
    // Fill's grow and basis would keep them sharing the row, whatever width was written.
    expect(ops).toEqual([
      { type: "set_classes", node: "y", add: ["w-[330px]"], remove: ["grow", "basis-[0%]"] },
      { type: "set_classes", node: "b", add: ["w-[330px]"], remove: ["grow", "basis-[0%]"] },
    ]);
  });
});

describe("the selection while a layer moves", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const frames = () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const view = () => ({ x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 });
  const at = (type, x, y) =>
    document.getElementById("board").dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: view().x + x, clientY: view().y + y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1 }));
  const showing = (selector) => [...document.querySelectorAll(selector)].filter((each) => !each.hidden && !each.classList.contains("hover")).length;
  it("hides the box and handles while it's moved, and shows them once the drop settles", async () => {
    current = boardOf([card(), loose]);
    changed = null;
    // A write brings the board back; the last test's board had y, b and r.
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }, { node: "y", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 300, w: 20, h: 20 } } });
    helperSays({ type: "board-selected", node: "n3" });
    await frames();
    // A text: its handles at either side.
    const handles = showing("#board-marks .handle");
    expect(handles).toBeGreaterThan(0);
    at("pointerdown", 405, 305);
    at("pointermove", 480, 305);
    await frames();
    expect(showing("#board-marks .box:not(.ghost)")).toBe(0);
    expect(showing("#board-marks .handle")).toBe(0);
    at("pointerup", 480, 305);
    await frames();
    expect(showing("#board-marks .handle")).toBe(0);
    await settle(300);
    await frames();
    expect(showing("#board-marks .handle")).toBe(handles);
  });
});


describe("leaving the sketch from Layers", () => {
  it("closes the sketch when a token page opens, like a screen or a component", async () => {
    expect(document.body.classList.contains("sketching")).toBe(true);
    const token = document.createElement("button");
    token.dataset.token = "colors";
    document.getElementById("layers").append(token);
    token.click();
    expect(document.body.classList.contains("sketching")).toBe(false);
    token.remove();
  });
});

describe("switching sketches", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const OTHER = { ...SKETCH, id: "s2", key: "later", name: "Later", position: 1 };
  const boardA = { ...boardOf([card(), loose]), background: "#ff0000" };
  const boardB = { sketch: OTHER, route: "/mergetray/drafts/later", renderable: true, drafts: [], background: null };
  const real = globalThis.fetch;
  let held = null; // an edit's answer, kept back until the test lets it go
  let boardFails = false;
  let editFails = false;
  const answer = (value, status = 200) => new Response(typeof value === "string" ? value : JSON.stringify(value), { status });
  const rowOf = (id) => document.querySelector(`.sketch-row[data-id="${id}"]`);
  const openRow = async (id) => {
    rowOf(id).querySelector(".open").click();
    await settle();
  };
  const ground = () => document.getElementById("board").style.getPropertyValue("--board-ground");

  beforeAll(async () => {
    globalThis.fetch = async (url, options = {}) => {
      const body = options.body ? JSON.parse(options.body) : null;
      if (!body) return real(url, options);
      asked.push(body);
      switch (body.ask) {
        case "list":
          return answer([SKETCH, OTHER]);
        case "board":
          if (body.sketchId === "s2" && boardFails) return answer("The sketch's files are missing.", 422);
          return answer(body.sketchId === "s2" ? boardB : boardA);
        case "edit":
          if (editFails) return answer("The draft changed on disk.", 409);
          if (held) return new Promise((resolve) => held.push(() => resolve(answer({ type: "draft_edited", streamId: STREAM, board: boardA, created: [] }))));
          return answer({ type: "draft_edited", streamId: STREAM, board: body.sketchId === "s2" ? boardB : boardA, created: [] });
        default:
          return real(url, options);
      }
    };
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    await settle();
  });

  const openA = async () => {
    await openRow("s1");
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    await settle();
  };

  it("keeps an edit's late answer from the sketch it left off the one now open", async () => {
    await openA();
    expect(ground()).toBe("#ff0000");
    held = [];
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "0.5" }] });
    await settle(350);
    expect(held.length).toBe(1);
    await openRow("s2");
    expect(ground()).toBe("");
    held.forEach((release) => release());
    held = null;
    await settle();
    // Still the other sketch's board, and its row is the open one.
    expect(ground()).toBe("");
    expect(rowOf("s2").getAttribute("aria-current")).toBe("true");
  });

  it("saves text being edited to its own sketch before opening another", async () => {
    await openA();
    helperSays({ type: "board-selected", node: "n2" });
    await settle();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    const editor = document.querySelector("#board-marks .editor");
    expect(editor).not.toBe(null);
    editor.textContent = "Plus";
    asked.length = 0;
    await openRow("s2");
    expect(asked.filter((body) => body.ask === "edit")).toEqual([expect.objectContaining({ sketchId: "s1", ops: [{ type: "set_text", node: "n2", text: "Plus" }] })]);
    expect(document.querySelector("#board-marks .editor")).toBe(null);
  });

  it("writes a change still resting to its own sketch before opening another", async () => {
    await openA();
    asked.length = 0;
    // The board's color, an inspector change and a nudge, each waiting to rest.
    helperSays({ type: "board-selected", node: null });
    await settle();
    canvasColor.put("#00ff00");
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "0.3" }] });
    helperSays({ type: "board-selected", node: "n3" });
    await settle();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    await openRow("s2");
    await settle(350);
    const edits = asked.filter((body) => body.ask === "edit");
    expect(edits.map((body) => body.sketchId)).toEqual(["s1", "s1", "s1"]);
    expect(edits.flatMap((body) => body.ops.map((op) => op.type)).sort()).toEqual(["place", "set_background", "set_classes"]);
    // The other sketch shows its own background, not the color chosen on the first.
    expect(ground()).toBe("");
  });

  it("opens Convert to component for a frame", async () => {
    await openA();
    helperSays({ type: "board-selected", node: "n1" });
    await settle();
    document.querySelector("#sketch-actions .buttons button").click();
    await settle();
    const dialog = document.querySelector("#sketch-convert [role=dialog]");
    expect(dialog).not.toBe(null);
    expect([...dialog.querySelectorAll("label > span")].map((label) => label.textContent)).toEqual(expect.arrayContaining(["Name", "Folder"]));
    dialog.querySelector("button[type=button]").click();
  });

  it("stays on the open sketch when another's board can't be read", async () => {
    await openA();
    boardFails = true;
    await openRow("s2");
    boardFails = false;
    expect(rowOf("s1").getAttribute("aria-current")).toBe("true");
    expect(rowOf("s2").getAttribute("aria-current")).toBe("false");
    expect(ground()).toBe("#ff0000");
    expect(document.getElementById("sketches-section").textContent).toContain("The sketch's files are missing.");
    // What's done next goes to the sketch on the board.
    asked.length = 0;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "0.4" }] });
    await settle(350);
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.sketchId)).toEqual(["s1"]);
  });

  it("says so in Sketches when text being typed can't be saved as the sketch closes", async () => {
    await openA();
    helperSays({ type: "board-selected", node: "n2" });
    await settle();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    document.querySelector("#board-marks .editor").textContent = "Plus";
    editFails = true;
    const screen = document.createElement("button");
    screen.dataset.route = "/";
    document.getElementById("layers").append(screen);
    screen.click();
    screen.remove();
    await settle();
    editFails = false;
    expect(document.body.classList.contains("sketching")).toBe(false);
    expect(document.getElementById("sketches-section").textContent).toContain("“Ideas”: your last change wasn't saved. The draft changed on disk.");
  });
});
