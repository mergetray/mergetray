/**
 * A hands-free conversation with Dingus: the mic, turn-taking, and his voice.
 * It holds no stored state; turns go through actions like typed ones, marked
 * as spoken. Its view of the world is what the panel tells it (`update`).
 */
import type { Action } from "../../bindings/Action";
import type { ActionOutcome } from "../../bindings/ActionOutcome";
import type { OracleVoicePause } from "../../bindings/OracleVoicePause";
import type { SessionId } from "../../bindings/SessionId";
import type { SessionProvider } from "../../bindings/SessionProvider";
import type { VoiceEvent } from "../../bindings/VoiceEvent";
import { isTypingTarget } from "../keyboardTargets";
import { ATTACHED_FILES_PROMPT, promptText } from "../pendingMessages";
import type { Chime } from "./chimes";
import { decide } from "./interruption";
import { VoicePlayer } from "./player";
import {
  DEFAULT_VOICE_PAUSE,
  TurnDetector,
  VOICE_PAUSE_TIMINGS,
  isPhantom,
  levelOf,
  looksFinished,
  type DetectorEvent,
} from "./turnDetection";
import { TurnStream, type HearingDependencies } from "./turnStream";

/** What the voice bar says. */
export type VoicePhase =
  | "off"
  | "starting"
  /** Waiting for the person to talk. */
  | "listening"
  /** They are talking. */
  | "hearing"
  /** They paused; their words are on the way. */
  | "heard"
  | "thinking"
  | "speaking";

/** Why voice stopped, if it didn't just end. */
export type VoiceProblem =
  | { kind: "no_key" }
  | { kind: "microphone"; message: string }
  | { kind: "service"; message: string };

/** Changes with the phase, a problem, or their live words; levels are read each frame instead. */
export interface VoiceSnapshot {
  phase: VoicePhase;
  problem: VoiceProblem | null;
  /** What they're saying, while they say it. */
  words: string;
  /** Their last words, on their way to Dingus: shown as their message until the chat has it. */
  sending: string | null;
  /** Something optional that failed, in the service's words (the quick acknowledgement). */
  notice: string | null;
  /** Files attached since the last turn, sent with the next one. */
  files: readonly string[];
  /** The mic is muted: nothing is captured, heard, or sent until it's live again. */
  muted: boolean;
  /** The voice bar has real (DOM) focus, so Space mutes and unmutes. The bar reports it. */
  focused: boolean;
}

/** The conversation's session, as the panel sees it. */
export interface VoiceSessionView {
  id: SessionId;
  provider: SessionProvider;
  working: boolean;
  /** His turn waits for the person to approve something. */
  waitingForYou: boolean;
}

export interface VoiceDependencies extends HearingDependencies {
  attachVoice(sessionId: SessionId, onEvent: (event: VoiceEvent) => void): Promise<number>;
  detachVoice(sessionId: SessionId, token: number): Promise<void>;
  cancelVoice(sessionId: SessionId): Promise<void>;
  dispatch(action: Action): Promise<ActionOutcome>;
  /** Starts a new Dingus session with a spoken first message and its files. `onStarted` gets
   *  it at once; the promise settles when the chat has loaded. */
  startSession(text: string, files: string[], onStarted: (id: SessionId) => void): Promise<void>;
  /** Whether an OpenAI key is saved. */
  hasKey(): Promise<boolean>;
  /** Opens the connection to the speech service ahead of the first reply. */
  warm(): Promise<void>;
  /** They paused at the end of a turn: start the quick reaction on their live words. */
  prepareAck(sessionId: SessionId, words: string): Promise<void>;
  /** They went on talking: drop the early reaction. */
  cancelAck(): Promise<void>;
  /** Readies the chimes; called from the click that starts voice. */
  primeChimes(): void;
  /** Plays the mic's "on" or "off" chime, resolving once it has finished (or was skipped). */
  chime(which: Chime): Promise<void>;
}

/** No speech for this long ends the conversation, not counting while he works or talks. */
export const IDLE_LIMIT_MS = 120_000;
/** Listening waits this long past the end of the "on" chime, for output and mic latency
 *  and the encoder's padding, so none of it is heard as speech. */
export const CHIME_TAIL_MS = 250;
/** Listening starts by this long after the mic opens, even if the chime never says it ended. */
export const CHIME_LIMIT_MS = 3000;
/** Typing pauses listening for this long after each key press. */
const TYPING_PAUSE_MS = 1500;
/** Listening stays paused this long after a pick or upload ends, so the closing click and
 *  the room settling aren't heard. */
