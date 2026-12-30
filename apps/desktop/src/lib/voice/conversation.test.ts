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
  UNMUTE_PAUSE_MS,
  VoiceConversation,
  type VoiceDependencies,
  type VoiceSessionView,
} from "./conversation";
import { encodePcm } from "./pcm";
import { DEFAULT_DETECTOR, DEFAULT_VOICE_PAUSE, VOICE_PAUSE_TIMINGS } from "./turnDetection";

const FRAME_MS = 20;
const LOUD = 0.3;
/** Silence long enough to finish a complete sentence and flush its audio tail. */
const FINISHED_SILENCE_MS = VOICE_PAUSE_TIMINGS[DEFAULT_VOICE_PAUSE].finishedPauseMs + 400;

interface FakeBuffer {
  duration: number;
  length: number;
  copyToChannel: () => void;
}

interface FakeSource {
  buffer: FakeBuffer | null;
  stopped: boolean;
  onended: (() => void) | null;
  connect: () => void;
  start: () => void;
  stop: () => void;
}

/** The mic's port: what the worklet posts frames to. */
let port: { onmessage: ((message: { data: unknown }) => void) | null };
/** Every piece of his voice started, and how to end it. */
let playing: FakeSource[];
/** The mic's one track. */
let mic: { enabled: boolean; stop: () => void };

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
  createWaveShaper = () => new FakeNode();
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
      stopped: false,
      onended: null,
      connect: () => undefined,
      start: () => {
        playing.push(source);
      },
      stop: () => {
        source.stopped = true;
      },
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
  const cancelled: string[] = [];
  const commits: boolean[] = [];
  const chimes: string[] = [];
  const started: { text: string; files: string[] }[] = [];
  /** Audio sent to be transcribed. */
  const heard = { count: 0 };
  let hearing: (event: HearingEvent) => void = () => undefined;
  let voice: (event: VoiceEvent) => void = () => undefined;
  let release: (() => void) | null = null;
  let loaded: () => void = () => undefined;
  const deps: VoiceDependencies = {
    listen: (onEvent) => {
      hearing = onEvent;
      return Promise.resolve(1);
    },
    hear: () => {
      heard.count++;
      return Promise.resolve();
    },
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
    cancelVoice: (id) => {
      cancelled.push(id);
      return Promise.resolve();
    },
    dispatch: (action) => {
      actions.push(action);
      return new Promise<ActionOutcome>((resolve) => {
        release = () => {
          resolve({ type: "pairing_code_cancelled" });
        };
      });
    },
    startSession: async (text, files, onStarted) => {
      started.push({ text, files });
      onStarted("new");
      await new Promise<void>((resolve) => {
        loaded = resolve;
      });
    },
    hasKey: () => Promise.resolve(true),
    primeChimes: () => undefined,
    chime: (which) => {
      chimes.push(which);
      return Promise.resolve();
    },
  };
  return {
    actions,
    attached,
    cancelled,
    chimes,
    started,
    heard,
    commits,
    deps,
    /** Sends a hearing event for the most recently opened turn. */
    hearEvent(event: HearingEvent) {
      hearing(event);
    },
    /** The person says `words`, and pauses until the turn ends and is heard. */
    async say(words: string) {
      await frames(600, LOUD);
      hearing({ type: "words", text: words });
      await frames(FINISHED_SILENCE_MS, 0);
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
  mic = { enabled: true, stop: () => undefined };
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
    mediaDevices: { getUserMedia: () => Promise.resolve({ getTracks: () => [mic] }) },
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

describe("pausing playback when the person speaks", () => {
  it("pauses immediately, buffers incoming audio, and resumes on a brief acknowledgement", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speakChunk(0, 12_000);
    expect(playing).toHaveLength(1);
    expect(playing[0]?.stopped).toBe(false);
    expect(talk.getSnapshot().phase).toBe("speaking");

    // Person starts speaking: active playback stops promptly.
    await frames(200, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
    expect(playing[0]?.stopped).toBe(true);

    // Incoming audio for the same line waits instead of playing over them.
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    expect(playing).toHaveLength(1);
    expect(talk.getSnapshot().phase).toBe("hearing");

    // Brief acknowledgement resumes playback from the paused point without cancelling.
    await frames(400, LOUD);
    dingus.hearEvent({ type: "words", text: "Okay." });
    await frames(FINISHED_SILENCE_MS, 0);
    dingus.hearEvent({ type: "heard", text: "Okay." });
    await vi.advanceTimersByTimeAsync(0);

    expect(dingus.actions).toEqual([]);
    expect(dingus.cancelled).toEqual([]);
    expect(playing).toHaveLength(2);
    expect(playing[1]?.stopped).toBe(false);
    expect(talk.getSnapshot().phase).toBe("speaking");
  });

  it("resumes paused playback when speech is dropped as noise or a phantom transcript", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    expect(playing).toHaveLength(1);

    // Too short to be words (< 300 ms): pauses, then resumes when dropped.
    await frames(200, LOUD);
    expect(playing[0]?.stopped).toBe(true);
    await frames(DEFAULT_DETECTOR.endSilenceMs + 100, 0);
    expect(playing).toHaveLength(2);
    expect(playing[1]?.stopped).toBe(false);
    expect(talk.getSnapshot().phase).toBe("speaking");

    // Phantom transcript: pauses, then resumes once heard as phantom.
    await dingus.say("Thank you.");
    expect(playing[1]?.stopped).toBe(true);
    expect(playing).toHaveLength(3);
    expect(playing[2]?.stopped).toBe(false);
    expect(dingus.actions).toEqual([]);
    expect(dingus.cancelled).toEqual([]);
    expect(talk.getSnapshot().phase).toBe("speaking");
  });

  it("discards paused and incoming stale audio on stop, steer, and follow-up", async () => {
    // Stop while working -> interrupts session and discards buffered audio.
    const stopCase = core();
    const stopTalk = await begin(stopCase.deps, view({ working: true }));
    stopCase.speakChunk(0, 12_000);
    expect(playing).toHaveLength(1);
    await frames(200, LOUD);
    expect(playing[0]?.stopped).toBe(true);
    stopCase.speakChunk(0, 12_000);
    stopCase.finishLine(0);
    await frames(400, LOUD);
    stopCase.hearEvent({ type: "words", text: "Stop." });
    await frames(FINISHED_SILENCE_MS, 0);
    stopCase.hearEvent({ type: "heard", text: "Stop." });
    await vi.advanceTimersByTimeAsync(0);
    expect(stopCase.cancelled).toEqual(["session"]);
    expect(stopCase.actions).toEqual([{ type: "interrupt_session", sessionId: "session" }]);
    expect(playing).toHaveLength(1);
    await stopCase.release();
    expect(stopTalk.getSnapshot().phase).toBe("listening");
    stopTalk.stop();

    // Steer while working -> cancels voice, discards buffered audio, dispatches steer.
    playing = [];
    const steerCase = core();
    const steerTalk = await begin(steerCase.deps, view({ working: true }));
    steerCase.speakChunk(0, 12_000);
    await frames(200, LOUD);
    expect(playing[0]?.stopped).toBe(true);
    steerCase.speakChunk(0, 12_000);
    await frames(400, LOUD);
    steerCase.hearEvent({ type: "words", text: "Check checkout instead." });
    await frames(FINISHED_SILENCE_MS, 0);
    steerCase.hearEvent({ type: "heard", text: "Check checkout instead." });
    await vi.advanceTimersByTimeAsync(0);
    expect(steerCase.cancelled).toEqual(["session"]);
    expect(steerCase.actions[0]).toMatchObject({
      type: "steer_session",
      text: "Check checkout instead.",
      spoken: true,
    });
    expect(playing).toHaveLength(1);
    steerTalk.stop();

    // Follow-up when idle and speaking -> cancels voice, discards buffered audio, sends follow-up.
    playing = [];
    const followCase = core();
    const followTalk = await begin(followCase.deps, view({ working: false }));
    followCase.speakChunk(0, 12_000);
    followCase.finishLine(0);
    await frames(200, LOUD);
    expect(playing[0]?.stopped).toBe(true);
    await frames(400, LOUD);
    followCase.hearEvent({ type: "words", text: "Check checkout instead." });
    await frames(FINISHED_SILENCE_MS, 0);
    followCase.hearEvent({ type: "heard", text: "Check checkout instead." });
    await vi.advanceTimersByTimeAsync(0);
    expect(followCase.cancelled).toEqual(["session"]);
    expect(followCase.actions[0]).toMatchObject({
      type: "send_follow_up",
      text: "Check checkout instead.",
      spoken: true,
    });
    expect(playing).toHaveLength(1);
    followTalk.stop();
  });

  it("holds incoming audio that starts while the person is already speaking", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps, view({ working: true }));

    // Person resumes speaking before any audio arrives.
    await frames(200, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");

    // Dingus's reply audio arrives mid-sentence: must stay paused, not speak over them.
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    expect(playing).toHaveLength(0);
    expect(talk.getSnapshot().phase).toBe("hearing");

    // Real interruption discards the held audio and steers.
    await frames(400, LOUD);
    dingus.hearEvent({ type: "words", text: "Check checkout instead." });
    await frames(FINISHED_SILENCE_MS, 0);
    dingus.hearEvent({ type: "heard", text: "Check checkout instead." });
    await vi.advanceTimersByTimeAsync(0);
    expect(playing).toHaveLength(0);
    expect(dingus.cancelled).toEqual(["session"]);
    expect(dingus.actions[0]).toMatchObject({
      type: "steer_session",
      text: "Check checkout instead.",
      spoken: true,
    });
  });

  it("keeps audio paused when an earlier turn resolves while the person resumed speaking", async () => {
    const dingus = core();
    const listeners: ((event: HearingEvent) => void)[] = [];
    const overlap = await begin({
      ...dingus.deps,
      listen: (onEvent) => {
        listeners.push(onEvent);
        return Promise.resolve(listeners.length);
      },
    });

    // Turn 1 ends after a brief pause; transcript hasn't returned yet.
    await frames(600, LOUD);
    listeners[0]?.({ type: "words", text: "Check payments." });
    await frames(FINISHED_SILENCE_MS, 0);
    expect(overlap.getSnapshot().phase).toBe("heard");

    // Person resumes speaking Turn 2 before Turn 1 finishes transcribing.
    await frames(200, LOUD);
    expect(overlap.getSnapshot().phase).toBe("hearing");

    // Turn 1 transcribes and sends while Turn 2 is still in progress; its ack audio arrives.
    listeners[0]?.({ type: "heard", text: "Check payments." });
    await vi.advanceTimersByTimeAsync(0);
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    expect(playing).toHaveLength(0);
    expect(overlap.getSnapshot().phase).toBe("hearing");

    // Turn 2 finishes and discards Turn 1's buffered ack audio.
    await dingus.release();
    overlap.update(view({ working: true }));
    await frames(400, LOUD);
    listeners[1]?.({ type: "words", text: "Actually check checkout." });
    await frames(FINISHED_SILENCE_MS, 0);
    listeners[1]?.({ type: "heard", text: "Actually check checkout." });
    await vi.advanceTimersByTimeAsync(0);
    expect(playing).toHaveLength(0);
    expect(dingus.actions).toHaveLength(2);
    expect(dingus.actions[1]).toMatchObject({
      type: "steer_session",
      text: "Actually check checkout.",
      spoken: true,
    });
  });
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
    await frames(DEFAULT_DETECTOR.endSilenceMs + 40, 0);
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

  it('sounds "got it" once per turn, when what they said is heard and on its way', async () => {
    const dingus = core();
    await begin(dingus.deps);
    await dingus.say("Check the payments stream.");
    expect(dingus.actions).toHaveLength(1);
    expect(dingus.chimes).toEqual(["on", "gotIt"]);
    await dingus.release();
    await vi.advanceTimersByTimeAsync(5000);
    // Nothing more for the same turn, his reply included.
    dingus.speak(0);
    finishPlaying();
    expect(dingus.chimes).toEqual(["on", "gotIt"]);
    await dingus.say("And the docs stream.");
    expect(dingus.chimes).toEqual(["on", "gotIt", "gotIt"]);
  });

  it('sounds "got it" for a steer, a queued message, and a new chat', async () => {
    const steer = core();
    const steerTalk = await begin(steer.deps, view({ working: true }));
    await steer.say("Check checkout instead.");
    expect(steer.actions[0]?.type).toBe("steer_session");
    expect(steer.chimes).toEqual(["on", "gotIt"]);
    steerTalk.stop();

    const queue = core();
    const queueTalk = await begin(queue.deps, view({ working: true, provider: "antigravity" }));
    await queue.say("Check checkout instead.");
    expect(queue.actions[0]?.type).toBe("steer_session");
    expect(queue.chimes).toEqual(["on", "gotIt"]);
    queueTalk.stop();

    const fresh = core();
    await begin(fresh.deps, null);
    await fresh.say("Check the payments stream.");
    expect(fresh.started).toHaveLength(1);
    expect(fresh.chimes).toEqual(["on", "gotIt"]);
  });

  it("stays quiet for a turn that's interrupted, dropped, or never sent", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps, view({ working: true }));
    // "Stop" ends his turn: nothing was asked of him.
    await dingus.say("Stop.");
    expect(dingus.actions).toEqual([{ type: "interrupt_session", sessionId: "session" }]);
    await dingus.release();
    // A filler word while he works is ignored.
    await dingus.say("Okay.");
    // A phantom transcript of silence is dropped.
    talk.update(view());
    await dingus.say("Thank you.");
    // Typing over what they were saying drops it.
    await frames(600, LOUD);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "a" }));
    await frames(FINISHED_SILENCE_MS, 0);
    // So does muting.
    await frames(2000, 0);
    await frames(600, LOUD);
    talk.toggleMute();
    await frames(FINISHED_SILENCE_MS, 0);
    expect(dingus.actions).toHaveLength(1);
    expect(dingus.chimes).toEqual(["on"]);
  });

  it("stays quiet for a turn heard after voice ended", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    await frames(600, LOUD);
    dingus.hearEvent({ type: "words", text: "Check the payments stream." });
    await frames(FINISHED_SILENCE_MS, 0);
    talk.stop();
    dingus.hearEvent({ type: "heard", text: "Check the payments stream." });
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.actions).toEqual([]);
    expect(dingus.chimes).toEqual(["on", "off"]);
  });

  it('doesn\'t hear its own "got it"', async () => {
    const dingus = core();
    let ended: () => void = () => undefined;
    const talk = await begin({
      ...dingus.deps,
      chime: (which) => {
        dingus.chimes.push(which);
        return which === "gotIt"
          ? new Promise<void>((resolve) => {
              ended = resolve;
            })
          : Promise.resolve();
      },
    });
    await dingus.say("Check the payments stream.");
    expect(dingus.chimes).toEqual(["on", "gotIt"]);
    // Still playing: a loud moment now isn't them talking.
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("thinking");
    ended();
    await frames(CHIME_TAIL_MS + FRAME_MS, 0);
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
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

/** The files an action sent along, if it sends any. */
function filesOf(action: Action | undefined): string[] | undefined {
  return action !== undefined && "files" in action ? action.files : undefined;
}

/** A pick the person hasn't finished yet, and how to finish it. */
function pending() {
  let finish: () => void = () => undefined;
  const picked = new Promise<void>((resolve) => {
    finish = resolve;
  });
  return { picked, finish };
}

describe("attached files", () => {
  it("go with the next spoken turn, and are gone once it's sent", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.setFiles(["/stream-files/screenshot.png"]);
    expect(talk.getSnapshot().files).toEqual(["/stream-files/screenshot.png"]);
    await dingus.say("What's wrong in this screenshot?");
    expect(dingus.actions[0]).toMatchObject({
      type: "send_follow_up",
      text: "What's wrong in this screenshot?",
      spoken: true,
    });
    expect(filesOf(dingus.actions[0])).toEqual(["/stream-files/screenshot.png"]);
    expect(talk.getSnapshot().files).toEqual([]);
    await dingus.release();
    await vi.advanceTimersByTimeAsync(5000);
    await dingus.say("And now?");
    expect(filesOf(dingus.actions[1])).toEqual([]);
  });

  it("leaves out a file removed before the turn", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.setFiles(["/a.png", "/b.pdf"]);
    talk.setFiles((current) => current.filter((path) => path !== "/a.png"));
    await dingus.say("Read this one.");
    expect(filesOf(dingus.actions[0])).toEqual(["/b.pdf"]);
  });

  it("go with a steer while he works, and with a new chat", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps, view({ working: true }));
    talk.setFiles(["/a.png"]);
    await dingus.say("Use this design instead.");
    expect(dingus.actions[0]?.type).toBe("steer_session");
    expect(filesOf(dingus.actions[0])).toEqual(["/a.png"]);
    talk.stop();

    const fresh = core();
    const chat = await begin(fresh.deps, null);
    chat.setFiles(["/b.pdf"]);
    await fresh.say("Summarize this document.");
    expect(fresh.started).toEqual([{ text: "Summarize this document.", files: ["/b.pdf"] }]);
  });

  it("stay for the next turn when this one isn't sent", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.setFiles(["/a.png"]);
    // A short noise, too brief to be speech.
    await frames(100, LOUD);
    await frames(1400, 0);
    expect(dingus.actions).toEqual([]);
    expect(talk.getSnapshot().files).toEqual(["/a.png"]);
  });

  it("are dropped when voice ends, and can't be added while it's off", async () => {
    const talk = await begin(core().deps);
    talk.setFiles(["/a.png"]);
    talk.stop();
    expect(talk.getSnapshot().files).toEqual([]);
    talk.setFiles(["/b.png"]);
    expect(talk.getSnapshot().files).toEqual([]);
  });

  it("don't end voice or get heard as speech while they're being picked", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    const pick = pending();
    void talk.attaching(pick.picked);
    // Clicks and keys in the picker, and as long as it takes.
    await frames(1000, LOUD);
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS + 10_000);
    expect(talk.active).toBe(true);
    expect(talk.getSnapshot().phase).toBe("listening");
    expect(dingus.commits).toEqual([]);
    talk.setFiles(["/a.png"]);
    pick.finish();
    // The click that closed the picker isn't heard either.
    await frames(200, LOUD);
    expect(talk.getSnapshot().phase).toBe("listening");
    await frames(1000, 0);
    await dingus.say("Look at this screenshot.");
    expect(filesOf(dingus.actions[0])).toEqual(["/a.png"]);
  });

  it("wait for a pick that's open when the turn ends", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    await frames(600, LOUD);
    const pick = pending();
    void talk.attaching(pick.picked);
    await dingus.say("Look at this screenshot.");
    expect(dingus.actions).toEqual([]);
    talk.setFiles(["/a.png"]);
    pick.finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(filesOf(dingus.actions[0])).toEqual(["/a.png"]);
  });
});

