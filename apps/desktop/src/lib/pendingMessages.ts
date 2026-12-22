import type { SessionId } from "../bindings/SessionId";
import type { SessionItemRecord } from "../bindings/SessionItemRecord";
import type { SessionTurn } from "../bindings/SessionTurn";

/** A message the person sent that the transcript doesn't have yet. */
export interface PendingMessage {
  id: string;
  /** The prompt as the core will record it. */
  text: string;
  sentAt: number;
  /** When the core accepted it; null while it's still sending. */
  acceptedAt: number | null;
  /** The turn a steer joins; null for a follow-up, which starts its own. */
  steers: string | null;
  /** What was there at the send: turn ids for a follow-up, item ids for a steer. */
  known: ReadonlySet<string>;
}

/** What the transcript shows, as far as pending messages are concerned. */
export interface Transcript {
  turns: readonly SessionTurn[];
  items: readonly SessionItemRecord[];
  active: boolean;
  currentTurnId: string | null;
  fetchedAt: number;
}

/** Mirrors the core's `prompt_with_files`. */
export function promptText(text: string, files: readonly string[]): string {
  const prompt = text.trim();
  if (files.length === 0) return prompt;
  return [
    prompt || "Please inspect the attached files.",
    "",
    "Files to inspect:",
    ...files.map((file) => `- ${file}`),
  ].join("\n");
}

/** The messages the transcript still lacks. Each recorded message confirms only one. */
export function unconfirmed(
  messages: readonly PendingMessage[],
  transcript: Transcript,
): PendingMessage[] {
  const used = new Set<string>();
  return messages.filter((message) => {
    const { steers, known, acceptedAt } = message;
    const record = transcript.items.find(
      ({ item, itemId, turnId }) =>
        item.type === "user_message" &&
        !used.has(itemId) &&
        (steers === null
          ? !known.has(turnId)
          : turnId === steers && !known.has(itemId) && item.text === message.text),
    );
    if (record !== undefined) {
      used.add(record.itemId);
      // Live items can arrive before the refresh that lists their turn, and
      // only a listed turn shows them.
      return !transcript.turns.some((turn) => turn.turnId === record.turnId);
    }
    // Accepted, yet its turn is over without it: nothing more is coming.
    const over = !transcript.active || (steers !== null && transcript.currentTurnId !== steers);
    return !(acceptedAt !== null && transcript.fetchedAt > acceptedAt && over);
  });
}

const NONE: readonly PendingMessage[] = [];
// Like drafts, these outlive the view, so leaving mid-send doesn't lose the message.
const pending = new Map<SessionId, readonly PendingMessage[]>();
const listeners = new Set<() => void>();

function save(sessionId: SessionId, messages: readonly PendingMessage[]) {
  if (messages.length === 0) pending.delete(sessionId);
  else pending.set(sessionId, messages);
  for (const listener of listeners) listener();
}

export const pendingMessages = {
  subscribe: (listener: () => void) => {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  },
  of: (sessionId: SessionId) => pending.get(sessionId) ?? NONE,
  add: (sessionId: SessionId, message: Omit<PendingMessage, "id" | "sentAt" | "acceptedAt">) => {
    const id = crypto.randomUUID();
    save(sessionId, [
      ...pendingMessages.of(sessionId),
      { ...message, id, sentAt: Date.now(), acceptedAt: null },
    ]);
    return id;
  },
  accept: (sessionId: SessionId, id: string) => {
    save(
      sessionId,
      pendingMessages
        .of(sessionId)
        .map((message) => (message.id === id ? { ...message, acceptedAt: Date.now() } : message)),
    );
  },
  remove: (sessionId: SessionId, id: string) => {
    save(
      sessionId,
      pendingMessages.of(sessionId).filter((message) => message.id !== id),
    );
  },
  clear: (sessionId: SessionId) => {
    if (pending.has(sessionId)) save(sessionId, NONE);
  },
};
