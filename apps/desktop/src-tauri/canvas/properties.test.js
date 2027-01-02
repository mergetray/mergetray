// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import "./properties.js";
import "./board.js";
import { readFileSync } from "node:fs";

const board = globalThis.sketchBoard;

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("sends a reset made during a save when the page reloads, to follow that save", async () => {
  document.body.innerHTML = '<p id="unwritten"></p>';
  const sent = [];
  let drop;
  vi.stubGlobal("fetch", (_url, { body, keepalive }) => {
    const asked = JSON.parse(body);
    if (!asked.rule) return Promise.resolve(Response.json([]));
    sent.push({ ...asked, keepalive });
    return new Promise((_answer, refuse) => (drop = refuse));
  });
  const here = "http://localhost:3000";
  const code = window.createCode({ ask: () => {}, headers: {}, stream: () => "1", page: () => here, frame: () => here });
  const home = { sheet: "/style.css", path: [".card"], index: 0, others: 0, zero: [] };

  code.write([{ name: "color", value: "tan", home }]);
  code.flush();
  await vi.waitFor(() => expect(sent).toHaveLength(1));
  code.write([{ name: "color", value: null, home }]);
  // A browser drops the save that's on its way before it says the page is going.
  drop(new TypeError("Load failed"));
  await new Promise((done) => setTimeout(done));
  window.dispatchEvent(new Event("pagehide"));

  expect(sent[0].changes).toEqual([{ property: "color", value: "tan" }]);
  expect(sent[0].turn).toBeTruthy();
  expect(sent).toHaveLength(2);
  expect(sent[1]).toMatchObject({ rule: sent[0].rule, changes: [], written: null, after: sent[0].turn, keepalive: true });
});

describe("the list of a property's usual values", () => {
  const element = (id) => ({
    id,
    tag: "p",
    label: "",
    words: true,
    svg: false,
    parent: "block",
    text: "Hi",
    every: null,
    auto: [],
    sized: { width: "auto", height: "auto" },
    size: { width: 100, height: 20 },
    spill: null,
    changed: [],
    set: [],
    fonts: [],
    colors: [],
    attributes: {},
    // Every property the inspector reads, as the helper sends it: "" for what isn't set.
    css: new Proxy({ "font-weight": "400", display: "block" }, { get: (css, name) => css[name] ?? "" }),
  });
  const setUp = () => {
    // No drawing here: every color reads as black.
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect() {},
      fillRect() {},
      getImageData: () => ({ data: [0, 0, 0, 255] }),
    });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    const asked = [];
    const inspector = window.createProperties({
      ask: (message) => asked.push(message),
      dragged: () => {},
      panel: document.getElementById("properties"),
      picker: document.getElementById("picker"),
      light: () => {},
    });
    inspector.show(element("a"));
    const trigger = document.querySelector('.menu-button[aria-label="Weight"]');
    const listbox = document.querySelector(".listbox");
    const key = (name) => document.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
    return { inspector, trigger, listbox, asked, key };
  };

  it("closes when the selection moves to another element, without sending its choice there", () => {
    const { inspector, trigger, listbox, asked, key } = setUp();
    trigger.click();
    expect(listbox.hidden).toBe(false);
    inspector.show(element("b"));
    expect(listbox.hidden).toBe(true);
    expect(trigger.getAttribute("aria-expanded")).toBe("false");
    key("ArrowDown");
    key("Enter");
    expect(asked.filter((each) => each.type === "style")).toEqual([]);
  });

  it("closes when the selection clears, and doesn't focus the old trigger", () => {
    const { inspector, trigger, listbox } = setUp();
    trigger.click();
    inspector.show(null);
    expect(listbox.hidden).toBe(true);
    expect(document.activeElement).not.toBe(trigger);
  });

  it("tells assistive technology which option is active", () => {
    const { trigger, listbox, key } = setUp();
    trigger.click();
    expect(document.activeElement).toBe(listbox);
    const options = [...listbox.querySelectorAll('[role="option"]')];
    expect(new Set(options.map((each) => each.id)).size).toBe(options.length);
    const active = () => listbox.getAttribute("aria-activedescendant");
    const first = active();
    expect(document.getElementById(first)?.classList.contains("active")).toBe(true);
    key("ArrowDown");
    expect(active()).not.toBe(first);
    expect(document.getElementById(active())?.classList.contains("active")).toBe(true);
    key("Escape");
    expect(listbox.hidden).toBe(true);
    expect(document.activeElement).toBe(trigger);
  });

  describe("where it opens", () => {
    const place = ({ top, bottom, tall }) => {
      vi.stubGlobal("innerHeight", 800);
      const { trigger, listbox } = setUp();
      vi.spyOn(trigger.closest(".field"), "getBoundingClientRect").mockReturnValue({ top, bottom, left: 20, width: 120, height: bottom - top });
      Object.defineProperty(listbox, "offsetHeight", { configurable: true, get: () => Math.min(tall, parseFloat(listbox.style.maxHeight) || Infinity) });
      trigger.click();
      return listbox.style;
    };

    it("goes under the field when it fits there", () => {
      expect(place({ top: 100, bottom: 127, tall: 262 }).top).toBe("131px");
    });

    // 800px high, a field at 580 to 607 and a list 262px high: under it, it
    // would end at 873px. Over it, it fits.
    it("goes over the field when it only fits there", () => {
      const style = place({ top: 580, bottom: 607, tall: 262 });
      expect(style.top).toBe(`${580 - 4 - 262}px`);
      expect(style.maxHeight).toBe("");
    });

    it("fits the room on the roomier side, and scrolls, when it fits on neither", () => {
      const style = place({ top: 300, bottom: 327, tall: 700 });
      // Under: 800 - 327 - 4 - 8 = 461. Over: 300 - 4 - 8 = 288.
      expect(style.maxHeight).toBe("461px");
      expect(style.top).toBe("331px");
    });
  });
});

