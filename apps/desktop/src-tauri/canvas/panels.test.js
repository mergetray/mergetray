import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import "./panels.js";

describe("the canvas's side panels and the Tools button", () => {
  it("starts with them open, with nothing selected", () => {
    expect(globalThis.createPanels().shown()).toBe(true);
  });

  it("hides them both with Tools, and shows them again", () => {
    const panels = globalThis.createPanels();
    panels.toggle();
    expect(panels.shown()).toBe(false);
    panels.toggle();
    expect(panels.shown()).toBe(true);
  });

  it("keeps them closed once the person closes them, even when something is selected", () => {
    const panels = globalThis.createPanels();
    panels.toggle();
    panels.selected();
    expect(panels.shown()).toBe(false);
  });
});

describe("where the page's frame goes between the panels", () => {
  const box = (shown) => globalThis.responsiveFrame({ width: 1400, height: 820, gutter: 12, ...shown });

  // Responsive is a real viewport: as wide as the room between the panels,
  // its edges a gutter from theirs, at 100%.
  it("fills the room between both panels, a gutter from each", () => {
    expect(box({ left: 284, right: 300 })).toEqual({ x: 296, y: 0, width: 1400 - 296 - 312, height: 820 });
  });

  it("reaches the window's edge on a side without a panel", () => {
    expect(box({ left: 284, right: 0 })).toEqual({ x: 296, y: 0, width: 1104, height: 820 });
    expect(box({ left: 0, right: 300 })).toEqual({ x: 0, y: 0, width: 1088, height: 820 });
    expect(box({ left: 0, right: 0 })).toEqual({ x: 0, y: 0, width: 1400, height: 820 });
  });

  it("never goes below nothing in a window too narrow for it", () => {
    expect(box({ width: 500, left: 284, right: 300 }).width).toBe(0);
  });

  const fitted = (shown) => globalThis.fittedFrame({ width: 1400, height: 820, ...shown });

  // A device's size is its own: shrunk only to fit, and centered in the room between the panels.
  it("centers a fixed size between the panels at 100% when it fits", () => {
    const at = fitted({ left: 284, right: 300, frame: [390, 600] });
    expect(at.zoom).toBe(1);
    expect(at.x).toBe(284 + (1400 - 284 - 300 - 390) / 2);
    expect(at.x + 390 / 2).toBe(284 + (1400 - 284 - 300) / 2);
    expect(at.y).toBe((820 - 600) / 2);
  });

  it("shrinks one too big for the room, and still centers it between the panels", () => {
    const at = fitted({ left: 284, right: 300, frame: [1440, 900] });
    expect(at.zoom).toBeCloseTo(Math.min((1400 - 284 - 300 - 64) / 1440, (820 - 128) / 900));
    expect(at.x + (1440 * at.zoom) / 2).toBeCloseTo(284 + (1400 - 284 - 300) / 2);
  });
});

describe("a layer row's actions", () => {
  const actions = (row) => globalThis.layerActions(row);

  it("offers to hide and lock a layer that's showing and free", () => {
    expect(actions({ hidden: false, locked: false })).toEqual([
      { view: "locked", on: false, label: "Lock", pinned: false },
      { view: "hidden", on: false, label: "Hide", pinned: false },
    ]);
  });

  it("offers to show and unlock one that's hidden and locked, and keeps those showing", () => {
    expect(actions({ hidden: true, locked: true })).toEqual([
      { view: "locked", on: true, label: "Unlock", pinned: true },
      { view: "hidden", on: true, label: "Show", pinned: true },
    ]);
  });

  it("treats a row with neither said as showing and free", () => {
    expect(actions({}).map((each) => each.on)).toEqual([false, false]);
  });
});

