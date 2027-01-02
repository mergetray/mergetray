// @vitest-environment happy-dom
import { beforeAll, describe, expect, it } from "vitest";
import "./board.js";
import "./toolbar.js";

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
        const created = body.ops.filter((op) => op.type === "paste" || op.type === "create_draft" || op.type === "insert").map((_, index) => `n${70 + index}`);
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
    // Lifted, but not raised: a layer moved on the board stays behind the layers in front of it.
    expect(previews[0].layers).toEqual([{ id: "n3", translate: [50, 20], lift: true, raise: false }]);
    expect(previews.at(-1).layers).toEqual([{ id: "n3", translate: [50, 20], ease: 220, lift: false }]);
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "place", node: "n3", x: 450, y: 20 }]]);
    // No new elements were drawn for the drag: the same ones moved.
    expect(marks.children.length).toBe(before);
  });

  it("keeps a nested layer inside its frame without ⌥, and nests with it", async () => {
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    asked.length = 0;
    // The title (⌘: straight to it, inside the card), dragged far out of its card, stays inside it.
    pointerAt("pointerdown", view.x + 20, view.y + 15, { metaKey: true });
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

  it("moves a frame without covering the layers in front of it, which aren't in it", async () => {
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    await frames();
    sent.length = 0;
    // The card, by its empty middle, across the board under the loose text in front of it.
    pointerAt("pointerdown", view.x + 200, view.y + 120);
    pointerAt("pointermove", view.x + 500, view.y + 120);
    await frames();
    pointerAt("pointermove", view.x + 500, view.y + 120, { altKey: true });
    await frames();
    pointerAt("pointerup", view.x + 500, view.y + 120);
    await new Promise((resolve) => setTimeout(resolve, 0));
    const previewed = sent.filter((message) => message.type === "board-preview").flatMap((message) => message.layers);
    // Only the card is touched (what's in it moves with it), and it's never raised over the board.
    expect(new Set(previewed.map((layer) => layer.id))).toEqual(new Set(["n1"]));
    expect(previewed.filter((layer) => "raise" in layer).every((layer) => layer.raise === false)).toBe(true);
    expect(previewed.some((layer) => "raise" in layer)).toBe(true);
    // The board renders the card back where it was, with nothing selected, for what comes next.
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    helperSays({ type: "board-selected", node: null });
    await frames();
  });

  it("keeps a layer behind a frame behind it while it's dragged over it, and after", async () => {
    const view = { x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 };
    // The loose text is at the back, the card in front of it.
    current = boardOf([loose, card()]);
    changed = null;
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    await frames();
    sent.length = 0;
    asked.length = 0;
    pointerAt("pointerdown", view.x + 405, view.y + 5);
    pointerAt("pointermove", view.x + 105, view.y + 85);
    await frames();
    pointerAt("pointerup", view.x + 105, view.y + 85);
    await new Promise((resolve) => setTimeout(resolve, 0));
    const previewed = sent.filter((message) => message.type === "board-preview").flatMap((message) => message.layers);
    expect(previewed.some((layer) => "raise" in layer)).toBe(true);
    expect(previewed.filter((layer) => "raise" in layer).every((layer) => layer.raise === false)).toBe(true);
    // Only its place changes, not its depth.
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "place", node: "n3", x: 100, y: 80 }]]);
    current = boardOf([card(), loose]);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
    helperSays({ type: "board-selected", node: null });
    await frames();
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
    // The header's action, in the panel's own look: a full-width button with its icon.
    expect(document.querySelector("#sketch-actions .buttons button").className).toBe("header-action");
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

  it("picks a color for the selected layer with I, when nothing's being typed in", async () => {
    const eyedrop = [];
    window.mergetrayCanvas.eyedrop = () => eyedrop.push("picked");
    try {
      helperSays({ type: "board-selected", node: "n1" });
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true }));
      expect(eyedrop).toEqual(["picked"]);
      // With nothing selected it isn't anyone's: I does nothing.
      helperSays({ type: "board-selected", node: null });
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true }));
      expect(eyedrop).toEqual(["picked"]);
      // When the screen can't be read, the app's reason shows with the sketch's actions.
      window.mergetrayCanvas.eyedrop = async () => {
        throw new Error("MergeTray may need Screen Recording.");
      };
      helperSays({ type: "board-selected", node: "n1" });
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true }));
      await new Promise((resolve) => setTimeout(resolve, 0));
      expect(document.querySelector("#sketch-actions [role=alert]").textContent).toBe("MergeTray may need Screen Recording.");
      helperSays({ type: "board-selected", node: null });
    } finally {
      delete window.mergetrayCanvas.eyedrop;
    }
  });

  it("shows a font chosen while text is being typed in the text being typed, not under it", async () => {
    helperSays({ type: "board-selected", node: "n3" });
    sent.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    const editor = document.querySelector("#board-marks .editor");
    expect(editor).not.toBe(null);
    // The page's own text stays hidden under the editor, through every render, until typing ends.
    expect(sent).toContainEqual({ canvas: true, type: "board-hold", node: "n3" });
    // The inspector's change shows in the editor at once...
    helperSays({ type: "step", changes: [{ node: "n3", name: "font-family", after: "Georgia, serif" }] });
    // The canvas's copy of the page's font first (see the next test), then the page's own list.
    expect(editor.style.fontFamily.replace(/['"]/g, "")).toBe("mt-page Georgia, Georgia, serif");
    await rest();
    // ...and the render's font and size after it.
    helperSays({
      type: "board",
      sketch: "ideas",
      origin: { x: -400, y: -400 },
      size: { w: 1200, h: 900 },
      nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 26, h: 22, font: { family: "Georgia, serif", size: "20px", weight: "700" } } },
    });
    expect(document.querySelector("#board-marks .editor")).toBe(editor);
    expect(editor.style.fontSize).toBe("20px");
    expect(editor.style.fontWeight).toBe("700");
    expect(editor.style.minWidth).toBe("26px");
    // Italic and capitals stay in the editor through the render after them.
    helperSays({ type: "step", changes: [{ node: "n3", name: "font-style", after: "italic" }, { node: "n3", name: "text-transform", after: "uppercase" }] });
    expect(editor.style.fontStyle).toBe("italic");
    await rest();
    helperSays({
      type: "board",
      sketch: "ideas",
      origin: { x: -400, y: -400 },
      size: { w: 1200, h: 900 },
      nodes: {
        n1: { x: 0, y: 0, w: 240, h: 160 },
        n2: { x: 16, y: 12, w: 30, h: 20 },
        n3: { x: 400, y: 0, w: 26, h: 22, font: { family: "Georgia, serif", size: "20px", weight: "700", style: "italic", transform: "uppercase" } },
      },
    });
    expect(editor.style.fontStyle).toBe("italic");
    expect(editor.style.textTransform).toBe("uppercase");
    sent.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(document.querySelector("#board-marks .editor")).toBe(null);
    expect(sent).toContainEqual({ canvas: true, type: "board-hold", node: null });
  });

  it("types in the page's own font: the helper's font files, added under the canvas's own names", async () => {
    const added = [];
    const realFontFace = globalThis.FontFace;
    const realAdd = document.fonts?.add;
    globalThis.FontFace = class {
      constructor(family, source, descriptors) {
        Object.assign(this, { family, source, descriptors });
      }
      load() {
        return Promise.resolve(this);
      }
    };
    const fonts = document.fonts ?? Object.defineProperty(document, "fonts", { value: {}, configurable: true }).fonts;
    fonts.add = (face) => added.push(face);
    try {
      const data = new ArrayBuffer(8);
      helperSays({
        type: "board-fonts",
        faces: [
          { family: "__Inter_d65c78", data, descriptors: { weight: "100 900", style: "normal", unicodeRange: "U+0000-00FF", bogus: "x" } },
          { family: "__Inter_Fallback_d65c78", source: 'local("Arial")', descriptors: {} },
          { family: 42, data },
        ],
      });
      expect(added.map((face) => [face.family, face.source, face.descriptors])).toEqual([
        ["mt-page __Inter_d65c78", data, { weight: "100 900", style: "normal", unicodeRange: "U+0000-00FF" }],
        ["mt-page __Inter_Fallback_d65c78", 'local("Arial")', {}],
      ]);
      // A reloaded page sends the same faces again: they aren't added twice. A new weight is.
      const bold = new ArrayBuffer(12);
      helperSays({
        type: "board-fonts",
        faces: [
          { family: "__Inter_d65c78", data: new ArrayBuffer(8), descriptors: { weight: "100 900", style: "normal", unicodeRange: "U+0000-00FF" } },
          { family: "__Inter_Fallback_d65c78", source: 'local("Arial")', descriptors: {} },
          { family: "__Inter_d65c78", data: bold, descriptors: { weight: "700", style: "normal" } },
        ],
      });
      expect(added.map((face) => face.source).slice(2)).toEqual([bold]);
      // The editor asks for the canvas's copy of each, then the page's name; generic families as they are.
      helperSays({ type: "board-selected", node: "n3" });
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
      const editor = document.querySelector("#board-marks .editor");
      helperSays({ type: "step", changes: [{ node: "n3", name: "font-family", after: "'__Inter_d65c78', '__Inter_Fallback_d65c78', system-ui" }] });
      expect(editor.style.fontFamily.replace(/['"]/g, "")).toBe("mt-page __Inter_d65c78, __Inter_d65c78, mt-page __Inter_Fallback_d65c78, __Inter_Fallback_d65c78, system-ui");
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      // The font change is written once it rests, here, not in the next test.
      await rest();
    } finally {
      globalThis.FontFace = realFontFace;
      if (realAdd) fonts.add = realAdd;
      else delete fonts.add;
    }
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
    // Just in front of it on the board (Card, then Loose: index 2).
    expect(edits()).toEqual([[{ type: "paste", parent: null, index: 2, x: 416, y: 16, source: '<p data-mt-node="n3">copied</p>' }]]);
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
    expect(edits().at(-1)).toEqual([{ type: "paste", parent: null, index: 2, x: 416, y: 16, source: '<p data-mt-node="n3">copied</p>' }]);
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
    // Raised over the others it slides past.
    expect(sliding).toContainEqual({ id: "a", translate: [100, 0], lift: true, raise: true });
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

  // The rows as canvas.html draws them, top of the stack first: Loose, then Card holding Title,
  // each placed by the canvas at its place in the list (translateY, 32px a row).
  const layerRows = () => {
    const rows = document.getElementById("rows");
    return [
      ["n3", 0, 0],
      ["n1", 1, 0],
      ["n2", 2, 1],
    ].map(([node, index, depth]) => {
      const row = document.createElement("div");
      row.className = "row";
      row.dataset.node = node;
      row.style.transform = `translateY(${index * 32}px)`;
      const indent = document.createElement("span");
      indent.className = "in";
      row.append(indent, document.createElement("b"));
      const top = index * 32;
      row.getBoundingClientRect = () => ({ top, bottom: top + 32, left: 0, right: 240, height: 32, width: 240, x: 0, y: top });
      indent.getBoundingClientRect = () => ({ top, bottom: top + 32, left: 8, right: 20 + depth * 14, height: 32, width: 12 + depth * 14, x: 8, y: top });
      rows.append(row);
      return row;
    });
  };
  const rowNamed = (made, node) => made.find((row) => row.dataset.node === node);
  const pressRow = (made, node) =>
    rowNamed(made, node).querySelector("b").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: 120, clientY: rowNamed(made, node).getBoundingClientRect().top + 16, button: 0, buttons: 1, pointerId: 2 }));
  const moveTo = (y, x = 120) => window.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: x, clientY: y, buttons: 1, pointerId: 2 }));
  const letGo = (y, x = 120) => window.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, clientX: x, clientY: y, pointerId: 2 }));
  // The canvas placing the rows again, as it does when the move renders.
  const redraw = (made) => {
    for (const row of made) row.style.setProperty("--drawn", String(Math.random()));
  };
  const cleanUp = async (made) => {
    for (const row of made) row.remove();
    await settle(250);
    for (const ghost of document.querySelectorAll(".row-ghost")) ghost.remove();
  };

  it("moves a layer by dragging its row in Layers: into a frame, out of one, and up or down the stack", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: null });
    const made = layerRows();
    try {
      // Loose picked up: it lifts, following the pointer, and its row is left as a gap.
      asked.length = 0;
      pressRow(made, "n3");
      moveTo(48);
      const ghost = document.querySelector(".row-ghost");
      expect(ghost).not.toBe(null);
      expect(ghost.style.translate).toBe("0px 32px");
      expect(rowNamed(made, "n3").classList.contains("row-held")).toBe(true);
      // Over the middle of Card's row: into the frame, Card lit, the gap just under it, a step in.
      expect(rowNamed(made, "n1").classList.contains("drop-into")).toBe(true);
      const gap = document.querySelector("#rows .row-gap");
      expect(gap.style.transform).toBe("translateY(32px)");
      expect(gap.style.getPropertyValue("--gap-indent")).toBe("14px");
      letGo(48);
      await settle();
      expect(asked.at(-1).ops).toEqual([expect.objectContaining({ type: "move", node: "n3", parent: "n1", index: 1 })]);
      redraw(made);
      await settle(250);

      // Title above Loose: out of the frame, on top of the board; the others slide down to make room.
      asked.length = 0;
      pressRow(made, "n2");
      moveTo(6);
      expect(rowNamed(made, "n3").style.translate).toBe("0px 32px");
      expect(rowNamed(made, "n1").style.translate).toBe("0px 32px");
      expect(document.querySelector("#rows .row-gap").style.transform).toBe("translateY(0px)");
      letGo(6);
      await settle();
      expect(asked.at(-1).ops).toEqual([{ type: "move", node: "n2", parent: null, index: 2, x: 16, y: 12 }]);
      redraw(made);
      await settle(250);

      // Loose just below Card's closed row: under Card, at the bottom of the board.
      asked.length = 0;
      pressRow(made, "n3");
      moveTo(61);
      expect(document.querySelector("#rows .row-gap").style.transform).toBe("translateY(64px)");
      letGo(61);
      await settle();
      expect(asked.at(-1).ops).toEqual([{ type: "move", node: "n3", parent: null, index: 0, x: 400, y: 0 }]);
      redraw(made);
      // Settled: the slides and the gap come off, and the row flashes where it landed.
      await new Promise((resolve) => requestAnimationFrame(resolve));
      expect(document.querySelector("#rows .row-gap")).toBe(null);
      expect(made.every((row) => !row.style.translate && !row.classList.contains("row-held"))).toBe(true);
      expect(rowNamed(made, "n3").classList.contains("row-landed")).toBe(true);
      await settle(250);

      // Let go where it already is: nothing written, it glides home, and the click doesn't select.
      asked.length = 0;
      pressRow(made, "n3");
      moveTo(23);
      letGo(23);
      await settle(250);
      expect(asked.filter((body) => body.ask === "edit")).toEqual([]);
      expect(document.querySelector(".row-ghost")).toBe(null);
      expect(made.every((row) => !row.classList.contains("row-held") && !row.style.translate)).toBe(true);
    } finally {
      await cleanUp(made);
    }
  });

  it("puts a dragged row back where it was with Esc, the others sliding back", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: null });
    const made = layerRows();
    try {
      asked.length = 0;
      pressRow(made, "n2");
      moveTo(6);
      expect(rowNamed(made, "n3").style.translate).toBe("0px 32px");
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      // The rows slide back at once; the row glides home, then comes back into the list.
      expect(made.every((row) => !row.style.translate)).toBe(true);
      expect(document.querySelector("#rows .row-gap")).toBe(null);
      await settle(250);
      letGo(6);
      await settle();
      expect(asked.filter((body) => body.ask === "edit")).toEqual([]);
      expect(document.querySelector(".row-ghost")).toBe(null);
      expect(made.some((row) => row.classList.contains("row-held"))).toBe(false);
    } finally {
      await cleanUp(made);
    }
  });

  it("drags several selected layers together as a stack, keeping their order", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    const made = layerRows();
    try {
      helperSays({ type: "board-selected", node: "n3" });
      rowNamed(made, "n2").dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
      expect(window.mergetraySketchSelection()).toEqual(["n3", "n2"]);
      asked.length = 0;
      pressRow(made, "n3");
      moveTo(61);
      // One stack, saying how many.
      expect(document.querySelector(".row-ghost.stack .count").textContent).toBe("2");
      expect(["n3", "n2"].every((node) => rowNamed(made, node).classList.contains("row-held"))).toBe(true);
      letGo(61);
      await settle();
      // Title (behind) then Loose, both under Card at the bottom of the board, in one write.
      expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
        [
          { type: "move", node: "n2", parent: null, index: 0, x: 16, y: 12 },
          { type: "move", node: "n3", parent: null, index: 1, x: 400, y: 0 },
        ],
      ]);
      expect(window.mergetraySketchSelection()).toEqual(["n3", "n2"]);
    } finally {
      await cleanUp(made);
    }
  });

  it("moves the selected layer up or down Layers with ⌥↑ and ⌥↓", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n1" });
    asked.length = 0;
    // The card is at the back: ⌥↑ brings it in front of the loose text.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowUp", altKey: true, bubbles: true }));
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "move", node: "n1", parent: null, index: 1, x: 0, y: 0 }]]);
    expect(window.mergetraySketchSelection()).toEqual(["n1"]);
  });

  it("keeps the layer selected after it's moved in Layers, once the move renders", async () => {
    const nodes = { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } };
    await load(boardOf([card(), loose]), nodes);
    const made = layerRows();
    try {
      helperSays({ type: "board-selected", node: "n3" });
      expect(window.mergetraySketchSelection()).toEqual(["n3"]);
      asked.length = 0;
      pressRow(made, "n3");
      moveTo(48);
      letGo(48);
      rowNamed(made, "n3").dispatchEvent(new MouseEvent("click", { bubbles: true }));
      await settle();
      expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toEqual([expect.objectContaining({ type: "move", node: "n3", parent: "n1" })]);
      // While the page renders the move, the text's element goes before its new one comes:
      // the page says nothing is selected, and that isn't the person's choice.
      helperSays({ type: "board-selected", node: null });
      expect(window.mergetraySketchSelection()).toEqual(["n3"]);
      sent.length = 0;
      helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { ...nodes, n3: { x: 100, y: 50, w: 20, h: 20 } } });
      await frames();
      // Selected again where it is now, on the board, in Layers and in the inspector.
      expect(sent.filter((message) => message.type === "board-select").at(-1)).toEqual({ canvas: true, type: "board-select", node: "n3", nodes: ["n3"] });
      expect(window.mergetraySketchSelection()).toEqual(["n3"]);
      expect([...document.querySelectorAll("#board-marks .box")].some((box) => !box.hidden && !box.classList.contains("hover") && !box.classList.contains("union"))).toBe(true);
      // After that, the page's own selection counts again.
      helperSays({ type: "board-selected", node: null });
      expect(window.mergetraySketchSelection()).toEqual([]);
    } finally {
      await cleanUp(made);
    }
  });

  // Outer (a free frame) holds Inner (a free frame holding a text) and a square, in that order;
  // a loose text sits beside Outer on the board.
  const nested = () =>
    boardOf([
      {
        id: "o",
        x: 0,
        y: 0,
        root: {
          id: "o", name: "Outer", kind: "frame", tag: "div", classes: ["relative", "w-[400px]", "h-[300px]"], text: null, component: null,
          children: [
            {
              id: "i", name: "Inner", kind: "frame", tag: "div", classes: ["absolute", "left-[20px]", "top-[20px]", "w-[200px]", "h-[150px]"], text: null, component: null,
              children: [{ id: "t", name: "Title", kind: "text", tag: "p", classes: ["absolute", "left-[10px]", "top-[10px]"], text: "Hi", component: null, children: [] }],
            },
            { id: "sq", name: "Square", kind: "rect", tag: "div", classes: ["absolute", "left-[300px]", "top-[200px]", "w-[50px]", "h-[50px]"], text: null, component: null, children: [] },
          ],
        },
      },
      // The tests' load() reloads a board through a change to n3: this board has one too.
      { id: "n3", x: 600, y: 0, root: { id: "n3", name: "Loose", kind: "text", tag: "p", classes: [], text: "Yo", component: null, children: [] } },
    ]);
  const nestedBoxes = {
    o: { x: 0, y: 0, w: 400, h: 300, inner: { x: 0, y: 0, w: 400, h: 300 } },
    i: { x: 20, y: 20, w: 200, h: 150, inner: { x: 20, y: 20, w: 200, h: 150 } },
    t: { x: 30, y: 30, w: 40, h: 20 },
    sq: { x: 300, y: 200, w: 50, h: 50 },
    n3: { x: 600, y: 0, w: 20, h: 20 },
  };

  it("takes a layer out of its frame with ⌥ to just in front of that frame, one level up, where it was let go", async () => {
    await load(nested(), nestedBoxes);
    helperSays({ type: "board-selected", node: null });
    asked.length = 0;
    // The text, out of Inner to a spot in Outer that's outside Inner (and off the square).
    at("pointerdown", 35, 35, { metaKey: true });
    at("pointermove", 250, 250, { altKey: true });
    await frames();
    at("pointerup", 250, 250, { altKey: true });
    await settle();
    // Outer holds Inner then the square: in front of Inner is index 1, not the front (2).
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toEqual([{ type: "move", node: "t", parent: "o", index: 1, x: 245, y: 245 }]);
    await settle(300);
    helperSays({ type: "board-selected", node: null });
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
  });

  it("takes it two levels up when let go outside the outer frame too, to just in front of that one", async () => {
    await load(nested(), nestedBoxes);
    helperSays({ type: "board-selected", node: null });
    asked.length = 0;
    at("pointerdown", 35, 35, { metaKey: true });
    at("pointermove", 500, 100, { altKey: true });
    await frames();
    at("pointerup", 500, 100, { altKey: true });
    await settle();
    // The board holds Outer then the loose text: in front of Outer is index 1. Its place stays where it was let go.
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toEqual([{ type: "move", node: "t", parent: null, index: 1, x: 495, y: 95 }]);
    // Settled, with nothing selected, on the board the tests after this one have.
    await settle(300);
    helperSays({ type: "board-selected", node: null });
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
  });

  it("selects a level deeper each click on the text inside Inner inside Outer, and drags the frame selected", async () => {
    await load(nested(), nestedBoxes);
    helperSays({ type: "board-selected", node: null });
    const click = (x, y) => {
      at("pointerdown", x, y);
      at("pointerup", x, y);
    };
    const chosen = () => window.mergetraySketchSelection();
    click(35, 35);
    expect(chosen()).toEqual(["o"]);
    click(35, 35);
    expect(chosen()).toEqual(["i"]);
    click(35, 35);
    expect(chosen()).toEqual(["t"]);
    click(35, 35);
    expect(chosen()).toEqual(["t"]);
    // The square is Inner's sibling, a level up from the text: from the text, Outer's level again.
    click(310, 210);
    expect(chosen()).toEqual(["o"]);
    // With Outer selected, pressing on the text and dragging moves Outer, not the text.
    asked.length = 0;
    at("pointerdown", 35, 35);
    at("pointermove", 65, 35);
    await frames();
    at("pointerup", 65, 35);
    await settle();
    expect(chosen()).toEqual(["o"]);
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toEqual([{ type: "place", node: "o", x: 30, y: 0 }]);
    await settle(300);
    helperSays({ type: "board-selected", node: null });
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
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

  it("keeps a layer's shape while Shift is held, writing both sizes", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    helperSays({ type: "board-selected", node: "n1" });
    await frames();
    // Selected: its size under its box, in the board's pixels whatever the zoom.
    expect(document.querySelector("#board-marks .size").textContent).toBe("240 × 160");
    asked.length = 0;
    sent.length = 0;
    const corner = [...document.querySelectorAll("#board-marks .handle")].find((handle) => handle.dataset.side === "se");
    corner.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: view().x + 240, clientY: view().y + 160, button: 0, buttons: 1, pointerId: 1 }));
    at("pointermove", 480, 170, { shiftKey: true });
    await frames();
    expect(sent.filter((message) => message.type === "board-preview").at(-1).layers).toEqual([{ id: "n1", translate: [0, 0], width: 480, height: 320 }]);
    // The size under the box follows the resize as it happens.
    const badge = document.querySelector("#board-marks .size");
    expect(badge.hidden).toBe(false);
    expect(badge.textContent).toBe("480 × 320");
    at("pointerup", 480, 170, { shiftKey: true });
    await settle();
    expect(asked.at(-1).ops).toEqual([{ type: "set_classes", node: "n1", add: ["w-[480px]", "h-[320px]"], remove: [] }]);
  });

  it("gives a shape's inspector its place, and moves and lines it up in its frame", async () => {
    await load(boardOf([card(), loose]), { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } });
    const shape = window.mergetraySketchShape;
    helperSays({ type: "board-selected", node: "n2" });
    await frames();
    expect(shape.place()).toEqual({ x: 16, y: 12 });
    expect(shape.canAlign()).toBe(true);
    asked.length = 0;
    shape.moveTo({ x: 40 });
    await settle();
    shape.align("center");
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
      [{ type: "set_classes", node: "n2", add: ["left-[40px]", "top-[12px]"], remove: [] }],
      [{ type: "set_classes", node: "n2", add: ["left-[105px]", "top-[12px]"], remove: [] }],
    ]);
    // On the board by itself: nothing to line up with; its place is the board's.
    helperSays({ type: "board-selected", node: "n3" });
    await frames();
    expect(shape.canAlign()).toBe(false);
    asked.length = 0;
    shape.moveTo({ y: 50 });
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([[{ type: "place", node: "n3", x: 400, y: 50 }]]);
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

  const selectTwo = async () => {
    helperSays({ type: "board-selected", node: null });
    // The loose text first, then the card with Shift: the frame still takes them in paint order.
    at("pointerdown", 405, 5);
    at("pointerup", 405, 5);
    at("pointerdown", 200, 150, { shiftKey: true });
    at("pointerup", 200, 150, { shiftKey: true });
    await frames();
  };
  const FRAMED = [
    { type: "create_draft", kind: "frame", name: expect.stringMatching(/^Frame \d+$/), x: 0, y: 0, classes: ["w-[420px]", "h-[160px]"], text: null },
    { type: "move", node: "n1", parent: "$0", index: null, x: 0, y: 0 },
    { type: "move", node: "n3", parent: "$0", index: null, x: 400, y: 0 },
  ];

  it("frames two selected layers with ⌥⌘G", async () => {
    await fresh();
    await selectTwo();
    // The several-layers header offers it too, in the same look as Convert to component.
    const header = document.querySelector("#sketch-actions .buttons button");
    expect([header.textContent, header.className]).toEqual(["Frame selection", "header-action"]);
    asked.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "©", code: "KeyG", altKey: true, metaKey: true, bubbles: true }));
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([FRAMED]);
  });

  it("frames layers inside a frame in that frame, where the front one of them was", async () => {
    current = boardOf([
      { ...card(), root: { ...card().root, children: [card().root.children[0], { id: "n4", name: "Dot", kind: "ellipse", tag: "div", classes: ["absolute", "left-[100px]", "top-[60px]", "w-[20px]", "h-[20px]"], text: null, component: null, children: [] }] } },
      loose,
    ]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { ...nodes, n4: { x: 100, y: 60, w: 20, h: 20 } } });
    await frames();
    helperSays({ type: "board-selected", node: null });
    at("pointerdown", 20, 15, { metaKey: true });
    at("pointerup", 20, 15, { metaKey: true });
    at("pointerdown", 105, 65, { shiftKey: true });
    at("pointerup", 105, 65, { shiftKey: true });
    await frames();
    asked.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "©", code: "KeyG", altKey: true, metaKey: true, bubbles: true }));
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
      [
        { type: "insert", parent: "n1", index: 2, kind: "frame", name: expect.stringMatching(/^Frame \d+$/), classes: ["w-[104px]", "h-[68px]"], text: null, x: 16, y: 12 },
        { type: "move", node: "n2", parent: "$0", index: null, x: 0, y: 0 },
        { type: "move", node: "n4", parent: "$0", index: null, x: 84, y: 48 },
      ],
    ]);
  });

  it("offers Frame selection on a right-click with two layers selected, doing what ⌥⌘G does", async () => {
    await fresh();
    await selectTwo();
    asked.length = 0;
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: view().x + 200, clientY: view().y + 150 });
    document.getElementById("board").dispatchEvent(event);
    // MergeTray's own menu, not the web view's.
    expect(event.defaultPrevented).toBe(true);
    const menu = document.querySelector(".board-menu:not([hidden])");
    const labels = [...menu.querySelectorAll("[role=menuitem]")].map((item) => item.querySelector("span").textContent);
    expect(labels).toEqual(["Frame selection", "Bring forward", "Send backward", "Duplicate", "Delete"]);
    expect(menu.querySelector("[role=menuitem] kbd").textContent).toBe("⌥⌘G");
    // The card is at the back already: it can't go further back, the text can.
    [...menu.querySelectorAll("[role=menuitem]")].find((item) => item.textContent.includes("Frame selection")).click();
    await settle();
    expect(document.querySelector(".board-menu:not([hidden])")).toBe(null);
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([FRAMED]);
  });

  it("keeps two layers selected for a Control-click between them or inside their box, with Frame selection in the menu", async () => {
    await fresh();
    await selectTwo();
    const menuItems = () => [...document.querySelectorAll(".board-menu:not([hidden]) [role=menuitem]")];
    const framing = () => menuItems().find((item) => item.textContent.includes("Frame selection"));
    // The Mac's Control-click: a left press with Control, then the menu. In the gap between the two.
    sent.length = 0;
    at("pointerdown", 300, 100, { ctrlKey: true });
    at("pointerup", 300, 100, { ctrlKey: true });
    document.getElementById("board").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, ctrlKey: true, clientX: view().x + 300, clientY: view().y + 100 }));
    expect(sent.filter((message) => message.type === "board-select")).toEqual([]);
    expect(framing()?.disabled).toBe(false);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    // On a layer inside the box that isn't selected itself (the card's title): still the two.
    document.getElementById("board").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: view().x + 20, clientY: view().y + 15 }));
    expect(sent.filter((message) => message.type === "board-select")).toEqual([]);
    expect(framing()?.disabled).toBe(false);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  });

  it("selects an unrelated layer right-clicked in front of the selection's box", async () => {
    current = boardOf([card(), loose, { id: "n5", x: 300, y: 60, root: { id: "n5", name: "Badge", kind: "text", tag: "p", classes: [], text: "New", component: null, children: [] } }]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { ...nodes, n5: { x: 300, y: 60, w: 40, h: 20 } } });
    await frames();
    await selectTwo();
    sent.length = 0;
    document.getElementById("board").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: view().x + 310, clientY: view().y + 70 }));
    expect(sent.filter((message) => message.type === "board-select").at(-1)).toMatchObject({ node: "n5", nodes: ["n5"] });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  });

  it("selects an unselected layer right-clicked, and offers Paste on the empty board only with something to paste", async () => {
    await fresh();
    helperSays({ type: "board-selected", node: null });
    const rightClick = (x, y) => document.getElementById("board").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: view().x + x, clientY: view().y + y }));
    rightClick(405, 5);
    expect(sent.filter((message) => message.type === "board-select").at(-1)).toMatchObject({ node: "n3", nodes: ["n3"] });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    helperSays({ type: "board-selected", node: null });
    localStorage.removeItem("mergetray-sketch-clipboard");
    rightClick(700, 400);
    const items = () => [...document.querySelectorAll(".board-menu:not([hidden]) [role=menuitem]")];
    expect(items().map((item) => [item.querySelector("span").textContent, item.disabled])).toEqual([["Paste", true]]);
  });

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
  const at = (type, x, y, more = {}) =>
    document.getElementById("board").dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: view().x + x, clientY: view().y + y, button: 0, buttons: type === "pointerup" ? 0 : 1, pointerId: 1, ...more }));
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

  it("draws a line with L, from corner to corner of what's dragged", async () => {
    await fresh();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "l", bubbles: true }));
    const shapes = document.querySelector('#board-tools [data-group="Shapes"] .tool-main');
    expect(shapes.dataset.tool).toBe("line");
    expect(shapes.getAttribute("aria-pressed")).toBe("true");
    asked.length = 0;
    // Up and to the right: it rises, so it's flipped.
    at("pointerdown", 600, 380);
    at("pointermove", 700, 300);
    at("pointerup", 700, 300);
    await settle();
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toEqual([
      { type: "create_draft", kind: "line", name: "Line 1", x: 600, y: 300, classes: ["w-[100px]", "h-[80px]", "[stroke:#000000]", "[stroke-width:2px]", "[scale:1_-1]"], text: null },
    ]);
    // Back to Move after drawing, with the shapes button still showing the line.
    expect(shapes.getAttribute("aria-pressed")).toBe("false");
    expect(shapes.dataset.tool).toBe("line");
  });

  it("types a text clicked onto a blank sketch", async () => {
    current = boardOf([]);
    changed = null;
    helperSays({ type: "step", changes: [] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: 0, y: 0 }, size: { w: 1200, h: 900 }, nodes: {} });
    helperSays({ type: "board-selected", node: null });
    await frames();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "t", bubbles: true }));
    asked.length = 0;
    const text = { id: "n70", x: 600, y: 300, root: { id: "n70", name: "Text 1", kind: "text", tag: "p", classes: ["text-[16px]"], text: "Text", component: null, children: [] } };
    changed = boardOf([text]);
    at("pointerdown", 600, 300);
    at("pointerup", 600, 300);
    await settle();
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops[0]).toMatchObject({ type: "create_draft", kind: "text", x: 600, y: 300, text: "Text" });
    current = changed;
    helperSays({ type: "board", sketch: "ideas", origin: { x: 0, y: 0 }, size: { w: 1200, h: 900 }, nodes: { n70: { x: 600, y: 300, w: 34, h: 22 } } });
    // The page, not caught up, says nothing's selected: the typing goes on.
    helperSays({ type: "board-selected", node: null });
    await frames();
    const editor = document.querySelector("#board-marks .editor");
    expect(editor).not.toBe(null);
    expect(document.activeElement).toBe(editor);
    editor.textContent = "Hello";
    document.getElementById("board").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, clientX: 5, clientY: 5, pointerId: 1 }));
    document.getElementById("board").dispatchEvent(new PointerEvent("pointerup", { bubbles: true, button: 0, clientX: 5, clientY: 5, pointerId: 1 }));
    await settle();
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toContainEqual(expect.objectContaining({ node: "n70" }));
    changed = null;
  });

  it("draws a circle with Shift held, and Shift let go mid-drag frees it again", async () => {
    await fresh();
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "o", bubbles: true }));
    asked.length = 0;
    at("pointerdown", 600, 300);
    at("pointermove", 700, 340, { shiftKey: true });
    at("pointerup", 700, 340, { shiftKey: true });
    await settle();
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops[0]).toMatchObject({ type: "create_draft", kind: "ellipse", x: 600, y: 300 });
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops[0].classes.slice(0, 2)).toEqual(["w-[100px]", "h-[100px]"]);
    // The stand-in follows Shift as it's pressed and let go, without the pointer moving.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "r", bubbles: true }));
    at("pointerdown", 600, 300);
    at("pointermove", 700, 340);
    await settle();
    const standIn = () => sent.filter((message) => message.type === "board-standin").at(-1).box;
    expect(standIn()).toMatchObject({ w: 100, h: 40 });
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift", shiftKey: true, bubbles: true }));
    await settle();
    expect(standIn()).toMatchObject({ w: 100, h: 100 });
    window.dispatchEvent(new KeyboardEvent("keyup", { key: "Shift", shiftKey: false, bubbles: true }));
    await settle();
    expect(standIn()).toMatchObject({ w: 100, h: 40 });
    at("pointerup", 700, 340);
    await settle();
  });

  it("draws a star picked from the shapes menu, at its default size with a click", async () => {
    await fresh();
    document.querySelector('#board-tools [data-group="Shapes"] .tool-more').click();
    const menu = document.querySelector(".tool-menu:not([hidden])");
    expect([...menu.querySelectorAll("[data-tool]")].filter((item) => item.disabled).map((item) => item.dataset.tool)).toEqual(["arrow", "image"]);
    menu.querySelector('[data-tool="star"]').click();
    asked.length = 0;
    at("pointerdown", 600, 300);
    at("pointerup", 600, 300);
    await settle();
    expect(asked.filter((body) => body.ask === "edit").at(-1).ops).toEqual([
      { type: "create_draft", kind: "star", name: "Star 1", x: 600, y: 300, classes: ["w-[100px]", "h-[100px]", "[fill:#d9d9d9]"], text: null },
    ]);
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


describe("one inspector change on several shapes", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const rect = (id, x) => ({ id, x, y: 0, root: { id, name: id, kind: "rect", tag: "div", classes: ["w-[100px]", "h-[100px]", "bg-[#d9d9d9]", "rounded-[4px]"], text: null, component: null, children: [] } });
  const corners = ["border-top-left-radius", "border-top-right-radius", "border-bottom-right-radius", "border-bottom-left-radius"];

  it("writes a radius set on three shapes as one gesture with a change for each, and keeps all three", async () => {
    const shapes = boardOf([rect("r1", 0), rect("r2", 200), rect("r3", 400)]);
    current = shapes;
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    const nodes = { r1: { x: 0, y: 0, w: 100, h: 100 }, r2: { x: 200, y: 0, w: 100, h: 100 }, r3: { x: 400, y: 0, w: 100, h: 100 } };
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
    helperSays({ type: "board-selected", node: "r1" });
    const rows = document.getElementById("rows");
    for (const id of ["r2", "r3"]) {
      const row = document.createElement("div");
      row.className = "row";
      row.dataset.node = id;
      rows.append(row);
      row.dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
      row.remove();
    }
    expect(window.mergetraySketchSelection()).toEqual(["r1", "r2", "r3"]);
    asked.length = 0;
    // The helper's one step for the change: every corner of every selected shape.
    helperSays({ type: "step", changes: ["r1", "r2", "r3"].flatMap((node) => corners.map((name) => ({ node, name, after: "12px" }))) });
    await settle(350);
    const edits = asked.filter((body) => body.ask === "edit");
    expect(edits).toHaveLength(1);
    expect(edits[0].ops).toEqual(
      ["r1", "r2", "r3"].map((node) => ({
        type: "set_classes",
        node,
        add: ["rounded-tl-[12px]", "rounded-tr-[12px]", "rounded-br-[12px]", "rounded-bl-[12px]"],
        remove: ["rounded-[4px]"],
      })),
    );
    // The board the write comes back with has all three at the new radius, and the preview
    // waits for that render ("board-settle" before the write), so none goes back.
    expect(sent.filter((message) => message.type === "board-settle").length).toBeGreaterThan(0);
    // The board as the tests after this one have it.
    current = boardOf([card(), loose]);
    helperSays({ type: "board-selected", node: null });
    helperSays({ type: "step", changes: [{ node: "r1", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
  });
});

describe("a stroke color set on three shapes, one without a stroke", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const rect = (id, x, more = []) => ({ id, x, y: 0, root: { id, name: id, kind: "rect", tag: "div", classes: ["w-[100px]", "h-[100px]", "bg-[#d9d9d9]", ...more], text: null, component: null, children: [] } });

  it("gives every one the stroke, the one without getting the others' width, the same in the preview and the write", async () => {
    current = boardOf([rect("r1", 0), rect("r2", 200, ["border-solid", "border-[21px]", "border-[#3b82f6]"]), rect("r3", 400, ["border-solid", "border-[21px]", "border-[#3b82f6]"])]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    const nodes = { r1: { x: 0, y: 0, w: 100, h: 100 }, r2: { x: 200, y: 0, w: 100, h: 100 }, r3: { x: 400, y: 0, w: 100, h: 100 } };
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
    helperSays({ type: "board-selected", node: "r1" });
    const rows = document.getElementById("rows");
    for (const id of ["r2", "r3"]) {
      const row = document.createElement("div");
      row.className = "row";
      row.dataset.node = id;
      rows.append(row);
      row.dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
      row.remove();
    }
    asked.length = 0;
    sent.length = 0;
    // The inspector's color, on all three.
    helperSays({ type: "step", changes: ["r1", "r2", "r3"].map((node) => ({ node, name: "border-color", after: "#ff0000" })) });
    // At once, the one without a stroke shows it whole: no waiting on the write, no flicker.
    expect(sent.filter((message) => message.type === "board-preview").flatMap((message) => message.layers)).toEqual([
      { id: "r1", style: { "border-style": "solid", "border-width": "21px" } },
    ]);
    await settle(350);
    const edits = asked.filter((body) => body.ask === "edit");
    expect(edits).toHaveLength(1);
    expect(edits[0].ops).toEqual([
      { type: "set_classes", node: "r1", add: ["border-[#ff0000]", "border-solid", "border-[21px]"], remove: [] },
      { type: "set_classes", node: "r2", add: ["border-[#ff0000]"], remove: ["border-[#3b82f6]"] },
      { type: "set_classes", node: "r3", add: ["border-[#ff0000]"], remove: ["border-[#3b82f6]"] },
    ]);
    // The board as the tests after this one have it.
    current = boardOf([card(), loose]);
    helperSays({ type: "board-selected", node: null });
    helperSays({ type: "step", changes: [{ node: "r1", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
  });
});

describe("framing in a Flex frame, and removing a frame", () => {
  const settle = (ms = 50) => new Promise((resolve) => setTimeout(resolve, ms));
  const view = () => ({ x: Number.parseFloat(document.getElementById("board-world").style.transform.match(/translate\(([-\d.]+)px/)[1]), y: 120 });
  const rect = (id) => ({ id, name: id, kind: "rect", tag: "div", classes: ["w-[100px]", "h-[100px]", "bg-[#d9d9d9]"], text: null, component: null, children: [] });
  const FLEX = ["flex", "gap-x-[48px]", "gap-y-[20px]", "justify-center", "items-center", "p-[48px]", "bg-[#ffffff]"];
  const nodes = {
    n1: { x: 0, y: 0, w: 444, h: 196, inner: { x: 0, y: 0, w: 444, h: 196 }, layout: "row", gap: 48 },
    a: { x: 48, y: 48, w: 100, h: 100 },
    b: { x: 196, y: 48, w: 100, h: 100 },
    c: { x: 344, y: 48, w: 100, h: 100 },
    n3: { x: 600, y: 0, w: 20, h: 20 },
  };
  const opened = [];
  async function flexBoard() {
    current = boardOf([{ id: "n1", x: 0, y: 0, root: { id: "n1", name: "Frame 1", kind: "frame", tag: "div", classes: FLEX, text: null, component: null, children: [rect("a"), rect("b"), rect("c")] } }, loose]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
    helperSays({ type: "board-selected", node: null });
    window.mergetrayCanvas.openSection = (title) => opened.push(title);
  }
  const selectAll = (...ids) => {
    helperSays({ type: "board-selected", node: ids[0] });
    const rows = document.getElementById("rows");
    for (const id of ids.slice(1)) {
      const row = document.createElement("div");
      row.className = "row";
      row.dataset.node = id;
      rows.append(row);
      row.dispatchEvent(new MouseEvent("click", { bubbles: true, metaKey: true }));
      row.remove();
    }
  };

  it("frames three layers of a Flex frame as a Flex frame, in one write, and opens it with its Layout showing", async () => {
    await flexBoard();
    selectAll("a", "b", "c");
    asked.length = 0;
    sent.length = 0;
    opened.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "©", code: "KeyG", altKey: true, metaKey: true, bubbles: true }));
    await settle();
    const edits = asked.filter((body) => body.ask === "edit");
    expect(edits).toHaveLength(1);
    expect(edits[0].ops).toEqual([
      { type: "insert", parent: "n1", index: 0, kind: "frame", name: expect.stringMatching(/^Frame \d+$/), classes: ["flex", "gap-x-[48px]", "gap-y-[20px]", "justify-center", "items-center"], text: null, x: 0, y: 0 },
      { type: "move", node: "a", parent: "$0", index: null, x: 0, y: 0 },
      { type: "move", node: "b", parent: "$0", index: null, x: 0, y: 0 },
      { type: "move", node: "c", parent: "$0", index: null, x: 0, y: 0 },
    ]);
    // The new frame, selected, with its Layout open in the inspector.
    expect(sent.filter((message) => message.type === "board-select").at(-1)).toMatchObject({ node: "n70" });
    expect(opened).toEqual(["Layout"]);
  });

  it("removes a frame with ⇧⌘G or from the board's menu, its layers back in its slot, in one write", async () => {
    current = boardOf([
      {
        id: "n1", x: 0, y: 0,
        root: { id: "n1", name: "Frame 1", kind: "frame", tag: "div", classes: FLEX, text: null, component: null, children: [{ id: "g", name: "Frame 2", kind: "frame", tag: "div", classes: ["flex", "gap-x-[48px]"], text: null, component: null, children: [rect("a"), rect("b")] }, rect("c")] },
      },
      loose,
    ]);
    changed = null;
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { ...nodes, g: { x: 48, y: 48, w: 248, h: 100 } } });
    selectAll("g");
    // The board's menu offers it for a frame.
    // In the frame, between its two rectangles.
    const rightClick = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: view().x + 170, clientY: view().y + 60 });
    document.getElementById("board").dispatchEvent(rightClick);
    const item = [...document.querySelectorAll(".board-menu:not([hidden]) [role=menuitem]")].find((each) => each.textContent.includes("Remove frame"));
    expect(item.querySelector("kbd").textContent).toBe("⇧⌘G");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    asked.length = 0;
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "G", code: "KeyG", shiftKey: true, metaKey: true, bubbles: true }));
    await settle();
    expect(asked.filter((body) => body.ask === "edit").map((body) => body.ops)).toEqual([
      [
        { type: "move", node: "a", parent: "n1", index: 0, x: 0, y: 0 },
        { type: "move", node: "b", parent: "n1", index: 1, x: 0, y: 0 },
        { type: "delete", node: "g" },
      ],
    ]);
    // Its layers, selected where they are now.
    expect(window.mergetraySketchSelection()).toEqual(["a", "b"]);
    delete window.mergetrayCanvas.openSection;
    // The board as the tests after this one have it.
    current = boardOf([card(), loose]);
    helperSays({ type: "board-selected", node: null });
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
  });
});

describe("copying a Flex row and pasting it again and again", () => {
  const settle = (ms = 150) => new Promise((resolve) => setTimeout(resolve, ms));
  const key = (letter, more = {}) => window.dispatchEvent(new KeyboardEvent("keydown", { key: letter, metaKey: true, bubbles: true, ...more }));
  const rect = (id) => ({ id, name: id, kind: "rect", tag: "div", classes: ["w-[100px]", "h-[100px]", "bg-[#d9d9d9]"], text: null, component: null, children: [] });
  const row = (id, a, b) => ({ id, name: id, kind: "frame", tag: "div", classes: ["flex", "gap-[8px]"], text: null, component: null, children: [rect(a), rect(b)] });
  const column = (rows) => boardOf([{ id: "c", x: 0, y: 0, root: { id: "c", name: "Frame 1", kind: "frame", tag: "div", classes: ["flex", "flex-col", "gap-[20px]"], text: null, component: null, children: rows } }, loose]);
  const pastes = () => asked.filter((body) => body.ask === "edit" && body.ops[0]?.type === "paste").map((body) => body.ops[0]);
  // The board comes back with the copy in the column, and the helper says where everything is.
  async function shows(rows) {
    changed = column(rows);
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    const nodes = { c: { x: 0, y: 0, w: 208, h: 400, layout: "column", gap: 20 }, n3: { x: 600, y: 0, w: 20, h: 20 } };
    rows.forEach((each, index) => {
      nodes[each.id] = { x: 0, y: index * 120, w: 208, h: 100, layout: "row", gap: 8 };
      nodes[each.children[0].id] = { x: 0, y: index * 120, w: 100, h: 100 };
      nodes[each.children[1].id] = { x: 108, y: index * 120, w: 100, h: 100 };
    });
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes });
  }

  it("stacks three copies after the one copied, in order, none inside another, each selected", async () => {
    current = column([row("r1", "a", "b"), row("r2", "d", "e")]);
    await shows([row("r1", "a", "b"), row("r2", "d", "e")]);
    helperSays({ type: "board-selected", node: "r1" });
    key("c");
    await settle();
    asked.length = 0;
    // The server answers each paste with n70, the copy's id: the board then shows it where it went.
    key("v");
    await settle();
    expect(pastes().at(-1)).toMatchObject({ type: "paste", parent: "c", index: 1 });
    expect(window.mergetraySketchSelection()).toEqual(["n70"]);
    await shows([row("r1", "a", "b"), row("n70", "f", "g"), row("r2", "d", "e")]);
    key("v");
    await settle();
    expect(pastes().at(-1)).toMatchObject({ type: "paste", parent: "c", index: 2 });
    await shows([row("r1", "a", "b"), row("n70", "f", "g"), row("n71", "h", "i"), row("r2", "d", "e")]);
    helperSays({ type: "board-selected", node: "n71" });
    key("v");
    await settle();
    expect(pastes().at(-1)).toMatchObject({ type: "paste", parent: "c", index: 3 });
    // Three pastes, all in the column.
    expect(pastes().map((op) => op.parent)).toEqual(["c", "c", "c"]);
  });

  it("pastes into the frame selected with ⇧⌘V, or Paste into from the board's menu", async () => {
    helperSays({ type: "board-selected", node: "r2" });
    asked.length = 0;
    key("V", { shiftKey: true });
    await settle();
    expect(pastes().at(-1)).toMatchObject({ type: "paste", parent: "r2", index: 2 });
    helperSays({ type: "board-selected", node: "r2" });
    document.getElementById("board").dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 0, clientY: 0 }));
    const item = [...document.querySelectorAll(".board-menu:not([hidden]) [role=menuitem]")].find((each) => each.textContent.includes("Paste into"));
    expect(item.querySelector("kbd").textContent).toBe("⇧⌘V");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    // The board as the tests after this one have it.
    changed = null;
    current = boardOf([card(), loose]);
    helperSays({ type: "board-selected", node: null });
    helperSays({ type: "step", changes: [{ node: "n3", name: "opacity", after: "1" }] });
    await settle(350);
    helperSays({ type: "board", sketch: "ideas", origin: { x: -400, y: -400 }, size: { w: 1200, h: 900 }, nodes: { n1: { x: 0, y: 0, w: 240, h: 160 }, n2: { x: 16, y: 12, w: 30, h: 20 }, n3: { x: 400, y: 0, w: 20, h: 20 } } });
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
