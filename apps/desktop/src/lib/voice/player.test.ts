import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { encodePcm, SPEECH_SAMPLE_RATE } from "./pcm";
import { playSample, PREBUFFER_SECONDS, VoicePlayer } from "./player";

interface ScheduledSource {
  startTime: number;
  duration: number;
  sampleCount: number;
  stopped: boolean;
  onended: (() => void) | null;
}

class FakeNode {
  gain = {
    value: 1,
    cancelScheduledValues: () => undefined,
    setTargetAtTime: () => undefined,
  };
  frequencyBinCount = 128;
  fftSize = 256;
  minDecibels = -90;
  maxDecibels = -30;
  smoothingTimeConstant = 0.4;
  connect() {
    return undefined;
  }
  getByteFrequencyData() {
    return undefined;
  }
  getFloatTimeDomainData() {
    return undefined;
  }
}

interface FakeBuffer {
  length: number;
  duration: number;
  copyToChannel: () => void;
}

interface FakeSource {
  buffer: FakeBuffer | null;
  onended: (() => void) | null;
  connect: () => void;
  start: (when?: number) => void;
  stop: () => void;
}

let currentTime = 0;
let closed = false;
let scheduled: ScheduledSource[] = [];

class FakeAudioContext {
  state: AudioContextState = "running";
  destination = {};

  get currentTime(): number {
    return currentTime;
  }

  createGain = () => new FakeNode();
  createAnalyser = () => new FakeNode();
  createBuffer = (_channels: number, length: number, sampleRate: number): FakeBuffer => ({
    length,
    duration: length / sampleRate,
    copyToChannel: () => undefined,
  });
  createBufferSource = (): FakeSource => {
    const entry: ScheduledSource = {
      startTime: 0,
      duration: 0,
      sampleCount: 0,
      stopped: false,
      onended: null,
    };
    const source: FakeSource = {
      buffer: null,
      get onended() {
        return entry.onended;
      },
      set onended(fn: (() => void) | null) {
        entry.onended = fn;
      },
      connect: () => undefined,
      start: (when = 0) => {
        entry.startTime = when;
        entry.duration = source.buffer?.duration ?? 0;
        entry.sampleCount = source.buffer?.length ?? 0;
        scheduled.push(entry);
      },
      stop: () => {
        entry.stopped = true;
      },
    };
    return source;
  };
  resume = () => {
    this.state = "running";
    return Promise.resolve();
  };
  close = () => {
    closed = true;
    return Promise.resolve();
  };
}

/** Encodes `ms` of 24 kHz mono silence as base64 PCM. */
function pcmMs(ms: number): string {
  return encodePcm(new Float32Array(Math.round((SPEECH_SAMPLE_RATE * ms) / 1000)));
}

/** Ends every source that has finished by `currentTime`. */
function endFinished() {
  for (const source of scheduled) {
    if (
      !source.stopped &&
      source.onended !== null &&
      source.startTime + source.duration <= currentTime
    ) {
      const cb = source.onended;
      source.onended = null;
      cb();
    }
  }
}