describe("how a layer in an auto layout frame is sized: Fixed, Hug or Fill", () => {
  const mode = (axis, more) => window.sizeModeOf({ axis, sized: { width: "120px", height: "40px" }, grow: "0", alignSelf: "auto", parentDirection: "row", parentAlign: "normal", ...more });
  it("reads Fill on the main axis from grow, and on the cross axis from stretch", () => {
    expect(mode("width", { grow: "1" })).toBe("fill");
    expect(mode("height", { alignSelf: "stretch", sized: { width: "120px", height: "auto" } })).toBe("fill");
    expect(mode("height", { parentDirection: "column", grow: "1" })).toBe("fill");
    expect(mode("width", { parentDirection: "column", sized: { width: "100%", height: "auto" } })).toBe("fill");
  });
  it("reads Hug from a size that follows the contents, and Fixed from a length", () => {
    expect(mode("width", { sized: { width: "fit-content", height: "40px" } })).toBe("hug");
    expect(mode("width", { sized: { width: "auto", height: "40px" } })).toBe("hug");
    // Across, no size of its own: the frame's stretch fills it, unless it lines layers up.
    expect(mode("height", { sized: { width: "1px", height: "auto" } })).toBe("fill");
    expect(mode("height", { sized: { width: "1px", height: "auto" }, parentAlign: "center" })).toBe("hug");
    expect(mode("width")).toBe("fixed");
    expect(mode("height")).toBe("fixed");
  });
  it("writes each mode as CSS for the axis it's on", () => {
    const css = (axis, chosen, parentDirection = "row") => window.sizeModeCss({ axis, mode: chosen, parentDirection, size: { width: 120.4, height: 40 } });
    expect(css("width", "fill")).toEqual({ "flex-grow": "1", "flex-basis": "0%", width: null });
    expect(css("height", "fill")).toEqual({ "align-self": "stretch", height: null });
    expect(css("width", "fill", "column")).toEqual({ "align-self": "stretch", width: null });
    expect(css("width", "hug")).toEqual({ width: "fit-content", "flex-grow": null, "flex-basis": null });
    expect(css("height", "hug")).toEqual({ height: "fit-content", "align-self": null });
    expect(css("width", "fixed")).toEqual({ width: "120px", "flex-grow": null, "flex-basis": null });
  });
  it("on a page, writes neutral values, since null only undoes the inspector's own change", () => {
    const css = (axis, chosen, parentDirection = "row") =>
      window.sizeModeCss({ axis, mode: chosen, parentDirection, size: { width: 120.4, height: 40 }, page: true });
    expect(css("width", "fill")).toEqual({ "flex-grow": "1", "flex-basis": "0%", width: "auto" });
    expect(css("height", "fill")).toEqual({ "align-self": "stretch", height: "auto" });
    expect(css("width", "fixed")).toEqual({ width: "120px", "flex-grow": "0", "flex-basis": "auto" });
    expect(css("height", "hug")).toEqual({ height: "fit-content", "align-self": "auto" });
  });
});

describe("editing several layers at once", () => {
  const layer = (css, more = {}) => ({ id: 1, tag: "div", label: "A", words: false, text: null, parent: "block", sized: { width: "10px", height: "10px" }, changed: [], css, ...more });
  it("shows a value every layer shares, and says Mixed where they differ", () => {
    const merged = window.mergeProperties([
      layer({ width: "40px", color: "rgb(0, 0, 0)", display: "block" }),
      layer({ width: "40px", color: "rgb(255, 0, 0)", display: "block" }, { id: 2 }),
    ]);
    expect(merged.css.width).toBe("40px");
    expect(merged.mixed).toEqual(["color"]);
    expect(merged.count).toBe(2);
  });
  it("keeps a kind's own sections only when every layer is that kind", () => {
    const words = window.mergeProperties([layer({}, { words: true, text: "Hi" }), layer({}, { words: true, text: "Yo", id: 2 })]);
    expect(words.words).toBe(true);
    // Texts that differ are Mixed, so Content still shows and can set them all.
    expect(words.text).toBe("");
    expect(words.mixed).toContain("#text");
    expect(window.mergeProperties([layer({}, { words: true }), layer({}, { id: 2 })]).words).toBe(false);
    // In its parent: only when they all sit in the same kind of frame.
    expect(window.mergeProperties([layer({}, { parent: "flex" }), layer({}, { parent: "block", id: 2 })]).parent).toBe("");
  });
});