/** Presses a key on `target` (the window when not given), returning both events. */
function press(key: string, target: EventTarget = window, shiftKey = false) {
  const down = new KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true });
  const up = new KeyboardEvent("keyup", { key, shiftKey, bubbles: true, cancelable: true });
  target.dispatchEvent(down);
  target.dispatchEvent(up);
  return { down, up };
}

describe("muting", () => {
  it("mutes and unmutes with Space while Dingus has focus", async () => {
    const talk = await begin(core().deps);
    talk.setFocused(true);
    expect(talk.getSnapshot()).toMatchObject({ muted: false, focused: true });
    const { down, up } = press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(true);
    // Not a scroll, nor a press of a focused button.
    expect(down.defaultPrevented).toBe(true);
    expect(up.defaultPrevented).toBe(true);
    press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(false);
    // Held down, it doesn't flicker.
    window.dispatchEvent(new KeyboardEvent("keydown", { key: " ", repeat: true }));
    expect(talk.getSnapshot().muted).toBe(false);
  });

  it("leaves Space to the rest of the app once focus is elsewhere, until Dingus has it again", async () => {
    const talk = await begin(core().deps);
    talk.setFocused(true);
    talk.setFocused(false);
    expect(talk.getSnapshot().focused).toBe(false);
    const { down, up } = press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(false);
    expect(down.defaultPrevented).toBe(false);
    expect(up.defaultPrevented).toBe(false);
    talk.setFocused(true);
    press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(true);
  });

  it("never takes Space from a text field or a terminal, even with Dingus focused", async () => {
    const talk = await begin(core().deps);
    talk.setFocused(true);
    const editor = document.createElement("div");
    editor.contentEditable = "true";
    const terminal = document.createElement("div");
    terminal.className = "xterm";
    const screen = terminal.appendChild(document.createElement("div"));
    for (const target of [
      document.createElement("input"),
      document.createElement("textarea"),
      editor,
      screen,
    ]) {
      document.body.append(target.parentElement === null ? target : terminal);
      const { down } = press(" ", target);
      expect(down.defaultPrevented).toBe(false);
      expect(talk.getSnapshot().muted).toBe(false);
    }
  });

  it("leaves Space with a modifier alone, such as a dictation shortcut", async () => {
    const talk = await begin(core().deps);
    talk.setFocused(true);
    for (const modifier of ["shiftKey", "altKey", "ctrlKey", "metaKey"] as const) {
      const down = new KeyboardEvent("keydown", { key: " ", [modifier]: true, cancelable: true });
      window.dispatchEvent(down);
      expect(down.defaultPrevented).toBe(false);
      expect(talk.getSnapshot().muted).toBe(false);
    }
  });

  it("captures and sends nothing while muted, and listens again once unmuted", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.toggleMute();
    expect(mic.enabled).toBe(false);
    await frames(1000, LOUD);
    expect(talk.getSnapshot().phase).toBe("listening");
    expect(talk.micLevel()).toBe(0);
    expect(talk.micSpectrum()).toHaveLength(0);
    expect(dingus.heard.count).toBe(0);
    talk.toggleMute();
    expect(mic.enabled).toBe(true);
    await frames(UNMUTE_PAUSE_MS, 0);
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
    expect(dingus.heard.count).toBeGreaterThan(0);
  });

  it("doesn't hear the key press or click that unmuted", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.setFocused(true);
    press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(true);
    press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(false);
    // The key's click right after unmuting is loud, but isn't a turn.
    await frames(200, LOUD);
    expect(talk.getSnapshot().phase).toBe("listening");
    expect(dingus.heard.count).toBe(0);
    await frames(1000, 0);
    expect(dingus.commits).toEqual([]);
    expect(dingus.actions).toEqual([]);
    // Then it listens as usual.
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
  });

  it("drops what it was hearing when muted", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    await frames(600, LOUD);
    expect(talk.getSnapshot().phase).toBe("hearing");
    talk.toggleMute();
    expect(talk.getSnapshot()).toMatchObject({ phase: "listening", words: "" });
    expect(dingus.commits).toEqual([false]);
    await frames(3000, 0);
    expect(dingus.actions).toEqual([]);
  });

  it("doesn't count muted time as quiet, and plays no chime", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.toggleMute();
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS * 2);
    expect(talk.active).toBe(true);
    talk.toggleMute();
    await vi.advanceTimersByTimeAsync(IDLE_LIMIT_MS + 10_000);
    expect(talk.active).toBe(false);
    expect(dingus.chimes).toEqual(["on", "off"]);
  });

  it("starts live each time, and does nothing while voice is off", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.toggleMute();
    talk.stop();
    expect(talk.getSnapshot().muted).toBe(false);
    talk.toggleMute();
    expect(talk.getSnapshot().muted).toBe(false);
    await talk.start();
    expect(talk.getSnapshot().muted).toBe(false);
    expect(mic.enabled).toBe(true);
  });

  it("has focus only as the voice bar reports it, and none once voice ends", async () => {
    const talk = await begin(core().deps);
    // Starting voice doesn't claim it; the bar does, by taking real focus.
    expect(talk.getSnapshot().focused).toBe(false);
    press(" ", document.body);
    expect(talk.getSnapshot().muted).toBe(false);
    talk.setFocused(true);
    talk.stop();
    expect(talk.getSnapshot().focused).toBe(false);
    talk.setFocused(true);
    expect(talk.getSnapshot().focused).toBe(false);
  });
});

