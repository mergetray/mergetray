// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { mountDingus } from "./host";
import { readHostMessage, type HostMessage } from "./protocol";
import { SKIN_BLEED } from "./skin";

/** What the host hands the worker: a stand-in for the canvas, sized when it was handed over. */
class FakeOffscreenCanvas {
  constructor(
    readonly width: number,
    readonly height: number,
  ) {}
}

class FakeWorker {
  static made: FakeWorker[] = [];
  sent: HostMessage[] = [];
  terminated = false;
  private readonly listeners = new Map<string, Set<(event: unknown) => void>>();

  constructor() {
    FakeWorker.made.push(this);
  }

  postMessage(message: unknown) {
    const read = readHostMessage(message);
    if (read === null) throw new Error(`The host sent something the worker can't read.`);
    this.sent.push(read);
  }

  addEventListener(type: string, listener: (event: unknown) => void) {
    const set = this.listeners.get(type) ?? new Set();
    set.add(listener);
    this.listeners.set(type, set);
  }

  terminate() {
    this.terminated = true;
  }

  reply(data: unknown) {
    for (const listener of this.listeners.get("message") ?? []) listener({ data });
  }

  crash(message: string) {
    for (const listener of this.listeners.get("error") ?? []) listener({ message });
  }

  /** Answers every ping so far. */
  answer() {
    for (const message of this.sent)
      if (message.type === "ping") this.reply({ type: "pong", id: message.id });
  }
}

/** A media query the test can fire `change` on, counting who listens. */
class FakeQuery extends EventTarget implements MediaQueryList {
  matches = false;
  onchange = null;
  listening = 0;
  constructor(readonly media: string) {
    super();
  }
  addListener() {
    throw new Error("Use addEventListener.");
  }
  removeListener() {
    throw new Error("Use removeEventListener.");
  }
  override addEventListener(...args: Parameters<EventTarget["addEventListener"]>) {
    this.listening += 1;
    super.addEventListener(...args);
  }
  override removeEventListener(...args: Parameters<EventTarget["removeEventListener"]>) {
    this.listening -= 1;
    super.removeEventListener(...args);
  }
  fire() {
    this.dispatchEvent(new Event("change"));
  }
}

const worker = () => {
  const made = FakeWorker.made.at(-1);
  if (made === undefined) throw new Error("No worker was started.");
  return made;
};

