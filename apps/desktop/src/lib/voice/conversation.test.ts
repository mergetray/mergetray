// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Action } from "../../bindings/Action";
import type { ActionOutcome } from "../../bindings/ActionOutcome";
import type { HearingEvent } from "../../bindings/HearingEvent";
import type { VoiceEvent } from "../../bindings/VoiceEvent";
import {
  CHIME_LIMIT_MS,
  CHIME_TAIL_MS,
  IDLE_LIMIT_MS,
  VoiceConversation,
  type VoiceDependencies,
  type VoiceSessionView,
} from "./conversation";
import { encodePcm } from "./pcm";

const FRAME_MS = 20;
const LOUD = 0.3;

interface FakeBuffer {
  duration: number;
  length: number;
  copyToChannel: () => void;
}

interface FakeSource {
  buffer: FakeBuffer | null;
  onended: (() => void) | null;
  connect: () => void;
  start: () => void;
  stop: () => void;
}

/** The mic's port: what the worklet posts frames to. */
let port: { onmessage: ((message: { data: unknown }) => void) | null };
/** Every piece of his voice started, and how to end it. */
let playing: FakeSource[];

class FakeNode {
  gain = {
    value: 1,
    cancelScheduledValues: () => undefined,
    setTargetAtTime: () => undefined,
  };
  frequencyBinCount = 128;
  fftSize = 256;
  connect() {
    return undefined;
  }
}

class FakeAudioContext {
  state = "running";
  currentTime = 0;
  destination = {};
  audioWorklet = { addModule: () => Promise.resolve() };
  createGain = () => new FakeNode();
  createAnalyser = () => new FakeNode();
  createMediaStreamSource = () => new FakeNode();
  createBuffer = (_channels: number, length: number): FakeBuffer => ({
    duration: 1,
    length,
    copyToChannel: () => undefined,
  });
  createBufferSource = (): FakeSource => {
    const source: FakeSource = {
      buffer: null,
      onended: null,
      connect: () => undefined,
      start: () => {
        playing.push(source);
      },
      stop: () => undefined,
    };
    return source;
  };
  resume = () => Promise.resolve();
  close = () => Promise.resolve();
}

/** Runs `ms` of mic frames at one loudness. */
async function frames(ms: number, rms: number) {
  for (let at = 0; at < ms; at += FRAME_MS) {
    port.onmessage?.({ data: { rms, samples: new Float32Array(480) } });
    await vi.advanceTimersByTimeAsync(FRAME_MS);
  }
}

function core() {
  const actions: Action[] = [];
  const attached: string[] = [];
  const commits: boolean[] = [];
  const chimes: string[] = [];
  let hearing: (event: HearingEvent) => void = () => undefined;
  let voice: (event: VoiceEvent) => void = () => undefined;
  let release: (() => void) | null = null;
  let loaded: () => void = () => undefined;
  const deps: VoiceDependencies = {
    listen: (onEvent) => {
      hearing = onEvent;
      return Promise.resolve(1);
    },
    hear: () => Promise.resolve(),
    endListening: (_token, commit) => {
      commits.push(commit);
      return Promise.resolve();
    },
    attachVoice: (id, onEvent) => {
      attached.push(id);
      voice = onEvent;
      return Promise.resolve(attached.length);
    },
    detachVoice: () => Promise.resolve(),
    cancelVoice: () => Promise.resolve(),
    dispatch: (action) => {
      actions.push(action);
      return new Promise<ActionOutcome>((resolve) => {
        release = () => {
          resolve({ type: "pairing_code_cancelled" });
        };
      });
    },
    startSession: async (_text, onStarted) => {
      onStarted("new");
      await new Promise<void>((resolve) => {
        loaded = resolve;
      });
    },
    hasKey: () => Promise.resolve(true),
    warm: () => Promise.resolve(),
    prepareAck: () => Promise.resolve(),
    cancelAck: () => Promise.resolve(),
    primeChimes: () => undefined,
    chime: (which) => {
      chimes.push(which);
      return Promise.resolve();
    },
  };
  return {
    actions,
    attached,
    chimes,
    commits,
    deps,
    /** The person says `words`, and pauses until the turn ends and is heard. */
    async say(words: string) {
      await frames(600, LOUD);
      hearing({ type: "words", text: words });
      await frames(1400, 0);
      hearing({ type: "heard", text: words });
      await vi.advanceTimersByTimeAsync(0);
    },
    fail(detail: string) {
      voice({ type: "error", detail });
    },
    speak(seq: number) {
      voice({ type: "audio", seq, pcm: encodePcm(new Float32Array(480)) });
      voice({ type: "line_done", seq });
    },
    speakChunk(seq: number, samples = 480) {
      voice({ type: "audio", seq, pcm: encodePcm(new Float32Array(samples)) });
    },
    finishLine(seq: number) {
      voice({ type: "line_done", seq });
    },
    async release() {
      release?.();
      await vi.advanceTimersByTimeAsync(0);
    },
    async load() {
      loaded();
      await vi.advanceTimersByTimeAsync(0);
    },
  };
}