describe("a sketch's layer in the inspector", () => {
  const layer = (more = {}) => ({
    id: "a",
    tag: "div",
    label: "Frame 1",
    words: false,
    svg: false,
    parent: "block",
    text: null,
    every: null,
    auto: [],
    sized: { width: "240px", height: "160px" },
    size: { width: 240, height: 160 },
    spill: null,
    changed: [],
    set: [],
    fonts: [],
    colors: [],
    attributes: {},
    css: new Proxy({ display: "block", "box-shadow": "none", "background-image": "none", "text-decoration-line": "none" }, { get: (css, name) => css[name] ?? "" }),
    ...more,
  });
  const setUp = () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect() {}, fillRect() {}, getImageData: () => ({ data: [0, 0, 0, 255] }) });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    return window.createProperties({ ask: () => {}, dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} });
  };
  const sectionsShown = () => [...document.querySelectorAll("#sections > details")].filter((each) => !each.hidden).map((each) => each.querySelector("summary span").textContent);
  const visible = (element) => {
    for (let at = element; at && at.id !== "sections"; at = at.parentElement) if (at.hidden) return false;
    return true;
  };
  const names = () => [...document.querySelectorAll("#sections .name, #sections [aria-label]")].filter(visible).map((each) => each.textContent || each.getAttribute("aria-label"));

  it("shows what a design tool would, not every CSS property", () => {
    setUp().show(layer({ drawn: "frame", layout: null }));
    expect(sectionsShown()).toEqual(["Layout", "Position", "Appearance", "Fill", "Stroke", "Effects"]);
    const shown = names();
    for (const kept of ["Opacity", "Corner radius", "Rotation", "Padding"]) expect(shown).toContain(kept);
    for (const gone of ["Min W", "Overflow across", "Sizing", "Aspect ratio", "Type", "Move", "Scale", "Z-index", "Transform", "Blend", "Visibility", "Margin", "Outline", "Filter", "Clip path", "Image or gradient"])
      expect(shown).not.toContain(gone);
  });

  it("keeps a page element's full inspector", () => {
    setUp().show(layer());
    expect(sectionsShown()).toEqual(expect.arrayContaining(["Element", "Typography", "All CSS", "Motion"]));
    expect(names()).toEqual(expect.arrayContaining(["Overflow across", "Blend", "Margin", "Transform"]));
  });

  it("shows a text layer its words, type and color first, without the page's extras", () => {
    setUp().show(layer({ drawn: "text", words: true, text: "Hi", tag: "p" }));
    expect(sectionsShown()).toEqual(["Content", "Typography", "Fill", "Layout", "Position", "Appearance", "Effects"]);
    expect(names()).not.toContain("Decoration");
    expect(names()).not.toContain("Truncate after");
  });
});

describe("a shape's inspector on a sketch", () => {
  const shape = (drawn, css = {}) => ({
    id: "s",
    tag: drawn === "rect" || drawn === "ellipse" ? "div" : "svg",
    label: "Rectangle 1",
    words: false,
    svg: drawn !== "rect" && drawn !== "ellipse",
    parent: "block",
    text: null,
    every: null,
    auto: [],
    sized: { width: "164px", height: "170px" },
    size: { width: 164, height: 170 },
    spill: null,
    changed: [],
    set: [],
    fonts: [],
    colors: [],
    attributes: {},
    drawn,
    layout: null,
    css: new Proxy(
      { display: "block", rotate: "none", scale: "none", opacity: "1", visibility: "visible", "background-color": "rgb(217, 217, 217)", "background-image": "none", "box-shadow": "none", "border-top-style": "none", "border-top-width": "0px", fill: "rgb(0, 0, 0)", stroke: "none", ...css },
      { get: (values, name) => values[name] ?? "0px" },
    ),
  });
  let asked = [];
  const setUp = () => {
    // Draws hex colors as they are, so a typed color reads back as itself.
    let style = "#000";
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect() {},
      fillRect() {},
      set fillStyle(value) {
        style = value;
      },
      get fillStyle() {
        return style;
      },
      getImageData: () => {
        const parts = /^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i.exec(style);
        return { data: parts ? [1, 2, 3].map((at) => Number.parseInt(parts[at], 16)).concat(255) : [0, 0, 0, 255] };
      },
    });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    asked = [];
    return window.createProperties({ ask: (message) => asked.push(message), dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} });
  };
  const shownSections = () => [...document.querySelectorAll("#sections > details")].filter((each) => !each.hidden).map((each) => each.querySelector("summary span").textContent);
  const sectionNamed = (title) => [...document.querySelectorAll("#sections > details")].find((each) => !each.hidden && each.querySelector("summary span").textContent === title);
  // Typed, then left: each field puts what's typed on the way out. (Enter can be taken
  // by a list an earlier test left open.)
  const typeInto = (input, text) => {
    input.focus();
    input.value = text;
    input.blur();
  };
  const sentStyles = () => asked.filter((message) => message.type === "style").map((message) => message.changes);

  it("shows a rectangle just Position, Layout, Appearance, Fill, Stroke, Effects and Export", () => {
    setUp().show(shape("rect"));
    expect(shownSections()).toEqual(["Position", "Layout", "Appearance", "Fill", "Stroke", "Effects", "Export"]);
    const position = sectionNamed("Position");
    expect([...position.querySelectorAll("button")].map((each) => each.getAttribute("aria-label"))).toEqual(
      expect.arrayContaining(["Align left", "Align center", "Align right", "Align top", "Align middle", "Align bottom", "Rotate 90°", "Flip across", "Flip up and down"]),
    );
    expect(sectionNamed("Layout").querySelector('[aria-label="Lock aspect ratio"]')).not.toBe(null);
    expect(sectionNamed("Appearance").querySelector('[aria-label="Hide"]')).not.toBe(null);
    // Stroke, Effects and Export start as headers with +.
    for (const title of ["Stroke", "Effects", "Export"]) {
      expect(sectionNamed(title).open).toBe(false);
      expect(sectionNamed(title).querySelector("summary .add")).not.toBe(null);
    }
  });

  it("keeps a frame's and a text's own inspector", () => {
    setUp().show(shape("frame"));
    expect(shownSections()).not.toContain("Export");
    expect(shownSections()).toContain("Layout");
  });

  it("writes rotation in degrees, and turns a quarter with its button", () => {
    setUp().show(shape("rect"));
    typeInto(sectionNamed("Position").querySelector('input[aria-label="Rotation"]'), "45");
    sectionNamed("Position").querySelector('[aria-label="Rotate 90°"]').click();
    expect(sentStyles()).toEqual([{ rotate: "45deg" }, { rotate: "90deg" }]);
  });

  it("sets a fill's opacity, hides it, takes it out, and adds another on top", () => {
    setUp().show(shape("rect"));
    const fill = sectionNamed("Fill");
    expect(fill.querySelectorAll(".fill-row").length).toBe(1);
    typeInto(fill.querySelector('.fill-row input[aria-label="Opacity"]'), "50");
    fill.querySelector('.fill-row [aria-label="Hide fill"]').click();
    fill.querySelector('.fill-row [aria-label="Remove fill"]').click();
    fill.querySelector("summary .add").click();
    expect(sentStyles()).toEqual([
      { "background-color": "rgba(217, 217, 217, 0.5)" },
      { "background-color": "rgba(217, 217, 217, 0)" },
      { "background-color": null },
      { "background-color": "rgb(217, 217, 217)", "background-image": "linear-gradient(#D9D9D9, #D9D9D9)" },
    ]);
  });

  it("fills a star with its fill, not a background", () => {
    setUp().show(shape("star", { fill: "rgb(217, 217, 217)" }));
    typeInto(sectionNamed("Fill").querySelector('.fill-row input[aria-label="Opacity"]'), "25");
    expect(sentStyles()).toEqual([{ fill: "rgba(217, 217, 217, 0.25)" }]);
    expect(shownSections()).toEqual(["Position", "Layout", "Appearance", "Fill", "Stroke", "Effects", "Export"]);
  });

  it("sets each corner's radius apart", () => {
    setUp().show(shape("rect"));
    const appearance = sectionNamed("Appearance");
    appearance.querySelector('[aria-label="Set each corner"]').click();
    typeInto(appearance.querySelector('input[aria-label="Corner radius, top left"]'), "8");
    expect(sentStyles()).toEqual([{ "border-top-left-radius": "8px" }]);
  });

  it("adds a stroke with its color and width, and changes its width", () => {
    setUp().show(shape("rect"));
    sectionNamed("Stroke").querySelector("summary .add").click();
    expect(sentStyles()).toEqual([{ "border-style": "solid", "border-width": "1px", "border-color": "#000000" }]);
  });

  it("keeps the shape when its width changes with the ratio locked", () => {
    setUp().show(shape("rect"));
    const layout = sectionNamed("Layout");
    layout.querySelector('[aria-label="Lock aspect ratio"]').click();
    typeInto(layout.querySelector('input[aria-label="Width"]'), "328");
    expect(sentStyles()).toEqual([{ width: "328px", height: "340px" }]);
  });

  it("places it with X and Y through the sketch, which knows where it is", () => {
    const moved = [];
    window.mergetraySketchShape = { place: () => ({ x: 10, y: 20 }), moveTo: (at) => moved.push(at), align: () => {}, canAlign: () => true };
    try {
      setUp().show(shape("rect"));
      const x = sectionNamed("Position").querySelector('input[aria-label="X"]');
      expect(x.value).toBe("10");
      typeInto(x, "40");
      expect(moved).toEqual([{ x: 40 }]);
    } finally {
      delete window.mergetraySketchShape;
    }
  });
});

