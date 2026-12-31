// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from "vitest";
import "./properties.js";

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
