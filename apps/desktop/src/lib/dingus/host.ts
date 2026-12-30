/**
 * The app's side of a skin: a canvas on the page whose drawing is handed to a
 * worker (`worker.ts`). The app only ever sends the contract's inputs, and only
 * hears back whether the skin is drawing.
 */
import { readSkinMessage, type HostMessage } from "./protocol";
import { canvasPixels, SKIN_BLEED, type DingusHandle } from "./skin";
import { createHangWatch } from "./watchdog";

/** How long a skin has to draw its first frame. */
const READY_MS = 15_000;
/** How often the skin is asked whether it's still there, and how long it may go quiet. */
const PING_MS = 1000;
const HANG_MS = 5000;

/**
 * Draws Dingus into `host`, `size` pixels across when facing front. Throws when he
 * can't be drawn here (no OffscreenCanvas or no WebGL in a worker); `onLost` runs,
 * with what went wrong, if he stops later (his WebGL went away, or the skin failed
 * or hung). `source` is a custom skin's module; without one he's the wizard.
 */
export async function mountDingus(
  host: HTMLElement,
  size: number,
  onLost: (detail: string) => void,
  source: string | null = null,
): Promise<DingusHandle> {
  const canvas = document.createElement("canvas");
  if (!("transferControlToOffscreen" in canvas)) {
    throw new Error("This WebView can't draw from a worker.");
  }
  // Drawn at least at 2x, so he stays crisp when scaled up.
  const ratio = () => Math.max(2, window.devicePixelRatio);
  let pixelRatio = ratio();
  const across = `${String(size * SKIN_BLEED)}px`;
  canvas.className = "dingus-canvas";
  canvas.style.width = across;
  canvas.style.height = across;
  // Once handed over, only the worker can size it.
  canvas.width = canvasPixels(size, pixelRatio);
  canvas.height = canvas.width;
  const offscreen = canvas.transferControlToOffscreen();
  const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  const still = window.matchMedia("(prefers-reduced-motion: reduce)");
  const accent = () => getComputedStyle(host).getPropertyValue("--needs-you").trim();
  const send = (message: HostMessage, transfer: Transferable[] = []) => {
    worker.postMessage(message, transfer);
  };

  const onMotion = () => {
    send({ type: "motion", reducedMotion: still.matches });
  };
  const onFocus = () => {
    send({ type: "focus", focused: true });
  };
  const onBlur = () => {
    send({ type: "focus", focused: false });
  };
  // The theme changes rarely, so its color is only read when it does.
  const themes = new MutationObserver(() => {
    send({ type: "accent", accent: accent() });
  });
  // The window moved to a display with another pixel ratio. A query only matches
  // one ratio, so it's watched afresh from each new one.
  let density: MediaQueryList | null = null;
  function watchDensity() {
    density?.removeEventListener("change", onDensity);
    density = window.matchMedia(`(resolution: ${String(window.devicePixelRatio)}dppx)`);
    density.addEventListener("change", onDensity);
  }
  function onDensity() {
    watchDensity();
    const next = ratio();
    if (next === pixelRatio) return;
    pixelRatio = next;
    send({ type: "resize", size, pixelRatio });
  }

  const hang = createHangWatch({ intervalMs: PING_MS, limitMs: HANG_MS });
  /** Only once he's ready: loading is covered by `READY_MS`, and may block his thread. */
  let pinger = 0;
  let pings = 0;
  let stopped = false;
  /** Read through a function, since the skin can stop at any message. */
  const isStopped = () => stopped;
  let started = false;
  let settle: { ready: () => void; fail: (error: Error) => void } | null = null;

  const stop = () => {
    if (stopped) return;
    stopped = true;
    window.clearInterval(pinger);
    window.clearTimeout(slowStart);
    themes.disconnect();
    density?.removeEventListener("change", onDensity);
    still.removeEventListener("change", onMotion);
    window.removeEventListener("focus", onFocus);
    window.removeEventListener("blur", onBlur);
    worker.terminate();
    canvas.remove();
  };
  /** Stops the skin. Before it's ready the mount fails; after, the app is told he's gone. */
  const fail = (detail: string) => {
    if (stopped) return;
    stop();
    if (started) onLost(detail);
    else settle?.fail(new Error(detail));
  };

  const slowStart = window.setTimeout(() => {
    if (!started) fail("Dingus took too long to load.");
  }, READY_MS);

  worker.addEventListener("message", (event: MessageEvent) => {
    const data: unknown = event.data;
    const message = readSkinMessage(data);
    if (message === null) return;
    hang.heard(performance.now());
    switch (message.type) {
      case "ready":
        settle?.ready();
        return;
      case "pong":
      case "picture":
        return;
      case "failed":
        fail(`${message.reason}: ${message.detail}`);
        return;
    }
  });
  worker.addEventListener("error", (event) => {
    fail(event.message);
  });

  try {
    await new Promise<void>((resolve, reject) => {
      settle = { ready: resolve, fail: reject };
      send(
        {
          type: "mount",
          canvas: offscreen,
          size,
          pixelRatio,
          mood: "idle",
          reducedMotion: still.matches,
          focused: document.hasFocus(),
          accent: accent(),
          source,
        },
        [offscreen],
      );
    });
  } catch (error) {
    stop();
    throw error;
  }
  // Stopped in the moment between being ready and hearing so.
  if (isStopped()) throw new Error("Dingus stopped while loading.");
  started = true;
  window.clearTimeout(slowStart);
  pinger = window.setInterval(() => {
    if (hang.check(performance.now())) {
      fail("Dingus stopped answering.");
      return;
    }
    pings += 1;
    send({ type: "ping", id: pings });
  }, PING_MS);
  host.append(canvas);
  themes.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  still.addEventListener("change", onMotion);
  window.addEventListener("focus", onFocus);
  window.addEventListener("blur", onBlur);
  watchDensity();
  // Anything that changed while he loaded.
  send({ type: "accent", accent: accent() });
  send({ type: "motion", reducedMotion: still.matches });
  send({ type: "focus", focused: document.hasFocus() });

  return {
    whirl(turns) {
      send({ type: "whirl", turns });
    },
    bounce() {
      send({ type: "bounce" });
    },
    setMood(next) {
      send({ type: "mood", mood: next });
    },
    dispose: stop,
  };
}
