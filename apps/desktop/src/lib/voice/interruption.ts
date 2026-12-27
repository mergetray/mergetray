/**
 * What a spoken transcript does, given what Dingus is up to. Pure: the voice
 * conversation turns the decision into actions.
 */
import type { SessionProvider } from "../../bindings/SessionProvider";
import { normalizeWords } from "./turnDetection";

export interface VoiceSituation {
  /** His turn is still running. */
  working: boolean;
  /** He is saying something right now. */
  speaking: boolean;
  provider: SessionProvider;
}

export type VoiceDecision =
  /** Not words that count while he talks ("okay", "mm"): his volume comes back. */
  | { kind: "ignore" }
  /** Stop talking, and end his turn. */
  | { kind: "interrupt" }
  /** Stop talking; nothing more. */
  | { kind: "hush" }
  /** Redirect the turn he's working on. */
  | { kind: "steer"; text: string }
  /** He can't be redirected mid-turn (Antigravity): it waits for his next turn. */
  | { kind: "queue"; text: string }
  /** A new turn. */
  | { kind: "follow_up"; text: string };

const HOLD_WORDS = new Set(["stop", "wait", "no"]);

/** Whether what was said counts as talking over him. */
export function counts(transcript: string): boolean {
  const words = normalizeWords(transcript).split(" ").filter(Boolean);
  if (words.length >= 2) return true;
  return words.length === 1 && HOLD_WORDS.has(words[0] ?? "");
}

export function decide(transcript: string, situation: VoiceSituation): VoiceDecision {
  const text = transcript.trim();
  const words = normalizeWords(text);
  if (words === "") return { kind: "ignore" };
  const busy = situation.working || situation.speaking;
  if (!busy) return { kind: "follow_up", text };
  if (!counts(text)) return { kind: "ignore" };
  if (words === "stop") return situation.working ? { kind: "interrupt" } : { kind: "hush" };
  if (!situation.working) {
    // He finished his turn and was only talking: a hold word just quiets him.
    return HOLD_WORDS.has(words) ? { kind: "hush" } : { kind: "follow_up", text };
  }
  return situation.provider === "antigravity" ? { kind: "queue", text } : { kind: "steer", text };
}
