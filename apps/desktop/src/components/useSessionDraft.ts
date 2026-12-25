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

export function useSessionDraft(key: string) {
  const value = useSyncExternalStore(subscribe, () => drafts.get(key) ?? empty);
  const update = useCallback(
    (change: (current: SessionDraft) => SessionDraft) => {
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
    },
    [key],
  );
  return [value, update] as const;
}
