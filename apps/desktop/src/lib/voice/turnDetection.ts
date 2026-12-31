/**
 * Hearing when the person talks to Dingus, from mic levels alone. Pure: the
 * caller feeds it a level and the time for each short audio frame.
 */
import type { OracleVoicePause } from "../../bindings/OracleVoicePause";

/** Whether Dingus is quiet (listening) or talking (so it takes more to count). */
export type DetectorMode = "listening" | "speaking";

export type DetectorEvent =
  /** The person started talking. While Dingus talks, duck his voice now. */
  | { type: "speech_start"; interrupting: boolean }
  /** They paused long enough: send what they said. */
  | { type: "speech_end"; durationMs: number }
  /** Too short to be words: throw it away. */
  | { type: "dropped" };

export interface PauseTiming {
  /** A pause this long ends the turn when the words so far sound finished. */
  finishedPauseMs: number;
  /** The longest pause before the turn ends anyway, however unfinished it sounds. */
  endSilenceMs: number;
}

/** Silence thresholds for each pause preset. */
export const VOICE_PAUSE_TIMINGS: Record<OracleVoicePause, PauseTiming> = {
  quick: { finishedPauseMs: 1000, endSilenceMs: 3000 },
  balanced: { finishedPauseMs: 1500, endSilenceMs: 4500 },
  patient: { finishedPauseMs: 2500, endSilenceMs: 6000 },
};

export const DEFAULT_VOICE_PAUSE: OracleVoicePause = "balanced";

export interface DetectorConfig {
  /** The lowest level that can start speech while Dingus is quiet. */
  startLevel: number;
  /** The lowest level that can start speech while Dingus talks (his own voice can leak in). */
  interruptLevel: number;
  /** How far above the room's noise speech has to be, while he's quiet / while he talks. */
  startMargin: number;
  interruptMargin: number;
  /** Below this (or the noise plus a little), it's quiet again. */
  endLevel: number;
  /** How long a level must hold to count as speech. */
  startMs: number;
  /** The longest pause before the turn ends anyway, however unfinished it sounds. The
   *  conversation ends it sooner when the words sound finished (`quietMs`, `end`). */
  endSilenceMs: number;
  /** Anything shorter is a cough or a click. */
  minSpeechMs: number;
  /** Optional cap on continuous speech; null lets a person talk until they pause. */
  maxSpeechMs: number | null;
}

export const DEFAULT_DETECTOR: DetectorConfig = {
  startLevel: 0.12,
  interruptLevel: 0.3,
  startMargin: 0.12,
  interruptMargin: 0.25,
  endLevel: 0.08,
  startMs: 120,
  // Long enough to think mid-sentence; a finished sentence ends sooner.
  endSilenceMs: VOICE_PAUSE_TIMINGS[DEFAULT_VOICE_PAUSE].endSilenceMs,
  minSpeechMs: 300,
  maxSpeechMs: null,
};

/** A frame's loudness (RMS of samples in -1…1) as a level from 0 (−50 dB) to 1 (0 dB). */
export function levelOf(rms: number): number {
  if (!(rms > 0)) return 0;
  const decibels = 20 * Math.log10(rms);
  return Math.max(0, Math.min(1, (decibels + 50) / 50));
}

export class TurnDetector {
  private config: DetectorConfig;
  /** The room's noise, learned while nobody talks. */
  private floor = 0;
  private seeded = false;
  private candidateSince: number | null = null;
  private speechSince: number | null = null;
  private silenceSince: number | null = null;

  constructor(config: Partial<DetectorConfig> = {}) {
    this.config = { ...DEFAULT_DETECTOR, ...config };
  }

  /** Updates detector thresholds in place (for example when the pause setting changes). */
  configure(config: Partial<DetectorConfig>): void {
    this.config = { ...this.config, ...config };
  }

  /** Whether the person is talking right now. */
  get hearing(): boolean {
    return this.speechSince !== null;
  }

  /** The current noise level, for tests and the level ring. */
  get noiseFloor(): number {
    return this.floor;
  }

