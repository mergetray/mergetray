// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vitest";
import { PREVIEW_FADE, fadingEdges, overlapsAny, rgbOf } from "./previewBounds";

describe("fadingEdges", () => {
  afterEach(() => {
    document.body.replaceChildren();
  });

  function fading(layout: { left: number; top: number; width: number; height: number }) {
    const element = document.createElement("div");
    element.setAttribute(PREVIEW_FADE, "");
    for (const [name, value] of [
      ["offsetLeft", layout.left],
      ["offsetTop", layout.top],
      ["offsetWidth", layout.width],
      ["offsetHeight", layout.height],
    ] as const)
      Object.defineProperty(element, name, { configurable: true, value });
    document.body.appendChild(element);
    return element;
  }

  it("measures the layout box, not the transformed one", () => {
    const flyout = fading({ left: 900, top: 400, width: 400, height: 500 });
    // Mid-poof: scaled to 60% toward the button.
    flyout.getBoundingClientRect = () => new DOMRect(1060, 600, 240, 300);
    expect(fadingEdges(document)).toEqual([{ left: 900, top: 400, right: 1300, bottom: 900 }]);
  });

  it("places an overlay positioned inside another one in the viewport", () => {
    const flyout = fading({ left: 900, top: 400, width: 400, height: 500 });
    const controls = fading({ left: 0, top: 520, width: 330, height: 32 });
    flyout.appendChild(controls);
    Object.defineProperty(controls, "offsetParent", { configurable: true, value: flyout });
    expect(fadingEdges(document)).toEqual([
      { left: 900, top: 400, right: 1300, bottom: 900 },
      { left: 900, top: 920, right: 1230, bottom: 952 },
    ]);
  });

  it("skips elements with no box, like hidden ones", () => {
    fading({ left: 0, top: 0, width: 0, height: 0 });
    fading({ left: 10, top: 20, width: 60, height: 60 });
    expect(fadingEdges(document)).toEqual([{ left: 10, top: 20, right: 70, bottom: 80 }]);
  });

  it("ignores elements that aren't marked", () => {
    document.body.appendChild(document.createElement("div"));
    expect(fadingEdges(document)).toEqual([]);
  });
});

describe("overlapsAny", () => {
  const box = { left: 100, top: 50, width: 1000, height: 800 };

  it("is false when nothing overlaps the box", () => {
    expect(overlapsAny(box, [])).toBe(false);
    expect(overlapsAny(box, [{ left: 0, top: 0, right: 90, bottom: 900 }])).toBe(false);
    // Touching an edge isn't covering it.
    expect(overlapsAny(box, [{ left: 1100, top: 50, right: 1200, bottom: 850 }])).toBe(false);
  });

  it("is true when any element overlaps the box, even a corner", () => {
    expect(
      overlapsAny(box, [
        { left: 0, top: 0, right: 90, bottom: 900 },
        { left: 1050, top: 800, right: 1400, bottom: 900 },
      ]),
    ).toBe(true);
    // A dialog's backdrop covers the whole window.
    expect(overlapsAny(box, [{ left: 0, top: 0, right: 2000, bottom: 2000 }])).toBe(true);
  });
});

describe("rgbOf", () => {
  it("reads computed colours", () => {
    expect(rgbOf("rgb(20, 20, 22)")).toEqual({ red: 20, green: 20, blue: 22 });
    expect(rgbOf("rgba(255, 255, 255, 0.5)")).toEqual({ red: 255, green: 255, blue: 255 });
    expect(rgbOf("rgb(1 2 3)")).toEqual({ red: 1, green: 2, blue: 3 });
  });

  it("is null for anything else", () => {
    expect(rgbOf("transparent")).toBeNull();
    expect(rgbOf("rgba(0, 0, 0, 0)")).toBeNull();
    expect(rgbOf("#ffffff")).toBeNull();
    expect(rgbOf("rgb(300, 0, 0)")).toBeNull();
  });
});
