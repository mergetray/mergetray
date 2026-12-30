/**
 * Talking to Dingus: the conversation (above the panel, so it keeps going
 * while the panel is closed), the mic button's hook into his composer, the
 * voice bar that takes the composer's place while the mic is on, and the
 * listening ring on his floating button.
 */
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ComponentProps,
  type Dispatch,
  type ReactNode,
  type SetStateAction,
} from "react";

import { backend } from "../api";
import {
  useActiveDingusSkin,
  useAssistantName,
  useCheckVoiceKey,
  useDispatch,
  useLoadSession,
} from "../api/queries";
import type { SessionId } from "../bindings/SessionId";
import type { SessionState } from "../bindings/SessionState";
import type { OracleConfig } from "../bindings/OracleConfig";
import type { Settings } from "../bindings/Settings";
import type { StreamDetail } from "../bindings/StreamDetail";
import type { StreamId } from "../bindings/StreamId";
import { defaultApproval } from "../lib/approvalPreference";
import { reportSkinFailure, skinKey } from "../lib/dingus/skinHealth";
import { isEditableTarget, isTypingTarget } from "../lib/keyboardTargets";
import { useSetupTools } from "../lib/useSetupTools";
import { playChime, primeChimes } from "../lib/voice/chimes";
import { VoiceConversation, type VoicePhase, type VoiceSnapshot } from "../lib/voice/conversation";
import { DEFAULT_VOICE_PAUSE } from "../lib/voice/turnDetection";
import { AttachedFile } from "./AttachedFile";
import { Button } from "./Button";
import { ComposerVoiceContext, type ComposerVoice } from "./composerVoice";
import { ErrorNotice } from "./ErrorNotice";
import { IconButton } from "./IconButton";
import { ArrowUpIcon, ImageIcon, MicrophoneIcon, MicrophoneMutedIcon, PlusIcon } from "./Icons";
import { Dingus } from "./Dingus";
import { defaultOracleConfig } from "./OracleSettings";
import { useAttachments } from "./useAttachments";

/** Controls that take focus themselves when clicked. */
const INTERACTIVE =
  "button, a[href], input, select, textarea, summary, [contenteditable], [role='button'], [role='menuitem'], [role='tab'], [tabindex]:not([tabindex='-1'])";

/** States in which his turn is still running. */
const WORKING: readonly SessionState[] = ["starting", "working", "waiting_for_approval"];

export interface OracleVoice {
  enabled: boolean;
  /** The assistant's name, for the voice bar's words. */
  assistant: string;
  snapshot: VoiceSnapshot;
  conversation: VoiceConversation;
  start: () => void;
  end: () => void;
  /** The composer's height when the mic was clicked, for the voice bar to shrink from. */
  fromHeight: number | null;
  /** The conversation the panel shows. */
  setSession: (sessionId: SessionId | null) => void;
  /** A session voice started from a new chat, for the panel to show. */
  started: SessionId | null;
  onOpenSettings: () => void;
  /** Dingus's stream, which attached files upload to; null until it has loaded. */
  streamId: StreamId | null;
  /** The files that go with the next spoken turn (`snapshot.files`). */
  setFiles: Dispatch<SetStateAction<string[]>>;
  /** Holds listening while files are picked or uploaded. */
  attaching: <T>(work: Promise<T>) => Promise<T>;
}

export const OracleVoiceContext = createContext<OracleVoice | null>(null);

export function useOracleVoice(): OracleVoice | null {
  return useContext(OracleVoiceContext);
}

/** Sets `property` on `element` to `read()` every animation frame, until stopped. */
function everyFrame(element: HTMLElement | null, property: string, read: () => number): () => void {
  let frame = 0;
  const paint = () => {
    element?.style.setProperty(property, String(read()));
    frame = requestAnimationFrame(paint);
  };
  frame = requestAnimationFrame(paint);
  return () => {
    cancelAnimationFrame(frame);
  };
}

/** Holds the latest of something for callbacks made long after a render. */
class Current<T> {
  private value: T;

  constructor(value: T) {
    this.value = value;
  }

  get(): T {
    return this.value;
  }

  set(value: T): void {
    this.value = value;
  }
}

