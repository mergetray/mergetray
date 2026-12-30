/**
 * The messages between the app and the worker a skin draws in. Each side reads
 * what it's sent through these, and drops anything else.
 */
import { DINGUS_MOODS, type DingusMood } from "./skin";

/** From the app to the skin: the contract's inputs, and nothing more. */
export type HostMessage =
  | {
      type: "mount";
      canvas: OffscreenCanvas;
      size: number;
      pixelRatio: number;
      mood: DingusMood;
      reducedMotion: boolean;
      focused: boolean;
      accent: string;
      /** A custom skin's module, or null for the wizard. */
      source: string | null;
    }
  | { type: "mood"; mood: DingusMood }
  | { type: "whirl"; turns: number }
  | { type: "bounce" }
  | { type: "resize"; size: number; pixelRatio: number }
  | { type: "motion"; reducedMotion: boolean }
  | { type: "focus"; focused: boolean }
  | { type: "accent"; accent: string }
  | { type: "ping"; id: number }
  /** Take a picture of the skin just after its next frame. */
  | { type: "snapshot" };

/** Why a skin stopped: it threw, its WebGL went away, or it hogged its frames. */
export type SkinFailure = "error" | "lost" | "slow";

/** From the skin's worker back to the app: whether it's drawing, and nothing else. */
export type SkinMessage =
  | { type: "ready" }
  | { type: "pong"; id: number }
  | { type: "failed"; reason: SkinFailure; detail: string }
  /** A PNG data URL of the skin, and whether it showed next to nothing. */
  | { type: "picture"; dataUrl: string; blank: boolean };

const FAILURES: readonly SkinFailure[] = ["error", "lost", "slow"];

type Fields = Record<string, unknown>;

const fields = (data: unknown): Fields | null =>
  typeof data === "object" && data !== null ? Object.fromEntries(Object.entries(data)) : null;

const finite = (value: unknown): value is number =>
  typeof value === "number" && Number.isFinite(value);
const positive = (value: unknown): value is number => finite(value) && value > 0;
const mood = (value: unknown): value is DingusMood => DINGUS_MOODS.some((known) => known === value);
const canvas = (value: unknown): value is OffscreenCanvas =>
  typeof OffscreenCanvas === "function" && value instanceof OffscreenCanvas;

export function readHostMessage(data: unknown): HostMessage | null {
  const m = fields(data);
  if (m === null) return null;
  const type = m["type"];
  switch (type) {
    case "mount": {
      const { canvas: c, size, pixelRatio, mood: md, reducedMotion, focused, accent, source } = m;
      if (
        canvas(c) &&
        (source === null || typeof source === "string") &&
        positive(size) &&
        positive(pixelRatio) &&
        mood(md) &&
        typeof reducedMotion === "boolean" &&
        typeof focused === "boolean" &&
        typeof accent === "string"
      ) {
        return {
          type,
          canvas: c,
          size,
          pixelRatio,
          mood: md,
          reducedMotion,
          focused,
          accent,
          source,
        };
      }
      return null;
    }
    case "mood":
      return mood(m["mood"]) ? { type, mood: m["mood"] } : null;
    case "whirl":
      return finite(m["turns"]) ? { type, turns: m["turns"] } : null;
    case "bounce":
      return { type };
    case "resize": {
      const { size, pixelRatio } = m;
      return positive(size) && positive(pixelRatio) ? { type, size, pixelRatio } : null;
    }
    case "motion":
      return typeof m["reducedMotion"] === "boolean"
        ? { type, reducedMotion: m["reducedMotion"] }
        : null;
    case "focus":
      return typeof m["focused"] === "boolean" ? { type, focused: m["focused"] } : null;
    case "accent":
      return typeof m["accent"] === "string" ? { type, accent: m["accent"] } : null;
    case "ping":
      return finite(m["id"]) ? { type, id: m["id"] } : null;
    case "snapshot":
      return { type };
    default:
      return null;
  }
}

export function readSkinMessage(data: unknown): SkinMessage | null {
  const m = fields(data);
  if (m === null) return null;
  const type = m["type"];
  switch (type) {
    case "ready":
      return { type };
    case "pong":
      return finite(m["id"]) ? { type, id: m["id"] } : null;
    case "failed": {
      const { reason, detail } = m;
      const known = FAILURES.find((failure) => failure === reason);
      return known !== undefined && typeof detail === "string"
        ? { type, reason: known, detail }
        : null;
    }
    case "picture": {
      const { dataUrl, blank } = m;
      return typeof dataUrl === "string" &&
        dataUrl.startsWith("data:image/png;base64,") &&
        typeof blank === "boolean"
        ? { type, dataUrl, blank }
        : null;
    }
    default:
      return null;
  }
}