describe("a new stroke", () => {
  const setUp = () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect() {}, fillRect() {}, getImageData: () => ({ data: [0, 0, 0, 255] }) });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    const asked = [];
    const inspector = window.createProperties({ ask: (message) => asked.push(message), dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} });
    return { inspector, asked };
  };
  const layer = (drawn, css) => ({
    id: "f", tag: "div", label: "Frame 1", words: false, svg: false, parent: "block", text: null, every: null, auto: [],
    sized: { width: "240px", height: "160px" }, size: { width: 240, height: 160 }, spill: null, changed: [], set: [], fonts: [], colors: [], attributes: {}, drawn, layout: null,
    css: new Proxy({ display: "block", "box-shadow": "none", "background-image": "none", "text-decoration-line": "none", color: "rgb(255, 0, 0)", ...css }, { get: (values, name) => values[name] ?? "none" }),
  });

  it("starts black and opaque on a frame given a width, whatever its text color", () => {
    const { inspector, asked } = setUp();
    inspector.show(layer("frame", { "border-top-style": "none", "border-top-width": "0px" }));
    const width = document.querySelector('input[aria-label="Width, every side"]');
    width.focus();
    width.value = "2";
    width.blur();
    expect(asked.filter((message) => message.type === "style").map((message) => message.changes)).toEqual([
      expect.objectContaining({ "border-top-width": "2px", "border-top-style": "solid", "border-top-color": "#000000", "border-left-color": "#000000" }),
    ]);
  });

  it("keeps the color of a stroke that's already there", () => {
    const { inspector, asked } = setUp();
    inspector.show(layer("frame", { "border-top-style": "solid", "border-right-style": "solid", "border-bottom-style": "solid", "border-left-style": "solid", "border-top-width": "1px", "border-top-color": "rgb(0, 0, 255)" }));
    const width = document.querySelector('input[aria-label="Width, every side"]');
    width.focus();
    width.value = "3";
    width.blur();
    const changes = asked.filter((message) => message.type === "style").at(-1).changes;
    expect(changes["border-top-width"]).toBe("3px");
    expect(Object.keys(changes).some((name) => name.endsWith("-color"))).toBe(false);
  });

  it("starts black and opaque on a shape with its +, whatever color was used last", () => {
    const { inspector, asked } = setUp();
    inspector.show({ ...layer("rect", { "border-top-style": "none", "border-top-width": "0px", "background-color": "rgb(255, 0, 0)" }), label: "Rectangle 1" });
    const stroke = [...document.querySelectorAll("#sections > details")].find((each) => !each.hidden && each.querySelector("summary span").textContent === "Stroke");
    stroke.querySelector("summary .add").click();
    expect(asked.filter((message) => message.type === "style").at(-1).changes).toEqual({ "border-style": "solid", "border-width": "1px", "border-color": "#000000" });
  });
});