const ATTACH_PAUSE_MS = 500;
/** Listening waits this long after unmuting, so the key or click that unmuted isn't heard. */
export const UNMUTE_PAUSE_MS = 500;
/** Pressed on their own, these aren't typing. */
const MODIFIER_KEYS = new Set(["Shift", "Control", "Alt", "Meta", "CapsLock", "Fn"]);
/** How long after the core takes a turn the panel may still show him idle. */
const TURN_SHOWS_MS = 2000;
/** Audio kept from just before speech starts, so its first sound isn't clipped. */
const PREROLL_FRAMES = 25;
/** How long a notice (a failed acknowledgement) stays in the voice bar. */
const NOTICE_MS = 8000;
/** How far before a turn ends to start the quick reaction, so its latency overlaps the pause. */
const EARLY_ACK_LEAD_MS = 700;
/** Minimum quiet time before starting an early reaction, so brief breaths don't trigger one. */
const EARLY_ACK_MIN_QUIET_MS = 300;
/** Audio kept going out after a turn ends, so its last word isn't clipped. */
const TAIL_MS = 300;
const WORKLET_URL = "/voice-capture-worklet.js";

interface CaptureFrame {
  rms: number;
  samples: Float32Array;
}

/**
 * Space on its own, outside anything that types: the mute shortcut, while Dingus has focus.
 * With a modifier it's someone else's (system dictation, for one).
 */
function muteKey(event: KeyboardEvent): boolean {
  return (
    event.key === " " &&
    !event.shiftKey &&
    !event.metaKey &&
    !event.ctrlKey &&
    !event.altKey &&
    !isTypingTarget(event.target)
  );
}

/** An error's own message: a backend error's, or the system's. */
function messageOf(error: unknown): string {
  if (
    typeof error === "object" &&
    error !== null &&
    "message" in error &&
    typeof error.message === "string" &&
    error.message !== ""
  ) {
    return error.message;
  }
  return typeof error === "string" ? error : "Something went wrong with voice.";
}

/** Why the mic couldn't open, in the system's words. */
function microphoneMessage(error: unknown): string {
  if (error instanceof DOMException && error.name === "NotAllowedError") {
    return "MergeTray isn't allowed to use the microphone. Turn it on in System Settings → Privacy & Security → Microphone.";
  }
  if (error instanceof DOMException && error.name === "NotFoundError") {
    return "No microphone was found.";
  }
  return messageOf(error);
}

export class VoiceConversation {
  private readonly deps: VoiceDependencies;
  private readonly listeners = new Set<() => void>();
  private snapshot: VoiceSnapshot = {
    phase: "off",
    problem: null,
    words: "",
    sending: null,
    notice: null,
    files: [],
    muted: false,
    focused: false,
  };
  /** Picks and uploads under way: no turn starts meanwhile, and a turn waits for them. */
  private readonly attachments = new Set<Promise<unknown>>();
  /** Whether the quick reaction was started early in this pause. */
  private ackStarted = false;
  /** A turn that ended, still sending its last moment of audio before it's committed. */
  private ending: { turn: TurnStream; until: number; durationMs: number } | null = null;
  /** Committed turns still waiting to be transcribed and decided. */
  private pendingDecisions = 0;
  private noticeTimer: ReturnType<typeof setTimeout> | null = null;
  private session: VoiceSessionView | null = null;
  private level = 0;

  private stream: MediaStream | null = null;
  private capture: AudioContext | null = null;
  /** The mic's spectrum, for the line in the voice bar. */
  private analyser: AnalyserNode | null = null;
  private spectrum = new Uint8Array(0);
  private player: VoicePlayer | null = null;
  private pause: OracleVoicePause = DEFAULT_VOICE_PAUSE;
  private detector = new TurnDetector();
  private preroll: Float32Array[] = [];
  /** The turn being heard, streaming to OpenAI. */
  private turn: TurnStream | null = null;
  private voiceToken: { sessionId: SessionId; token: number } | null = null;
  /** The session he's heard in, or about to be, and which attempt that is. */
  private attachedTo: SessionId | null = null;
  private attachment = 0;
  /** What they said is on its way to the core: he isn't idle, whatever the panel shows. */
  private sendingTurn = false;
  /** The latest line of his that arrived, and the last one they talked over. */
  private lastLine = -1;
  private mutedThrough = -1;
  private pausedUntil = 0;
  /** Listening waits for the "on" chime until then; kept apart so typing can't shorten it. */
  private chimeUntil = 0;
  private lastSpeech = 0;
  private idleTimer: ReturnType<typeof setInterval> | null = null;
  /** The "on" chime played this run, so ending it plays "off". */
  private chimedOn = false;
  /** Transcriptions go one at a time, in order. */
  private queue: Promise<void> = Promise.resolve();
  /** Bumped on every start and end, so late work from an old run does nothing. */
  private run = 0;

