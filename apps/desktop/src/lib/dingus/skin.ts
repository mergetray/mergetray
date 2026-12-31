/**
 * The contract every Dingus skin meets. A skin can look like anything; what it
 * shares with every other skin is the moods it shows and how it reacts.
 *
 * A skin runs in a worker (see `worker.ts`), drawing into an OffscreenCanvas. It
 * gets only what's below: no page, no network, no MergeTray.
 */
import type * as Three from "three";

/** Waiting, thinking, or calling for you: there's a question or a new reply. */
export type DingusMood = "idle" | "thinking" | "calling";

export const DINGUS_MOODS: readonly DingusMood[] = ["idle", "thinking", "calling"];

/**
 * How much bigger the canvas is than the square the character stands in: room to
 * turn, bounce, and glow without being cut off.
 */
export const SKIN_BLEED = 1.65;

/** How many device pixels across a skin's canvas is, for a square `size` CSS pixels across. */
export const canvasPixels = (size: number, pixelRatio: number) =>
  Math.floor(size * SKIN_BLEED * pixelRatio);

/** A skin a person made: its module, and its picture (a PNG data URL) to show while it loads. */
export interface CustomSkin {
  source: string;
  picture: string;
}

/** What the app does with a skin. Every skin answers all of it. */
export interface DingusHandle {
  /** Pointed at (two turns) or asked to spin (one): `turns` full turns, unless already turning. */
  whirl: (turns: number) => void;
  /** Clicked: a hop or two on the spot, on top of any turn under way. */
  bounce: () => void;
  /** Moves smoothly into `mood`. `calling` must show even at sidebar sizes. */
  setMood: (mood: DingusMood) => void;
  dispose: () => void;
}

/** What a skin is given when it starts. */
export interface SkinContext {
  THREE: typeof Three;
  /**
   * Sized already, `canvasPixels(size, pixelRatio)` pixels square, and sized again
   * before each `resize`. A WebGL skin sets its drawing size to match.
   */
  canvas: OffscreenCanvas;
  /** How many CSS pixels across the character's square is. */
  size: number;
  pixelRatio: number;
  mood: DingusMood;
  /** Hold still, but keep each mood recognizable (glow, color). */
  reducedMotion: boolean;
  /** Whether the window has focus. Idle motion can rest while it doesn't. */
  focused: boolean;
  /** The theme's "needs you" color, as CSS. `calling` should use it. */
  accent: string;
  /** Like `requestAnimationFrame`. Frames drawn through it are timed, and a skin that hogs them is stopped. */
  requestFrame: (draw: (now: number) => void) => number;
  cancelFrame: (id: number) => void;
  /** Call if the skin can no longer draw (its WebGL context went away). The app falls back. */
  lost: (detail: string) => void;
}

/** What a skin hands back: the handle, plus the app's changes it must follow. */
export interface Skin extends DingusHandle {
  /** The window moved to a display with another pixel ratio. The canvas is already resized. */
  resize: (size: number, pixelRatio: number) => void;
  setReducedMotion: (still: boolean) => void;
  setFocused: (focused: boolean) => void;
  setAccent: (accent: string) => void;
}

/** A skin module's default export. Ready once its first frame can be drawn without a stall. */
export type SkinFactory = (context: SkinContext) => Skin | Promise<Skin>;