/** What the conversation needs from the panel, kept current by its provider. */
interface Latest {
  dispatch: ReturnType<typeof useDispatch>;
  config: OracleConfig;
  detail: StreamDetail | null;
  loadSession: ReturnType<typeof useLoadSession>;
  checkKey: () => Promise<boolean>;
}

/** The conversation, calling the core and reading `latest` only when it needs to. */
function createConversation(
  latest: Current<Latest>,
  setStarted: (id: SessionId) => void,
): VoiceConversation {
  return new VoiceConversation({
    warm: () => backend.voiceWarm(),
    prepareAck: (sessionId, words) => backend.voicePrepareAck(sessionId, words),
    cancelAck: () => backend.voiceCancelAck(),
    primeChimes,
    chime: playChime,
    listen: (onEvent) => backend.voiceListen(onEvent),
    hear: (token, pcm) => backend.voiceHear(token, pcm),
    endListening: (token, commit) => backend.voiceEndListening(token, commit),
    attachVoice: (id, onEvent) => backend.attachVoice(id, onEvent),
    detachVoice: (id, token) => backend.detachVoice(id, token),
    cancelVoice: (id) => backend.cancelVoice(id),
    dispatch: (action) => latest.get().dispatch.mutateAsync(action),
    hasKey: () => latest.get().checkKey(),
    startSession: async (text, files, onStarted) => {
      const { dispatch: run, config: chosen, detail: oracle, loadSession: load } = latest.get();
      if (oracle === null) return;
      const outcome = await run.mutateAsync({
        type: "start_session",
        streamId: oracle.summary.stream.id,
        provider: chosen.provider,
        prompt: text,
        files,
        model: chosen.model,
        effort: chosen.effort,
        approvalLevel: chosen.approvalLevel ?? defaultApproval[chosen.provider],
        executionPolicy: { kind: "ordinary" },
        spoken: true,
      });
      if (outcome.type !== "session_started") return;
      onStarted(outcome.session.id);
      setStarted(outcome.session.id);
      await load(outcome.session.id);
    },
  });
}

export function OracleVoiceProvider({
  enabled,
  settings,
  detail,
  onOpenSettings,
  children,
}: {
  /** The "Voice for Dingus" alpha feature is on. */
  enabled: boolean;
  settings: Settings;
  detail: StreamDetail | null;
  onOpenSettings: () => void;
  children: ReactNode;
}) {
  const checkKey = useCheckVoiceKey();
  // The voice bar shows what goes wrong.
  const dispatch = useDispatch(undefined, { quiet: true, errorNotice: "inline" });
  const loadSession = useLoadSession();
  const setup = useSetupTools();
  const config = settings.oracle ?? defaultOracleConfig(settings, setup.tools);
  const [sessionId, setSessionId] = useState<SessionId | null>(null);
  const [started, setStarted] = useState<SessionId | null>(null);

  // What the conversation calls, always current.
  const [latest] = useState(
    () => new Current<Latest>({ dispatch, config, detail, loadSession, checkKey }),
  );
  useLayoutEffect(() => {
    latest.set({ dispatch, config, detail, loadSession, checkKey });
  });
  const [conversation] = useState(() => createConversation(latest, setStarted));
  const snapshot = useSyncExternalStore(conversation.subscribe, conversation.getSnapshot);
  const pause = config.voice?.pause ?? DEFAULT_VOICE_PAUSE;
  useEffect(() => {
    conversation.setPause(pause);
  }, [conversation, pause]);

  // A chat voice just started stays the conversation until the panel shows another one.
  const conversationId = sessionId ?? started;
  const session = useMemo(() => {
    if (detail === null || conversationId === null) return null;
    return detail.sessions.find((entry) => entry.session.id === conversationId)?.session ?? null;
  }, [detail, conversationId]);
  useEffect(() => {
    conversation.update(
      session === null
        ? null
        : {
            id: session.id,
            provider: session.provider,
            working: WORKING.includes(session.state),
            waitingForYou: session.state === "waiting_for_approval",
          },
    );
  }, [conversation, session]);

  // Off with the feature, and when the panel's owner goes away (Dingus hidden, or quitting).
  useEffect(() => {
    if (!enabled) conversation.stop();
  }, [conversation, enabled]);
  useEffect(
    () => () => {
      conversation.stop();
    },
    [conversation],
  );

  const [fromHeight, setFromHeight] = useState<number | null>(null);
  const start = useCallback(() => {
    void conversation.start();
  }, [conversation]);
  const startFrom = useCallback(
    (height: number | null) => {
      setFromHeight(height);
      start();
    },
    [start],
  );
  const end = useCallback(() => {
    conversation.stop();
  }, [conversation]);
  const setFiles = useCallback<Dispatch<SetStateAction<string[]>>>(
    (next) => {
      conversation.setFiles(next);
    },
    [conversation],
  );
  const attaching = useCallback(
    <T,>(work: Promise<T>) => conversation.attaching(work),
    [conversation],
  );
  const streamId = detail?.summary.stream.id ?? null;
  const setSession = useCallback((id: SessionId | null) => {
    setSessionId(id);
    if (id !== null) setStarted((current) => (current === id ? current : null));
  }, []);

  const assistant = useAssistantName();
  const value = useMemo<OracleVoice>(
    () => ({
      enabled,
      assistant,
      snapshot,
      conversation,
      start,
      end,
      fromHeight,
      setSession,
      started,
      onOpenSettings,
      streamId,
      setFiles,
      attaching,
    }),
    [
      enabled,
      snapshot,
      conversation,
      start,
      end,
      fromHeight,
      setSession,
      started,
      onOpenSettings,
      streamId,
      setFiles,
      attaching,
      assistant,
    ],
  );
  const active = snapshot.phase !== "off";
  const composer = useMemo<ComposerVoice | null>(
    () => (enabled ? { onVoice: startFrom, active, assistant } : null),
    [enabled, startFrom, active, assistant],
  );

  return (
    <OracleVoiceContext.Provider value={value}>
      <ComposerVoiceContext.Provider value={composer}>{children}</ComposerVoiceContext.Provider>
    </OracleVoiceContext.Provider>
  );
}