  constructor(deps: VoiceDependencies) {
    this.deps = deps;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): VoiceSnapshot => this.snapshot;

  /** Whether the mic is on. */
  get active(): boolean {
    return this.snapshot.phase !== "off";
  }

  /** How loud Dingus is right now, 0…1, for his glow. */
  speakingLevel(): number {
    return this.player?.level() ?? 0;
  }

  /** How loud the mic is right now, 0…1, for the ring. */
  micLevel(): number {
    return this.active && !this.snapshot.muted ? this.level : 0;
  }

  /** Dingus's voice's frequency bands right now, 0…255 each, low to high; empty when silent. */
  speakingSpectrum(): Uint8Array {
    return this.player?.spectrum() ?? new Uint8Array(0);
  }

  /** The mic's frequency bands right now, 0…255 each, low to high; empty while it's off. */
  micSpectrum(): Uint8Array {
    if (!this.active || this.snapshot.muted || this.analyser === null) return new Uint8Array(0);
    this.analyser.getByteFrequencyData(this.spectrum);
    return this.spectrum;
  }

  private set(patch: Partial<VoiceSnapshot>) {
    const next = { ...this.snapshot, ...patch };
    if (
      next.phase === this.snapshot.phase &&
      next.problem === this.snapshot.problem &&
      next.words === this.snapshot.words &&
      next.sending === this.snapshot.sending &&
      next.notice === this.snapshot.notice &&
      next.files === this.snapshot.files &&
      next.muted === this.snapshot.muted &&
      next.focused === this.snapshot.focused
    ) {
      return;
    }
    this.snapshot = next;
    for (const listener of this.listeners) listener();
  }

  /** The panel's conversation and whether Dingus is working in it. */
  update(session: VoiceSessionView | null): void {
    const previous = this.session;
    this.session = session;
    if (!this.active) return;
    if (session?.id !== previous?.id) void this.attach(session?.id ?? null);
    if (session?.working === true) {
      if (previous?.working !== true && this.snapshot.phase === "listening") {
        this.set({ phase: "thinking" });
      }
    } else if (session !== null) {
      this.settle();
    }
  }

  /** Back to listening from thinking, once nothing is on its way and he isn't working. */
  private settle() {
    if (this.snapshot.phase === "thinking" && !this.busy() && !this.speaking()) {
      this.set({ phase: "listening", sending: null });
    }
  }

  /** Whether he's working, or about to be. */
  private busy(): boolean {
    return this.sendingTurn || this.session?.working === true;
  }

  private speaking(): boolean {
    return this.player?.speaking ?? false;
  }

  /** Whether Dingus's voice is audibly playing (not idle and not paused). */
  private audible(): boolean {
    return this.speaking() && !(this.player?.paused ?? false);
  }

  /** Whether a spoken turn is still open, finishing its tail, or awaiting a decision. */
  private hasPendingSpeech(): boolean {
    return this.turn !== null || this.ending !== null || this.pendingDecisions > 0;
  }

  /** Resumes paused playback once no spoken turn is still open or awaiting a decision. */
  private resumeOrKeepHearing(patch: Partial<VoiceSnapshot>): void {
    if (this.hasPendingSpeech()) {
      this.set({ ...patch, phase: this.turn !== null ? "hearing" : "heard" });
      return;
    }
    this.player?.resumePlayback();
    this.set({ ...patch, phase: this.restingPhase() });
  }