describe("mountDingus", () => {
  let host: HTMLDivElement;
  let queries: FakeQuery[];
  let ratio: number;

  beforeEach(() => {
    vi.useFakeTimers({
      toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "performance"],
    });
    FakeWorker.made = [];
    queries = [];
    ratio = 2;
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("OffscreenCanvas", FakeOffscreenCanvas);
    Object.defineProperty(window, "devicePixelRatio", { configurable: true, get: () => ratio });
    vi.spyOn(window, "matchMedia").mockImplementation((media: string) => {
      const query = new FakeQuery(media);
      queries.push(query);
      return query;
    });
    Object.defineProperty(HTMLCanvasElement.prototype, "transferControlToOffscreen", {
      configurable: true,
      value(this: HTMLCanvasElement) {
        return new FakeOffscreenCanvas(this.width, this.height);
      },
    });
    host = document.createElement("div");
    document.body.append(host);
  });

  afterEach(() => {
    host.remove();
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  /** Mounts and makes the skin ready. */
  async function mounted(size = 40, onLost = vi.fn()) {
    const mounting = mountDingus(host, size, onLost);
    worker().reply({ type: "ready" });
    const handle = await mounting;
    return { handle, onLost };
  }

  it("hands the skin a canvas already sized in device pixels", async () => {
    await mounted(40);
    const mount = worker().sent.find((message) => message.type === "mount");
    expect(mount?.type === "mount" && mount.canvas).toEqual(
      new FakeOffscreenCanvas(Math.floor(40 * SKIN_BLEED * 2), Math.floor(40 * SKIN_BLEED * 2)),
    );
  });

  it("starts the wizard unless given a skin's module", async () => {
    await mounted(40);
    const wizard = worker().sent.find((message) => message.type === "mount");
    expect(wizard?.type === "mount" && wizard.source).toBeNull();
    const mounting = mountDingus(host, 40, vi.fn(), "export default function skin() {}");
    worker().reply({ type: "ready" });
    await mounting;
    const custom = worker().sent.find((message) => message.type === "mount");
    expect(custom?.type === "mount" && custom.source).toBe("export default function skin() {}");
  });

  it("shows the canvas once the skin is ready", async () => {
    const mounting = mountDingus(host, 40, vi.fn());
    expect(host.querySelector("canvas")).toBeNull();
    worker().reply({ type: "ready" });
    await mounting;
    expect(host.querySelector("canvas")).not.toBeNull();
  });

  it("gives up on a skin that doesn't load in time, and stops its worker", async () => {
    const mounting = mountDingus(host, 40, vi.fn());
    const failed = expect(mounting).rejects.toThrow("Dingus took too long to load.");
    vi.advanceTimersByTime(15_000);
    await failed;
    expect(worker().terminated).toBe(true);
  });

  it("lets a skin take its whole load time without answering pings", async () => {
    const mounting = mountDingus(host, 40, vi.fn());
    // Busy loading, its thread doesn't answer anything for 10 s.
    vi.advanceTimersByTime(10_000);
    expect(worker().terminated).toBe(false);
    worker().reply({ type: "ready" });
    await expect(mounting).resolves.toBeDefined();
  });

  it("fails the mount when the skin fails before it's ready", async () => {
    const onLost = vi.fn();
    const mounting = mountDingus(host, 40, onLost);
    worker().reply({ type: "failed", reason: "error", detail: "no WebGL" });
    await expect(mounting).rejects.toThrow("error: no WebGL");
    expect(worker().terminated).toBe(true);
    expect(onLost).not.toHaveBeenCalled();
  });

  it("fails the mount when the worker itself breaks while loading", async () => {
    const mounting = mountDingus(host, 40, vi.fn());
    worker().crash("Couldn't load the module.");
    await expect(mounting).rejects.toThrow("Couldn't load the module.");
    expect(worker().terminated).toBe(true);
  });

  it("fails the mount when the skin fails between being ready and the host hearing so", async () => {
    const onLost = vi.fn();
    const mounting = mountDingus(host, 40, onLost);
    worker().reply({ type: "ready" });
    worker().reply({ type: "failed", reason: "lost", detail: "gone" });
    await expect(mounting).rejects.toThrow("Dingus stopped while loading.");
    expect(onLost).not.toHaveBeenCalled();
    expect(host.querySelector("canvas")).toBeNull();
  });

  it("tells the app once when a ready skin fails", async () => {
    const { onLost } = await mounted();
    worker().reply({ type: "failed", reason: "slow", detail: "Its frames took too long." });
    worker().reply({ type: "failed", reason: "error", detail: "again" });
    worker().crash("and again");
    expect(onLost).toHaveBeenCalledTimes(1);
    expect(onLost).toHaveBeenCalledWith("slow: Its frames took too long.");
    expect(worker().terminated).toBe(true);
    expect(host.querySelector("canvas")).toBeNull();
  });

  it("stops a ready skin that stops answering", async () => {
    const { onLost } = await mounted();
    for (let second = 0; second < 3; second += 1) {
      vi.advanceTimersByTime(1000);
      worker().answer();
    }
    expect(onLost).not.toHaveBeenCalled();
    vi.advanceTimersByTime(7000);
    expect(onLost).toHaveBeenCalledTimes(1);
    expect(worker().terminated).toBe(true);
  });

  it("forwards the handle's calls as messages", async () => {
    const { handle } = await mounted();
    worker().sent = [];
    handle.whirl(2);
    handle.bounce();
    handle.setMood("calling");
    expect(worker().sent).toEqual([
      { type: "whirl", turns: 2 },
      { type: "bounce" },
      { type: "mood", mood: "calling" },
    ]);
  });

  it("tells the skin when the display's pixel ratio changes", async () => {
    await mounted(40);
    worker().sent = [];
    ratio = 3;
    for (const query of queries.filter((q) => q.media.includes("resolution"))) query.fire();
    expect(worker().sent).toEqual([{ type: "resize", size: 40, pixelRatio: 3 }]);
    // And keeps watching from the new ratio.
    ratio = 2;
    for (const query of queries.filter((q) => q.media.includes("resolution"))) query.fire();
    expect(worker().sent).toContainEqual({ type: "resize", size: 40, pixelRatio: 2 });
  });

  it("cleans up on dispose, once", async () => {
    const { handle, onLost } = await mounted();
    handle.dispose();
    expect(worker().terminated).toBe(true);
    expect(host.querySelector("canvas")).toBeNull();
    expect(queries.every((query) => query.listening === 0)).toBe(true);
    const sent = worker().sent.length;
    vi.advanceTimersByTime(20_000);
    handle.dispose();
    expect(worker().sent.length).toBe(sent);
    expect(onLost).not.toHaveBeenCalled();
  });
});
