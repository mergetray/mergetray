// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vitest";
import "./eyedropper.js";

const E = window.mergetrayEyedropper;
// A 20 × 20 snapshot (a 10 × 10 page at 2×): each pixel's red is its x, green its y, blue 217.
const image = (() => {
  const width = 20;
  const height = 20;
  const data = new Uint8ClampedArray(width * height * 4);
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++) data.set([x, y, 217, 255], (y * width + x) * 4);
  return { width, height, data };
})();

describe("the eyedropper's loupe", () => {
  it("finds the device pixel under a point, at the snapshot's scale", () => {
    expect(E.devicePixel(5, 5, 2)).toEqual({ x: 10, y: 10 });
    expect(E.devicePixel(5.4, 0.6, 2)).toEqual({ x: 10, y: 1 });
    expect(E.devicePixel(3, 4, 1)).toEqual({ x: 3, y: 4 });
  });

  it("shows a grid of pixels centered on that one, with nothing past the edges", () => {
    const rows = E.grid(image, 10, 10, 11);
    expect(rows).toHaveLength(11);
    expect(rows[5][5]).toEqual([10, 10, 217]);
    expect(rows[0][0]).toEqual([5, 5, 217]);
    expect(rows[10][10]).toEqual([15, 15, 217]);
    // At the corner, what's outside the snapshot is empty.
    const corner = E.grid(image, 0, 0, 3);
    expect(corner[0]).toEqual([null, null, null]);
    expect(corner[1]).toEqual([null, [0, 0, 217], [1, 0, 217]]);
  });

  it("says the color as RGB, with its hex", () => {
    expect(E.rgbText([217, 217, 217])).toBe("RGB 217 217 217");
    expect(E.hexOf([217, 217, 217])).toBe("#D9D9D9");
    expect(E.hexOf([0, 10, 255])).toBe("#000AFF");
  });

  it("picks the pixel clicked, nudged a pixel with the arrows, from a snapshot", async () => {
    vi.stubGlobal("innerWidth", 10);
    const picking = E.pick({ snapshot: async () => image });
    await new Promise((resolve) => setTimeout(resolve, 0));
    const cover = document.querySelector(".eyedropper-cover");
    expect(cover).not.toBe(null);
    cover.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: 5, clientY: 5 }));
    const loupe = document.querySelector(".eyedropper-loupe");
    expect(loupe.querySelector(".value").textContent).toBe("RGB 10 10 217");
    expect(loupe.title).toBe("#0A0AD9");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true }));
    expect(loupe.querySelector(".value").textContent).toBe("RGB 11 10 217");
    cover.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, clientX: 5, clientY: 5, button: 0 }));
    // The click commits where the loupe is (the nudge counts until the pointer moves again).
    await expect(picking).resolves.toBe("#0B0AD9");
    expect(document.querySelector(".eyedropper-cover")).toBe(null);
    vi.unstubAllGlobals();
  });

  it("picks nothing with Esc", async () => {
    const picking = E.pick({ snapshot: async () => image });
    await new Promise((resolve) => setTimeout(resolve, 0));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    await expect(picking).resolves.toBe(null);
    expect(document.querySelector(".eyedropper-loupe")).toBe(null);
  });
});
