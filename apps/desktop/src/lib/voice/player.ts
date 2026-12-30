/**
 * Plays Dingus's voice: audio lines from the core, back to back, through one
 * Web Audio graph with pause/resume for interruptions and an analyser for his glow.
 */
import { decodePcm, joinSamples, SPEECH_SAMPLE_RATE } from "./pcm";
import { levelOf } from "./turnDetection";

export const DEFAULT_VOICE_VOLUME = 50;

/** A little slack so a line starting from idle doesn't click in. */
const LEAD_SECONDS = 0.03;
/**
 * Audio held before starting from idle, so an early pause between streaming chunks
 * doesn't skip. Exceeds one 16 KiB HTTP/2 frame (~341 ms at 24 kHz 16-bit mono).
 */
export const PREBUFFER_SECONDS = 0.4;
const PREBUFFER_SAMPLES = Math.round(SPEECH_SAMPLE_RATE * PREBUFFER_SECONDS);

interface ScheduledAudio {
  source: AudioBufferSourceNode;
  samples: Float32Array<ArrayBuffer>;
  startTime: number;
}

export class VoicePlayer {
  private readonly context: AudioContext;
  private readonly volume: WaveShaperNode;
  private readonly analyser: AnalyserNode;
  private readonly samples: Float32Array<ArrayBuffer>;
  private readonly bands: Uint8Array<ArrayBuffer>;
  private readonly sources = new Set<ScheduledAudio>();
  private pending: Float32Array<ArrayBuffer>[] = [];
  private pendingSamples = 0;
  private streaming = false;
  private playedSinceIdle = false;
  private startedPlaying = false;
  private _paused = false;
  private nextTime = 0;
  /** Called when the last scheduled audio has played. */
  onIdle: (() => void) | null = null;

  constructor(volumePercent = DEFAULT_VOICE_VOLUME) {
    this.context = new AudioContext();
    this.analyser = this.context.createAnalyser();
    // The same bands as the mic's, so his bars read like the person's.
    this.analyser.fftSize = 256;
    this.analyser.smoothingTimeConstant = 0.4;
    this.analyser.minDecibels = -90;
    this.analyser.maxDecibels = -30;
    this.samples = new Float32Array(this.analyser.fftSize);
    this.bands = new Uint8Array(this.analyser.frequencyBinCount);
    this.volume = this.context.createWaveShaper();
    this.analyser.connect(this.volume);
    this.volume.connect(this.context.destination);
    this.setVolume(volumePercent);
  }

  setVolume(percent: number): void {
    const gain = percent / DEFAULT_VOICE_VOLUME;
    if (gain <= 1) {
      this.volume.curve = gain === 1 ? null : new Float32Array([-gain, gain]);
      return;
    }
    // Boost quiet speech, tapering smoothly to unity at full scale on either side.
    const knee = gain ** 6 - 1;
    const curve = new Float32Array(2049);
    for (let i = 0; i < curve.length; i++) {
      const x = (2 * i) / (curve.length - 1) - 1;
      curve[i] = (gain * x) / (1 + knee * x ** 6) ** (1 / 6);
    }
    this.volume.curve = curve;
  }

  /**
   * Browsers start audio suspended until a click; the mic button is one. WebKit also
   * interrupts audio that was playing when the mic opens (a state outside the standard
   * list), so anything but running needs resuming.
   */
  async resume(): Promise<void> {
    if (this.context.state !== "running") await this.context.resume();
  }

  /** Whether anything is playing, pre-buffering, paused, or waiting for more of the current line. */
  get speaking(): boolean {
    return this.sources.size > 0 || this.pendingSamples > 0 || this.streaming;
  }

  /** Whether playback is paused while waiting to see if the person interrupted. */
  get paused(): boolean {
    return this._paused;
  }

  /** Plays a chunk of 24 kHz PCM (base64) right after what's already scheduled. */
  enqueue(pcm: string): void {
    const samples = decodePcm(pcm);
    if (samples.length === 0) return;
    this.streaming = true;
    this.playedSinceIdle = true;
    if (this._paused) {
      this.pending.push(samples);
      this.pendingSamples += samples.length;
      return;
    }
    // Opening the mic can interrupt this context after the click that started it.
    if (this.context.state !== "running") void this.resume().catch(() => undefined);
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
    this.streaming = false;
    if (this._paused) return;
    this.flushPending();
    if (this.sources.size === 0) this.finish();
  }

  /** Pauses active playback promptly and buffers remaining and incoming audio until resumed. */
  pause(): void {
    if (this._paused) return;
    this._paused = true;
    if (this.sources.size === 0) return;
    const now = this.context.currentTime;
    const unplayed: Float32Array<ArrayBuffer>[] = [];
    let unplayedSamples = 0;
    for (const entry of this.sources) {
      entry.source.onended = null;
      try {
        entry.source.stop();
      } catch {
        // Already stopped.
      }
      const played =
        now <= entry.startTime ? 0 : Math.round((now - entry.startTime) * SPEECH_SAMPLE_RATE);
      if (played < entry.samples.length) {
        const rest = played === 0 ? entry.samples : entry.samples.slice(played);
        unplayed.push(rest);
        unplayedSamples += rest.length;
      }
    }
    this.sources.clear();
    this.nextTime = 0;
    if (unplayed.length > 0) {
      this.pending = [...unplayed, ...this.pending];
      this.pendingSamples += unplayedSamples;
    }
  }

  /** Resumes from where playback paused, or finishes if nothing remains. */
  resumePlayback(): void {
    if (!this._paused) return;
    this._paused = false;
    if (
      this.pendingSamples > 0 &&
      (!this.streaming || this.pendingSamples >= PREBUFFER_SAMPLES || this.startedPlaying)
    ) {
      this.flushPending();
    }
    if (this.sources.size === 0 && !this.streaming && this.pendingSamples === 0) {
      this.finish();
    }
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
    source.connect(this.analyser);
    const now = this.context.currentTime;
    // Only add lead slack from idle or after an underrun; never open a gap mid-stream.
    const start = this.nextTime > now ? this.nextTime : now + LEAD_SECONDS;
    source.start(start);
    this.nextTime = start + buffer.duration;
    this.startedPlaying = true;
    const entry: ScheduledAudio = { source, samples, startTime: start };
    this.sources.add(entry);
    source.onended = () => {
      this.sources.delete(entry);
      if (this.sources.size === 0 && !this.streaming && this.pendingSamples === 0) {
        this.finish();
      }
    };
  }

  private finish(): void {
    if (!this.playedSinceIdle) return;
    this.playedSinceIdle = false;
    this.startedPlaying = false;
    this.onIdle?.();
  }

  /** Drops everything playing, paused, or scheduled, at once. */
  cancel(): void {
    for (const entry of this.sources) {
      entry.source.onended = null;
      try {
        entry.source.stop();
      } catch {
        // Already stopped.
      }
    }
    this.sources.clear();
    this.pending = [];
    this.pendingSamples = 0;
    this.streaming = false;
    this._paused = false;
    this.startedPlaying = false;
    this.nextTime = 0;
    this.finish();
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
  volumePercent = DEFAULT_VOICE_VOLUME,
): Promise<void> {
  const player = new VoicePlayer(volumePercent);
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
