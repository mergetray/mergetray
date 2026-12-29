import { useCallback, useSyncExternalStore } from "react";
import type { SessionProvider } from "../bindings/SessionProvider";
import type { SessionId } from "../bindings/SessionId";
import type { ApprovalLevel } from "../bindings/ApprovalLevel";
import type { ModelChoice } from "./ModelPicker";

export interface SessionChoice extends ModelChoice {
  approvalLevel?: ApprovalLevel | undefined;
}

interface SessionDraft {
  agent?: SessionProvider;
  draft: string;
  files: string[];
  choice: SessionChoice | null;
}

const empty: SessionDraft = { draft: "", files: [], choice: null };
// Editing state survives navigation for the lifetime of this app window.
const drafts = new Map<string, SessionDraft>();

export function readSessionDraft(key: string): SessionDraft {
  return drafts.get(key) ?? empty;
}

export function hasSessionDraft(sessionId: SessionId | null): boolean {
  const value = sessionId === null ? undefined : drafts.get(sessionId);
  return value !== undefined && (value.draft !== "" || value.files.length > 0);
}
const listeners = new Set<() => void>();
const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
};

/** Changes the draft at `key`, as a composer's own edits do. */
export function updateSessionDraft(key: string, change: (current: SessionDraft) => SessionDraft) {
  const next = change(drafts.get(key) ?? empty);
  if (
    next.draft === "" &&
    next.files.length === 0 &&
    next.choice === null &&
    next.agent === undefined
  ) {
    drafts.delete(key);
  } else {
    drafts.set(key, next);
  }
  for (const listener of listeners) listener();
}

/**
 * Hands what was typed at `from` to the composer at `to`, for `agent`: a
 * follow-up that this session can't do goes to a new one that can.
 */
export function moveSessionDraft(from: string, to: string, agent: SessionProvider) {
  const { draft, files } = readSessionDraft(from);
  // A choice (approval level, model, effort) belongs to the agent it was
  // picked for, so it doesn't carry over to another one.
  updateSessionDraft(to, (current) =>
    draft === "" && files.length === 0
      ? { ...current, agent, choice: current.agent === agent ? current.choice : null }
      : { agent, draft, files, choice: null },
  );
  updateSessionDraft(from, () => empty);
}

export function useSessionDraft(key: string) {
  const value = useSyncExternalStore(subscribe, () => drafts.get(key) ?? empty);
  const update = useCallback(
    (change: (current: SessionDraft) => SessionDraft) => {
      updateSessionDraft(key, change);
    },
    [key],
  );
  return [value, update] as const;
}
