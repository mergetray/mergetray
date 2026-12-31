import { useSyncExternalStore } from "react";

/** A Settings field another part of the app can send someone to. */
export type SettingsField = "openai-key";

let requested: SettingsField | null = null;
const listeners = new Set<() => void>();

function set(next: SettingsField | null) {
  if (requested === next) return;
  requested = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Asks Settings to bring `field` into view and focus it the next time it shows. */
export function requestSettingsFocus(field: SettingsField): void {
  set(field);
}

/** Marks the request handled, so it happens once. */
export function clearSettingsFocus(): void {
  set(null);
}

/** The field Settings was asked to focus, if any. */
export function useSettingsFocus(): SettingsField | null {
  return useSyncExternalStore(subscribe, () => requested);
}
