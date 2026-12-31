/**
 * Checks a skin before it's offered: it loads, goes through every mood and
 * reaction without throwing, keeps within its frame budget, keeps answering,
 * and draws something at rest, which becomes its picture. It runs in the same
 * sandboxed worker Dingus is drawn in, on a canvas that's never shown.
 */
import { readSkinMessage, type HostMessage } from "./protocol";
import { canvasPixels } from "./skin";
import { sourceProblems } from "./source";
import { createHangWatch } from "./watchdog";

/** What a check found: what's wrong, or the skin's picture when nothing is. */
export interface SkinCheck {
  problems: string[];
  picture: string | null;
}

const SIZE = 96;
const PIXEL_RATIO = 2;
const READY_MS = 15_000;
const PICTURE_MS = 3000;
const PING_MS = 1000;
const HANG_MS = 4000;

/** Each mood and reaction, in turn, with long enough to show it. */
const STEPS: { label: string; messages: HostMessage[]; ms: number }[] = [
  { label: "At rest", messages: [], ms: 600 },
  { label: "Thinking", messages: [{ type: "mood", mood: "thinking" }], ms: 1000 },
  { label: "Calling", messages: [{ type: "mood", mood: "calling" }], ms: 1000 },
  { label: "Pointed at", messages: [{ type: "whirl", turns: 2 }], ms: 1500 },
  { label: "Clicked", messages: [{ type: "bounce" }], ms: 800 },
  {
    label: "Reduced motion",
    messages: [
      { type: "motion", reducedMotion: true },
      { type: "mood", mood: "thinking" },
      { type: "motion", reducedMotion: false },
    ],
    ms: 400,
  },
  {
    label: "Unfocused",
    messages: [
      { type: "focus", focused: false },
      { type: "focus", focused: true },
    ],
    ms: 300,
  },
  { label: "Theme change", messages: [{ type: "accent", accent: "#3b82f6" }], ms: 300 },
  {
    label: "Small size",
    messages: [{ type: "resize", size: 20, pixelRatio: PIXEL_RATIO }],
    ms: 400,
  },
  {
    label: "Resized",
    messages: [{ type: "resize", size: SIZE, pixelRatio: PIXEL_RATIO }],
    ms: 300,
  },
  { label: "At rest", messages: [{ type: "mood", mood: "idle" }], ms: 1000 },
];

/** Thrown to end a check early; its message is the problem. */
class Stopped extends Error {}

export async function checkSkin(source: string): Promise<SkinCheck> {
  const problems = sourceProblems(source);
  if (problems.length > 0) return { problems, picture: null };
  if (typeof OffscreenCanvas !== "function") {
    return { problems: ["This WebView can't draw skins."], picture: null };
  }

  const across = canvasPixels(SIZE, PIXEL_RATIO);
  const canvas = new OffscreenCanvas(across, across);
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  const hang = createHangWatch({ intervalMs: PING_MS, limitMs: HANG_MS });
  let step = "Loading";
  let stop: (problem: string) => void = () => undefined;
  const stopped = new Promise<never>((_resolve, reject) => {
    stop = (problem) => {
      reject(new Stopped(`${step}: ${problem}`));
    };
  });
  // Nothing may be waiting on it when it's stopped.
  stopped.catch(() => undefined);
  let ready: () => void = () => undefined;
  const readied = new Promise<void>((resolve) => {
    ready = resolve;
  });
  let pictured: (picture: { dataUrl: string; blank: boolean }) => void = () => undefined;
  const picture = new Promise<{ dataUrl: string; blank: boolean }>((resolve) => {
    pictured = resolve;
  });

  worker.addEventListener("message", (event: MessageEvent) => {
    const data: unknown = event.data;
    const message = readSkinMessage(data);
    if (message === null) return;
    hang.heard(performance.now());
    switch (message.type) {
      case "ready":
        ready();
        return;
      case "pong":
        return;
      case "failed":
        stop(message.detail);
        return;
      case "picture":
        pictured(message);
        return;
    }
  });
  worker.addEventListener("error", (event: ErrorEvent) => {
    stop(event.message);
  });

  const send = (message: HostMessage, transfer: Transferable[] = []) => {
    worker.postMessage(message, transfer);
  };
  /** Waits for `promise`, or `ms` at most, unless the skin fails first. */
  const within = <T>(promise: Promise<T>, ms: number, late: string) =>
    Promise.race([
      promise,
      stopped,
      new Promise<never>((_resolve, reject) => {
        window.setTimeout(() => {
          reject(new Stopped(`${step}: ${late}`));
        }, ms);
      }),
    ]);
  const pause = (ms: number) =>
    Promise.race([
      new Promise<void>((resolve) => {
        window.setTimeout(resolve, ms);
      }),
      stopped,
    ]);

  let pinger = 0;
  let pings = 0;
  try {
    send(
      {
        type: "mount",
        canvas,
        size: SIZE,
        pixelRatio: PIXEL_RATIO,
        mood: "idle",
        reducedMotion: false,
        focused: true,
        accent: "#f59e0b",
        source,
      },
      [canvas],
    );
    await within(readied, READY_MS, "It didn't finish loading in time.");
    pinger = window.setInterval(() => {
      if (hang.check(performance.now())) {
        stop("It stopped answering.");
        return;
      }
      pings += 1;
      send({ type: "ping", id: pings });
    }, PING_MS);
    for (const { label, messages, ms } of STEPS) {
      step = label;
      for (const message of messages) send(message);
      await pause(ms);
    }
    send({ type: "snapshot" });
    const still = await within(picture, PICTURE_MS, "It didn't send its picture.");
    if (still.blank)
      return { problems: [`${step}: It drew nothing, so it has no picture.`], picture: null };
    return { problems: [], picture: still.dataUrl };
  } catch (error) {
    if (error instanceof Stopped) return { problems: [error.message], picture: null };
    throw error;
  } finally {
    window.clearInterval(pinger);
    worker.terminate();
  }
}