beforeEach(() => {
  currentTime = 0;
  closed = false;
  scheduled = [];
  vi.stubGlobal("AudioContext", FakeAudioContext);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("VoicePlayer", () => {
  it("pre-buffers cold starts past one HTTP/2 frame before scheduling audio", () => {
    const player = new VoicePlayer();
    expect(PREBUFFER_SECONDS).toBeGreaterThan(16_384 / 2 / SPEECH_SAMPLE_RATE);

    // One 16 KiB frame (~341 ms): held until more audio arrives so a pause after it doesn't skip.
    player.enqueue(encodePcm(new Float32Array(8192)));
    expect(scheduled).toHaveLength(0);
    expect(player.speaking).toBe(true);

    // Second chunk pushes buffered audio past the pre-buffer watermark and plays as one buffer.
    player.enqueue(pcmMs(150));
    expect(scheduled).toHaveLength(1);
    const first = scheduled[0];
    expect(first?.sampleCount).toBe(8192 + Math.round((SPEECH_SAMPLE_RATE * 150) / 1000));
    expect(first?.startTime).toBeCloseTo(0.03, 5);
  });

  it("flushes a short line on endLine and fires onIdle when it finishes", () => {
    const player = new VoicePlayer();
    let idleCount = 0;
    player.onIdle = () => {
      idleCount += 1;
    };

    player.enqueue(pcmMs(120));
    expect(scheduled).toHaveLength(0);
    expect(idleCount).toBe(0);

    player.endLine();
    expect(scheduled).toHaveLength(1);
    expect(scheduled[0]?.duration).toBeCloseTo(0.12, 4);
    expect(idleCount).toBe(0);

    currentTime = 0.2;
    endFinished();
    expect(idleCount).toBe(1);
    expect(player.speaking).toBe(false);
  });

  it("joins a chunk arriving within LEAD_SECONDS of nextTime without a gap", () => {
    const player = new VoicePlayer();
    player.enqueue(pcmMs(500));
    expect(scheduled).toHaveLength(1);
    const first = scheduled[0];
    expect(first).toBeDefined();
    const firstEnd = (first?.startTime ?? 0) + (first?.duration ?? 0);

    // Arrives 10 ms before the first buffer finishes (inside the 30 ms lead window).
    currentTime = firstEnd - 0.01;
    player.enqueue(pcmMs(200));

    expect(scheduled).toHaveLength(2);
    expect(scheduled[1]?.startTime).toBeCloseTo(firstEnd, 6);
  });

  it("does not fire onIdle on a mid-stream underrun before endLine", () => {
    const player = new VoicePlayer();
    let idleCount = 0;
    player.onIdle = () => {
      idleCount += 1;
    };

    player.enqueue(pcmMs(500));
    expect(scheduled).toHaveLength(1);

    // Stream stalls long enough for the first buffer to finish playing.
    currentTime = 1.0;
    endFinished();
    expect(idleCount).toBe(0);
    expect(player.speaking).toBe(true);

    // Later chunks still play, and onIdle fires only after endLine and playback finishes.
    player.enqueue(pcmMs(200));
    player.endLine();
    expect(scheduled).toHaveLength(2);
    expect(idleCount).toBe(0);

    currentTime = 2.0;
    endFinished();
    expect(idleCount).toBe(1);
    expect(player.speaking).toBe(false);
  });

  it("fires onIdle on endLine if a mid-stream underrun already drained all audio", () => {
    const player = new VoicePlayer();
    let idleCount = 0;
    player.onIdle = () => {
      idleCount += 1;
    };

    player.enqueue(pcmMs(500));
    currentTime = 1.0;
    endFinished();
    expect(idleCount).toBe(0);

    player.endLine();
    expect(idleCount).toBe(1);
    expect(player.speaking).toBe(false);
  });

  it("schedules a back-to-back line directly without re-buffering while still playing", () => {
    const player = new VoicePlayer();
    player.enqueue(pcmMs(500));
    player.endLine();
    const first = scheduled[0];
    const firstEnd = (first?.startTime ?? 0) + (first?.duration ?? 0);

    // Second line begins while the first is still playing.
    currentTime = 0.1;
    player.enqueue(pcmMs(100));
    expect(scheduled).toHaveLength(2);
    expect(scheduled[1]?.startTime).toBeCloseTo(firstEnd, 6);
  });

  it("drops pre-buffered audio and fires onIdle when cancelled before playback starts", () => {
    const player = new VoicePlayer();
    let idleCount = 0;
    player.onIdle = () => {
      idleCount += 1;
    };

    player.enqueue(pcmMs(100));
    expect(scheduled).toHaveLength(0);
    expect(player.speaking).toBe(true);

    player.cancel();
    expect(player.speaking).toBe(false);
    expect(idleCount).toBe(1);
    // Subsequent endLine after cancel is a no-op.
    player.endLine();
    expect(scheduled).toHaveLength(0);
    expect(idleCount).toBe(1);
  });
});

describe("playSample", () => {
  it("keeps playing to the end even when early chunks stall during loading", async () => {
    let releaseRest: () => void = () => undefined;
    let finished = false;
    const playing = playSample(async (onChunk) => {
      // Early small chunk followed by a pause while the server synthesizes the rest.
      onChunk(pcmMs(100));
      await new Promise<void>((resolve) => {
        releaseRest = resolve;
      });
      onChunk(pcmMs(500));
      onChunk(pcmMs(500));
    }).then(() => {
      finished = true;
    });

    await Promise.resolve();
    await Promise.resolve();
    // Even if time passes before the next chunk arrives, the sample hasn't ended or closed.
    currentTime = 0.5;
    endFinished();
    await Promise.resolve();
    expect(finished).toBe(false);
    expect(closed).toBe(false);

    // Rest of the sample arrives and load() completes.
    releaseRest();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    expect(finished).toBe(false);
    expect(closed).toBe(false);
    expect(scheduled.length).toBeGreaterThan(0);

    // Only once all scheduled audio has finished playing does playSample resolve and close.
    currentTime = 5.0;
    endFinished();
    await playing;
    expect(finished).toBe(true);
    expect(closed).toBe(true);
  });

  it("plays a short sample under the pre-buffer threshold", async () => {
    let finished = false;
    const playing = playSample((onChunk) => {
      onChunk(pcmMs(150));
      return Promise.resolve();
    }).then(() => {
      finished = true;
    });

    await Promise.resolve();
    await Promise.resolve();
    expect(scheduled).toHaveLength(1);
    expect(finished).toBe(false);

    currentTime = 1.0;
    endFinished();
    await playing;
    expect(finished).toBe(true);
    expect(closed).toBe(true);
  });

  it("returns immediately when no chunks are loaded", async () => {
    await playSample(() => Promise.resolve());
    expect(scheduled).toHaveLength(0);
    expect(closed).toBe(true);
  });
});
