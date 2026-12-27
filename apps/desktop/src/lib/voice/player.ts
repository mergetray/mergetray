/**
 * Plays Dingus's voice: audio lines from the core, back to back, through one
 * Web Audio graph with a gain for ducking and an analyser for his glow.
 */
import { decodePcm, joinSamples, SPEECH_SAMPLE_RATE } from "./pcm";
import { levelOf } from "./turnDetection";

/** His volume while the person talks over him. */
const DUCKED = 0.15;
/** About 80 ms to duck or come back. */
const DUCK_TIME_CONSTANT = 0.027;
/** A little slack so a line starting from idle doesn't click in. */
const LEAD_SECONDS = 0.03;
/**
 * Audio held before starting from idle, so an early pause between streaming chunks
 * doesn't skip. Exceeds one 16 KiB HTTP/2 frame (~341 ms at 24 kHz 16-bit mono).
 */
export const PREBUFFER_SECONDS = 0.4;
const PREBUFFER_SAMPLES = Math.round(SPEECH_SAMPLE_RATE * PREBUFFER_SECONDS);

export class VoicePlayer {
  private readonly context: AudioContext;
  private readonly gain: GainNode;
  private readonly analyser: AnalyserNode;
  private readonly samples: Float32Array<ArrayBuffer>;
  private readonly bands: Uint8Array<ArrayBuffer>;
  private readonly sources = new Set<AudioBufferSourceNode>();
  private pending: Float32Array<ArrayBuffer>[] = [];
  private pendingSamples = 0;
  private streaming = false;
  private playedSinceIdle = false;
  private nextTime = 0;
  /** Called when the last scheduled audio has played. */
  onIdle: (() => void) | null = null;

  constructor() {
    this.context = new AudioContext();
    this.gain = this.context.createGain();
    this.analyser = this.context.createAnalyser();
    // The same bands as the mic's, so his bars read like the person's.
    this.analyser.fftSize = 256;
    this.analyser.smoothingTimeConstant = 0.4;
    this.analyser.minDecibels = -90;
    this.analyser.maxDecibels = -30;
    this.samples = new Float32Array(this.analyser.fftSize);
    this.bands = new Uint8Array(this.analyser.frequencyBinCount);
    this.gain.connect(this.analyser);
    this.analyser.connect(this.context.destination);
  }

  /**
   * Browsers start audio suspended until a click; the mic button is one. WebKit also
   * interrupts audio that was playing when the mic opens (a state outside the standard
   * list), so anything but running needs resuming.
   */
  async resume(): Promise<void> {
    if (this.context.state !== "running") await this.context.resume();
  }

  /** Whether anything is playing, pre-buffering, or waiting for more of the current line. */
  get speaking(): boolean {
    return this.sources.size > 0 || this.pendingSamples > 0 || this.streaming;
  }

  /** Plays a chunk of 24 kHz PCM (base64) right after what's already scheduled. */
  enqueue(pcm: string): void {
    const samples = decodePcm(pcm);
    if (samples.length === 0) return;
    // Opening the mic can interrupt this context after the click that started it.
    if (this.context.state !== "running") void this.resume().catch(() => undefined);
    this.streaming = true;
    this.playedSinceIdle = true;
    if (this.sources.size > 0) {
      this.schedule(samples);
      return;
    }
    this.pending.push(samples);
    this.pendingSamples += samples.length;
    if (this.pendingSamples >= PREBUFFER_SAMPLES) this.flushPending();
  }

  /** Marks the current streamed line complete, flushing any audio still pre-buffering. */
  endLine(): void {
    this.flushPending();
    this.streaming = false;
    if (this.sources.size === 0) this.finish();
  }

  private flushPending(): void {
    if (this.pending.length === 0) return;
    const combined = this.pending.length === 1 ? this.pending[0] : joinSamples(this.pending);
    this.pending = [];
    this.pendingSamples = 0;
    if (combined !== undefined) this.schedule(combined);
  }

  private schedule(samples: Float32Array<ArrayBuffer>): void {
    if (samples.length === 0) return;
    if (this.context.state !== "running") void this.resume().catch(() => undefined);
    const buffer = this.context.createBuffer(1, samples.length, SPEECH_SAMPLE_RATE);
    buffer.copyToChannel(samples, 0);
    const source = this.context.createBufferSource();
    source.buffer = buffer;
    source.connect(this.gain);
    const now = this.context.currentTime;
    // Only add lead slack from idle or after an underrun; never open a gap mid-stream.
    const start = this.nextTime > now ? this.nextTime : now + LEAD_SECONDS;
    source.start(start);
    this.nextTime = start + buffer.duration;
    this.sources.add(source);
    source.onended = () => {
      this.sources.delete(source);
      if (this.sources.size === 0 && !this.streaming && this.pendingSamples === 0) {
        this.finish();
      }
    };
  }

  private finish(): void {
    if (!this.playedSinceIdle) return;
    this.playedSinceIdle = false;
    this.onIdle?.();
  }

  /** Drops everything playing or scheduled, at once. */
  cancel(): void {
    for (const source of this.sources) {
      source.onended = null;
      try {
        source.stop();
      } catch {
        // Already stopped.
      }
    }
    this.sources.clear();
    this.pending = [];
    this.pendingSamples = 0;
    this.streaming = false;
    this.nextTime = 0;
    this.duck(false);
    this.finish();
  }

  /** Lowers his voice while the person talks over him, or brings it back. */
  duck(on: boolean): void {
    const now = this.context.currentTime;
    this.gain.gain.cancelScheduledValues(now);
    this.gain.gain.setTargetAtTime(on ? DUCKED : 1, now, DUCK_TIME_CONSTANT);
  }

  /** His voice's frequency bands right now, 0…255 each, low to high, for his bars. */
  spectrum(): Uint8Array {
    this.analyser.getByteFrequencyData(this.bands);
    return this.bands;
  }

  /** How loud he is right now, 0…1, for his glow. */
  level(): number {
    if (this.sources.size === 0) return 0;
    this.analyser.getFloatTimeDomainData(this.samples);
    let squares = 0;
    for (const sample of this.samples) squares += sample * sample;
    return levelOf(Math.sqrt(squares / this.samples.length));
  }

  close(): void {
    this.cancel();
    void this.context.close();
  }
}

/** Plays one voice sample to the end, for Settings. */
export async function playSample(
  load: (onChunk: (pcm: string) => void) => Promise<void>,
): Promise<void> {
  const player = new VoicePlayer();
  try {
    await player.resume();
    await load((pcm) => {
      player.enqueue(pcm);
    });
    if (!player.speaking) return;
    const done = new Promise<void>((resolve) => {
      player.onIdle = resolve;
    });
    player.endLine();
    await done;
  } finally {
    player.close();
  }
}
