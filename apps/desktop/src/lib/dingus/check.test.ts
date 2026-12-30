// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { checkSkin } from "./check";
import { readHostMessage, type HostMessage } from "./protocol";

const SOURCE = "export default function skin(context) { return {}; }";
const PICTURE = "data:image/png;base64,AAAA";

class FakeOffscreenCanvas {
  constructor(
    readonly width: number,
    readonly height: number,
  ) {}
}

/** A worker that plays a skin: `behave` answers each message the check sends. */
class FakeWorker {
  static made: FakeWorker[] = [];
  static behave: (message: HostMessage, worker: FakeWorker) => void = () => undefined;
  sent: HostMessage[] = [];
  terminated = false;
  private readonly listeners = new Map<string, ((event: unknown) => void)[]>();

  constructor() {
    FakeWorker.made.push(this);
  }

  postMessage(message: unknown) {
    const read = readHostMessage(message);
    if (read === null) throw new Error("The check sent something the worker can't read.");
    this.sent.push(read);
    queueMicrotask(() => {
      if (!this.terminated) FakeWorker.behave(read, this);
    });
  }

  addEventListener(type: string, listener: (event: unknown) => void) {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  terminate() {
    this.terminated = true;
  }

  reply(data: unknown) {
    for (const listener of this.listeners.get("message") ?? []) listener({ data });
  }
}

/** A skin that does everything right. */
const healthy = (message: HostMessage, worker: FakeWorker) => {
  if (message.type === "mount") worker.reply({ type: "ready" });
  if (message.type === "ping") worker.reply({ type: "pong", id: message.id });
  if (message.type === "snapshot")
    worker.reply({ type: "picture", dataUrl: PICTURE, blank: false });
};

async function run(source = SOURCE) {
  const checking = checkSkin(source);
  await vi.runAllTimersAsync();
  return checking;
}

describe("checkSkin", () => {
  beforeEach(() => {
    vi.useFakeTimers({
      toFake: ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "performance"],
    });
    FakeWorker.made = [];
    FakeWorker.behave = healthy;
    vi.stubGlobal("Worker", FakeWorker);
    vi.stubGlobal("OffscreenCanvas", FakeOffscreenCanvas);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("puts a healthy skin through every mood and reaction and takes its picture", async () => {
    const result = await run();
    expect(result).toEqual({ problems: [], picture: PICTURE });
    const [worker] = FakeWorker.made;
    const sent = worker?.sent ?? [];
    const mount = sent[0];
    expect(mount?.type === "mount" && mount.source).toBe(SOURCE);
    const moods = sent.flatMap((message) => (message.type === "mood" ? [message.mood] : []));
    expect(moods).toEqual(expect.arrayContaining(["thinking", "calling", "idle"]));
    for (const type of ["whirl", "bounce", "motion", "focus", "accent", "resize"] as const) {
      expect(
        sent.some((message) => message.type === type),
        type,
      ).toBe(true);
    }
    // The picture is taken at rest, last.
    expect(sent.filter((message) => message.type !== "ping").at(-1)).toEqual({ type: "snapshot" });
    expect(worker?.terminated).toBe(true);
  });

  it("refuses a module that loads things without starting it", async () => {
    const result = await run(`import x from "y";\n${SOURCE}`);
    expect(result.problems.length).toBeGreaterThan(0);
    expect(result.picture).toBeNull();
    expect(FakeWorker.made).toHaveLength(0);
  });

  it("says which mood or reaction a skin failed in", async () => {
    FakeWorker.behave = (message, worker) => {
      if (message.type === "mood" && message.mood === "calling") {
        worker.reply({ type: "failed", reason: "error", detail: "glow is not defined" });
        return;
      }
      healthy(message, worker);
    };
    const result = await run();
    expect(result).toEqual({ problems: ["Calling: glow is not defined"], picture: null });
    expect(FakeWorker.made[0]?.terminated).toBe(true);
  });

  it("reports a skin that hogs its frames", async () => {
    FakeWorker.behave = (message, worker) => {
      if (message.type === "whirl") {
        worker.reply({ type: "failed", reason: "slow", detail: "Its frames took too long." });
        return;
      }
      healthy(message, worker);
    };
    const result = await run();
    expect(result.problems).toEqual(["Pointed at: Its frames took too long."]);
  });

  it("reports a skin that doesn't load, or stops answering", async () => {
    FakeWorker.behave = () => undefined;
    expect((await run()).problems).toEqual(["Loading: It didn't finish loading in time."]);

    FakeWorker.behave = (message, worker) => {
      if (message.type === "mount") worker.reply({ type: "ready" });
    };
    expect((await run()).problems).toEqual([
      expect.stringMatching(/^[A-Z][a-z ]+: It stopped answering\.$/),
    ]);
  });

  it("reports a skin that draws nothing at rest", async () => {
    FakeWorker.behave = (message, worker) => {
      if (message.type === "snapshot") {
        worker.reply({ type: "picture", dataUrl: PICTURE, blank: true });
        return;
      }
      healthy(message, worker);
    };
    expect(await run()).toEqual({
      problems: ["At rest: It drew nothing, so it has no picture."],
      picture: null,
    });
  });
});