/** Where each spark sits around Dingus (degrees), and when it first flickers (seconds). */
const SPARKS: readonly { angle: number; delay: number; period: number }[] = [
  { angle: 20, delay: 0.2, period: 2.6 },
  { angle: 85, delay: 1.4, period: 3.4 },
  { angle: 150, delay: 0.7, period: 2.9 },
  { angle: 205, delay: 2.1, period: 3.8 },
  { angle: 265, delay: 1.1, period: 3.1 },
  { angle: 320, delay: 2.6, period: 4.2 },
];

/**
 * The brand-orange glow behind Dingus's floating button, there whenever the
 * mic is on, even with the panel closed. Sparks flicker around it now and
 * then, and it swells with his voice as he speaks.
 */
export function OracleFabVoice() {
  const voice = useOracleVoice();
  const ring = useRef<HTMLSpanElement>(null);
  const phase = voice?.snapshot.phase ?? "off";
  const conversation = voice?.conversation;
  const on = phase !== "off";
  useEffect(() => {
    if (!on || conversation === undefined) return;
    return everyFrame(ring.current, "--voice-glow", () => conversation.speakingLevel());
  }, [on, conversation]);
  if (!on) return null;
  return (
    <span ref={ring} className="oracle-fab-listening" data-phase={phase} aria-hidden="true">
      {SPARKS.map(({ angle, delay, period }) => (
        <span
          key={angle}
          className="oracle-fab-spark"
          style={{
            transform: `rotate(${String(angle)}deg)`,
            animationDelay: `${String(delay)}s`,
            animationDuration: `${String(period)}s`,
          }}
        />
      ))}
    </span>
  );
}

/**
 * Dingus on his floating button. While he talks out loud, he isn't shown thinking: his voice
 * glow is what moves then, and two glows at once is too much.
 */
export function OracleFabDingus(props: ComponentProps<typeof Dingus>) {
  const voice = useOracleVoice();
  const speaking = voice?.snapshot.phase === "speaking";
  // He wears the skin the person chose. One that fails gives way to the wizard,
  // and Settings says why.
  const skin = useActiveDingusSkin();
  return (
    <Dingus
      {...props}
      mood={speaking ? "idle" : props.mood}
      skin={skin}
      onSkinFailed={(detail) => {
        if (skin !== null) reportSkinFailure(skinKey(skin), detail);
      }}
    />
  );
}

