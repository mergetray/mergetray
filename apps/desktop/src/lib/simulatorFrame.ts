import type { ChromeButton } from "../bindings/ChromeButton";
import type { SimulatorDevice } from "../bindings/SimulatorDevice";
import type { SimulatorInput } from "../bindings/SimulatorInput";

export interface Point {
  x: number;
  y: number;
}

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** A bezel button, placed in the frame. */
export interface PlacedButton {
  button: ChromeButton;
  /** Its top left at rest, and while the pointer is over it. */
  normal: Point;
  rollover: Point;
}

/** Where everything in a device frame goes, in device points. */
export interface FrameLayout {
  /** The whole frame, with room for buttons that slide out. */
  width: number;
  height: number;
  bezel: Rect;
  screen: Rect;
  /** The screen's corner radius, for when there's no mask from Xcode. */
  radius: number;
  buttons: PlacedButton[];
}

/** The bezel drawn around a screen when Xcode has none for the device. */
const PLAIN_BEZEL = 14;

/** Where a device frame's bezel, screen, and buttons go. */
export function frameLayout(device: SimulatorDevice): FrameLayout {
  const { screen } = device;
  // Modern iPhones and iPads round their screens at about this share of the width.
  const radius = Math.round(screen.width * 0.137);
  const chrome = device.chrome;
  if (chrome === null) {
    const bezel = {
      x: 0,
      y: 0,
      width: screen.width + 2 * PLAIN_BEZEL,
      height: screen.height + 2 * PLAIN_BEZEL,
    };
    return {
      width: bezel.width,
      height: bezel.height,
      bezel,
      screen: { x: PLAIN_BEZEL, y: PLAIN_BEZEL, width: screen.width, height: screen.height },
      radius,
      buttons: [],
    };
  }
  // How far buttons stick out past each side, at rest or rolled over.
  let side = 0;
  let end = 0;
  for (const button of chrome.buttons) {
    for (const offset of [button.normal, button.rollover]) {
      if (button.anchor === "left") side = Math.max(side, button.width - offset.x);
      else if (button.anchor === "right") side = Math.max(side, button.width + offset.x);
      else if (button.anchor === "top") end = Math.max(end, button.height - offset.y);
      else if (button.anchor === "bottom") end = Math.max(end, button.height + offset.y);
    }
  }
  const bezel = { x: side, y: end, width: chrome.width, height: chrome.height };
  const place = (button: ChromeButton, offset: Point): Point => {
    const along = (start: number, length: number, at: number, size: number) =>
      button.align === "trailing"
        ? start + length - at - size
        : button.align === "center"
          ? start + length / 2 + at - size / 2
          : start + at;
    switch (button.anchor) {
      case "right":
        return {
          x: bezel.x + bezel.width + offset.x,
          y: along(bezel.y, bezel.height, offset.y, button.height),
        };
      case "top":
        return {
          x: along(bezel.x, bezel.width, offset.x, button.width),
          y: bezel.y + offset.y - button.height,
        };
      case "bottom":
        return {
          x: along(bezel.x, bezel.width, offset.x, button.width),
          y: bezel.y + bezel.height + offset.y,
        };
      default:
        return {
          x: bezel.x + offset.x - button.width,
          y: along(bezel.y, bezel.height, offset.y, button.height),
        };
    }
  };
  return {
    width: bezel.width + 2 * side,
    height: bezel.height + 2 * end,
    bezel,
    screen: {
      x: bezel.x + (bezel.width - screen.width) / 2,
      y: bezel.y + (bezel.height - screen.height) / 2,
      width: screen.width,
      height: screen.height,
    },
    radius,
    buttons: chrome.buttons.map((button) => ({
      button,
      normal: place(button, button.normal),
      rollover: place(button, button.rollover),
    })),
  };
}

/** A point on the screen as drawn (`drawn`, in page pixels) in device points, kept on the screen. */
export function devicePoint(
  point: Point,
  drawn: { left: number; top: number; width: number; height: number },
  screen: { width: number; height: number },
): Point {
  const clamp = (value: number, max: number) => Math.min(max, Math.max(0, Math.round(value)));
  return {
    x: clamp(((point.x - drawn.left) / drawn.width) * screen.width, screen.width),
    y: clamp(((point.y - drawn.top) / drawn.height) * screen.height, screen.height),
  };
}

/** Farther than this, in points, and a touch is a swipe. */
const SWIPE_POINTS = 10;
/** Held longer than this, without moving, and a touch is a long press. */
const LONG_PRESS_MS = 500;

/** What a touch from `from` to `to`, held for `millis`, does. */
export function gestureInput(from: Point, to: Point, millis: number): SimulatorInput {
  if (Math.hypot(to.x - from.x, to.y - from.y) >= SWIPE_POINTS)
    return { kind: "swipe", fromX: from.x, fromY: from.y, toX: to.x, toY: to.y };
  if (millis >= LONG_PRESS_MS)
    return { kind: "long_press", x: from.x, y: from.y, millis: Math.round(millis) };
  return { kind: "tap", x: from.x, y: from.y };
}

/** USB HID keyboard usages for keys that type no character. */
const NAMED_KEYS: Record<string, number> = {
  Enter: 40,
  Escape: 41,
  Backspace: 42,
  Tab: 43,
  Delete: 76,
  ArrowRight: 79,
  ArrowLeft: 80,
  ArrowDown: 81,
  ArrowUp: 82,
};

/** What a key pressed on the screen sends, or null for keys left to MergeTray (shortcuts, modifiers). */
export function keyInput(event: {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
}): SimulatorInput | null {
  if (event.metaKey || event.ctrlKey) return null;
  const keycode = NAMED_KEYS[event.key];
  if (keycode !== undefined) return { kind: "key", keycode };
  // Keys that type nothing have names, such as Shift or F5; the rest are what they type.
  return event.key === "" || /^[A-Z][A-Za-z0-9]+$/.test(event.key)
    ? null
    : { kind: "type", text: event.key };
}
