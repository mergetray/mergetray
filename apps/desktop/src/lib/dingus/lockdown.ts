/**
 * Takes away what a skin has no use for, before its module runs: the network,
 * storage, and other workers. The worker's content security policy already
 * refuses network requests and scripts from elsewhere (`skin-worker-csp.txt`);
 * this is a second wall, in case a WebView doesn't apply it.
 */
const UNNEEDED = [
  "fetch",
  "XMLHttpRequest",
  "WebSocket",
  "WebTransport",
  "EventSource",
  "importScripts",
  "indexedDB",
  "caches",
  "BroadcastChannel",
  "Worker",
  "SharedWorker",
] as const;

const prototypeOf = (target: object): object | null => {
  const next: unknown = Object.getPrototypeOf(target);
  return typeof next === "object" ? next : null;
};

/**
 * The worker's own frame functions, timed. A skin that uses
 * `requestAnimationFrame` directly, or three's `setAnimationLoop` (which uses it),
 * gets these, so its frames count against its budget like `context.requestFrame`'s.
 */
export interface TimedFrames {
  requestAnimationFrame: (draw: (now: number) => void) => number;
  cancelAnimationFrame: (id: number) => void;
}

/** Sets `name` to `value` for good: on the global, and on any prototype that has its own. */
function replace(name: string, value: unknown) {
  for (let target: object | null = globalThis; target !== null; target = prototypeOf(target)) {
    if (target === globalThis || Object.prototype.hasOwnProperty.call(target, name)) {
      Reflect.defineProperty(target, name, { value, writable: false, configurable: false });
    }
  }
}

export function lockDown(frames: TimedFrames) {
  // Each may be on the global itself or on a prototype it inherits from.
  for (const name of UNNEEDED) {
    if (Reflect.has(globalThis, name)) replace(name, undefined);
  }
  replace("requestAnimationFrame", frames.requestAnimationFrame);
  replace("cancelAnimationFrame", frames.cancelAnimationFrame);
  const navigator: unknown = Reflect.get(globalThis, "navigator");
  if (typeof navigator === "object" && navigator !== null) {
    for (let target: object | null = navigator; target !== null; target = prototypeOf(target)) {
      if (Object.prototype.hasOwnProperty.call(target, "sendBeacon")) {
        Reflect.defineProperty(target, "sendBeacon", { value: undefined, configurable: false });
      }
    }
  }
}
