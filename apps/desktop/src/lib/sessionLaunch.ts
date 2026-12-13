/**
 * Starting a session from the middle of the panel: the composer slides down to
 * where the running session's composer sits, then the session takes over and
 * its first output fades in.
 */

const SLIDE_MS = 460;
/** The space under the running session's composer (`.session-conversation .session-footer`). */
const FOOTER_BOTTOM_PX = 10;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Slide `composer` down to the bottom of `panel`. Resolves once it's there. */
export async function slideToFooter(composer: HTMLElement, panel: HTMLElement): Promise<void> {
  if (reducedMotion()) return;
  const distance =
    panel.getBoundingClientRect().bottom -
    FOOTER_BOTTOM_PX -
    composer.getBoundingClientRect().bottom;
  if (distance <= 0) return;
  await composer.animate(
    [{ transform: "translateY(0)" }, { transform: `translateY(${String(distance)}px)` }],
    { duration: SLIDE_MS, easing: "cubic-bezier(.4,0,.2,1)", fill: "forwards" },
  ).finished;
}

/** Put the composer back where it was, when the session didn't start. */
export function settle(composer: HTMLElement) {
  for (const animation of composer.getAnimations()) animation.cancel();
}

/** Sessions just started this way, whose first output fades in. */
const arriving = new Set<string>();

export function markArriving(sessionId: string) {
  arriving.add(sessionId);
}

export function isArriving(sessionId: string): boolean {
  return arriving.has(sessionId);
}

export function arrived(sessionId: string) {
  arriving.delete(sessionId);
}
