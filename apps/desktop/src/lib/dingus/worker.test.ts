// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from "vitest";

import { readSkinMessage, type HostMessage, type SkinMessage } from "./protocol";
import { SKIN_BLEED, type Skin, type SkinFactory } from "./skin";

const wizard = vi.hoisted(() => ({ create: vi.fn<SkinFactory>() }));
const custom = vi.hoisted(() => ({
  importSkinModule: vi.fn<(source: string) => Promise<unknown>>(),
  lockDown: vi.fn(),
  capturePicture: vi.fn<() => Promise<{ dataUrl: string; blank: boolean }>>(),
}));

vi.mock("three", () => ({}));
vi.mock("./skins/wizard", () => ({ createWizard: wizard.create }));
vi.mock("./skinModule", () => ({ importSkinModule: custom.importSkinModule }));
vi.mock("./lockdown", () => ({ lockDown: custom.lockDown }));
vi.mock("./picture", () => ({ capturePicture: custom.capturePicture }));

class FakeOffscreenCanvas {
  width = 300;
  height = 150;
}

type FakeSkin = { [Key in keyof Skin]: Mock<Skin[Key]> };

const fakeSkin = (): FakeSkin => ({
  whirl: vi.fn(),
  bounce: vi.fn(),
  setMood: vi.fn(),
  dispose: vi.fn(),
  resize: vi.fn(),
  setReducedMotion: vi.fn(),
  setFocused: vi.fn(),
  setAccent: vi.fn(),
});

/** A promise the test settles, like a skin that's still starting. */
function later<T>() {
  let resolve: (value: T) => void = () => undefined;
  let reject: (error: unknown) => void = () => undefined;
  const promise = new Promise<T>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
}

const settle = async () => {
  for (let i = 0; i < 5; i += 1) await Promise.resolve();
};

