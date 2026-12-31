/**
 * Why a custom skin stopped working in this window, so Settings can say so while
 * Dingus wears the wizard instead. Keyed by the skin and when it was last saved:
 * a refined skin gets another chance.
 */
import { useSyncExternalStore } from "react";

const failures = new Map<string, string>();
const listeners = new Set<() => void>();

export const skinKey = (skin: { id: string; updatedAt: number }) =>
  `${skin.id}:${String(skin.updatedAt)}`;

export function reportSkinFailure(key: string, detail: string) {
  failures.set(key, detail);
  for (const listener of listeners) listener();
}

export const skinFailure = (key: string): string | null => failures.get(key) ?? null;

export function subscribeToSkinFailures(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** For tests. */
export function clearSkinFailures() {
  failures.clear();
}

/** Why `key`'s skin failed here, or null. */
export function useSkinFailure(key: string | null): string | null {
  return useSyncExternalStore(subscribeToSkinFailures, () =>
    key === null ? null : skinFailure(key),
  );
}