describe("the eyedropper in the color picker", () => {
  const setUp = () => {
    let style = "#000";
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({
      clearRect() {}, fillRect() {},
      set fillStyle(value) { style = value; },
      get fillStyle() { return style; },
      getImageData: () => {
        const parts = /^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i.exec(style);
        return { data: parts ? [1, 2, 3].map((at) => Number.parseInt(parts[at], 16)).concat(255) : [0, 0, 0, 255] };
      },
    });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    const asked = [];
    const inspector = window.createProperties({ ask: (message) => asked.push(message), dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} });
    return { inspector, asked };
  };
  const rect = {
    id: "s", tag: "div", label: "Rectangle 1", words: false, svg: false, parent: "block", text: null, every: null, auto: [],
    sized: { width: "100px", height: "100px" }, size: { width: 100, height: 100 }, spill: null, changed: [], set: [], fonts: [], colors: [], attributes: {}, drawn: "rect", layout: null,
    css: new Proxy({ display: "block", rotate: "none", opacity: "1", visibility: "visible", "background-color": "rgb(217, 217, 217)", "background-image": "none", "box-shadow": "none", "border-top-style": "none", "border-top-width": "0px" }, { get: (values, name) => values[name] ?? "0px" }),
  };
  const styles = (asked) => asked.filter((message) => message.type === "style").map((message) => message.changes);
  const picks = () => new Promise((resolve) => setTimeout(resolve, 0));

  it("sits to the left of the hue and opacity sliders, between them", () => {
    setUp();
    const row = document.querySelector("#picker .picker-slides");
    expect(row.firstElementChild.getAttribute("aria-label")).toBe("Pick a color from the screen (I)");
    expect([...row.querySelector(".picker-bars").children].map((each) => each.id)).toEqual(["hue", "alpha"]);
  });

  it("puts the color picked into the field the picker is open for, from its button or I", async () => {
    window.mergetrayEyedropper = { pick: vi.fn(async () => "#FF0000") };
    try {
      const { inspector, asked } = setUp();
      inspector.show(rect);
      document.querySelector(".fill-row .swatch").click();
      expect(document.getElementById("picker").hidden).toBe(false);
      document.querySelector("#picker .picker-slides button").click();
      await picks();
      expect(styles(asked).at(-1)).toEqual({ "background-color": "#FF0000" });
      // I does the same while the picker's open, when nothing is being typed in.
      window.mergetrayEyedropper.pick = vi.fn(async () => "#00FF00");
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true }));
      await picks();
      expect(window.mergetrayEyedropper.pick).toHaveBeenCalledTimes(1);
      expect(styles(asked).at(-1)).toEqual({ "background-color": "#00FF00" });
      // Called off: nothing changes.
      window.mergetrayEyedropper.pick = vi.fn(async () => null);
      const before = styles(asked).length;
      document.querySelector("#picker .picker-slides button").click();
      await picks();
      expect(styles(asked)).toHaveLength(before);
    } finally {
      delete window.mergetrayEyedropper;
    }
  });

  it("fills the selected shape with it, with no picker open (I on a sketch)", async () => {
    window.mergetrayEyedropper = { pick: vi.fn(async () => "#0000FF") };
    try {
      const { inspector, asked } = setUp();
      inspector.show(rect);
      await inspector.eyedrop();
      expect(styles(asked).at(-1)).toEqual({ "background-color": "#0000FF" });
    } finally {
      delete window.mergetrayEyedropper;
    }
  });

  it("hands back why the screen couldn't be read when no picker is open to say it", async () => {
    window.mergetrayEyedropper = { pick: vi.fn(async () => { throw new Error("could not create image from display"); }) };
    try {
      const { inspector, asked } = setUp();
      inspector.show(rect);
      await expect(inspector.eyedrop()).rejects.toThrow("could not create image from display");
      expect(styles(asked)).toHaveLength(0);
      expect(document.querySelector("#picker .dropper-failed").hidden).toBe(true);
    } finally {
      delete window.mergetrayEyedropper;
    }
  });

  it("says why in the picker when it's open", async () => {
    window.mergetrayEyedropper = { pick: vi.fn(async () => { throw new Error("could not create image from display"); }) };
    try {
      const { inspector } = setUp();
      inspector.show(rect);
      document.querySelector(".fill-row .swatch").click();
      await expect(inspector.eyedrop()).resolves.toBeNull();
      const failed = document.querySelector("#picker .dropper-failed");
      expect(failed.hidden).toBe(false);
      expect(failed.textContent).toBe("could not create image from display");
    } finally {
      delete window.mergetrayEyedropper;
    }
  });
});