const view = (patch: Partial<VoiceSessionView> = {}): VoiceSessionView => ({
  id: "session",
  provider: "codex",
  working: false,
  waitingForYou: false,
  ...patch,
});

function finishPlaying() {
  for (const source of playing.splice(0)) source.onended?.();
}

let conversation: VoiceConversation | null = null;

async function begin(deps: VoiceDependencies, session: VoiceSessionView | null = view()) {
  conversation = new VoiceConversation(deps);
  conversation.update(session);
  await conversation.start();
  // Past the chime; then the first frame teaches it the room.
  await frames(CHIME_TAIL_MS, 0);
  await frames(FRAME_MS, 0);
  return conversation;
}

beforeEach(() => {
  vi.useFakeTimers();
  port = { onmessage: null };
  playing = [];
  vi.stubGlobal("AudioContext", FakeAudioContext);
  vi.stubGlobal(
    "AudioWorkletNode",
    class {
      port = port;
      connect() {
        return undefined;
      }
    },
  );
  vi.stubGlobal("navigator", {
    mediaDevices: { getUserMedia: () => Promise.resolve({ getTracks: () => [] }) },
  });
});

afterEach(() => {
  conversation?.stop();
  conversation = null;
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("turning itself off", () => {
  it("counts quiet time only while he's idle", async () => {
    const talk = await begin(core().deps);
    talk.update(view({ working: true }));
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS * 3);
    expect(talk.active).toBe(true);
    talk.update(view());
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS - 10_000);
    expect(talk.active).toBe(true);
    await vi.advanceTimersByTimeAsync(20_000);
    expect(talk.active).toBe(false);
  });

  it("stays on while he talks", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speak(0);
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS * 2);
    expect(talk.active).toBe(true);
    finishPlaying();
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS + 10_000);
    expect(talk.active).toBe(false);
  });

  it("turns off while an approval waits for the person", async () => {
    const talk = await begin(core().deps);
    talk.update(view({ working: true, waitingForYou: true }));
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS + 10_000);
    expect(talk.active).toBe(false);
  });
});

describe("while what they said is on its way", () => {
  it("keeps thinking, and their words, when the session refreshes before it starts", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    await dingus.say("Check the payments stream.");
    expect(dingus.actions).toHaveLength(1);
    talk.update(view());
    expect(talk.getSnapshot()).toMatchObject({
      phase: "thinking",
      sending: "Check the payments stream.",
    });
    await dingus.release();
    talk.update(view({ working: true }));
    expect(talk.getSnapshot().phase).toBe("thinking");
    talk.update(view());
    expect(talk.getSnapshot()).toMatchObject({ phase: "listening", sending: null });
  });

  it("listens again when the turn ended before the core answered", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    await dingus.say("Check the payments stream.");
    talk.update(view({ working: true }));
    talk.update(view());
    await dingus.release();
    await vi.advanceTimersByTimeAsync(5000);
    expect(talk.getSnapshot()).toMatchObject({ phase: "listening", sending: null });
  });

  it("doesn't go back to thinking once he's already answering", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps, view({ working: true }));
    await dingus.say("Check the payments stream.");
    expect(dingus.actions[0]?.type).toBe("steer_session");
    expect(talk.getSnapshot().phase).toBe("thinking");
    dingus.speak(0);
    await dingus.release();
    expect(talk.getSnapshot().phase).toBe("speaking");
  });
});

it("drops what's left of a line once they talk over him", async () => {
  const dingus = core();
  await begin(dingus.deps);
  dingus.speak(3);
  await dingus.say("Stop.");
  expect(playing).toHaveLength(1);
  // Already on its way when he was stopped.
  dingus.speak(3);
  expect(playing).toHaveLength(1);
  dingus.speak(4);
  expect(playing).toHaveLength(2);
});

it("ignores a late line_done from a muted line while the next line is streaming", async () => {
  const dingus = core();
  const talk = await begin(dingus.deps);
  dingus.speakChunk(3);
  await dingus.say("Stop.");
  // Line 4 starts with a small chunk (held in pre-buffer until line_done(4) or enough audio).
  dingus.speakChunk(4);
  expect(talk.getSnapshot().phase).toBe("speaking");
  // Late line_done from muted line 3 must not flush or end line 4.
  dingus.finishLine(3);
  expect(playing).toHaveLength(0);
  expect(talk.getSnapshot().phase).toBe("speaking");
  // Line 4's own line_done flushes it and lets it finish cleanly.
  dingus.finishLine(4);
  expect(playing).toHaveLength(1);
  finishPlaying();
  expect(talk.getSnapshot().phase).toBe("listening");
});

