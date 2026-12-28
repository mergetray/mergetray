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

/** What the core asks for files sent without words (`prompt_with_files`). */
export const ATTACHED_FILES_PROMPT = "Please inspect the attached files.";

/** Mirrors the core's `prompt_with_files`. */
export function promptText(text: string, files: readonly string[]): string {
  const prompt = text.trim();
  if (files.length === 0) return prompt;
  return [
    prompt || ATTACHED_FILES_PROMPT,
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
        item.text === message.text &&
        !used.has(itemId) &&
        !known.has(steers === null ? turnId : itemId),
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

/** The listed turn an unconfirmed message belongs under, if there is one yet. */
export function turnOf(
  { steers, known }: PendingMessage,
  { turns, items, currentTurnId }: Pick<Transcript, "turns" | "items" | "currentTurnId">,
): string | undefined {
  // The core steers whichever turn is current when it handles the send.
  if (steers !== null) return currentTurnId ?? steers;
  // A new turn that already has a prompt is someone else's.
  return turns.find(
    ({ turnId }) =>
      !known.has(turnId) &&
      !items.some((record) => record.turnId === turnId && record.item.type === "user_message"),
  )?.turnId;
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
  /** `turnId` is the turn the core reports, which a steer joined. */
  accept: (sessionId: SessionId, id: string, turnId: string | null) => {
    save(
      sessionId,
      pendingMessages.of(sessionId).map((message) =>
        message.id === id
          ? {
              ...message,
              acceptedAt: Date.now(),
              steers: message.steers === null ? null : (turnId ?? message.steers),
            }
          : message,
      ),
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