describe("a shape's sections, open when there's something in them", () => {
  const setUp = () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect() {}, fillRect() {}, getImageData: () => ({ data: [0, 0, 0, 255] }) });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    const asked = [];
    return { inspector: window.createProperties({ ask: (message) => asked.push(message), dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} }), asked };
  };
  const rect = (id, css = {}) => ({
    id, tag: "div", label: id, words: false, svg: false, parent: "block", text: null, every: null, auto: [],
    sized: { width: "100px", height: "100px" }, size: { width: 100, height: 100 }, spill: null, changed: [], set: [], fonts: [], colors: [], attributes: {}, drawn: "rect", layout: null,
    css: new Proxy(
      // What a merged selection reads too (mergeProperties copies the values, not this default).
      { display: "block", rotate: "none", translate: "none", scale: "none", opacity: "1", visibility: "visible", "background-color": "rgb(217, 217, 217)", "background-image": "none", "box-shadow": "none", "border-top-style": "none", "border-top-width": "0px", ...css },
      { get: (values, name) => values[name] ?? "0px" },
    ),
  });
  const STROKE = { "border-top-style": "solid", "border-top-width": "21px", "border-top-color": "rgb(59, 130, 246)" };
  const open = () => Object.fromEntries([...document.querySelectorAll("#sections > details")].filter((each) => !each.hidden).map((each) => [each.querySelector("summary span").textContent, each.open]));

  it("opens Fill and Stroke for a layer that has them, and keeps empty ones folded with their +", () => {
    const { inspector } = setUp();
    inspector.show(rect("a", STROKE));
    expect(open()).toMatchObject({ Fill: true, Stroke: true, Effects: false, Export: false });
    inspector.show(rect("b", { "background-color": "rgba(0, 0, 0, 0)" }));
    expect(open()).toMatchObject({ Fill: false, Stroke: false, Effects: false });
    inspector.show(rect("c", { "box-shadow": "rgba(0, 0, 0, 0.25) 0px 4px 12px 0px" }));
    expect(open()).toMatchObject({ Effects: true });
    expect(document.querySelector('input[aria-label="Shadow"]')).not.toBe(null);
  });

  it("opens a section when any of the layers selected has what's in it", () => {
    // These layers' CSS answers every property; the merge copies only what's listed.
    const merge = window.mergeProperties;
    window.mergeProperties = (list) => ({ ...merge(list), css: list[0].css });
    try {
      const { inspector } = setUp();
      // The first has no stroke; another does.
      inspector.show({ ...rect("a"), others: [rect("b", STROKE), rect("c", STROKE)] });
      expect(open()).toMatchObject({ Stroke: true });
      inspector.show({ ...rect("a"), others: [rect("d")] });
      expect(open()).toMatchObject({ Stroke: false });
    } finally {
      window.mergeProperties = merge;
    }
  });

  it("keeps a section folded by hand for that selection, and opens it again for another", () => {
    const { inspector } = setUp();
    inspector.show(rect("a", STROKE));
    const stroke = () => [...document.querySelectorAll("#sections > details")].find((each) => !each.hidden && each.querySelector("summary span").textContent === "Stroke");
    stroke().querySelector("summary").click();
    stroke().open = false;
    // The same layers again (a property changed): still folded.
    inspector.show(rect("a", { ...STROKE, opacity: "0.5" }));
    expect(stroke().open).toBe(false);
    inspector.show(rect("b", STROKE));
    expect(stroke().open).toBe(true);
  });

  it("adds a soft shadow with Effects' +", () => {
    const { inspector, asked } = setUp();
    inspector.show(rect("a"));
    const effects = [...document.querySelectorAll("#sections > details")].find((each) => !each.hidden && each.querySelector("summary span").textContent === "Effects");
    effects.querySelector("summary .add").click();
    expect(asked.filter((message) => message.type === "style").at(-1).changes).toEqual({ "box-shadow": "0px 4px 12px 0px rgba(0, 0, 0, 0.25)" });
    expect(effects.open).toBe(true);
  });
});

