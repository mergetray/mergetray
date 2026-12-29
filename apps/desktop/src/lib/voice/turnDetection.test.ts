import { describe, expect, it } from "vitest";

import {
  DEFAULT_DETECTOR,
  DEFAULT_VOICE_PAUSE,
  TurnDetector,
  VOICE_PAUSE_TIMINGS,
  isPhantom,
  levelOf,
  looksFinished,
  normalizeWords,
  type DetectorEvent,
  type DetectorMode,
} from "./turnDetection";

const FRAME = 20;

/** Feeds `level` for `ms`, from `start`; returns the events and the time after. */
function feed(
  detector: TurnDetector,
  level: number,
  ms: number,
  start: number,
  mode: DetectorMode = "listening",
): { events: DetectorEvent[]; end: number } {
  const events: DetectorEvent[] = [];
  let now = start;
  for (; now < start + ms; now += FRAME) {
    const event = detector.push(level, now, mode);
    if (event !== null) events.push(event);
  }
  return { events, end: now };
}

describe("levelOf", () => {
  it("maps −50 dB…0 dB onto 0…1", () => {
    expect(levelOf(0)).toBe(0);
    expect(levelOf(1)).toBe(1);
    expect(levelOf(10 ** (-25 / 20))).toBeCloseTo(0.5);
    expect(levelOf(10 ** (-70 / 20))).toBe(0);
  });
});

describe("TurnDetector", () => {
  it("hears speech that holds, then ends it after a pause", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 500, 0);
    expect(t.events).toEqual([]);
    t = feed(detector, 0.6, 1000, t.end);
    expect(t.events).toEqual([{ type: "speech_start", interrupting: false }]);
    expect(detector.hearing).toBe(true);
    t = feed(detector, 0.02, DEFAULT_DETECTOR.endSilenceMs + 100, t.end);
    expect(t.events).toHaveLength(1);
    const [ended] = t.events;
    expect(ended?.type).toBe("speech_end");
    if (ended?.type === "speech_end") expect(ended.durationMs).toBeGreaterThanOrEqual(1000);
    expect(detector.hearing).toBe(false);
  });

  it("waits through a thinking pause mid-sentence", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 500, 0);
    t = feed(detector, 0.6, 1500, t.end);
    // "…we can find, like a…" and a few seconds to think: still the same turn.
    t = feed(detector, 0.02, 3500, t.end);
    expect(t.events).toEqual([]);
    expect(detector.hearing).toBe(true);
    t = feed(detector, 0.6, 800, t.end);
    expect(t.events).toEqual([]);
  });

  it("says how long it's been quiet, and ends the turn when asked", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 500, 0);
    t = feed(detector, 0.6, 1000, t.end);
    expect(detector.quietMs(t.end)).toBe(0);
    t = feed(detector, 0.02, 800, t.end);
    expect(t.events).toEqual([]);
    expect(detector.quietMs(t.end)).toBeGreaterThanOrEqual(700);
    const ended = detector.end(t.end);
    expect(ended?.type).toBe("speech_end");
    if (ended?.type === "speech_end") expect(ended.durationMs).toBeGreaterThanOrEqual(1000);
    expect(detector.hearing).toBe(false);
    expect(detector.quietMs(t.end)).toBe(0);
    expect(detector.end(t.end)).toBeNull();
  });

  it("ignores a level below the minimum, however quiet the room", () => {
    const detector = new TurnDetector();
    const t = feed(detector, 0.1, 2000, 0);
    expect(t.events).toEqual([]);
  });

  it("ignores a blip shorter than the hold time", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 200, 0);
    t = feed(detector, 0.8, DEFAULT_DETECTOR.startMs - FRAME, t.end);
    t = feed(detector, 0.02, 1000, t.end);
    expect(t.events).toEqual([]);
  });

  it("drops a sound too short to be words", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 200, 0);
    t = feed(detector, 0.7, 200, t.end);
    expect(t.events).toEqual([{ type: "speech_start", interrupting: false }]);
    t = feed(detector, 0.02, DEFAULT_DETECTOR.endSilenceMs + 200, t.end);
    expect(t.events).toEqual([{ type: "dropped" }]);
  });

  it("takes more to count while Dingus talks", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 200, 0, "speaking");
    // His own voice leaking in, at a speaking level that would start a turn otherwise.
    t = feed(detector, 0.25, 1000, t.end, "speaking");
    expect(t.events).toEqual([]);
    t = feed(detector, 0.7, 300, t.end, "speaking");
    expect(t.events).toEqual([{ type: "speech_start", interrupting: true }]);
  });

  it("adapts to a noisy room", () => {
    const detector = new TurnDetector();
    // Steady noise above the minimum is the room, not speech.
    let t = feed(detector, 0.15, 3000, 0);
    expect(t.events).toEqual([]);
    expect(detector.noiseFloor).toBeGreaterThan(0.1);
    t = feed(detector, 0.6, 500, t.end);
    expect(t.events).toEqual([{ type: "speech_start", interrupting: false }]);
  });

  it("lets continuous speech run without a forced cutoff by default", () => {
    const detector = new TurnDetector();
    expect(DEFAULT_DETECTOR.maxSpeechMs).toBeNull();
    expect(DEFAULT_DETECTOR.endSilenceMs).toBe(
      VOICE_PAUSE_TIMINGS[DEFAULT_VOICE_PAUSE].endSilenceMs,
    );
    let t = feed(detector, 0.02, 200, 0);
    t = feed(detector, 0.7, 90_000, t.end);
    expect(t.events).toEqual([{ type: "speech_start", interrupting: false }]);
    expect(detector.hearing).toBe(true);
    t = feed(detector, 0.02, DEFAULT_DETECTOR.endSilenceMs + 100, t.end);
    expect(t.events).toHaveLength(1);
    expect(t.events[0]?.type).toBe("speech_end");
  });

  it("still enforces an explicit maxSpeechMs cap when configured", () => {
    const detector = new TurnDetector({ maxSpeechMs: 2000 });
    let t = feed(detector, 0.02, 200, 0);
    t = feed(detector, 0.7, 2100, t.end);
    expect(t.events.map((event) => event.type)).toEqual(["speech_start", "speech_end"]);
  });

  it("updates endSilenceMs when reconfigured", () => {
    const detector = new TurnDetector();
    detector.configure({ endSilenceMs: VOICE_PAUSE_TIMINGS.quick.endSilenceMs });
    let t = feed(detector, 0.02, 200, 0);
    t = feed(detector, 0.7, 600, t.end);
    t = feed(detector, 0.02, VOICE_PAUSE_TIMINGS.quick.endSilenceMs + 100, t.end);
    expect(t.events.map((event) => event.type)).toEqual(["speech_end"]);
  });

  it("drops the turn being heard when a key is pressed", () => {
    const detector = new TurnDetector();
    let t = feed(detector, 0.02, 200, 0);
    t = feed(detector, 0.7, 500, t.end);
    expect(detector.drop()).toBe(true);
    expect(detector.hearing).toBe(false);
    t = feed(detector, 0.02, 1500, t.end);
    expect(t.events).toEqual([]);
    expect(detector.drop()).toBe(false);
  });
});