describe("how tall the canvas tells a page it is", () => {
  const pinned = (shown) => globalThis.pinnedHeight(shown);

  it("pins a page to its screen's height only when showing the whole page", () => {
    expect(pinned({ full: true, component: null, screen: 1117 })).toBe(1117);
    expect(pinned({ full: false, component: null, screen: 1117 })).toBe(0);
  });

  // A component's frame is its own size. Pinned to a screen's height, a page
  // that centers it in a full-height main puts it below the frame.
  it("never pins a component's frame, whatever the page setting", () => {
    expect(pinned({ full: true, component: "Label", screen: 1117 })).toBe(0);
    expect(pinned({ full: false, component: "Label", screen: 1117 })).toBe(0);
  });
});

describe("selection belongs to Inspect", () => {
  const page = readFileSync(new URL("./canvas.html", import.meta.url), "utf8");

  it("selects a component's root on load only with Inspect", () => {
    expect(globalThis.selectsOnLoad({ tool: "inspect", component: "Label" })).toBe(true);
    expect(globalThis.selectsOnLoad({ tool: "navigate", component: "Label" })).toBe(false);
    expect(globalThis.selectsOnLoad({ tool: "hand", component: "Label" })).toBe(false);
    // A page is never selected on its own.
    expect(globalThis.selectsOnLoad({ tool: "inspect", component: null })).toBe(false);
  });

  it("keeps a selection only while Inspect is the tool", () => {
    expect(globalThis.keepsSelection("inspect")).toBe(true);
    expect(globalThis.keepsSelection("navigate")).toBe(false);
    expect(globalThis.keepsSelection("hand")).toBe(false);
  });

  // Navigate is a page as in a browser: the frame gets no outline for having the page.
  it("draws no outline on the frame for Navigate", () => {
    expect(page).not.toMatch(/#frame\.active::after\s*\{[^}]*outline:[^}]*var\(--on\)/);
  });

  it("selects on load and on switching tools only by asking these", () => {
    expect(page).toMatch(/selectsOnLoad\(\{ tool, component \}\)\)\s*selectComponent\(\)/);
    expect(page).toMatch(/keepsSelection\(tool\)/);
  });
});

