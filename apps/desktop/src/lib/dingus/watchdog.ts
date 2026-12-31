/** Guardrails that stop a skin that tanks the frame rate or hangs. Times are in milliseconds. */

/**
 * How much of its thread a skin's frames take. `record` is told about each frame
 * as it ends and says whether, across the last `windowMs`, frames took more than
 * `share` of the time. A short burst is forgiven; only a full window counts.
 */
export function createFrameBudget({ windowMs, share }: { windowMs: number; share: number }) {
  let frames: { at: number; took: number }[] = [];
  let busy = 0;
  let since: number | null = null;
  return {
    record(at: number, took: number) {
      const cutoff = at - windowMs;
      const kept = frames.filter((frame) => frame.at > cutoff);
      if (kept.length !== frames.length) {
        busy = kept.reduce((sum, frame) => sum + frame.took, 0);
        frames = kept;
      }
      // After a pause in drawing, start watching afresh.
      if (frames.length === 0) since = at;
      frames.push({ at, took });
      busy += took;
      return since !== null && at - since >= windowMs && busy > share * windowMs;
    },
  };
}

/**
 * Whether a skin still answers. The host calls `check` every `intervalMs` and
 * `heard` whenever the skin answers; `check` says it's hung once it's been silent
 * for `limitMs`. If the host's own checks were held back (the app was asleep or
 * hidden), the silence isn't the skin's fault, so the clock starts again.
 */
export function createHangWatch({ intervalMs, limitMs }: { intervalMs: number; limitMs: number }) {
  let lastHeard: number | null = null;
  let lastCheck: number | null = null;
  return {
    heard(at: number) {
      lastHeard = at;
    },
    check(at: number) {
      const late = lastCheck !== null && at - lastCheck > 2 * intervalMs;
      lastCheck = at;
      if (lastHeard === null || late) {
        lastHeard = at;
        return false;
      }
      return at - lastHeard > limitMs;
    },
  };
}
