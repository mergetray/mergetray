/** Typing in the context doc saves once you pause for this long. */
export const SAVE_AFTER_MS = 3000;

/**
 * How long to wait before saving the doc after an edit. Gaining its first text
 * or losing its last changes what the stream offers next, so that saves at once.
 */
export function saveDelay(before: string, after: string): number {
  return (before.trim() === "") !== (after.trim() === "") ? 0 : SAVE_AFTER_MS;
}
