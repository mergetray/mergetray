/**
 * The bounce he does when clicked, in turn: a crouch, a big hop, a give as he
 * lands, a little hop, and a last give. `hop` is how high he goes and `squash`
 * how far he's squashed down (negative stretches him up), at their most.
 */
const PHASES = [
  { seconds: 0.12, hop: 0, squash: 0.8 },
  { seconds: 0.52, hop: 1, squash: -1 },
  { seconds: 0.13, hop: 0, squash: 0.8 },
  { seconds: 0.28, hop: 0.35, squash: -0.45 },
  { seconds: 0.11, hop: 0, squash: 0.35 },
] as const;
export const BOUNCE_SECONDS = PHASES.reduce((sum, phase) => sum + phase.seconds, 0);

const REST = { hop: 0, squash: 0 } as const;

/** Where he is `time` seconds into a bounce: `hop` from 0 to 1, `squash` from -1 to 1. */
function bounceAt(time: number): { hop: number; squash: number } {
  let start = 0;
  for (const phase of PHASES) {
    const t = (time - start) / phase.seconds;
    start += phase.seconds;
    if (t < 0 || t >= 1) continue;
    // Each hop is a thrown arc. He stretches most as he rises and falls fast, and
    // not at the top, where he's slow (and highest, so there's least room).
    if (phase.hop > 0) {
      return {
        hop: phase.hop * 4 * t * (1 - t),
        squash: phase.squash * Math.sin(t * Math.PI * 2) ** 2,
      };
    }
    // On the ground, each squash swells and settles back.
    return { hop: 0, squash: phase.squash * Math.sin(t * Math.PI) };
  }
  return REST;
}

/**
 * Dingus bouncing when clicked. It's separate from his spin, so he can do both
 * at once. A click while he's already bouncing doesn't start him again.
 */
export function createBounce() {
  let elapsed: number | null = null;

  return {
    moving: () => elapsed !== null,
    start() {
      elapsed ??= 0;
    },
    /** Back on the ground at once, as when motion is turned off. */
    stop() {
      elapsed = null;
    },
    /** How high and how squashed he is now. */
    now: () => (elapsed === null ? REST : bounceAt(elapsed)),
    /** Moves on `dt` seconds. */
    step(dt: number) {
      if (elapsed === null) return;
      elapsed += dt;
      if (elapsed >= BOUNCE_SECONDS) elapsed = null;
    },
  };
}