describe("sending attached files", () => {
  it("shows the files with their words as their message, as the chat will", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.setFiles(["/a.png"]);
    await dingus.say("What's wrong with this screenshot?");
    expect(talk.getSnapshot().sending).toBe(
      "What's wrong with this screenshot?\n\nFiles to inspect:\n- /a.png",
    );
  });

  it("sends them now, with no words, as a spoken turn he answers aloud", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.setFiles(["/a.png", "/b.pdf"]);
    talk.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.actions).toEqual([
      {
        type: "send_follow_up",
        sessionId: "session",
        text: "Please inspect the attached files.",
        files: ["/a.png", "/b.pdf"],
        model: null,
        effort: null,
        spoken: true,
      },
    ]);
    expect(talk.getSnapshot()).toMatchObject({
      phase: "thinking",
      files: [],
      sending: "Please inspect the attached files.\n\nFiles to inspect:\n- /a.png\n- /b.pdf",
    });
    // Nothing to send, nothing sent.
    await dingus.release();
    talk.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.actions).toHaveLength(1);
  });

  it("sends them now while muted, which is the only way then", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    talk.toggleMute();
    talk.setFiles(["/a.png"]);
    talk.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(filesOf(dingus.actions[0])).toEqual(["/a.png"]);
    expect(talk.getSnapshot().muted).toBe(true);
  });

  it("sends them now into his turn while he works, or as a new chat", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps, view({ working: true }));
    talk.setFiles(["/a.png"]);
    talk.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.actions[0]).toMatchObject({ type: "steer_session", files: ["/a.png"] });
    talk.stop();

    const fresh = core();
    const chat = await begin(fresh.deps, null);
    chat.setFiles(["/b.pdf"]);
    chat.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(fresh.started).toEqual([
      { text: "Please inspect the attached files.", files: ["/b.pdf"] },
    ]);
  });

  it("waits for an upload under way before sending now", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    const upload = pending();
    void talk.attaching(upload.picked);
    talk.setFiles(["/a.png"]);
    talk.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.actions).toEqual([]);
    talk.setFiles((current) => [...current, "/b.pdf"]);
    upload.finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(filesOf(dingus.actions[0])).toEqual(["/a.png", "/b.pdf"]);
  });
});

