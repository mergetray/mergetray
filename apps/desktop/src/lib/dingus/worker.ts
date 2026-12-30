/**
 * Where a skin runs: a dedicated worker, drawing into the OffscreenCanvas the app
 * handed over. A worker has no page, no storage, and no Tauri bridge, so all a
 * skin can do is draw, and tell the app it's ready or has failed.
 *
 * The worker runs each frame through a budget, answers the app's pings so it can
 * tell a hung skin, and stops the skin at its first error.
 */
import * as THREE from "three";

import { lockDown } from "./lockdown";
import { capturePicture } from "./picture";
import { readHostMessage, type HostMessage, type SkinFailure, type SkinMessage } from "./protocol";
import { canvasPixels, type DingusMood, type Skin, type SkinFactory } from "./skin";
import { importSkinModule } from "./skinModule";
import { createWizard } from "./skins/wizard";
import { sourceProblems } from "./source";
import { createFrameBudget } from "./watchdog";

/** A skin may take up to this share of its thread, over this long, before it's stopped. */
const FRAME_WINDOW_MS = 3000;
const FRAME_SHARE = 0.6;
/** How long a picture waits for the next frame before it's taken of the last one. */
const SNAPSHOT_WAIT_MS = 500;

/** Everything a skin hands back. A custom skin is checked for all of it. */
const SKIN_FUNCTIONS = [
  "setMood",
  "whirl",
  "bounce",
  "resize",
  "setReducedMotion",
  "setFocused",
  "setAccent",
  "dispose",
] as const satisfies readonly (keyof Skin)[];

const isFactory = (value: unknown): value is SkinFactory => typeof value === "function";

/** The first part of the contract `value` leaves out, if any. */
function missing(value: unknown): string | null {
  if (typeof value !== "object" || value === null) return "The skin function returned no skin.";
  for (const name of SKIN_FUNCTIONS) {
    if (typeof Reflect.get(value, name) !== "function") return `The skin has no ${name} function.`;
  }
  return null;
}
const isSkin = (value: unknown): value is Skin => missing(value) === null;

/** The wizard, or a custom skin's factory once its module has loaded. */
async function loadFactory(source: string | null): Promise<SkinFactory> {
  if (source === null) return createWizard;
  const problems = sourceProblems(source);
  if (problems.length > 0) throw new Error(problems.join(" "));
  lockDown({ requestAnimationFrame: requestFrame, cancelAnimationFrame: cancelFrame });
  const loaded = await importSkinModule(source);
  const factory: unknown =
    typeof loaded === "object" && loaded !== null ? Reflect.get(loaded, "default") : undefined;
  if (!isFactory(factory)) throw new Error("The skin's default export isn't a function.");
  return factory;
}

const post = (message: SkinMessage) => {
  globalThis.postMessage(message);
};

// Kept now, since `lockDown` puts the timed `requestFrame` in their place.
const nativeRequest =
  "requestAnimationFrame" in globalThis ? self.requestAnimationFrame.bind(self) : null;
const nativeCancel =
  "cancelAnimationFrame" in globalThis ? self.cancelAnimationFrame.bind(self) : null;
const requestNative = (draw: (now: number) => void): number =>
  nativeRequest !== null
    ? nativeRequest(draw)
    : self.setTimeout(() => {
        draw(performance.now());
      }, 1000 / 60);
const cancelNative = (id: number) => {
  if (nativeRequest !== null && nativeCancel !== null) nativeCancel(id);
  else self.clearTimeout(id);
};

let skin: Skin | null = null;
/** The canvas the skin draws in, sized here so every skin gets it sized. */
let surface: OffscreenCanvas | null = null;
let failed = false;
/** Read through a function, since a failure can happen in any call. */
const hasFailed = () => failed;
const frames = new Set<number>();
/** The latest inputs, so changes made while the skin was starting aren't lost. */
const latest: { mood: DingusMood; reducedMotion: boolean; focused: boolean; accent: string } = {
  mood: "idle",
  reducedMotion: false,
  focused: true,
  accent: "",
};
const budget = createFrameBudget({ windowMs: FRAME_WINDOW_MS, share: FRAME_SHARE });

const describe = (error: unknown) => (error instanceof Error ? error.message : String(error));

function fail(reason: SkinFailure, detail: string) {
  if (failed) return;
  failed = true;
  for (const id of frames) cancelNative(id);
  frames.clear();
  const gone = skin;
  skin = null;
  try {
    gone?.dispose();
  } catch {
    // It's being stopped anyway.
  }
  post({ type: "failed", reason, detail });
}