  push(level: number, now: number, mode: DetectorMode): DetectorEvent | null {
    const c = this.config;
    if (!this.seeded) {
      // The first frame is the room as the mic opens (capped, in case someone is already talking).
      this.floor = Math.min(level, c.interruptLevel);
      this.seeded = true;
      return null;
    }
    if (this.speechSince === null) {
      const interrupting = mode === "speaking";
      const threshold = interrupting
        ? Math.max(c.interruptLevel, this.floor + c.interruptMargin)
        : Math.max(c.startLevel, this.floor + c.startMargin);
      if (level >= threshold) {
        this.candidateSince ??= now;
        if (now - this.candidateSince >= c.startMs) {
          this.speechSince = this.candidateSince;
          this.candidateSince = null;
          this.silenceSince = null;
          return { type: "speech_start", interrupting };
        }
        return null;
      }
      this.candidateSince = null;
      // Learn the room only from quiet frames, slowly, so speech doesn't teach it.
      if (level < this.floor + c.startMargin) this.floor = this.floor * 0.98 + level * 0.02;
      return null;
    }

    const started = this.speechSince;
    if (c.maxSpeechMs !== null && now - started >= c.maxSpeechMs) {
      this.reset();
      return { type: "speech_end", durationMs: now - started };
    }
    const quiet = level < Math.max(c.endLevel, this.floor + c.endLevel * 0.75);
    if (!quiet) {
      this.silenceSince = null;
      return null;
    }
    this.silenceSince ??= now;
    if (now - this.silenceSince < c.endSilenceMs) return null;
    const durationMs = this.silenceSince - started;
    this.reset();
    return durationMs < c.minSpeechMs ? { type: "dropped" } : { type: "speech_end", durationMs };
  }

  /** How long it's been quiet in the turn being heard; 0 while they talk or between turns. */
  quietMs(now: number): number {
    if (this.speechSince === null || this.silenceSince === null) return 0;
    return now - this.silenceSince;
  }

  /** Ends the turn being heard now (its words sound finished). Null between turns. */
  end(now: number): DetectorEvent | null {
    const started = this.speechSince;
    if (started === null) return null;
    const durationMs = (this.silenceSince ?? now) - started;
    this.reset();
    return durationMs < this.config.minSpeechMs
      ? { type: "dropped" }
      : { type: "speech_end", durationMs };
  }

  /** Forgets the turn being heard (a key was pressed, so it's typing, not talking). */
  drop(): boolean {
    const was = this.speechSince !== null || this.candidateSince !== null;
    this.reset();
    return was;
  }

  private reset() {
    this.candidateSince = null;
    this.speechSince = null;
    this.silenceSince = null;
  }
}

/** Words a thought doesn't end on: someone who stops here is still thinking. */
const TRAILING = new Set([
  "a",
  "an",
  "the",
  "and",
  "or",
  "but",
  "so",
  "like",
  "to",
  "of",
  "for",
  "with",
  "in",
  "on",
  "at",
  "about",
  "because",
  "that",
  "then",
  "if",
  "um",
  "uh",
  "my",
  "your",
  "this",
  "gonna",
  "wanna",
  "gotta",
  "just",
  "maybe",
  "er",
  "hmm",
  "mm",
  "our",
  "their",
  "its",
  "while",
  "unless",
  "whether",
  "although",
  "until",
  "i'm",
  "we're",
  "you're",
  "they're",
  "it's",
  "let's",
  "i'll",
  "we'll",
  "i've",
  "we've",
  "i'd",
  "we'd",
  "there's",
  "here's",
]);

/**
 * Whether live words sound like a finished thought: a sentence that ends in . ? or !,
 * not trailing off ("…", "...") and not ending on a word like "and" or "a".
 */
export function looksFinished(text: string): boolean {
  const trimmed = text.trim();
  if (trimmed === "" || trimmed.endsWith("…") || trimmed.endsWith("..")) return false;
  if (!/[.?!]["')\]]*$/.test(trimmed)) return false;
  const words = normalizeWords(trimmed).split(" ");
  const last = words[words.length - 1] ?? "";
  return !TRAILING.has(last);
}

/** What speech-to-text makes of silence, breath, or a room. */
const PHANTOMS = new Set([
  "you",
  "thank you",
  "thanks",
  "thank you very much",
  "thanks for watching",
  "thank you for watching",
  "bye",
  "uh",
  "um",
  "hmm",
  "mm",
  "subtitles by the amara org community",
]);

/** Lowercase words without punctuation. */
export function normalizeWords(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s']/gu, " ")
    .replace(/\s+/g, " ")
    .trim();
}

/** Whether a transcript is something speech-to-text invented, not words the person said. */
export function isPhantom(text: string, durationMs: number): boolean {
  const words = normalizeWords(text);
  if (words === "") return true;
  return durationMs < 1500 && PHANTOMS.has(words);
}