describe("the size fields: W and H with their sizing in them", () => {
  const setUp = () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect() {}, fillRect() {}, getImageData: () => ({ data: [0, 0, 0, 255] }) });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    const asked = [];
    return { inspector: window.createProperties({ ask: (message) => asked.push(message), dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} }), asked };
  };
  // A sketch's frame 660 × 200, hugging: in a Flex row, or in a free frame.
  const frame = ({ flex = true, drawn = "frame", sized = { width: "fit-content", height: "fit-content" }, css = {} } = {}) => ({
    id: "f", tag: "div", label: "Frame 12", words: false, svg: false, text: null, every: null, auto: [], spill: null, changed: [], set: [], fonts: [], colors: [], attributes: {},
    drawn, layout: null, parent: flex ? "flex" : "block", parentDirection: flex ? "row" : "", parentAlign: flex ? "normal" : "",
    sized, size: { width: 660, height: 200 },
    css: new Proxy({ display: "flex", "flex-direction": "row", "flex-grow": "0", "align-self": "auto", width: "660px", height: "200px", "min-width": "auto", "max-width": "none", "box-shadow": "none", "background-image": "none", "text-decoration-line": "none", rotate: "none", translate: "none", scale: "none", ...css }, { get: (values, name) => values[name] ?? "none" }),
  });
  const styles = (asked) => asked.filter((message) => message.type === "style").map((message) => message.changes);
  const size = (axis) => document.querySelector(`.size-field[data-axis="${axis}"]`);
  const menu = () => document.querySelector(".size-menu:not([hidden])");
  const items = () => [...menu().querySelectorAll("[role^=menuitem]")];
  const choose = (label) => items().find((each) => each.textContent.includes(label)).click();
  const typeInto = (input, text) => {
    input.focus();
    input.value = text;
    input.blur();
  };

  it("shows each size with its label, its pixels and how it's sized, the lock beside the pair", () => {
    setUp().inspector.show(frame());
    expect(size("width").querySelector(".pre").textContent).toBe("W");
    expect(size("width").querySelector("input").value).toBe("660");
    expect(size("width").querySelector(".mode").textContent).toBe("Hug");
    expect(size("height").querySelector(".mode").textContent).toBe("Hug");
    expect(size("height").closest(".trail-row").querySelector('[aria-label="Lock aspect ratio"]')).not.toBe(null);
    // The old Fixed / Hug / Fill rows under In its parent don't show (a live page keeps them).
    expect(document.querySelector('[role=group][aria-label="W"]').closest("[hidden]")).not.toBe(null);
  });

  it("keeps Fixed, Hug and Fill under In its parent for a text in a Flex row, which has no W and H fields", () => {
    const { inspector, asked } = setUp();
    inspector.show({ ...frame({ drawn: "text" }), words: true, label: "Text" });
    // The W and H size fields are for frames and shapes.
    expect(!size("width") || Boolean(size("width").closest("[hidden]"))).toBe(true);
    const modes = document.querySelector('[role=group][aria-label="W"]');
    expect(modes.closest("[hidden]")).toBe(null);
    modes.querySelector('[aria-label^="Fill"], [title^="Fill"]').click();
    expect(styles(asked).at(-1)).toMatchObject({ "flex-grow": "1", "flex-basis": "0%", width: null });
  });

  it("opens a menu of the ways to size it, with a check on the one it is and an icon each", () => {
    setUp().inspector.show(frame());
    size("width").querySelector(".mode").click();
    expect(items().map((each) => each.textContent)).toEqual(["Fixed width (660)", "Hug contents", "Fill container", "Add min width…", "Add max width…"]);
    expect(items().filter((each) => each.getAttribute("aria-checked") === "true").map((each) => each.textContent)).toEqual(["Hug contents"]);
    expect(items().every((each) => each.querySelector("svg.icon"))).toBe(true);
    expect(menu().querySelector("hr")).not.toBe(null);
  });

  it("says height for H, and has no Fill outside a Flex frame", () => {
    setUp().inspector.show(frame({ flex: false, sized: { width: "660px", height: "fit-content" } }));
    size("height").querySelector(".mode").click();
    expect(items().map((each) => each.textContent)).toEqual(["Fixed height (200)", "Hug contents", "Add min height…", "Add max height…"]);
    // Height's icons stand upright; width's lie across.
    expect(menu().classList.contains("upright")).toBe(true);
    // The first click closes height's menu, the next opens width's.
    size("width").querySelector(".mode").click();
    if (!menu()) size("width").querySelector(".mode").click();
    expect(menu()?.classList.contains("upright")).toBe(false);
    expect(size("width").querySelector(".mode").textContent).toBe("Fixed");
  });

  it("writes each way of sizing as the classes it's always been", () => {
    const { inspector, asked } = setUp();
    inspector.show(frame());
    for (const label of ["Fixed width", "Fill container", "Hug contents"]) {
      size("width").querySelector(".mode").click();
      choose(label);
    }
    expect(styles(asked)).toEqual([
      { width: "660px", "flex-grow": null, "flex-basis": null },
      { "flex-grow": "1", "flex-basis": "0%", width: null },
      { width: "fit-content", "flex-grow": null, "flex-basis": null },
    ]);
    expect(board.cssOps(["w-[660px]"], { "flex-grow": "1", "flex-basis": "0%", width: null })).toMatchObject({ add: ["grow", "basis-[0%]"], remove: ["w-[660px]"] });
    // In a free frame: a width of its own, or hugging.
    const free = setUp();
    free.inspector.show(frame({ flex: false, sized: { width: "660px", height: "fit-content" } }));
    size("width").querySelector(".mode").click();
    choose("Hug contents");
    expect(styles(free.asked)).toEqual([{ width: "fit-content" }]);
  });

  it("makes a typed number Fixed", () => {
    const { inspector, asked } = setUp();
    inspector.show(frame());
    typeInto(size("width").querySelector("input"), "320");
    expect(styles(asked)).toEqual([{ width: "320px", "flex-grow": null, "flex-basis": null }]);
    const free = setUp();
    free.inspector.show(frame({ flex: false }));
    typeInto(size("height").querySelector("input"), "90");
    expect(styles(free.asked)).toEqual([{ height: "90px" }]);
  });

  it("adds a min or max row when asked, written as min-w and max-w", () => {
    const { inspector, asked } = setUp();
    inspector.show(frame());
    expect(document.querySelector('input[aria-label="Min width"]').closest(".control").hidden || document.querySelector('input[aria-label="Min width"]').closest("[hidden]")).toBeTruthy();
    size("width").querySelector(".mode").click();
    choose("Add min width");
    expect(menu()).toBe(null);
    const min = document.querySelector('input[aria-label="Min width"]');
    expect(min.closest("[hidden]")).toBe(null);
    typeInto(min, "100");
    expect(styles(asked).at(-1)).toEqual({ "min-width": "100px" });
    expect(board.tailwindFor("min-width", "100px")).toBe("min-w-[100px]");
    expect(board.tailwindFor("max-width", "800px")).toBe("max-w-[800px]");
    // One that's set shows without asking.
    setUp().inspector.show(frame({ css: { "max-width": "800px" } }));
    expect(document.querySelector('input[aria-label="Max width"]').closest("[hidden]")).toBe(null);
  });

  it("shows just the pixels for a layer on the board or in a free frame, with min and max under …", () => {
    // A lone rectangle on the board: no Fixed, Hug or Fill there, only its size.
    setUp().inspector.show(frame({ drawn: "rect", flex: false, sized: { width: "200px", height: "202px" }, css: { display: "block" } }));
    expect(size("width").querySelector("input").value).toBe("660");
    expect(size("width").querySelector(".mode").textContent).toBe("");
    expect(size("width").querySelector(".mode").getAttribute("aria-label")).toBe("More width options");
    size("width").querySelector(".mode").click();
    expect(items().map((each) => each.textContent)).toEqual(["Add min width…", "Add max width…"]);
    expect(menu().querySelector("hr")).toBe(null);
    expect(size("width").closest(".trail-row").querySelector('[aria-label="Lock aspect ratio"]')).not.toBe(null);
  });

  it("keeps the sizing for a Flex frame's own size, even on the board", () => {
    // A Flex frame can hug what's in it wherever it is; Fill needs a Flex frame around it.
    setUp().inspector.show(frame({ flex: false, sized: { width: "fit-content", height: "200px" } }));
    expect(size("width").querySelector(".mode").textContent).toBe("Hug");
    size("width").querySelector(".mode").click();
    expect(items().map((each) => each.textContent)).toEqual(["Fixed width (660)", "Hug contents", "Add min width…", "Add max width…"]);
  });

  it("draws the flex directions as two squares with an arrow along the flow", () => {
    setUp().inspector.show(frame());
    const paths = ["Across", "Down", "Across, reversed", "Down, reversed"].map((title) => document.querySelector(`[role=group][aria-label="Direction"] [title="${title}"] path`).getAttribute("d"));
    // Two rounded squares (arcs) and an arrow each, all different.
    for (const d of paths) expect((d.match(/a1 1/g) ?? []).length).toBeGreaterThanOrEqual(8);
    expect(new Set(paths).size).toBe(4);
  });
});