const PHASE_LABEL: Record<VoicePhase, string> = {
  off: "",
  starting: "Starting…",
  listening: "Listening",
  hearing: "Listening",
  heard: "Got it…",
  thinking: "Thinking",
  speaking: "Speaking",
};

/** How many bars the meter has, each one band of a voice, low to high. */
const BARS = 40;
/** The quietest a voice is scaled to, so silence stays flat. */
const PEAK_FLOOR = 0.35;
/** The bands the bars span: speech lives from about 150 Hz to 6 kHz. */
const LOWEST_BIN = 1;
const HIGHEST_BIN = 34;
/** How far apart, in time, neighbouring bars start to fade in or out. */
const STAGGER_MS = 9;
const FADE_MS = 90;
/** How fast words type in and delete. */
const TYPE_MS = 45;
const DELETE_MS = 22;

/** What the meter shows: someone's bars, words, or nothing. */
type MeterShow =
  { kind: "bars"; who: "you" | "dingus" } | { kind: "text"; text: string } | { kind: "none" };

function meterShow(phase: VoicePhase): MeterShow {
  switch (phase) {
    case "listening":
    case "hearing":
    case "heard":
      return { kind: "bars", who: "you" };
    case "speaking":
      return { kind: "bars", who: "dingus" };
    case "thinking":
    case "starting":
      return { kind: "text", text: PHASE_LABEL[phase] };
    case "off":
      return { kind: "none" };
  }
}

function meterKey(show: MeterShow): string {
  switch (show.kind) {
    case "bars":
      return `bars:${show.who}`;
    case "text":
      return `text:${show.text}`;
    case "none":
      return "none";
  }
}

/** How long `show` takes to come in or go out. */
function meterLength(show: MeterShow, leaving: boolean): number {
  switch (show.kind) {
    case "bars":
      return (BARS - 1) * STAGGER_MS + FADE_MS;
    case "text":
      return show.text.length * (leaving ? DELETE_MS : TYPE_MS);
    case "none":
      return 0;
  }
}

const clamp01 = (value: number) => Math.min(1, Math.max(0, value));

/** A voice's bands as bar heights (0…1), scaled to how loud it's been lately. */
interface VoiceSource {
  spectrum: () => Uint8Array;
  level: () => number;
}

/**
 * The voice bar's meter. While they talk: purple EQ bars (their bubbles' colour), one band
 * of their voice each, rising from the middle with a dimmer reflection. When they finish,
 * the bars fade out right to left and "Thinking" types in, in monospace. When Dingus talks,
 * it deletes and his orange bars fade in left to right, moving with his voice.
 */
