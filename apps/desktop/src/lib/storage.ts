/**
 * Browser storage for conveniences like the last view or a sidebar's width.
 * Storage may be unavailable; then nothing is remembered, which is fine.
 */
export function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function writeStored(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Ignore: remembering is optional.
  }
}

export function forgetStored(key: string): void {
  try {
    localStorage.removeItem(key);
  } catch {
    // Ignore: remembering is optional.
  }
}