describe("isPhantom", () => {
  it("drops what speech-to-text invents from silence", () => {
    expect(isPhantom("", 2000)).toBe(true);
    expect(isPhantom(" ... ", 2000)).toBe(true);
    expect(isPhantom("Thank you.", 800)).toBe(true);
    expect(isPhantom("Thanks for watching!", 600)).toBe(true);
    expect(isPhantom("you", 400)).toBe(true);
  });

  it("keeps real words, and the same words said at length", () => {
    expect(isPhantom("What needs me?", 900)).toBe(false);
    expect(isPhantom("Thank you.", 2500)).toBe(false);
    expect(isPhantom("Stop", 400)).toBe(false);
  });
});

describe("normalizeWords", () => {
  it("lowercases and drops punctuation", () => {
    expect(normalizeWords("  Wait, what?! ")).toBe("wait what");
    expect(normalizeWords("It's ready.")).toBe("it's ready");
  });
});

describe("looksFinished", () => {
  it("is done after a whole sentence", () => {
    expect(looksFinished("Take me to the payments stream.")).toBe(true);
    expect(looksFinished("What needs me?")).toBe(true);
    expect(looksFinished("Stop!")).toBe(true);
    expect(looksFinished("Where is that from?")).toBe(true);
    expect(looksFinished("Check the tests though.")).toBe(true);
  });

  it("waits when they trail off or haven't ended the thought", () => {
    expect(looksFinished("Make a stream that we can find, like a")).toBe(false);
    expect(looksFinished("Make a stream that we can find, like a…")).toBe(false);
    expect(looksFinished("so I was thinking...")).toBe(false);
    expect(looksFinished("Check the payments stream and.")).toBe(false);
    expect(looksFinished("Check the payments stream")).toBe(false);
    expect(looksFinished("All right, I'm gonna.")).toBe(false);
    expect(looksFinished("So I wanna.")).toBe(false);
    expect(looksFinished("I just.")).toBe(false);
    expect(looksFinished("All right, I'm.")).toBe(false);
    expect(looksFinished("So let's.")).toBe(false);
    expect(looksFinished("I think it's.")).toBe(false);
    expect(looksFinished("Run it while.")).toBe(false);
    expect(looksFinished("Check it unless.")).toBe(false);
    expect(looksFinished("Look at our.")).toBe(false);
    expect(looksFinished("Hmm.")).toBe(false);
    expect(looksFinished("")).toBe(false);
  });
});
