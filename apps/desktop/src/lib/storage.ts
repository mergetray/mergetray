import { WEBSITE_DEMO } from "./websiteDemo";

/**
 * Browser storage for conveniences like the last view or a sidebar's width.
 * Storage may be unavailable; then nothing is remembered, which is fine.
 *
 * The website's demo remembers in memory only. In development it shares an
 * origin with the browser preview, so it must neither read nor change what
 * the preview saved; each load starts from the defaults.
 */
const memory = WEBSITE_DEMO ? new Map<string, string>() : null;

export function readStored(key: string): string | null {
  if (memory) return memory.get(key) ?? null;
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function writeStored(key: string, value: string): void {
  if (memory) {
    memory.set(key, value);
    return;
  }
  try {
    localStorage.setItem(key, value);
  } catch {
    // Ignore: remembering is optional.
  }
}

export function forgetStored(key: string): void {
  if (memory) {
    memory.delete(key);
    return;
  }
  try {
    localStorage.removeItem(key);
  } catch {
    // Ignore: remembering is optional.
  }
}
