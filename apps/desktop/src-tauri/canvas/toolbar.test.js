// @vitest-environment happy-dom
import { beforeEach, describe, expect, it } from "vitest";
import "./toolbar.js";

// A sketch's tools, as sketches.js gives them: groups, each with a ▾ when it has more than one.
const groups = [
  { name: "Move", tools: [{ id: "move", name: "Move", key: "V" }, { id: "hand", name: "Hand", key: "H" }] },
  { name: "Frame", tools: [{ id: "frame", name: "Frame", key: "F" }] },
  {
    name: "Shapes",
    tools: [
      { id: "rect", name: "Rectangle", key: "R" },
      { id: "line", name: "Line", key: "L" },
      { id: "arrow", name: "Arrow", key: "⇧L", disabled: "Not in sketches yet" },
      { id: "ellipse", name: "Ellipse", key: "O" },
      { id: "polygon", name: "Polygon" },
      { id: "star", name: "Star" },
      { id: "image", name: "Image/video…", key: "⇧⌘K", disabled: "Not in sketches yet" },
    ],
  },
  { name: "Text", tools: [{ id: "text", name: "Text", key: "T" }] },
];

let tool = "move";
let picked = [];
let bar = null;
const main = (group) => bar.element.querySelector(`[data-group="${group}"] .tool-main`);
const more = (group) => bar.element.querySelector(`[data-group="${group}"] .tool-more`);
const menu = () => document.querySelector(".tool-menu:not([hidden])");
const choose = (id) => menu().querySelector(`[data-tool="${id}"]`).click();

beforeEach(() => {
  document.body.innerHTML = "";
  tool = "move";
  picked = [];
  bar = window.createToolbar({ label: "Sketch tools", groups, current: () => tool, pick: (id) => picked.push(id) });
  document.body.append(bar.element);
  bar.update();
});

describe("the tool bar", () => {
  it("shows one button a group, with a ▾ only for a group of several, and the tool in use filled", () => {
    expect([...bar.element.querySelectorAll(".tool-group")].map((each) => each.dataset.group)).toEqual(["Move", "Frame", "Shapes", "Text"]);
    expect([...bar.element.querySelectorAll(".tool-main")].map((each) => each.dataset.tool)).toEqual(["move", "frame", "rect", "text"]);
    expect([...bar.element.querySelectorAll(".tool-more")].map((each) => each.closest(".tool-group").dataset.group)).toEqual(["Move", "Shapes"]);
    expect(main("Move").getAttribute("aria-pressed")).toBe("true");
    expect(main("Shapes").getAttribute("aria-pressed")).toBe("false");
    expect(main("Frame").title).toBe("Frame (F)");
  });

  it("lists a group's tools in its menu, each with its icon and shortcut, a check on the one showing, and those not ready off", () => {
    more("Shapes").click();
    const items = [...menu().querySelectorAll("[role=menuitemradio]")];
    expect(items.map((each) => [each.querySelector("span").textContent, each.querySelector("kbd")?.textContent ?? ""])).toEqual([
      ["Rectangle", "R"],
      ["Line", "L"],
      ["Arrow", "⇧L"],
      ["Ellipse", "O"],
      ["Polygon", ""],
      ["Star", ""],
      ["Image/video…", "⇧⌘K"],
    ]);
    expect(items.every((each) => each.querySelector("svg.icon"))).toBe(true);
    expect(items.filter((each) => each.getAttribute("aria-checked") === "true").map((each) => each.dataset.tool)).toEqual(["rect"]);
    expect(items.filter((each) => each.disabled).map((each) => each.dataset.tool)).toEqual(["arrow", "image"]);
    // One that's off does nothing.
    choose("arrow");
    expect(picked).toEqual([]);
  });

  it("picks from the menu, and the group's button keeps the last shape used", () => {
    more("Shapes").click();
    choose("ellipse");
    expect(picked).toEqual(["ellipse"]);
    expect(menu()).toBe(null);
    tool = "ellipse";
    bar.update();
    expect(main("Shapes").dataset.tool).toBe("ellipse");
    expect(main("Shapes").getAttribute("aria-pressed")).toBe("true");
    // Back to Move: the shapes button still shows the ellipse, and picks it again.
    tool = "move";
    bar.update();
    expect(main("Shapes").dataset.tool).toBe("ellipse");
    expect(main("Shapes").getAttribute("aria-pressed")).toBe("false");
    main("Shapes").click();
    expect(picked).toEqual(["ellipse", "ellipse"]);
  });

  it("switches Move and Hand in the same control", () => {
    more("Move").click();
    expect([...menu().querySelectorAll("[data-tool]")].map((each) => each.dataset.tool)).toEqual(["move", "hand"]);
    choose("hand");
    tool = "hand";
    bar.update();
    expect(main("Move").dataset.tool).toBe("hand");
    expect(main("Move").getAttribute("aria-pressed")).toBe("true");
  });

  it("finds a tool by its shortcut, with its modifiers, and not one that's off", () => {
    expect(bar.toolFor({ key: "l" })).toBe("line");
    expect(bar.toolFor({ key: "L", shiftKey: true })).toBe(null);
    expect(bar.toolFor({ key: "r" })).toBe("rect");
    expect(bar.toolFor({ key: "h" })).toBe("hand");
    expect(bar.toolFor({ key: "k", shiftKey: true, metaKey: true })).toBe(null);
    expect(bar.toolFor({ key: "r", metaKey: true })).toBe(null);
    expect(bar.toolFor({ key: "x" })).toBe(null);
  });

  it("closes its menu with Escape or a click elsewhere", () => {
    more("Shapes").click();
    expect(bar.isOpen()).toBe(true);
    menu().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    expect(menu()).toBe(null);
    more("Shapes").click();
    document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    expect(bar.isOpen()).toBe(false);
  });
});