describe("the skin worker", () => {
  let send: (message: HostMessage | Record<string, unknown>) => void;
  let posted: SkinMessage[];
  let canvas: FakeOffscreenCanvas;
  let frames: ((now: number) => void)[];

  beforeEach(async () => {
    vi.resetModules();
    wizard.create.mockReset();
    for (const fn of Object.values(custom)) fn.mockReset();
    posted = [];
    frames = [];
    vi.stubGlobal("requestAnimationFrame", (draw: (now: number) => void) => {
      frames.push(draw);
      return frames.length;
    });
    vi.stubGlobal("cancelAnimationFrame", () => undefined);
    canvas = new FakeOffscreenCanvas();
    vi.stubGlobal("OffscreenCanvas", FakeOffscreenCanvas);
    vi.stubGlobal("postMessage", (data: unknown) => {
      const message = readSkinMessage(data);
      if (message === null) throw new Error("The worker posted something the host can't read.");
      posted.push(message);
    });
    // Each test gets a fresh worker module; keep only its message listener.
    const listeners: ((event: MessageEvent) => void)[] = [];
    vi.spyOn(globalThis, "addEventListener").mockImplementation(
      (type: string, listener: EventListenerOrEventListenerObject) => {
        if (type === "message" && typeof listener === "function") listeners.push(listener);
      },
    );
    await import("./worker");
    const listener = listeners[0];
    if (listener === undefined) throw new Error("The worker didn't listen for messages.");
    send = (message) => {
      listener(new MessageEvent("message", { data: message }));
    };
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const mount = (source: string | null = null) => {
    send({
      type: "mount",
      canvas,
      size: 40,
      pixelRatio: 2,
      mood: "idle",
      reducedMotion: false,
      focused: true,
      accent: "#f80",
      source,
    });
  };

  const SOURCE = "export default function skin(context) { return {}; }";

  it("starts the skin with the contract's inputs and says when it's ready", async () => {
    const skin = fakeSkin();
    wizard.create.mockResolvedValue(skin);
    mount();
    await settle();
    const context = wizard.create.mock.calls[0]?.[0];
    expect(context).toMatchObject({
      canvas,
      size: 40,
      pixelRatio: 2,
      mood: "idle",
      accent: "#f80",
    });
    expect(posted).toEqual([{ type: "ready" }]);
  });

  it("catches the skin up on what changed while it started", async () => {
    const skin = fakeSkin();
    const starting = later<Skin>();
    wizard.create.mockReturnValue(starting.promise);
    mount();
    send({ type: "mood", mood: "thinking" });
    send({ type: "motion", reducedMotion: true });
    send({ type: "focus", focused: false });
    send({ type: "accent", accent: "#0af" });
    starting.resolve(skin);
    await settle();
    expect(skin.setMood).toHaveBeenCalledWith("thinking");
    expect(skin.setReducedMotion).toHaveBeenCalledWith(true);
    expect(skin.setFocused).toHaveBeenCalledWith(false);
    expect(skin.setAccent).toHaveBeenCalledWith("#0af");
    expect(posted).toEqual([{ type: "ready" }]);
  });

  it("reports a skin that fails to start", async () => {
    wizard.create.mockRejectedValue(new Error("no WebGL"));
    mount();
    await settle();
    expect(posted).toEqual([{ type: "failed", reason: "error", detail: "no WebGL" }]);
  });

  it("stops a skin at its first throw, and calls it no more", async () => {
    const skin = fakeSkin();
    skin.whirl.mockImplementation(() => {
      throw new Error("bad turn");
    });
    wizard.create.mockResolvedValue(skin);
    mount();
    await settle();
    send({ type: "whirl", turns: 2 });
    send({ type: "bounce" });
    expect(posted).toEqual([
      { type: "ready" },
      { type: "failed", reason: "error", detail: "bad turn" },
    ]);
    expect(skin.dispose).toHaveBeenCalledTimes(1);
    expect(skin.bounce).not.toHaveBeenCalled();
  });

  it("resizes the canvas before telling the skin", async () => {
    const skin = fakeSkin();
    const seen: number[] = [];
    skin.resize.mockImplementation(() => {
      seen.push(canvas.width, canvas.height);
    });
    wizard.create.mockResolvedValue(skin);
    mount();
    await settle();
    send({ type: "resize", size: 40, pixelRatio: 3 });
    const across = Math.floor(40 * SKIN_BLEED * 3);
    expect(seen).toEqual([across, across]);
    expect(skin.resize).toHaveBeenCalledWith(40, 3);
  });

  it("answers pings", () => {
    send({ type: "ping", id: 7 });
    expect(posted).toEqual([{ type: "pong", id: 7 }]);
  });

  it("loads a custom skin's module, after locking the worker down, and starts it", async () => {
    const skin = fakeSkin();
    const factory = vi.fn<SkinFactory>(() => skin);
    custom.importSkinModule.mockImplementation(() => {
      expect(custom.lockDown).toHaveBeenCalledTimes(1);
      return Promise.resolve({ default: factory });
    });
    mount(SOURCE);
    await settle();
    expect(custom.importSkinModule).toHaveBeenCalledWith(SOURCE);
    expect(factory.mock.calls[0]?.[0]).toMatchObject({ canvas, size: 40, mood: "idle" });
    expect(wizard.create).not.toHaveBeenCalled();
    expect(posted).toEqual([{ type: "ready" }]);
  });

  it("times a custom skin's frames even when it asks the worker's own requestAnimationFrame", async () => {
    let clock = 0;
    vi.spyOn(performance, "now").mockImplementation(() => clock);
    custom.importSkinModule.mockResolvedValue({
      default: () => {
        // What `lockDown` puts in place of the worker's `requestAnimationFrame`.
        const frameHooks: unknown = custom.lockDown.mock.calls[0]?.[0];
        const request: unknown =
          typeof frameHooks === "object" && frameHooks !== null
            ? Reflect.get(frameHooks, "requestAnimationFrame")
            : undefined;
        if (typeof request !== "function")
          throw new Error("lockDown got no requestAnimationFrame.");
        const burn = () => {
          clock += 30;
          Reflect.apply(request, undefined, [burn]);
        };
        Reflect.apply(request, undefined, [burn]);
        return fakeSkin();
      },
    });
    mount(SOURCE);
    await settle();
    // 30 ms of every 33 for a few seconds: far over its share of the thread.
    for (let frame = 0; frame < 200 && posted.at(-1)?.type !== "failed"; frame += 1) {
      clock += 3;
      frames.at(-1)?.(clock);
    }
    expect(posted.at(-1)).toEqual({
      type: "failed",
      reason: "slow",
      detail: "Its frames took too long.",
    });
  });

  it("refuses a module that loads things, without running it", async () => {
    mount(`import x from "https://example.com/x.js";\n${SOURCE}`);
    await settle();
    expect(custom.importSkinModule).not.toHaveBeenCalled();
    expect(posted).toMatchObject([{ type: "failed", reason: "error" }]);
  });

  it("refuses a module without a default function", async () => {
    custom.importSkinModule.mockResolvedValue({ default: 42 });
    mount(SOURCE);
    await settle();
    expect(posted).toEqual([
      { type: "failed", reason: "error", detail: "The skin's default export isn't a function." },
    ]);
  });

  it("refuses a skin that leaves out part of the contract", async () => {
    const partial: Partial<FakeSkin> = fakeSkin();
    delete partial.bounce;
    custom.importSkinModule.mockResolvedValue({ default: () => partial });
    mount(SOURCE);
    await settle();
    expect(posted).toEqual([
      { type: "failed", reason: "error", detail: "The skin has no bounce function." },
    ]);
  });

  it("takes a picture just after the skin's next frame", async () => {
    const requests: ((draw: (now: number) => void) => number)[] = [];
    wizard.create.mockImplementation((context) => {
      requests.push(context.requestFrame);
      return Promise.resolve(fakeSkin());
    });
    custom.capturePicture.mockResolvedValue({
      dataUrl: "data:image/png;base64,AAAA",
      blank: false,
    });
    mount();
    await settle();
    send({ type: "snapshot" });
    expect(custom.capturePicture).not.toHaveBeenCalled();
    const draw = vi.fn();
    requests[0]?.(draw);
    frames.at(-1)?.(16);
    expect(draw).toHaveBeenCalled();
    expect(custom.capturePicture).toHaveBeenCalledWith(canvas);
    await settle();
    expect(posted).toEqual([
      { type: "ready" },
      { type: "picture", dataUrl: "data:image/png;base64,AAAA", blank: false },
    ]);
  });

  it("takes a picture anyway when the skin draws no more frames", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    try {
      wizard.create.mockResolvedValue(fakeSkin());
      custom.capturePicture.mockResolvedValue({
        dataUrl: "data:image/png;base64,AAAA",
        blank: true,
      });
      mount();
      await settle();
      send({ type: "snapshot" });
      await vi.advanceTimersByTimeAsync(1000);
      expect(custom.capturePicture).toHaveBeenCalledTimes(1);
      expect(posted.at(-1)).toEqual({
        type: "picture",
        dataUrl: "data:image/png;base64,AAAA",
        blank: true,
      });
    } finally {
      vi.useRealTimers();
    }
  });
});
