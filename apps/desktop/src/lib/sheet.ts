/**
 * The stream view's sheet motion: a new stream
 * slides up from the bottom over what was showing, which sinks back behind it.
 * A new stream left empty slides back down the same way, revealing where you went.
 */

const SHEET_IN = "cubic-bezier(.16,1,.3,1)";
const SHEET_OUT = "cubic-bezier(.5,0,.75,0)";
const DURATION = 680;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
/**
 * The sheet's top corners while it moves. They're set once, not animated:
 * changing a radius repaints the whole sheet every frame.
 */
const SHEET_CORNERS = "14px 14px 0 0";
/** How far the view behind darkens as it sinks. */
const SUNK_SHADE = 0.3;

/**
 * Sinks `el` back (or raises it, reversed): it shrinks a little, fades, and
 * darkens under a shade of its own. Only transform and opacity animate, which
 * the compositor handles without repainting.
 */
function sink(el: HTMLElement, easing: string, reverse: boolean, fill: FillMode): Animation {
  const rect = el.getBoundingClientRect();
  const shade = document.createElement("div");
  shade.setAttribute("aria-hidden", "true");
  Object.assign(shade.style, {
    position: "fixed",
    left: `${String(rect.left)}px`,
    top: `${String(rect.top)}px`,
    width: `${String(rect.width)}px`,
    height: `${String(rect.height)}px`,
    zIndex: "40",
    pointerEvents: "none",
    background: "#000",
    transformOrigin: "50% 0",
  });
  // Added after any picture of the view (also fixed at 40), so above it; below the sheet at 41.
  document.body.appendChild(shade);
  const order = <T>(frames: [T, T]): [T, T] => (reverse ? [frames[1], frames[0]] : frames);
  const timing = { duration: DURATION, easing, fill };
  const moved = el.animate(
    order([
      { transform: "scale(1)", opacity: 1 },
      { transform: "scale(.965)", opacity: 0.55 },
    ]),
    timing,
  );
  shade.animate(
    order([
      { transform: "scale(1)", opacity: 0 },
      { transform: "scale(.965)", opacity: SUNK_SHADE },
    ]),
    timing,
  );
  const clear = () => {
    shade.remove();
  };
  moved.finished.then(clear, clear);
  return moved;
}
/**
 * A picture of `el` as it is now, pinned where it sits, to stay on screen
 * while the real one changes underneath. Null when there's nothing to animate.
 */
export function holdSnapshot(el: Element | null): HTMLElement | null {
  if (!(el instanceof HTMLElement) || reducedMotion()) return null;
  const rect = el.getBoundingClientRect();
  if (rect.height === 0) return null;
  const ghost = el.cloneNode(true);
  if (!(ghost instanceof HTMLElement)) return null;
  ghost.inert = true;
  ghost.setAttribute("aria-hidden", "true");
  Object.assign(ghost.style, {
    position: "fixed",
    left: `${String(rect.left)}px`,
    top: `${String(rect.top)}px`,
    width: `${String(rect.width)}px`,
    height: `${String(rect.height)}px`,
    margin: "0",
    zIndex: "40",
    pointerEvents: "none",
    transformOrigin: "50% 0",
    // Its layout stays its own, so adding it doesn't lay out the page again.
    contain: "strict",
  });
  document.body.appendChild(ghost);
  return ghost;
}

/** Slide `sheet` up from the bottom over `behind`, which sinks back, then remove `behind`. */
export function slideUp(sheet: Element | null, behind: HTMLElement | null) {
  if (!behind) return;
  if (!(sheet instanceof HTMLElement)) {
    behind.remove();
    return;
  }
  const distance = sheet.getBoundingClientRect().height + 40;
  Object.assign(sheet.style, {
    position: "relative",
    zIndex: "41",
    overflow: "clip",
    borderRadius: SHEET_CORNERS,
    boxShadow: "0 -1px 0 var(--border), 0 -30px 80px rgb(0 0 0 / 0.45)",
    willChange: "transform",
  });
  const rise = sheet.animate(
    [{ transform: `translateY(${String(distance)}px)` }, { transform: "translateY(0)" }],
    { duration: DURATION, easing: SHEET_IN, fill: "both" },
  );
  sink(behind, SHEET_IN, false, "both");
  const done = () => {
    sheet.getAnimations().forEach((a) => {
      a.cancel();
    });
    for (const property of [
      "position",
      "zIndex",
      "overflow",
      "borderRadius",
      "boxShadow",
      "willChange",
    ] as const)
      sheet.style[property] = "";
    behind.remove();
  };
  rise.finished.then(done, done);
}

/** The reverse of `slideUp`: `leaving`, a picture of the sheet, drops off the bottom while `revealed` rises back from behind it. */
export function slideDown(leaving: HTMLElement | null, revealed: Element | null) {
  if (!leaving) return;
  const distance = leaving.getBoundingClientRect().height + 40;
  Object.assign(leaving.style, {
    zIndex: "41",
    overflow: "clip",
    borderRadius: SHEET_CORNERS,
    boxShadow: "0 -1px 0 var(--border), 0 -30px 80px rgb(0 0 0 / 0.45)",
    willChange: "transform",
  });
  const fall = leaving.animate(
    [{ transform: "translateY(0)" }, { transform: `translateY(${String(distance)}px)` }],
    { duration: DURATION, easing: SHEET_OUT, fill: "both" },
  );
  if (revealed instanceof HTMLElement) sink(revealed, SHEET_IN, true, "none");
  const done = () => {
    leaving.remove();
  };
  fall.finished.then(done, done);
}