  /**
   * Mutes or unmutes the mic, while voice is on. Muted, its track is off, so nothing is
   * captured; what was being heard is dropped, and a turn that already ended still goes.
   * No chime plays: a sound on unmuting would be heard as it starts listening again.
   */
  toggleMute(): void {
    if (!this.active) return;
    const muted = !this.snapshot.muted;
    for (const track of this.stream?.getTracks() ?? []) track.enabled = !muted;
    this.level = 0;
    if (!muted) {
      // Listening picks up once the unmuting key or click has sounded; the quiet before
      // doesn't count toward the timeout.
      const now = performance.now();
      this.lastSpeech = now;
      this.pausedUntil = Math.max(this.pausedUntil, now + UNMUTE_PAUSE_MS);
      this.set({ muted });
      return;
    }
    const ending = this.ending;
    if (ending !== null) {
      this.ending = null;
      this.commit(ending.turn, ending.durationMs);
    }
    this.preroll = [];
    const hearing = this.turn !== null;
    if (this.detector.drop() || hearing) {
      this.dropAck();
      this.turn?.drop();
      this.turn = null;
      this.resumeOrKeepHearing({ muted, words: "" });
      return;
    }
    this.set({ muted });
  }

  /** Sets how long silence waits before ending a spoken turn. Applies immediately. */
  setPause(pause: OracleVoicePause): void {
    this.pause = pause;
    this.detector.configure({ endSilenceMs: VOICE_PAUSE_TIMINGS[pause].endSilenceMs });
  }

  /** Whether the voice bar has focus, so Space is his; only while voice is on. */
  setFocused(focused: boolean): void {
    if (this.active) this.set({ focused });
  }

  /** Sets the files that go with the next turn; only while voice is on. */
  setFiles(next: string[] | ((current: string[]) => string[])): void {
    if (!this.active) return;
    const files = typeof next === "function" ? next([...this.snapshot.files]) : next;
    this.set({ files: [...new Set(files)] });
  }

  /**
   * Holds listening while files are picked or uploaded: the picker's clicks and keys
   * aren't a turn, and a turn that ends meanwhile waits for them, so its files go with it.
   * The mic stays on. Resolves (or rejects) as `work` does.
   */
  attaching<T>(work: Promise<T>): Promise<T> {
    if (!this.active) return work;
    const run = this.run;
    const held: Promise<unknown> = work.then(
      () => undefined,
      () => undefined,
    );
    this.attachments.add(held);
    void held.then(() => {
      this.attachments.delete(held);
      if (run !== this.run) return;
      this.lastSpeech = performance.now();
      this.pausedUntil = Math.max(this.pausedUntil, performance.now() + ATTACH_PAUSE_MS);
    });
    return work;
  }

  /** Waits for picks and uploads under way, including any started meanwhile. */
  private async attached(): Promise<void> {
    while (this.attachments.size > 0) await Promise.all([...this.attachments]);
  }

  /** Clears a problem shown after voice stopped. */
  dismiss(): void {
    this.set({ problem: null });
  }