describe("pausing playback with muting and attached files", () => {
  it("resumes paused playback when muting drops what was being heard", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    await frames(600, LOUD);
    expect(playing[0]?.stopped).toBe(true);
    talk.toggleMute();
    expect(playing).toHaveLength(2);
    expect(playing[1]?.stopped).toBe(false);
    expect(talk.getSnapshot()).toMatchObject({ phase: "speaking", muted: true, words: "" });
    expect(dingus.cancelled).toEqual([]);
  });

  it("stays paused when muted until a turn that already ended is decided", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    await frames(600, LOUD);
    dingus.hearEvent({ type: "words", text: "Okay." });
    await frames(FINISHED_SILENCE_MS, 0);
    talk.toggleMute();
    expect(playing).toHaveLength(1);
    expect(talk.getSnapshot().phase).toBe("heard");
    dingus.hearEvent({ type: "heard", text: "Okay." });
    await vi.advanceTimersByTimeAsync(0);
    expect(playing).toHaveLength(2);
    expect(talk.getSnapshot()).toMatchObject({ phase: "speaking", muted: true });
  });

  it("holds incoming audio while a turn waits for a file being picked", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speakChunk(0, 12_000);
    await frames(600, LOUD);
    const pick = pending();
    void talk.attaching(pick.picked);
    await dingus.say("Look at this screenshot.");
    dingus.speakChunk(0, 12_000);
    expect(playing).toHaveLength(1);
    expect(talk.getSnapshot().phase).toBe("heard");
    talk.setFiles(["/a.png"]);
    pick.finish();
    await vi.advanceTimersByTimeAsync(0);
    expect(playing).toHaveLength(1);
    expect(dingus.cancelled).toEqual(["session"]);
    expect(filesOf(dingus.actions[0])).toEqual(["/a.png"]);
  });

  it("holds new audio when files are sent while the person is speaking", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    dingus.speakChunk(0, 12_000);
    dingus.finishLine(0);
    await frames(600, LOUD);
    talk.setFiles(["/a.png"]);
    talk.sendFiles();
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.actions).toHaveLength(1);
    dingus.speakChunk(1, 12_000);
    dingus.finishLine(1);
    expect(playing).toHaveLength(1);
    expect(talk.getSnapshot().phase).toBe("hearing");
  });
});

