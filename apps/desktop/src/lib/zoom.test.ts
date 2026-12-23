import { describe, expect, it } from "vitest";
import { parseAppZoom, zoomStepForKey } from "./zoom";

describe("parseAppZoom", () => {
  it("reads the level Rust set before the page ran", () => {
    expect(parseAppZoom("1.25")).toBe(1.25);
    expect(parseAppZoom(" 0.75")).toBe(0.75);
  });

  it("is actual size when unset or unusable", () => {
    expect(parseAppZoom("")).toBe(1);
    expect(parseAppZoom("big")).toBe(1);
    expect(parseAppZoom("0")).toBe(1);
    expect(parseAppZoom("-2")).toBe(1);
  });
});

const press = (
  key: string,
  mods: Partial<Record<"metaKey" | "ctrlKey" | "altKey", boolean>> = {},
) => ({
  key,
  metaKey: false,
  ctrlKey: false,
  altKey: false,
  ...mods,
});

describe("zoomStepForKey", () => {
  it("zooms in on ⌘+, which the View menu can't bind", () => {
    expect(zoomStepForKey(press("+", { metaKey: true }))).toBe("in");
  });

  it("leaves the menu's own shortcuts to the menu", () => {
    expect(zoomStepForKey(press("=", { metaKey: true }))).toBeNull();
    expect(zoomStepForKey(press("-", { metaKey: true }))).toBeNull();
    expect(zoomStepForKey(press("0", { metaKey: true }))).toBeNull();
  });

  it("ignores + without ⌘, or with other modifiers", () => {
    expect(zoomStepForKey(press("+"))).toBeNull();
    expect(zoomStepForKey(press("+", { metaKey: true, ctrlKey: true }))).toBeNull();
    expect(zoomStepForKey(press("+", { metaKey: true, altKey: true }))).toBeNull();
  });
});