  async start(): Promise<void> {
    if (this.active) return;
    const run = ++this.run;
    this.level = 0;
    this.set({ phase: "starting", problem: null });
    this.deps.primeChimes();
    // The player first, before anything waits, while this is still the click: WebKit only
    // lets audio start from one.
    const player = new VoicePlayer();
    this.player = player;
    const resumed = player.resume();
    // Awaited below; this only keeps an early return from leaving it unhandled.
    void resumed.catch(() => undefined);
    player.onIdle = () => {
      if (run !== this.run) return;
      if (this.snapshot.phase === "speaking") {
        this.set({ phase: this.busy() ? "thinking" : "listening" });
      }
    };
    try {
      if (!(await this.deps.hasKey())) {
        if (run === this.run) this.stop({ kind: "no_key" });
        return;
      }
      // So the first acknowledgement isn't spent connecting.
      void this.deps.warm().catch(() => undefined);
    } catch (error) {
      if (run === this.run) this.stop({ kind: "service", message: messageOf(error) });
      return;
    }
    if (run !== this.run) return;
    let stream: MediaStream;
    try {
      await resumed;
      stream = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
      });
    } catch (error) {
      if (run === this.run) this.stop({ kind: "microphone", message: microphoneMessage(error) });
      return;
    }
    if (run !== this.run) {
      for (const track of stream.getTracks()) track.stop();
      return;
    }
    this.stream = stream;
    // Muted while the mic was opening, it opens muted.
    for (const track of stream.getTracks()) track.enabled = !this.snapshot.muted;
    try {
      const context = new AudioContext();
      this.capture = context;
      await context.audioWorklet.addModule(WORKLET_URL);
      const source = context.createMediaStreamSource(stream);
      const analyser = context.createAnalyser();
      analyser.fftSize = 256;
      analyser.smoothingTimeConstant = 0.4;
      // Sensitive: even quiet speech reads well up the scale (the line scales to the voice).
      analyser.minDecibels = -90;
      analyser.maxDecibels = -40;
      source.connect(analyser);
      this.analyser = analyser;
      this.spectrum = new Uint8Array(analyser.frequencyBinCount);
      const node = new AudioWorkletNode(context, "voice-capture");
      // Silent, but connected, so the browser keeps pulling audio through it.
      const mute = context.createGain();
      mute.gain.value = 0;
      source.connect(node);
      node.connect(mute);
      mute.connect(context.destination);
      node.port.onmessage = (message: MessageEvent<CaptureFrame>) => {
        if (run === this.run) this.onFrame(message.data);
      };
      if (context.state === "suspended") await context.resume();
    } catch (error) {
      if (run === this.run) this.stop({ kind: "microphone", message: microphoneMessage(error) });
      return;
    }
    if (run !== this.run) return;
    this.detector = new TurnDetector({
      endSilenceMs: VOICE_PAUSE_TIMINGS[this.pause].endSilenceMs,
    });
    this.lastSpeech = performance.now();
    this.idleTimer = setInterval(() => {
      // Waiting for his answer isn't quiet time; an approval waiting for them is.
      const answering = this.busy() && this.session?.waitingForYou !== true;
      if (
        answering ||
        this.speaking() ||
        this.hasPendingSpeech() ||
        this.attachments.size > 0 ||
        this.snapshot.muted
      ) {
        this.lastSpeech = performance.now();
      }
      if (performance.now() - this.lastSpeech >= IDLE_LIMIT_MS) this.stop(null);
    }, 5000);
    window.addEventListener("keydown", this.onKey, true);
    window.addEventListener("keyup", this.onKeyUp, true);
    // The mic is live now. Echo cancellation should take the chime out, but it isn't
    // relied on: listening starts after it has played out, however late it started.
    this.chimedOn = true;
    const opened = performance.now();
    this.chimeUntil = opened + CHIME_LIMIT_MS;
    void this.deps.chime("on").finally(() => {
      if (run !== this.run) return;
      this.chimeUntil = Math.min(performance.now() + CHIME_TAIL_MS, opened + CHIME_LIMIT_MS);
    });
    this.set({ phase: this.session?.working === true ? "thinking" : "listening" });
    await this.attach(this.session?.id ?? null);
  }

  /** Turns everything off: the mic, his voice, and listening. */
  stop(problem: VoiceProblem | null = null): void {
    this.run++;
    window.removeEventListener("keydown", this.onKey, true);
    window.removeEventListener("keyup", this.onKeyUp, true);
    if (this.idleTimer !== null) clearInterval(this.idleTimer);
    this.idleTimer = null;
    for (const track of this.stream?.getTracks() ?? []) track.stop();
    this.stream = null;
    void this.capture?.close();
    this.capture = null;
    this.analyser = null;
    this.player?.close();
    this.player = null;
    // After his voice stops, so they don't overlap.
    if (this.chimedOn) {
      this.chimedOn = false;
      void this.deps.chime("off");
    }
    this.turn?.drop();
    this.turn = null;
    this.preroll = [];
    const attached = this.voiceToken;
    this.voiceToken = null;
    this.attachedTo = null;
    this.attachment++;
    this.sendingTurn = false;
    if (attached !== null) {
      void this.deps.detachVoice(attached.sessionId, attached.token).catch(() => undefined);
    }
    this.level = 0;
    if (this.noticeTimer !== null) clearTimeout(this.noticeTimer);
    this.noticeTimer = null;
    this.ending?.turn.drop();
    this.ending = null;
    this.pendingDecisions = 0;
    this.dropAck();
    this.attachments.clear();
    this.set({
      phase: "off",
      problem,
      words: "",
      sending: null,
      notice: null,
      files: [],
      muted: false,
      focused: false,
    });
  }

  /** Listens to what Dingus says in one session, or none. */
  private async attach(sessionId: SessionId | null): Promise<void> {
    if (this.attachedTo === sessionId) return;
    this.attachedTo = sessionId;
    this.dropAck();
    const attempt = ++this.attachment;
    const previous = this.voiceToken;
    this.voiceToken = null;
    // Each listener numbers his lines from the start.
    this.lastLine = -1;
    this.mutedThrough = -1;
    this.player?.cancel();
    if (this.hasPendingSpeech()) this.player?.pause();
    if (previous !== null) {
      void this.deps.detachVoice(previous.sessionId, previous.token).catch(() => undefined);
    }
    if (sessionId === null) return;
    try {
      const token = await this.deps.attachVoice(sessionId, (event) => {
        if (attempt === this.attachment) this.onVoice(event);
      });
      if (attempt !== this.attachment) {
        void this.deps.detachVoice(sessionId, token).catch(() => undefined);
        return;
      }
      this.voiceToken = { sessionId, token };
    } catch (error) {
      if (attempt === this.attachment) {
        this.stop({ kind: "service", message: messageOf(error) });
      }
    }
  }

  private onVoice(event: VoiceEvent) {
    switch (event.type) {
      case "audio":
        // The rest of a line they talked over was already on its way.
        if (event.seq <= this.mutedThrough) return;
        this.lastLine = event.seq;
        this.player?.enqueue(event.pcm);
        if (!this.hasPendingSpeech()) {
          // He's answering, so the chat has their message by now.
          this.set({ phase: "speaking", sending: null });
        }
        return;
      case "line_done":
        if (event.seq <= this.mutedThrough) return;
        this.player?.endLine();
        return;
      case "error":
        // His reply still appears in the chat; only listening stops.
        this.stop({ kind: "service", message: event.detail });
        return;
      case "warning":
        // Something optional failed: say so for a moment, and keep going.
        this.showNotice(event.detail);
        return;
    }
  }

  private showNotice(notice: string) {
    if (this.noticeTimer !== null) clearTimeout(this.noticeTimer);
    this.set({ notice });
    const run = this.run;
    this.noticeTimer = setTimeout(() => {
      this.noticeTimer = null;
      if (run === this.run) this.set({ notice: null });
    }, NOTICE_MS);
  }

  private onKey = (event: KeyboardEvent) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      this.stop(null);
      return;
    }
    if (this.snapshot.focused && muteKey(event)) {
      // Not a scroll, nor a press of the focused button (see onKeyUp).
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) this.toggleMute();
      return;
    }
    if (MODIFIER_KEYS.has(event.key)) return;
    // Typing, not talking: drop what's being heard and pause for a moment.
    this.pausedUntil = performance.now() + TYPING_PAUSE_MS;
    if (this.detector.drop()) {
      this.dropAck();
      this.turn?.drop();
      this.turn = null;
      this.resumeOrKeepHearing({ words: "" });
    }
  };

  /** Space toggles mute on key down; its key up would press a focused button. */
  private onKeyUp = (event: KeyboardEvent) => {
    if (!this.snapshot.focused || !muteKey(event)) return;
    event.preventDefault();
    event.stopPropagation();
  };

  private restingPhase(): VoicePhase {
    if (this.speaking()) return "speaking";
    return this.busy() ? "thinking" : "listening";
  }

  private onFrame(frame: CaptureFrame) {
    // Muted, the track sends silence; none of it is heard.
    if (this.snapshot.muted) return;
    const now = performance.now();
    const level = levelOf(frame.rms);
    this.level = level;
    // A turn that already ended is sent even if they start typing.
    const ending = this.ending;
    if (ending !== null) {
      ending.turn.push(frame.samples);
      if (now >= ending.until) {
        this.ending = null;
        this.commit(ending.turn, ending.durationMs);
      }
    }
    if (now < this.pausedUntil || now < this.chimeUntil) return;
    // Picking files isn't talking; a turn already under way goes on.
    if (this.turn === null && this.attachments.size > 0) return;
    if (this.turn === null) {
      this.preroll.push(frame.samples);
      if (this.preroll.length > PREROLL_FRAMES) this.preroll.shift();
    }
    const event = this.detector.push(level, now, this.audible() ? "speaking" : "listening");
    // Everything goes out while a turn is open, pauses too, so no soft last word is lost.
    this.turn?.push(frame.samples);
    if (event !== null) {
      this.onDetected(event, now);
      return;
    }
    this.earlyAck(now);
    // A shorter pause after a finished sentence ends the turn; trailing off waits longer.
    const { finishedPauseMs } = VOICE_PAUSE_TIMINGS[this.pause];
    if (
      this.turn !== null &&
      this.detector.quietMs(now) >= finishedPauseMs &&
      looksFinished(this.turn.words)
    ) {
      const ended = this.detector.end(now);
      if (ended !== null) this.onDetected(ended, now);
    }
  }

  /** Starts the quick reaction shortly before a pause would end the turn; drops it if they go on talking. */
  private earlyAck(now: number) {
    const quiet = this.turn !== null ? this.detector.quietMs(now) : 0;
    if (!this.ackStarted && this.turn !== null && quiet >= EARLY_ACK_MIN_QUIET_MS) {
      if (this.session === null) return;
      const words = this.turn.words.trim();
      if (words === "") return;
      const { finishedPauseMs, endSilenceMs } = VOICE_PAUSE_TIMINGS[this.pause];
      const targetPauseMs = looksFinished(words) ? finishedPauseMs : endSilenceMs;
      if (quiet < Math.max(EARLY_ACK_MIN_QUIET_MS, targetPauseMs - EARLY_ACK_LEAD_MS)) return;
      this.ackStarted = true;
      void this.deps.prepareAck(this.session.id, words).catch(() => undefined);
    } else if (this.ackStarted && this.turn !== null && quiet === 0) {
      this.dropAck();
    }
  }

  private dropAck() {
    if (!this.ackStarted) return;
    this.ackStarted = false;
    void this.deps.cancelAck().catch(() => undefined);
  }

  private onDetected(event: DetectorEvent, now: number) {
    switch (event.type) {
      case "speech_start": {
        this.lastSpeech = now;
        const run = this.run;
        const turn = new TurnStream(this.deps, (words) => {
          if (run === this.run && (this.turn === turn || this.ending?.turn === turn)) {
            this.set({ words });
          }
        });
        for (const samples of this.preroll) turn.push(samples);
        this.preroll = [];
        this.turn = turn;
        this.player?.pause();
        this.set({ phase: "hearing", words: "" });
        return;
      }
      case "dropped":
        this.dropAck();
        this.turn?.drop();
        this.turn = null;
        this.resumeOrKeepHearing({ words: "" });
        return;
      case "speech_end": {
        const turn = this.turn;
        this.turn = null;
        if (turn === null) return;
        this.lastSpeech = now;
        // The early reaction (if any) is the core's now, waiting for this turn.
        this.ackStarted = false;
        this.set({ phase: "heard" });
        // A moment more of audio first (see onFrame), then it's committed.
        if (this.ending !== null) this.commit(this.ending.turn, this.ending.durationMs);
        this.ending = { turn, until: now + TAIL_MS, durationMs: event.durationMs };
        return;
      }
    }
  }

  /** The turn is over: hear its words, then act on them, one turn at a time. */
  private commit(turn: TurnStream, durationMs: number) {
    turn.commit();
    const run = this.run;
    this.pendingDecisions += 1;
    this.queue = this.queue.then(() => this.handle(turn, durationMs, run)).catch(() => undefined);
  }

  /** Turns what the person said into what Dingus should do. */
  private async handle(turn: TurnStream, durationMs: number, run: number): Promise<void> {
    if (run !== this.run) return;
    let words: string;
    try {
      words = await turn.heard;
    } catch (error) {
      if (run === this.run) this.stop({ kind: "service", message: messageOf(error) });
      return;
    }
    if (run !== this.run) return;
    // A file being picked or uploaded goes with what they just said.
    await this.attached();
    if (run !== this.run) return;
    this.pendingDecisions = Math.max(0, this.pendingDecisions - 1);
    // Their words stay on screen as their message until the chat shows it.
    this.set({
      ...(this.turn === null && this.ending === null ? { words: "" } : {}),
      sending: words.trim() === "" ? null : words,
    });
    const session = this.session;
    if (isPhantom(words, durationMs)) {
      void this.deps.cancelAck().catch(() => undefined);
      this.resumeOrKeepHearing({ sending: null });
      return;
    }
    const decision = decide(words, {
      working: session?.working ?? false,
      speaking: this.speaking(),
      provider: session?.provider ?? "codex",
    });
    // Only a spoken follow-up or steer reacts; anything else drops an early reaction.
    if (decision.kind !== "follow_up" && decision.kind !== "steer") {
      void this.deps.cancelAck().catch(() => undefined);
    }
    const hush = () => {
      this.hush(session);
    };
    /** The attached files, taken for this turn; shown with its words, as the chat will. */
    const take = (shown: boolean): string[] => {
      const files = this.takeFiles();
      if (shown && files.length > 0) this.set({ sending: promptText(words, files) });
      return files;
    };
    try {
      switch (decision.kind) {
        case "ignore":
          this.resumeOrKeepHearing({ sending: null });
          return;
        case "hush":
          hush();
          this.resumeOrKeepHearing({ sending: null });
          return;
        case "interrupt":
          hush();
          this.set({ sending: null });
          if (session !== null) {
            await this.deps.dispatch({ type: "interrupt_session", sessionId: session.id });
          }
          if (run === this.run && !this.hasPendingSpeech()) this.set({ phase: "listening" });
          return;
        case "steer":
        case "queue": {
          hush();
          // Queued, it shows in the queue rather than the chat.
          if (decision.kind === "queue") this.set({ sending: null });
          if (session === null) return;
          const files = take(decision.kind === "steer");
          // The core queues a spoken steer he can't take for his next turn, which then
          // answers aloud.
          await this.send(run, () =>
            this.deps.dispatch({
              type: "steer_session",
              sessionId: session.id,
              text: decision.text,
              files,
              spoken: true,
            }),
          );
          return;
        }
        case "follow_up": {
          hush();
          const files = take(true);
          await this.send(run, () =>
            session === null
              ? this.deps.startSession(decision.text, files, (id) => {
                  // At once, not when the chat shows, so his first line isn't missed.
                  if (run === this.run) void this.attach(id);
                })
              : this.deps.dispatch({
                  type: "send_follow_up",
                  sessionId: session.id,
                  text: decision.text,
                  files,
                  model: null,
                  effort: null,
                  spoken: true,
                }),
          );
          return;
        }
      }
    } catch (error) {
      if (run === this.run) this.stop({ kind: "service", message: messageOf(error) });
    }
  }

  /** Stops what he's saying in `session`, for a new turn. */
  private hush(session: VoiceSessionView | null) {
    this.mutedThrough = this.lastLine;
    this.player?.cancel();
    if (this.hasPendingSpeech()) this.player?.pause();
    if (session !== null) void this.deps.cancelVoice(session.id).catch(() => undefined);
  }

  /** The attached files, taken for the turn that sends them. */
  private takeFiles(): string[] {
    const files = [...this.snapshot.files];
    this.set({ files: [] });
    return files;
  }

  /**
   * Sends the attached files now, with no words: for when they just want him to look. It
   * goes as a spoken turn (the core's own words for files alone), so he answers aloud, and
   * works while muted. It waits for transcriptions and uploads under way.
   */
  sendFiles(): void {
    if (!this.active || this.snapshot.files.length === 0) return;
    const run = this.run;
    this.queue = this.queue.then(() => this.sendFilesNow(run)).catch(() => undefined);
  }

  private async sendFilesNow(run: number): Promise<void> {
    await this.attached();
    if (run !== this.run) return;
    const files = this.takeFiles();
    if (files.length === 0) return;
    const session = this.session;
    const text = ATTACHED_FILES_PROMPT;
    void this.deps.cancelAck().catch(() => undefined);
    this.hush(session);
    this.set({ sending: promptText(text, files) });
    try {
      await this.send(run, () =>
        session === null
          ? this.deps.startSession(text, files, (id) => {
              if (run === this.run) void this.attach(id);
            })
          : session.working
            ? this.deps.dispatch({
                type: "steer_session",
                sessionId: session.id,
                text,
                files,
                spoken: true,
              })
            : this.deps.dispatch({
                type: "send_follow_up",
                sessionId: session.id,
                text,
                files,
                model: null,
                effort: null,
                spoken: true,
              }),
      );
    } catch (error) {
      if (run === this.run) this.stop({ kind: "service", message: messageOf(error) });
    }
  }

  /** Sends a turn to the core, thinking until he answers or turns out to be done. */
  private async send(run: number, turn: () => Promise<unknown>): Promise<void> {
    this.sendingTurn = true;
    if (!this.hasPendingSpeech()) this.set({ phase: "thinking" });
    await turn();
    if (run !== this.run) return;
    this.sendingTurn = false;
    // The panel shows him working a moment after the core does. If it still doesn't, his
    // turn is already over.
    setTimeout(() => {
      if (run === this.run) this.settle();
    }, TURN_SHOWS_MS);
  }
}
