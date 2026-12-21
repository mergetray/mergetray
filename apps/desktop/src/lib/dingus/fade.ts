/** How long Dingus takes to go from one state to another. The outline in styles.css matches it. */
export const FADE_SECONDS = 0.8;

/** Fades one of his states in and out, from 0 to 1, starting and landing gently. */
export function createFade() {
  let progress = 0;
  const value = () => progress * progress * (3 - 2 * progress);

  return {
    value,
    fading: () => progress > 0 && progress < 1,
    /** Moves on `dt` seconds toward `on`, from wherever it had got to. */
    step(on: boolean, dt: number) {
      const next = progress + ((on ? 1 : -1) * dt) / FADE_SECONDS;
      progress = Math.min(1, Math.max(0, next));
      return value();
    },
    /** Goes straight there. */
    set(on: boolean) {
      progress = on ? 1 : 0;
    },
  };
}