describe("turn timing and pause detection", () => {
  it("keeps a long uninterrupted message in one turn past 30 s and the idle limit", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    // Speak continuously for longer than the old 30 s cap and the 2-minute idle limit.
    await frames(IDLE_LIMIT_MS + 10_000, LOUD);
    expect(talk.active).toBe(true);
    expect(talk.getSnapshot().phase).toBe("hearing");
    expect(dingus.commits).toEqual([]);
    expect(dingus.actions).toEqual([]);

    dingus.hearEvent({ type: "words", text: "That's the whole plan." });
    await frames(FINISHED_SILENCE_MS, 0);
    dingus.hearEvent({ type: "heard", text: "That's the whole plan." });
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.commits).toEqual([true]);
    expect(dingus.actions).toHaveLength(1);
  });

  it("survives a mid-thought pause and a brief pause between sentences under balanced timing", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);

    // Unfinished thought: 3.5 s pause to think does not cut off.
    await frames(600, LOUD);
    dingus.hearEvent({ type: "words", text: "I want to check the payments stream and" });
    await frames(3500, 0);
    expect(talk.getSnapshot().phase).toBe("hearing");
    expect(dingus.commits).toEqual([]);

    // Resume speaking and finish sentence 1; a 1.2 s breath before sentence 2 does not cut off.
    await frames(600, LOUD);
    dingus.hearEvent({ type: "words", text: "I want to check the payments stream." });
    await frames(1200, 0);
    expect(talk.getSnapshot().phase).toBe("hearing");
    expect(dingus.commits).toEqual([]);

    // Continue with sentence 2, then pause for the finished-sentence threshold: sends promptly.
    await frames(600, LOUD);
    dingus.hearEvent({
      type: "words",
      text: "I want to check the payments stream. Also look at checkout.",
    });
    await frames(FINISHED_SILENCE_MS, 0);
    dingus.hearEvent({
      type: "heard",
      text: "I want to check the payments stream. Also look at checkout.",
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(dingus.commits).toEqual([true]);
    expect(dingus.actions).toHaveLength(1);
  });

  it("ends an unfinished turn at the longest pause", async () => {
    const dingus = core();
    const talk = await begin(dingus.deps);
    await frames(600, LOUD);
    dingus.hearEvent({ type: "words", text: "Check the payments stream and" });
    await frames(VOICE_PAUSE_TIMINGS[DEFAULT_VOICE_PAUSE].endSilenceMs + 400, 0);
    expect(talk.getSnapshot().phase).toBe("heard");
    expect(dingus.commits).toEqual([true]);
  });

  it("respects quick and patient pause presets", async () => {
    // Quick: sends after 1 s on a finished sentence.
    const quickCore = core();
    const quickTalk = await begin(quickCore.deps);
    quickTalk.setPause("quick");
    await frames(600, LOUD);
    quickCore.hearEvent({ type: "words", text: "What needs me?" });
    await frames(VOICE_PAUSE_TIMINGS.quick.finishedPauseMs + 400, 0);
    expect(quickCore.commits).toEqual([true]);
    quickTalk.stop();

    // Patient: waits past 2 s on a finished sentence, then sends after 2.5 s.
    const patientCore = core();
    const patientTalk = await begin(patientCore.deps);
    patientTalk.setPause("patient");
    await frames(600, LOUD);
    patientCore.hearEvent({ type: "words", text: "What needs me?" });
    await frames(2000, 0);
    expect(patientTalk.getSnapshot().phase).toBe("hearing");
    expect(patientCore.commits).toEqual([]);
    await frames(900, 0);
    expect(patientCore.commits).toEqual([true]);
    patientTalk.stop();
  });
});