describe("the frame's backdrop before its page paints", () => {
  const page = readFileSync(new URL("./canvas.html", import.meta.url), "utf8");
  const rule = (selector) => page.match(new RegExp(`\\n\\s*${selector.replace(/[.#()]/g, "\\$&")}\\s*\\{([^}]*)\\}`))?.[1] ?? "";

  // White behind a loaded page without a background of its own, as in a browser.
  it("is white under a page once it's there", () => {
    expect(rule("#frame")).toMatch(/background: #fff/);
  });

  // The canvas's own surface while the page is on its way: dark in dark mode,
  // and a component's own scheme when it has one, so nothing flashes white.
  it("is the canvas's surface while the page is on its way", () => {
    expect(rule("#frame.waiting")).toMatch(/background: var\(--panel\)/);
  });

  // An empty frame is a light document. Matching it until the first page is
  // there keeps it see-through instead of an opaque white when the canvas is dark.
  it("keeps the frame's own document see-through in a dark canvas until the first page", () => {
    expect(page).toMatch(/<div id="frame" class="blank">/);
    expect(rule("#frame.blank #page")).toMatch(/color-scheme: light/);
  });

  // A later page loads while the one before it is still on screen, so that one
  // keeps its scheme rather than switching to light for the wait.
  it("doesn't force light on a page that's showing while the next one loads", () => {
    expect(rule("#frame.waiting #page")).toBe("");
    expect(page).not.toMatch(/classList\.add\("blank"\)/);
  });

  // Once it's there, the page prefers what the canvas does (the Mac's setting,
  // or a component's Dark or Light), so a dark page isn't shown in its light styles.
  it("leaves a loaded page the canvas's scheme", () => {
    expect(rule("#page")).not.toMatch(/color-scheme/);
    expect(rule("iframe")).not.toMatch(/color-scheme/);
    expect(rule("#frame")).not.toMatch(/color-scheme/);
    const schemed = [...page.matchAll(/\n\s*([^{}\n]+)\{[^}]*color-scheme/g)].map(([, selector]) => selector.trim());
    expect(schemed.filter((selector) => /#page|iframe|#frame/.test(selector))).toEqual(["#frame.blank #page"]);
  });

  it("waits from each opening until the page says it's ready, or loads", () => {
    expect(page).toMatch(/async function open\(retry = false\) \{[\s\S]{0,200}frame\.classList\.add\("waiting"\)/);
    expect(page).toMatch(/data\.type === "ready"\) \{[\s\S]{0,120}frame\.classList\.remove\("waiting", "blank"\)/);
    expect(page).toMatch(/page\.addEventListener\("load", \(\) => \{[\s\S]{0,300}frame\.classList\.remove\("waiting", "blank"\)/);
  });

  // The empty document the frame starts with can load before anything is asked of it.
  it("doesn't count the frame's starting empty document as a page", () => {
    expect(page).toMatch(/page\.addEventListener\("load", \(\) => \{[\s\S]{0,200}if \(!page\.getAttribute\("src"\)\) return;/);
  });
});

describe("zooming with the wheel, in every tool", () => {
  const zoom = (event) => globalThis.wheelZoom({ deltaMode: 0, ctrlKey: false, metaKey: false, zoom: 1, ...event });

  // A trackpad pinch comes as a wheel with Control, fine-grained.
  it("zooms with Control (and a pinch) around the cursor's spot", () => {
    expect(zoom({ ctrlKey: true, deltaY: -10 })).toBeCloseTo(Math.exp(0.1));
    expect(zoom({ ctrlKey: true, deltaY: 10, zoom: 2 })).toBeCloseTo(2 * Math.exp(-0.1));
  });

  // A mouse's wheel with Command, in bigger steps, so slower per step.
  it("zooms with Command at a mouse wheel's pace", () => {
    expect(zoom({ metaKey: true, deltaY: -100 })).toBeCloseTo(Math.exp(0.3));
    // A wheel that counts in lines.
    expect(zoom({ metaKey: true, deltaY: -1, deltaMode: 1 })).toBeCloseTo(Math.exp(16 * 0.003));
  });

  it("leaves a plain scroll to the page", () => {
    expect(zoom({ deltaY: 40 })).toBe(null);
    expect(zoom({ shiftKey: true, deltaY: 40 })).toBe(null);
  });
});

describe("a zoom gesture over the page in Navigate", () => {
  const helper = readFileSync(new URL("./helper.js", import.meta.url), "utf8");
  const page = readFileSync(new URL("./canvas.html", import.meta.url), "utf8");

  // In Navigate the page has the mouse, so its helper hands the canvas what's
  // the canvas's: Control or Command with the wheel, and a pinch.
  it("goes to the canvas, and not to the page", () => {
    expect(helper).toMatch(/if \(event\.ctrlKey \|\| event\.metaKey\) \{\s*event\.preventDefault\(\);[\s\S]{0,400}?tell\(\{ type: "wheel-zoom"/);
    for (const type of ["gesturestart", "gesturechange"]) {
      expect(helper).toMatch(new RegExp(`"${type}"[\\s\\S]{0,160}preventDefault\\(\\)[\\s\\S]{0,120}tell\\(\\{ type: "pinch"`));
    }
  });

  it("zooms the canvas the same way its own wheel does", () => {
    expect(page).toMatch(/data\.type === "wheel-zoom"[\s\S]{0,1200}?wheelZoom\(/);
    expect(page).toMatch(/const next = wheelZoom\(\{[^}]*zoom: view\.zoom \}\);/);
    expect(page).toMatch(/data\.type === "pinch"/);
  });
});

describe("fitting a selection in view", () => {
  // A 1400 × 820 window, panels taking 284 on the left and 300 on the right;
  // the frame's name above (56) and the bar below (88) aren't room either.
  const area = { window: [1400, 820], left: 284, right: 300, top: 56, bottom: 88 };
  const fit = (shown) => globalThis.selectionView({ frame: [1280, 2000], padding: 48, most: 2, ...area, ...shown });
  const room = { x0: 284, x1: 1400 - 300, y0: 56, y1: 820 - 88 };
  const onScreen = ({ x, y, zoom }, box) => ({
    left: x + box.x * zoom,
    right: x + (box.x + box.width) * zoom,
    top: y + box.y * zoom,
    bottom: y + (box.y + box.height) * zoom,
  });

  it("centers the selection in the room between the panels", () => {
    const box = { x: 100, y: 300, width: 400, height: 200 };
    const at = onScreen(fit({ box }), box);
    expect((at.left + at.right) / 2).toBeCloseTo((room.x0 + room.x1) / 2);
    expect((at.top + at.bottom) / 2).toBeCloseTo((room.y0 + room.y1) / 2);
  });

  it("leaves the padding round it on the side that fits tightest", () => {
    const box = { x: 0, y: 0, width: 1200, height: 100 };
    const at = onScreen(fit({ box }), box);
    expect(at.left - room.x0).toBeCloseTo(48);
    expect(room.x1 - at.right).toBeCloseTo(48);
    expect(at.top).toBeGreaterThan(room.y0 + 48);
  });

  it("doesn't zoom a tiny element past the cap", () => {
    const view = fit({ box: { x: 10, y: 10, width: 12, height: 12 } });
    expect(view.zoom).toBe(2);
    expect(globalThis.selectionView({ ...area, frame: [1280, 2000], padding: 40, most: 4, box: { x: 10, y: 10, width: 12, height: 12 } }).zoom).toBe(4);
  });

  it("fits only the part the frame shows, and nothing outside it", () => {
    const cut = fit({ frame: [1280, 832], box: { x: 0, y: 700, width: 600, height: 400 } });
    const at = onScreen(cut, { x: 0, y: 700, width: 600, height: 132 });
    expect((at.top + at.bottom) / 2).toBeCloseTo((room.y0 + room.y1) / 2);
    expect(fit({ frame: [1280, 832], box: { x: 0, y: 900, width: 100, height: 100 } })).toBe(null);
  });

  it("follows the panels: without them, the whole window is the room", () => {
    const box = { x: 100, y: 100, width: 300, height: 300 };
    const at = onScreen(globalThis.selectionView({ ...area, left: 0, right: 0, frame: [1280, 2000], padding: 48, most: 2, box }), box);
    expect((at.left + at.right) / 2).toBeCloseTo(700);
  });
});

describe("Zoom to selection", () => {
  const page = readFileSync(new URL("./canvas.html", import.meta.url), "utf8");

  it("is a checkable item in the zoom menu, kept across sessions", () => {
    expect(page).toMatch(/<button type="button" role="menuitemcheckbox" data-zoom="follow"[^>]*>[\s\S]{0,200}Zoom to selection/);
    expect(page).toMatch(/localStorage\.setItem\(FOLLOW, /);
  });

  // Only a new selection moves the view, only with Inspect, and only when on.
  it("follows a new selection with Inspect when it's on, and otherwise only reveals it", () => {
    expect(page).toMatch(/if \(following\(\)\) followSelection\(\);\s*else reveal\(data\.box\);/);
    expect(page).toMatch(/const following = \(\) =>\s*followsSelection && tool === "inspect"/);
  });
});

describe("a page that reloads while a sketch has the panels", () => {
  const page = readFileSync(new URL("./canvas.html", import.meta.url), "utf8");

  // Its setup (height, scheme, Inspect's state, code) waits for the sketch to close.
  it("gets the setup a new page gets once the sketch closes", () => {
    expect(page).toMatch(/if \(board && data\.type === "ready"\) \{[\s\S]{0,300}readyWhileBoard = true;[\s\S]{0,40}return;/);
    expect(page).toMatch(/if \(data\.type === "ready"\) pageReady\(\);/);
    expect(page).toMatch(/function pageReady\(\) \{[\s\S]{0,600}tellFull\(\);[\s\S]{0,80}ask\(\{ type: "scheme", dark \}\)/);
    expect(page).toMatch(/if \(!frame\) \{[\s\S]{0,200}if \(readyWhileBoard\) \{\s*readyWhileBoard = false;\s*pageReady\(\);/);
  });
});
