import { describe, expect, it } from "vitest";

import type { ChromeButton } from "../bindings/ChromeButton";
import type { SimulatorDevice } from "../bindings/SimulatorDevice";
import { devicePoint, frameLayout, gestureInput, keyInput } from "./simulatorFrame";

const button = (overrides: Partial<ChromeButton>): ChromeButton => ({
  name: "volume-up",
  title: "Volume Up",
  anchor: "left",
  align: "leading",
  normal: { x: 8, y: 221 },
  rollover: { x: 3, y: 221 },
  image: "data:image/png;base64,",
  imageDown: null,
  width: 16,
  height: 64,
  onTop: false,
  press: null,
  ...overrides,
});

const iPhone = (buttons: ChromeButton[]): SimulatorDevice => ({
  udid: "E1039FEF-E91E-4C49-B9CE-F97853ADC18D",
  name: "iPhone 17 Pro",
  screen: { width: 402, height: 874, scale: 3 },
  chrome: {
    composite: "data:image/png;base64,",
    width: 436,
    height: 908,
    mask: null,
    buttons,
  },
  inputAvailable: true,
  inputInstall: "brew install cameroncooke/axe/axe",
});

describe("frameLayout", () => {
  it("centers the screen in the bezel and leaves room for buttons to slide out", () => {
    const layout = frameLayout(
      iPhone([
        button({}),
        button({
          name: "power",
          anchor: "right",
          normal: { x: -8, y: 262 },
          rollover: { x: -3, y: 262 },
          height: 101,
          press: "lock",
        }),
      ]),
    );
    // Rolled over, a button sticks out 13 points past the bezel.
    expect(layout.bezel).toEqual({ x: 13, y: 0, width: 436, height: 908 });
    expect(layout.width).toBe(436 + 26);
    expect(layout.height).toBe(908);
    expect(layout.screen).toEqual({ x: 13 + 17, y: 17, width: 402, height: 874 });
    const [volume, power] = layout.buttons;
    // Its inner edge is `x` inside the bezel's left edge.
    expect(volume?.normal).toEqual({ x: 13 + 8 - 16, y: 221 });
    expect(volume?.rollover).toEqual({ x: 13 + 3 - 16, y: 221 });
    // On the right, its outer side is `x` from the bezel's right edge.
    expect(power?.normal).toEqual({ x: 13 + 436 - 8, y: 262 });
    expect(power?.rollover).toEqual({ x: 13 + 436 - 3, y: 262 });
  });

  it("measures trailing and centered buttons from their end of the edge", () => {
    const layout = frameLayout(
      iPhone([
        button({ align: "trailing", normal: { x: 8, y: 100 }, rollover: { x: 8, y: 100 } }),
        button({
          anchor: "top",
          align: "center",
          normal: { x: 10, y: 8 },
          rollover: { x: 10, y: 8 },
          width: 64,
          height: 16,
        }),
      ]),
    );
    const [trailing, top] = layout.buttons;
    expect(trailing?.normal.y).toBe(layout.bezel.y + 908 - 100 - 64);
    expect(top?.normal).toEqual({
      x: layout.bezel.x + 436 / 2 + 10 - 32,
      y: layout.bezel.y + 8 - 16,
    });
  });

  it("draws a plain frame around the screen without chrome", () => {
    const layout = frameLayout({ ...iPhone([]), chrome: null });
    expect(layout.buttons).toEqual([]);
    expect(layout.screen.width).toBe(402);
    expect(layout.bezel.width).toBe(402 + 2 * layout.screen.x);
    expect(layout.width).toBe(layout.bezel.width);
    expect(layout.radius).toBeGreaterThan(0);
  });
});

describe("devicePoint", () => {
  const screen = { left: 100, top: 50, width: 201, height: 437 };
  it("maps a point on the drawn screen to device points, at any zoom", () => {
    expect(devicePoint({ x: 100, y: 50 }, screen, { width: 402, height: 874 })).toEqual({
      x: 0,
      y: 0,
    });
    expect(devicePoint({ x: 200.5, y: 268.5 }, screen, { width: 402, height: 874 })).toEqual({
      x: 201,
      y: 437,
    });
  });
  it("keeps points on the screen", () => {
    expect(devicePoint({ x: 0, y: 900 }, screen, { width: 402, height: 874 })).toEqual({
      x: 0,
      y: 874,
    });
  });
});

describe("gestureInput", () => {
  it("is a tap when the pointer barely moves", () => {
    expect(gestureInput({ x: 10, y: 10 }, { x: 12, y: 11 }, 120)).toEqual({
      kind: "tap",
      x: 10,
      y: 10,
    });
  });
  it("is a long press when held still", () => {
    expect(gestureInput({ x: 10, y: 10 }, { x: 11, y: 10 }, 900)).toEqual({
      kind: "long_press",
      x: 10,
      y: 10,
      millis: 900,
    });
  });
  it("is a swipe when it moves", () => {
    expect(gestureInput({ x: 200, y: 700 }, { x: 200, y: 200 }, 300)).toEqual({
      kind: "swipe",
      fromX: 200,
      fromY: 700,
      toX: 200,
      toY: 200,
    });
  });
});

describe("keyInput", () => {
  const key = (key: string, extra: Partial<KeyboardEventInit> = {}) => ({
    key,
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    ...extra,
  });
  it("types characters and presses named keys", () => {
    expect(keyInput(key("a"))).toEqual({ kind: "type", text: "a" });
    expect(keyInput(key("Enter"))).toEqual({ kind: "key", keycode: 40 });
    expect(keyInput(key("Backspace"))).toEqual({ kind: "key", keycode: 42 });
    expect(keyInput(key("ArrowUp"))).toEqual({ kind: "key", keycode: 82 });
  });
  it("leaves shortcuts to the app", () => {
    expect(keyInput(key("c", { metaKey: true }))).toBeNull();
    expect(keyInput(key("Shift"))).toBeNull();
  });
});
