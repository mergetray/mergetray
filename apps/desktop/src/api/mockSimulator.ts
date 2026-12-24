/**
 * A stand-in iOS Simulator for the browser preview: a drawn device frame and
 * a small app screen that shows the taps, swipes, and typing it gets.
 */
import type { ChromeButton } from "../bindings/ChromeButton";
import type { SimulatorDevice } from "../bindings/SimulatorDevice";
import type { SimulatorFeed } from "../bindings/SimulatorFeed";
import type { SimulatorFrame } from "../bindings/SimulatorFrame";
import type { SimulatorInput } from "../bindings/SimulatorInput";

/** Whether a mock server runs in a simulator rather than serving a page. */
export function isMockSimulatorServer(command: string): boolean {
  return command.includes("MERGETRAY_PREVIEW_SIMULATOR");
}

/** The device id a mock simulator server prints, the same for a stream each time. */
export function mockSimulatorUdid(key: string): string {
  let hash = 0;
  for (const char of key) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  const hex = hash.toString(16).toUpperCase().padStart(8, "0");
  return `${hex}-0000-4000-8000-${hex}0000`;
}

const SCREEN = { width: 402, height: 874, scale: 3 };
const svg = (width: number, height: number, body: string) =>
  `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${String(width)}" height="${String(height)}" viewBox="0 0 ${String(width)} ${String(height)}">${body}</svg>`,
  )}`;

const sideButton = (
  name: string,
  title: string,
  anchor: "left" | "right",
  y: number,
  height: number,
  press: ChromeButton["press"],
): ChromeButton => {
  const image = (fill: string) =>
    svg(16, height, `<rect width="16" height="${String(height)}" rx="4" fill="${fill}"/>`);
  const across = anchor === "left" ? 8 : -8;
  const out = anchor === "left" ? 3 : -3;
  return {
    name,
    title,
    anchor,
    align: "leading",
    normal: { x: across, y },
    rollover: { x: out, y },
    image: image("#3a3a3c"),
    imageDown: image("#2c2c2e"),
    width: 16,
    height,
    onTop: false,
    press,
  };
};

/** An iPhone-shaped device, as the core describes one with Xcode's chrome. */
export function mockSimulatorDevice(udid: string, inputAvailable: boolean): SimulatorDevice {
  return {
    udid,
    name: "iPhone 17 Pro",
    screen: SCREEN,
    chrome: {
      composite: svg(
        436,
        908,
        `<rect x="0.5" y="0.5" width="435" height="907" rx="80" fill="#1c1c1e" stroke="#8e8e93"/><rect x="5" y="5" width="426" height="898" rx="76" fill="#000"/>`,
      ),
      width: 436,
      height: 908,
      mask: svg(
        SCREEN.width,
        SCREEN.height,
        `<rect width="402" height="874" rx="62" fill="#000"/>`,
      ),
      buttons: [
        sideButton("action", "Action", "left", 160, 36, null),
        sideButton("volume-up", "Volume Up", "left", 221, 64, null),
        sideButton("volume-down", "Volume Down", "left", 300, 64, null),
        sideButton("power", "Sleep/Wake", "right", 262, 101, "lock"),
      ],
    },
    inputAvailable,
    inputInstall: "brew install cameroncooke/axe/axe",
  };
}

interface MockScreen {
  text: string;
  taps: { x: number; y: number }[];
  scroll: number;
  locked: boolean;
  home: number;
}

const screens = new Map<string, MockScreen>();
const viewers = new Map<number, { udid: string; onFeed: (feed: SimulatorFeed) => void }>();
let nextViewer = 1;
let ticking = 0;

function screenOf(udid: string): MockScreen {
  let screen = screens.get(udid);
  if (!screen) {
    screen = { text: "", taps: [], scroll: 0, locked: false, home: 0 };
    screens.set(udid, screen);
  }
  return screen;
}

/** What the mock app does with one input. */
export function mockSimulatorInput(udid: string, input: SimulatorInput) {
  const screen = screenOf(udid);
  switch (input.kind) {
    case "tap":
    case "long_press":
      screen.locked = false;
      screen.taps = [...screen.taps.slice(-4), { x: input.x, y: input.y }];
      break;
    case "swipe":
      screen.scroll += input.toY - input.fromY;
      break;
    case "type":
      screen.text = (screen.text + input.text).slice(-40);
      break;
    case "key":
      if (input.keycode === 42) screen.text = screen.text.slice(0, -1);
      if (input.keycode === 40) screen.text = "";
      break;
    case "button":
      if (input.button === "lock") screen.locked = !screen.locked;
      if (input.button === "home") {
        screen.home += 1;
        screen.locked = false;
      }
      break;
  }
  sendFrames();
}

function draw(udid: string): SimulatorFrame | null {
  const canvas = document.createElement("canvas");
  canvas.width = SCREEN.width;
  canvas.height = SCREEN.height;
  const context = canvas.getContext("2d");
  if (!context) return null;
  const screen = screenOf(udid);
  if (screen.locked) {
    context.fillStyle = "#000";
    context.fillRect(0, 0, SCREEN.width, SCREEN.height);
  } else {
    const gradient = context.createLinearGradient(0, 0, 0, SCREEN.height);
    gradient.addColorStop(0, "#2b1055");
    gradient.addColorStop(1, "#7597de");
    context.fillStyle = gradient;
    context.fillRect(0, 0, SCREEN.width, SCREEN.height);
    context.fillStyle = "#fff";
    context.font = "600 15px system-ui";
    const now = new Date();
    context.fillText(
      `${String(now.getHours())}:${String(now.getMinutes()).padStart(2, "0")}`,
      40,
      34,
    );
    context.font = "700 34px system-ui";
    context.fillText("HeyDJ", 24, 130 + screen.scroll / 4);
    context.font = "16px system-ui";
    context.fillText("A stand-in for the stream's iOS app.", 24, 162 + screen.scroll / 4);
    context.fillText(`Home pressed ${String(screen.home)} times`, 24, 190 + screen.scroll / 4);
    context.fillStyle = "rgb(255 255 255 / 0.9)";
    context.beginPath();
    context.roundRect(24, 230, SCREEN.width - 48, 44, 12);
    context.fill();
    context.fillStyle = screen.text ? "#111" : "#888";
    context.fillText(screen.text || "Type something…", 38, 258);
    for (const tap of screen.taps) {
      context.strokeStyle = "rgb(255 255 255 / 0.8)";
      context.lineWidth = 3;
      context.beginPath();
      context.arc(tap.x, tap.y, 18, 0, Math.PI * 2);
      context.stroke();
    }
    context.fillStyle = "rgb(255 255 255 / 0.8)";
    context.beginPath();
    context.roundRect(SCREEN.width / 2 - 70, SCREEN.height - 14, 140, 5, 3);
    context.fill();
  }
  const jpeg = canvas.toDataURL("image/jpeg", 0.8).replace(/^data:image\/jpeg;base64,/, "");
  return { jpeg, width: SCREEN.width, height: SCREEN.height };
}

function sendFrames() {
  for (const viewer of viewers.values()) {
    const frame = draw(viewer.udid);
    if (frame) viewer.onFeed({ kind: "frame", frame });
  }
}

export function attachMockSimulator(udid: string, onFeed: (feed: SimulatorFeed) => void) {
  const token = nextViewer++;
  viewers.set(token, { udid, onFeed });
  sendFrames();
  // The clock moves, as a real screen does.
  if (ticking === 0) ticking = window.setInterval(sendFrames, 5000);
  return token;
}

export function detachMockSimulator(token: number) {
  viewers.delete(token);
  if (viewers.size === 0 && ticking !== 0) {
    window.clearInterval(ticking);
    ticking = 0;
  }
}
