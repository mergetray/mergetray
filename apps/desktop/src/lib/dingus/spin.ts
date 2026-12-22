const TAU = Math.PI * 2;
/** How long a whirl of `turns` takes when asked for: more turns go faster. */
const whirlSeconds = (turns: number) => 0.9 + 0.25 * turns;
/**
 * The whirls he breaks into while thinking, in order. More turns take barely
 * longer, so he spins faster.
 */
const THINKING_WHIRLS = [
  { turns: 1, seconds: 0.95 },
  { turns: 2, seconds: 1.05 },
  { turns: 1, seconds: 0.95 },
  { turns: 2, seconds: 1.05 },
  { turns: 1, seconds: 0.95 },
  { turns: 3, seconds: 1.15 },
] as const;
/** Pauses before each of them: uneven, so they don't feel timed. */
const PAUSES = [2.2, 4.6, 3.2, 5.8];

const easeInOut = (t: number) => (t < 0.5 ? 2 * t ** 2 : 1 - (2 - 2 * t) ** 2 / 2);

/** How far Dingus has turned, in radians: 0 faces front. He always ends a turn facing front. */
export function createSpin(random: () => number = Math.random) {
  /** Left or right, as the mood takes him. */
  const way = () => (random() < 0.5 ? 1 : -1);
  let thinking = false;
  /** `turns` is negative the other way round. */
  let whirling: { turns: number; seconds: number; elapsed: number } | null = null;
  let count = 0;
  let waited = 0;

  return {
    moving: () => thinking || whirling !== null,
    /** `turns` full turns, a random way round, unless he's already turning. */
    whirl(turns: number) {
      whirling ??= { turns: turns * way(), seconds: whirlSeconds(turns), elapsed: 0 };
    },
    /** While on, he breaks into a fast whirl every few seconds. */
    think(on: boolean) {
      if (on === thinking) return;
      thinking = on;
      count = 0;
      waited = 0;
    },
    /** How high he is in a leap that lasts the whole whirl, from 0 to 1. */
    leap: () =>
      whirling ? Math.sin(Math.min(1, whirling.elapsed / whirling.seconds) * Math.PI) : 0,
    /** Moves on `dt` seconds and gives the angle, which passes a full turn in longer whirls and is negative the other way round. */
    step(dt: number) {
      if (whirling) {
        whirling.elapsed += dt;
        const t = whirling.elapsed / whirling.seconds;
        if (t < 1) return TAU * whirling.turns * easeInOut(t);
        whirling = null;
      } else if (thinking) {
        waited += dt;
        const next = THINKING_WHIRLS[count % THINKING_WHIRLS.length];
        if (next && waited >= (PAUSES[count % PAUSES.length] ?? 4)) {
          whirling = { turns: next.turns * way(), seconds: next.seconds, elapsed: 0 };
          count += 1;
          waited = 0;
        }
      }
      return 0;
    },
  };
}