/** Runs `act` on the skin, stopping it if it throws. */
function call(act: (current: Skin) => void) {
  if (skin === null || failed) return;
  try {
    act(skin);
  } catch (error) {
    fail("error", describe(error));
  }
}

function requestFrame(draw: (now: number) => void) {
  const id = requestNative((now) => {
    frames.delete(id);
    if (failed) return;
    const start = performance.now();
    try {
      draw(now);
    } catch (error) {
      fail("error", describe(error));
      return;
    }
    const end = performance.now();
    if (budget.record(end, end - start)) {
      fail("slow", "Its frames took too long.");
      return;
    }
    // Straight after the frame, before WebGL clears what it drew.
    if (snapshotWanted) takePicture();
  });
  frames.add(id);
  return id;
}

function cancelFrame(id: number) {
  frames.delete(id);
  cancelNative(id);
}

async function mount(message: Extract<HostMessage, { type: "mount" }>) {
  Object.assign(latest, {
    mood: message.mood,
    reducedMotion: message.reducedMotion,
    focused: message.focused,
    accent: message.accent,
  });
  surface = message.canvas;
  try {
    const factory = await loadFactory(message.source);
    const made: unknown = await factory({
      THREE,
      canvas: message.canvas,
      size: message.size,
      pixelRatio: message.pixelRatio,
      mood: message.mood,
      reducedMotion: message.reducedMotion,
      focused: message.focused,
      accent: message.accent,
      requestFrame,
      cancelFrame,
      lost: (detail) => {
        fail("lost", detail);
      },
    });
    if (!isSkin(made)) throw new Error(missing(made) ?? "The skin doesn't fit the contract.");
    if (hasFailed()) {
      made.dispose();
      return;
    }
    skin = made;
  } catch (error) {
    fail("error", describe(error));
    return;
  }
  // Catch up on anything that changed while it started.
  call((current) => {
    if (latest.mood !== message.mood) current.setMood(latest.mood);
    if (latest.reducedMotion !== message.reducedMotion)
      current.setReducedMotion(latest.reducedMotion);
    if (latest.focused !== message.focused) current.setFocused(latest.focused);
    if (latest.accent !== message.accent) current.setAccent(latest.accent);
  });
  if (!hasFailed()) post({ type: "ready" });
}

let snapshotWanted = false;
let snapshotTimer: number | null = null;

function takePicture() {
  snapshotWanted = false;
  if (snapshotTimer !== null) self.clearTimeout(snapshotTimer);
  snapshotTimer = null;
  if (surface === null || failed) return;
  capturePicture(surface)
    .then(({ dataUrl, blank }) => {
      if (!hasFailed()) post({ type: "picture", dataUrl, blank });
    })
    .catch((error: unknown) => {
      fail("error", `Couldn't take the skin's picture: ${describe(error)}`);
    });
}

let mounting = false;

globalThis.addEventListener("message", (event: MessageEvent) => {
  const data: unknown = event.data;
  const message = readHostMessage(data);
  if (message === null) return;
  switch (message.type) {
    case "mount":
      if (mounting) return;
      mounting = true;
      void mount(message);
      return;
    case "ping":
      post({ type: "pong", id: message.id });
      return;
    case "snapshot":
      if (skin === null || failed || snapshotWanted) return;
      snapshotWanted = true;
      // A skin at rest may draw no more frames; then the last one will do.
      snapshotTimer = self.setTimeout(takePicture, SNAPSHOT_WAIT_MS);
      return;
    case "mood":
      latest.mood = message.mood;
      call((current) => {
        current.setMood(message.mood);
      });
      return;
    case "whirl":
      call((current) => {
        current.whirl(message.turns);
      });
      return;
    case "bounce":
      call((current) => {
        current.bounce();
      });
      return;
    case "resize":
      call((current) => {
        if (surface !== null) {
          const across = canvasPixels(message.size, message.pixelRatio);
          surface.width = across;
          surface.height = across;
        }
        current.resize(message.size, message.pixelRatio);
      });
      return;
    case "motion":
      latest.reducedMotion = message.reducedMotion;
      call((current) => {
        current.setReducedMotion(message.reducedMotion);
      });
      return;
    case "focus":
      latest.focused = message.focused;
      call((current) => {
        current.setFocused(message.focused);
      });
      return;
    case "accent":
      latest.accent = message.accent;
      call((current) => {
        current.setAccent(message.accent);
      });
      return;
  }
});

globalThis.addEventListener("error", (event: ErrorEvent) => {
  fail("error", event.message);
});
globalThis.addEventListener("unhandledrejection", (event: PromiseRejectionEvent) => {
  fail("error", describe(event.reason));
});