function VoiceMeter({
  phase,
  you,
  dingus,
}: {
  phase: VoicePhase;
  you: VoiceSource;
  dingus: VoiceSource;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  // Read each frame, so a phase change doesn't restart the drawing.
  const phaseRef = useRef(phase);
  useLayoutEffect(() => {
    phaseRef.current = phase;
  }, [phase]);
  useEffect(() => {
    const element = canvas.current;
    const context = element?.getContext("2d");
    if (!element || !context) return;
    const heights = new Array<number>(BARS).fill(0);
    let peak = PEAK_FLOOR;
    let showing = meterShow(phaseRef.current);
    let stage: "in" | "steady" | "out" = "in";
    let started = performance.now();
    let frame = 0;

    const measure = (source: VoiceSource) => {
      const bands = source.spectrum();
      // Spread low to high on a log scale, the way an EQ shows it.
      const raws = Array.from({ length: BARS }, (_, i) => {
        const bin = Math.round(LOWEST_BIN * (HIGHEST_BIN / LOWEST_BIN) ** (i / (BARS - 1)));
        return (bands[bin] ?? 0) / 255;
      });
      peak = Math.max(...raws, peak * 0.99, PEAK_FLOOR);
      // Only sound moves them: a quiet room stays flat however sensitive the bands are.
      const gate = clamp01((source.level() - 0.08) / 0.12);
      for (let i = 0; i < BARS; i++) {
        const target = clamp01(((raws[i] ?? 0) / peak - 0.12) / 0.7) ** 0.75 * gate;
        const current = heights[i] ?? 0;
        // Up at once, down a touch slower, so they jump rather than flicker.
        heights[i] = current + (target - current) * (target > current ? 0.85 : 0.35);
      }
    };

    const draw = (now: number) => {
      const wanted = meterShow(phaseRef.current);
      if (stage !== "out" && meterKey(wanted) !== meterKey(showing)) {
        stage = "out";
        started = now;
      }
      let elapsed = now - started;
      if (stage === "out" && elapsed >= meterLength(showing, true)) {
        showing = wanted;
        stage = "in";
        started = now;
        elapsed = 0;
        heights.fill(0);
        peak = PEAK_FLOOR;
      }
      if (stage === "in" && elapsed >= meterLength(showing, false)) stage = "steady";

      const ratio = window.devicePixelRatio;
      const width = element.clientWidth;
      const height = element.clientHeight;
      if (element.width !== Math.round(width * ratio)) element.width = Math.round(width * ratio);
      if (element.height !== Math.round(height * ratio)) {
        element.height = Math.round(height * ratio);
      }
      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      context.clearRect(0, 0, width, height);
      const middle = height / 2;
      const style = getComputedStyle(element);

      if (showing.kind === "bars") {
        measure(showing.who === "you" ? you : dingus);
        // Their purple is the meter's border colour; his orange its text colour (see CSS).
        context.fillStyle = showing.who === "you" ? style.borderTopColor : style.color;
        const reach = middle - 1;
        const slot = width / BARS;
        const barWidth = Math.max(1.5, slot * 0.55);
        for (let i = 0; i < BARS; i++) {
          // In left to right; out right to left.
          const shown =
            stage === "in"
              ? clamp01((elapsed - i * STAGGER_MS) / FADE_MS)
              : stage === "out"
                ? 1 - clamp01((elapsed - (BARS - 1 - i) * STAGGER_MS) / FADE_MS)
                : 1;
          if (shown <= 0) continue;
          const x = i * slot + (slot - barWidth) / 2;
          // A sliver even when quiet, so the row of bars is always there.
          const bar = Math.max(1.5, (heights[i] ?? 0) * reach);
          context.globalAlpha = shown;
          context.beginPath();
          context.roundRect(x, middle - bar, barWidth, bar, [barWidth / 2, barWidth / 2, 0, 0]);
          context.fill();
          // The reflection.
          context.globalAlpha = shown * 0.35;
          context.beginPath();
          context.roundRect(x, middle + 1, barWidth, bar, [0, 0, barWidth / 2, barWidth / 2]);
          context.fill();
        }
        context.globalAlpha = 1;
      } else if (showing.kind === "text") {
        const { text } = showing;
        const count =
          stage === "in"
            ? Math.min(text.length, Math.floor(elapsed / TYPE_MS))
            : stage === "out"
              ? Math.max(0, text.length - Math.floor(elapsed / DELETE_MS))
              : text.length;
        context.fillStyle = style.caretColor;
        context.font = `500 12px ui-monospace, SFMono-Regular, Menlo, monospace`;
        context.textBaseline = "middle";
        context.fillText(text.slice(0, count), 2, middle);
      }
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [you, dingus]);
  return <canvas ref={canvas} className="oracle-voice-meter" aria-hidden="true" />;
}

/** Takes the composer's place while the mic is on, and shows why voice stopped. */
export function OracleVoiceBar() {
  const voice = useOracleVoice();
  if (!voice?.enabled) return null;
  const { problem, phase } = voice.snapshot;
  if (phase !== "off") return <LiveVoiceBar voice={voice} />;
  if (problem === null) return null;
  return (
    <div className="oracle-voice-notice" role="alert">
      <span className="oracle-voice-notice-text">
        {problem.kind === "no_key"
          ? `Add an OpenAI API key to talk to ${voice.assistant}.`
          : problem.message}
      </span>
      <div className="oracle-voice-notice-actions">
        {problem.kind === "no_key" && (
          <Button
            size="standard"
            variant="outline"
            onClick={() => {
              voice.conversation.dismiss();
              voice.onOpenSettings();
            }}
          >
            Open Settings
          </Button>
        )}
        {problem.kind === "microphone" && (
          <Button
            size="standard"
            variant="outline"
            onClick={() => {
              void backend.openMicrophoneSettings();
            }}
          >
            Open System Settings
          </Button>
        )}
        <Button
          size="standard"
          variant="ghost"
          onClick={() => {
            voice.conversation.dismiss();
          }}
        >
          Dismiss
        </Button>
      </div>
    </div>
  );
}

/**
 * The bar while the mic is on: the mic (mute), the meter, + and End. Files dragged over the
 * panel fold the meter into a drop zone; dropped, pasted, or picked files wait in a tray
 * above it, to go with what's said next or be sent at once from its arrow.
 */
function LiveVoiceBar({ voice }: { voice: OracleVoice }) {
  const { conversation, snapshot, streamId, setFiles, attaching } = voice;
  const level = useRef<HTMLSpanElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const you = useMemo<VoiceSource>(
    () => ({
      spectrum: () => conversation.micSpectrum(),
      level: () => conversation.micLevel(),
    }),
    [conversation],
  );
  const dingus = useMemo<VoiceSource>(
    () => ({
      spectrum: () => conversation.speakingSpectrum(),
      level: () => conversation.speakingLevel(),
    }),
    [conversation],
  );
  useEffect(
    () => everyFrame(level.current, "--voice-level", () => conversation.micLevel()),
    [conversation],
  );
  // The composer shrinks into the bar rather than jumping to its height.
  const fromHeight = useRef(voice.fromHeight);
  useLayoutEffect(() => {
    const element = bar.current;
    const from = fromHeight.current;
    if (element === null || from === null) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const to = element.getBoundingClientRect().height;
    if (Math.abs(to - from) < 1) return;
    const shrink = element.animate(
      [{ height: `${String(from)}px` }, { height: `${String(to)}px` }],
      { duration: 280, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" },
    );
    return () => {
      shrink.cancel();
    };
  }, []);

  // Files dropped anywhere on the panel come here; the composer under it is hidden.
  const dropZone = useCallback(
    () => bar.current?.closest(".oracle-flyout-content") ?? bar.current,
    [],
  );
  const attachments = useAttachments({ streamId, setFiles, dropZone, track: attaching });
  const { paste, dropTarget } = attachments;
  // With no composer to paste into, a paste of files anywhere but a text field attaches them.
  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      if (event.defaultPrevented || event.clipboardData === null) return;
      if (isEditableTarget(event.target)) return;
      if (paste(event.clipboardData)) event.preventDefault();
    };
    document.addEventListener("paste", onPaste);
    return () => {
      document.removeEventListener("paste", onPaste);
    };
  }, [paste]);
  // Space is Dingus's while the bar has real focus: it takes focus as voice starts, once the
  // panel has finished moving, unless they're typing somewhere. Focus anywhere else (a
  // composer, the context doc, a terminal) blurs it, and Space types there again.
  useEffect(() => {
    const element = bar.current;
    if (element === null) return;
    let cancelled = false;
    const panel = element.closest(".oracle-flyout") ?? element;
    // The panel opening and the composer shrinking into the bar; not endless loops.
    const moving = panel
      .getAnimations({ subtree: true })
      .filter((animation) => animation.effect?.getTiming().iterations !== Infinity)
      .map((animation) => animation.finished.catch(() => undefined));
    void Promise.all(moving).then(() => {
      if (cancelled || !element.isConnected) return;
      const active = document.activeElement;
      if (active instanceof HTMLElement && isTypingTarget(active) && active.checkVisibility()) {
        return;
      }
      element.focus({ preventScroll: true });
    });
    return () => {
      cancelled = true;
    };
  }, []);
  // A click on the panel's content or on the bar's own buttons gives the bar focus; another
  // control or a text field in the panel keeps the focus it takes. Keyboard presses of a
  // button (no pointer, so no detail) are left alone.
  useEffect(() => {
    const element = bar.current;
    if (element === null) return;
    const panel = element.closest<HTMLElement>(".oracle-flyout") ?? element;
    const onClick = (event: MouseEvent) => {
      if (event.detail === 0 || !(event.target instanceof Element)) return;
      if (isTypingTarget(event.target)) return;
      const inBar = element.contains(event.target);
      if (!inBar && event.target.closest(INTERACTIVE) !== null) return;
      if (element.isConnected) element.focus({ preventScroll: true });
    };
    panel.addEventListener("click", onClick);
    return () => {
      panel.removeEventListener("click", onClick);
      // With his panel closed, nothing of his has focus.
      conversation.setFocused(false);
    };
  }, [conversation]);
  const { files, muted, focused } = snapshot;
  const micAction = muted ? "Unmute mic" : "Mute mic";

  return (
    <div
      ref={bar}
      className="oracle-voice-bar"
      data-phase={snapshot.phase}
      data-muted={muted ? "" : undefined}
      tabIndex={-1}
      onFocus={(event) => {
        conversation.setFocused(event.target === event.currentTarget);
      }}
      onBlur={(event) => {
        if (event.target === event.currentTarget) conversation.setFocused(false);
      }}
      data-drag={dropTarget ? "" : undefined}
      role="group"
      aria-label="Voice"
    >
      {files.length > 0 && streamId !== null && (
        <div className="oracle-voice-files">
          <div className="oracle-voice-tray">
            <div className="session-files oracle-voice-tray-files">
              {files.map((file) => (
                <AttachedFile
                  key={file}
                  streamId={streamId}
                  path={file}
                  onRemove={() => {
                    setFiles((current) => current.filter((path) => path !== file));
                  }}
                />
              ))}
            </div>
            <IconButton
              size="standard"
              variant="solid"
              className="oracle-voice-send"
              label={`Send to ${voice.assistant} now`}
              title="Send now, without speaking"
              disabled={attachments.busy}
              onClick={() => {
                conversation.sendFiles();
              }}
            >
              <ArrowUpIcon />
            </IconButton>
          </div>
          <p className="oracle-voice-caption">
            {muted ? "Mic muted. Send with the arrow." : "Sends with what you say next"}
          </p>
        </div>
      )}
      {attachments.error !== null && (
        <div className="oracle-voice-files">
          <ErrorNotice error={attachments.error} />
        </div>
      )}
      <IconButton
        size="standard"
        className="oracle-voice-mic"
        label={micAction}
        title={
          focused ? `${micAction} (Space)` : `${micAction} · click ${voice.assistant} to use Space`
        }
        pressed={muted}
        onClick={() => {
          conversation.toggleMute();
        }}
      >
        <span ref={level} className="oracle-voice-level">
          {muted ? <MicrophoneMutedIcon className="oracle-voice-muted-icon" /> : <MicrophoneIcon />}
        </span>
      </IconButton>
      {/* The meter and the drop zone share a place: the bars fold into the zone. */}
      <div className="oracle-voice-stage">
        {snapshot.notice !== null ? (
          <span className="oracle-voice-label oracle-voice-warning" title={snapshot.notice}>
            {snapshot.notice}
          </span>
        ) : (
          <>
            <VoiceMeter phase={snapshot.phase} you={you} dingus={dingus} />
            <span className="sr-only" aria-live="polite">
              {muted ? "Mic muted" : PHASE_LABEL[snapshot.phase]}
            </span>
          </>
        )}
        {dropTarget && (
          <div className="oracle-voice-dropzone" role="status">
            <ImageIcon />
            <span>Drop to show {voice.assistant}</span>
          </div>
        )}
      </div>
      {streamId !== null && (
        <Button
          size="standard"
          variant="ghost"
          className="oracle-voice-attach"
          title="Attach files"
          aria-label="Attach files"
          loading={attachments.busy}
          disabled={attachments.busy}
          onClick={attachments.pick}
        >
          <PlusIcon />
        </Button>
      )}
      <Button
        size="standard"
        variant="outline"
        title="End (Esc)"
        onClick={() => {
          voice.end();
        }}
      >
        End
      </Button>
    </div>
  );
}