describe("the inspector's one grid of fields and trailing icons", () => {
  const css = readFileSync(`${import.meta.dirname}/properties.css`, "utf8");
  const setUp = () => {
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue({ clearRect() {}, fillRect() {}, getImageData: () => ({ data: [0, 0, 0, 255] }) });
    document.body.innerHTML = `<aside id="properties"><h2 id="what"></h2><button id="undo-all"><span></span>Reset</button>
      <div id="sections"></div></aside><datalist id="fonts"></datalist>
      <div id="picker" hidden><div id="plane"><span></span></div><div id="hue"><span></span></div><div id="alpha"><span></span></div><div id="used"></div></div>`;
    return window.createProperties({ ask: () => {}, dragged: () => {}, panel: document.getElementById("properties"), picker: document.getElementById("picker"), light: () => {} });
  };
  const rect = {
    id: "r", tag: "div", label: "Rectangle 1", words: false, svg: false, parent: "block", text: null, every: null, auto: [], spill: null, changed: [], set: [], fonts: [], colors: [], attributes: {},
    drawn: "rect", layout: null, sized: { width: "200px", height: "202px" }, size: { width: 200, height: 202 },
    css: new Proxy({ display: "block", rotate: "none", translate: "none", scale: "none", opacity: "1", visibility: "visible", "background-color": "rgb(217, 217, 217)", "background-image": "none", "box-shadow": "none", "border-top-style": "solid", "border-top-width": "2px", "border-top-color": "rgb(0, 0, 0)" }, { get: (values, name) => values[name] ?? "0px" }),
  };
  const section = (title) => [...document.querySelectorAll("#sections > details")].find((each) => !each.hidden && each.querySelector("summary span").textContent === title);

  it("gives headers, fields and rows with icons the same tracks: the field, then two icon columns", () => {
    // One template, everywhere: fields, section headers, and the rows that carry icons (subgrids of it).
    expect(css).toMatch(/--tracks: minmax\(0, 1fr\) var\(--icon\) var\(--icon\);/);
    expect(css).toMatch(/\.fields \{[^}]*grid-template-columns: var\(--tracks\);/);
    expect(css).toMatch(/#properties summary \{[^}]*grid-template-columns: var\(--tracks\);/);
    expect(css).toMatch(/grid-template-columns: subgrid;/);
    expect(css).toMatch(/\.trail-2 \{[^}]*grid-column: 2;/);
    expect(css).toMatch(/\.trail-3 \{[^}]*grid-column: 3;/);
  });

  it("stretches a field over the icon columns its row leaves empty", () => {
    // No icon: all three tracks. One icon (last column): the field and the column before it.
    // Two icons: the field's own track only.
    expect(css).toMatch(/\.fields > \* \{ grid-column: 1 \/ -1;/);
    expect(css).toMatch(/\.trail-row > :not\(\.trail-2, \.trail-3\) \{ grid-column: 1 \/ 3;/);
    expect(css).toMatch(/\.trail-row:has\(> \.trail-2\) > :not\(\.trail-2, \.trail-3\) \{ grid-column: 1;/);
    expect(css).toMatch(/\.fields \.control > \.sides > :not\(\.split\) \{ grid-column: 1 \/ 3;/);
  });

  it("puts each row's last icon in the last column and a second one in the column before it", () => {
    setUp().show(rect);
    // Layout: W and H, then the lock in the last column.
    expect(section("Layout").querySelector('.trail-row > .trail-3 [aria-label="Lock aspect ratio"]')).not.toBe(null);
    // Appearance: the eye last; the corner radius's expand button last too.
    expect(section("Appearance").querySelector('.trail-row > .trail-3 [aria-label="Hide"]')).not.toBe(null);
    expect(section("Appearance").querySelector(".sides > .split")).not.toBe(null);
    // Fill: the eye under the header's +, the − under its chevron.
    const fill = section("Fill").querySelector(".fill-row");
    expect(fill.classList.contains("trail-row")).toBe(true);
    expect(fill.querySelector(".trail-2").getAttribute("aria-label")).toBe("Hide fill");
    expect(fill.querySelector(".trail-3").getAttribute("aria-label")).toBe("Remove fill");
    // Stroke: one icon, the −, in the last column.
    const stroke = section("Stroke").querySelector(".fill-row");
    expect(stroke.querySelector(".trail-3").getAttribute("aria-label")).toBe("Remove stroke");
    expect(stroke.querySelector(".trail-2")).toBe(null);
  });
});