it("drops buffered audio and leaves speaking when switching sessions mid-line", async () => {
  const dingus = core();
  const talk = await begin(dingus.deps, view({ id: "first" }));
  dingus.speakChunk(0, 480);
  expect(playing).toHaveLength(0);
  expect(talk.getSnapshot().phase).toBe("speaking");

  talk.update(view({ id: "second" }));
  await vi.advanceTimersByTimeAsync(0);
  expect(talk.getSnapshot().phase).toBe("listening");

  // Audio from the new session must not include the previous session's pre-buffered chunk.
  dingus.speakChunk(0, 600);
  dingus.finishLine(0);
  expect(playing).toHaveLength(1);
  expect(playing[0]?.buffer?.length).toBe(600);
  finishPlaying();
  expect(talk.getSnapshot().phase).toBe("listening");

  // Detaching to no session mid-line also resets speaking.
  dingus.speakChunk(1, 480);
  expect(talk.getSnapshot().phase).toBe("speaking");
  talk.update(null);
  expect(talk.getSnapshot().phase).toBe("listening");
});

describe("keys", () => {
  it("doesn't take a modifier on its own for typing", async () => {
    const talk = await begin(core().deps);
    await frames(400, LOUD);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Shift" }));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Meta" }));
    expect(talk.getSnapshot().phase).toBe("hearing");
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a" }));
    expect(talk.getSnapshot().phase).toBe("listening");
  });

  it("still sends a turn that ended just before", async () => {
    const dingus = core();
    await begin(dingus.deps);
    await frames(600, LOUD);
    // Past the longest pause, but not its last moment of audio.
    await frames(2540, 0);
    expect(dingus.commits).toEqual([]);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a" }));
    await frames(400, 0);
    expect(dingus.commits).toEqual([true]);
  });
});

it("listens to a chat voice starts at once, and only once", async () => {
  const dingus = core();
  const talk = await begin(dingus.deps, null);
  await dingus.say("Check the payments stream.");
  // Before the chat has loaded, so his first line isn't missed.
  expect(dingus.attached).toEqual(["new"]);
  talk.update(view({ id: "new", working: true }));
  await dingus.load();
  expect(dingus.attached).toEqual(["new"]);
});

describe("chimes", () => {
  it("chimes on once the mic is live, and off when it ends", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    expect(dingus.chimes).toEqual(["on"]);
    talk.stop();
    expect(dingus.chimes).toEqual(["on", "off"]);
    talk.stop();
    expect(dingus.chimes).toEqual(["on", "off"]);
  });

  it("doesn't hear its own chime, however late it plays", async () => {
    const dingus = core();
    let ended: () => void = () => undefined;
    const talk = new VoiceConversation({
      ...dingus.deps,
      chime: () =>
        new Promise<void>((resolve) => {
          ended = resolve;
        }),
    });
    conversation = talk;
    talk.update(view());
    await talk.start();
    // The chime started late and is still playing.
    await frames(1000, LOUD);
    expect(talk.getSnapshot().phase).toBe("listening");
    ended();
    await frames(CHIME_TAIL_MS - FRAME_MS, LOUD);
    expect(talk.getSnapshot().phase).toBe("listening");
    // Then it listens: the first frame after teaches it the room.
    await frames(2 * FRAME_MS, 0);
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
  });

  it("listens anyway when the chime never says it ended", async () => {
    const dingus = core();
    const talk = new VoiceConversation({
      ...dingus.deps,
      chime: () => new Promise<void>(() => undefined),
    });
    conversation = talk;
    talk.update(view());
    await talk.start();
    await frames(CHIME_LIMIT_MS, 0);
    await frames(FRAME_MS, 0);
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
  });

  it("chimes off on Esc, the timeout, and an error", async () => {
    const dingus = core();
    await begin(dingus.deps);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await begin(dingus.deps);
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS + 10_000);
    const talk = await begin(dingus.deps);
    dingus.fail("The speech service is down.");
    expect(talk.active).toBe(false);
    expect(dingus.chimes).toEqual(["on", "off", "on", "off", "on", "off"]);
  });

  it("stays quiet when the mic never came on", async () => {
    const dingus = core();
    const talk = new VoiceConversation({ ...dingus.deps, hasKey: () => Promise.resolve(false) });
    conversation = talk;
    await talk.start();
    expect(talk.getSnapshot().problem).toEqual({ kind: "no_key" });
    expect(dingus.chimes).toEqual([]);
  });
});
