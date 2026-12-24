/**
 * Sidebar rows and tabs coming and going. A new stream's row slides down into view,
 * opening its space. A discarded one goes up in smoke: its contents vaporize
 * into a puff, the empty space holds for a moment after the smoke clears,
 * then closes as the rows below slide up. An archived one is swept off: the
 * archive mark appears, an orange wipe crosses it, and it slides away right
 * before its space closes. Smoke is gone for good; a sweep is put away.
 */

const PUFFS = 22;
const SMOKE_MS = 720;
const HOLD_MS = 160;
const CLOSE_MS = 280;
const APPEAR_MS = 520;
/** The height of a group's "No streams." line (`.group-empty`), which takes a last row's place. */
const EMPTY_GROUP_PX = 20;

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
const sleep = (ms: number) =>
  new Promise<void>((resolve) => {
    window.setTimeout(resolve, ms);
  });
const between = (low: number, high: number) => low + Math.random() * (high - low);

/** Smoke rising from `rect`, removed once it has cleared. */
function smoke(rect: DOMRect) {
  const layer = document.createElement("div");
  layer.className = "poof-smoke";
  Object.assign(layer.style, {
    left: `${String(rect.left)}px`,
    top: `${String(rect.top)}px`,
    width: `${String(rect.width)}px`,
    height: `${String(rect.height)}px`,
  });
  for (let i = 0; i < PUFFS; i += 1) {
    const puff = document.createElement("span");
    puff.className = "poof-puff";
    const size = between(10, 26);
    Object.assign(puff.style, {
      width: `${String(size)}px`,
      height: `${String(size)}px`,
      left: `${String(between(0.05, 0.85) * rect.width)}px`,
      top: `${String(rect.height / 2 - size / 2 + between(-4, 4))}px`,
    });
    layer.appendChild(puff);
    const dx = between(-34, 34);
    const dy = between(-26, 6);
    puff.animate(
      [
        { transform: "translate(0, 0) scale(.3)", opacity: 0 },
        {
          transform: `translate(${String(dx * 0.3)}px, ${String(dy * 0.3)}px) scale(1)`,
          opacity: 0.85,
          offset: 0.18,
        },
        {
          transform: `translate(${String(dx)}px, ${String(dy)}px) scale(${String(between(2, 3.2))})`,
          opacity: 0,
        },
      ],
      {
        duration: between(SMOKE_MS * 0.75, SMOKE_MS),
        delay: between(0, 110),
        easing: "cubic-bezier(.2,.7,.3,1)",
        fill: "both",
      },
    );
  }
  document.body.appendChild(layer);
  window.setTimeout(() => {
    layer.remove();
  }, SMOKE_MS + 140);
}

/**
 * Vaporize a sidebar item and close its space. Resolves once the space has closed.
 * A tab (`across`) goes up in smoke whole, and its neighbors slide over to close the gap.
 */
export async function vaporize(item: HTMLElement, { across = false } = {}): Promise<void> {
  item.style.overflow = "hidden";
  if (!reducedMotion()) {
    const row =
      !across && item.firstElementChild instanceof HTMLElement ? item.firstElementChild : item;
    smoke(row.getBoundingClientRect());
    row.animate(
      [
        { opacity: 1, filter: "blur(0)", transform: "scale(1)" },
        { opacity: 0, filter: "blur(6px)", transform: "scale(1.05)" },
      ],
      { duration: 240, easing: "ease-out", fill: "forwards" },
    );
    await sleep(SMOKE_MS + HOLD_MS);
  }
  await (across ? closeAcross(item) : close(item));
}

/** The archive mark, as on the stream header's Archive button. */
const ARCHIVE_MARK =
  '<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 3h12v3H2zM3 6v7h10V6M6.5 8.5h3"/></svg>';

/** Sweep an archived sidebar item off and close its space. Resolves once the space has closed. */
export async function sweepAway(item: HTMLElement): Promise<void> {
  item.style.overflow = "hidden";
  if (!reducedMotion()) {
    const row = item.firstElementChild instanceof HTMLElement ? item.firstElementChild : item;
    const wipe = document.createElement("span");
    wipe.className = "sweep-wipe sweep-part";
    const mark = document.createElement("span");
    mark.className = "sweep-mark sweep-part";
    mark.innerHTML = ARCHIVE_MARK;
    row.append(wipe, mark);
    mark.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 120, fill: "forwards" });
    wipe.animate([{ transform: "scaleX(0)" }, { transform: "scaleX(1)" }], {
      duration: 280,
      easing: "ease-out",
      fill: "forwards",
    });
    await row.animate(
      [
        { transform: "translateX(0)", opacity: 1 },
        { transform: "translateX(60%)", opacity: 0 },
      ],
      { duration: 320, delay: 380, easing: "cubic-bezier(.5,0,.75,0)", fill: "forwards" },
    ).finished;
  }
  await close(item);
}

/** Close an item's space as the rows below slide up. */
async function close(item: HTMLElement) {
  const height = item.getBoundingClientRect().height;
  // The group's last row closes only as far as the line that replaces it, so the group doesn't jump.
  const last = item.parentElement?.children.length === 1;
  const to = last ? Math.min(EMPTY_GROUP_PX, height) : 0;
  await item.animate([{ height: `${String(height)}px` }, { height: `${String(to)}px` }], {
    duration: reducedMotion() ? 0 : CLOSE_MS,
    easing: "cubic-bezier(.2,.8,.2,1)",
    fill: "forwards",
  }).finished;
}

/** Close a tab's space, and the gap after it, as the tabs beside it slide over. */
async function closeAcross(item: HTMLElement) {
  const style = getComputedStyle(item);
  const gap = item.parentElement
    ? parseFloat(getComputedStyle(item.parentElement).columnGap) || 0
    : 0;
  await item.animate(
    [
      {
        width: `${String(item.getBoundingClientRect().width)}px`,
        minWidth: style.minWidth,
        borderInlineWidth: style.borderInlineStartWidth,
        marginInlineEnd: "0px",
      },
      {
        width: "0px",
        minWidth: "0px",
        borderInlineWidth: "0px",
        marginInlineEnd: `${String(-gap)}px`,
      },
    ],
    {
      duration: reducedMotion() ? 0 : CLOSE_MS,
      easing: "cubic-bezier(.2,.8,.2,1)",
      fill: "forwards",
    },
  ).finished;
}

/** Bring an item back, as it was, when it turned out not to go. */
export function restore(item: HTMLElement) {
  for (const animation of item.getAnimations({ subtree: true })) animation.cancel();
  for (const part of item.querySelectorAll(".sweep-part")) part.remove();
  item.style.overflow = "";
}

/** Slide a new item down into view, as if from behind the row above, opening its space as it comes. */
export function appear(item: HTMLElement) {
  if (reducedMotion()) return;
  const height = item.getBoundingClientRect().height;
  const row = item.firstElementChild instanceof HTMLElement ? item.firstElementChild : item;
  item.style.overflow = "hidden";
  const open = item.animate([{ height: "0px" }, { height: `${String(height)}px` }], {
    duration: APPEAR_MS,
    easing: "cubic-bezier(.16,1,.3,1)",
  });
  row.animate(
    [
      { transform: "translateY(-100%)", opacity: 0 },
      { transform: "translateY(0)", opacity: 1 },
    ],
    { duration: APPEAR_MS, easing: "cubic-bezier(.16,1,.3,1)" },
  );
  const done = () => {
    item.style.overflow = "";
  };
  open.finished.then(done, done);
}

const SLIDE_MS = 320;
const SLIDE_EASING = "cubic-bezier(.16,1,.3,1)";

/** A copy of a list as it looked, to slide away once it has been replaced. */
export interface Leaving {
  copy: HTMLElement;
  top: number;
  left: number;
  width: number;
}

/** Copy `list` before it changes, for `slideAcross`. */
export function snapshot(list: HTMLElement): Leaving | null {
  if (reducedMotion()) return null;
  const copy = list.cloneNode(true);
  if (!(copy instanceof HTMLElement)) return null;
  // Only a picture: nothing in it can be found, focused or clicked.
  copy.className = "slide-leaving";
  copy.inert = true;
  copy.setAttribute("aria-hidden", "true");
  for (const row of copy.querySelectorAll("[data-stream-id]"))
    row.removeAttribute("data-stream-id");
  return { copy, top: list.offsetTop, left: list.offsetLeft, width: list.offsetWidth };
}

/**
 * Swap one list for another sideways inside `section`: the old copy slides
 * out one way while `entering` slides in from the other. A direction of 1
 * moves things left, as if the new list were to the right.
 */
export function slideAcross(
  section: HTMLElement,
  entering: HTMLElement | null,
  leaving: Leaving | null,
  direction: 1 | -1,
  /** Clip `section` while sliding; off when it already clips, as a scroller does. */
  { clip = true }: { clip?: boolean } = {},
) {
  if (reducedMotion() || (entering === null && leaving === null)) return;
  for (const old of section.querySelectorAll(":scope > .slide-leaving")) old.remove();
  if (clip) section.style.overflow = "clip";
  const options = { duration: SLIDE_MS, easing: SLIDE_EASING };
  const animations: Animation[] = [];
  if (leaving) {
    const { copy } = leaving;
    Object.assign(copy.style, {
      position: "absolute",
      top: `${String(leaving.top)}px`,
      left: `${String(leaving.left)}px`,
      width: `${String(leaving.width)}px`,
      margin: "0",
      pointerEvents: "none",
    });
    section.append(copy);
    animations.push(
      copy.animate(
        [
          { transform: "translateX(0)", opacity: 1 },
          { transform: `translateX(${String(-direction * 100)}%)`, opacity: 0 },
        ],
        { ...options, fill: "forwards" },
      ),
    );
  }
  if (entering) {
    animations.push(
      entering.animate(
        [
          { transform: `translateX(${String(direction * 100)}%)`, opacity: 0 },
          { transform: "translateX(0)", opacity: 1 },
        ],
        options,
      ),
    );
  }
  const done = () => {
    leaving?.copy.remove();
    if (clip && section.querySelector(":scope > .slide-leaving") === null) {
      section.style.overflow = "";
    }
  };
  Promise.all(animations.map((animation) => animation.finished)).then(done, done);
}

const MAGIC_MS = 620;
const MAGIC_PUFFS = 26;
const SPARKLES = 12;

/**
 * A magic cloud over `rect`: puffs billow out from `origin` across the area
 * while gold sparkles fly off and twinkle out. Removed once it has cleared.
 */
function magicCloud(rect: DOMRect, origin: { x: number; y: number }) {
  const layer = document.createElement("div");
  layer.className = "poof-smoke";
  Object.assign(layer.style, {
    left: `${String(rect.left)}px`,
    top: `${String(rect.top)}px`,
    width: `${String(rect.width)}px`,
    height: `${String(rect.height)}px`,
  });
  const ox = origin.x - rect.left;
  const oy = origin.y - rect.top;
  const scale = Math.min(rect.width, rect.height);
  for (let i = 0; i < MAGIC_PUFFS; i += 1) {
    const puff = document.createElement("span");
    puff.className = "poof-puff poof-puff-magic";
    const size = between(0.18, 0.42) * scale;
    // Each puff ends somewhere over the window, starting nearer the origin.
    const endX = between(0.05, 0.95) * rect.width;
    const endY = between(0.05, 0.95) * rect.height;
    Object.assign(puff.style, {
      width: `${String(size)}px`,
      height: `${String(size)}px`,
      left: `${String(endX - size / 2)}px`,
      top: `${String(endY - size / 2)}px`,
    });
    layer.appendChild(puff);
    const fromX = (ox - endX) * 0.6;
    const fromY = (oy - endY) * 0.6;
    puff.animate(
      [
        { transform: `translate(${String(fromX)}px, ${String(fromY)}px) scale(.2)`, opacity: 0 },
        { transform: "translate(0, 0) scale(1)", opacity: 0.9, offset: 0.35 },
        {
          transform: `translate(${String(between(-12, 12))}px, ${String(between(-28, -6))}px) scale(${String(between(1.4, 1.9))})`,
          opacity: 0,
        },
      ],
      {
        duration: between(MAGIC_MS * 0.8, MAGIC_MS),
        delay: between(0, 90),
        easing: "cubic-bezier(.2,.7,.3,1)",
        fill: "both",
      },
    );
  }
  for (let i = 0; i < SPARKLES; i += 1) {
    const sparkle = document.createElement("span");
    sparkle.className = "poof-sparkle";
    const size = between(8, 16);
    Object.assign(sparkle.style, {
      width: `${String(size)}px`,
      height: `${String(size)}px`,
      left: `${String(between(0.1, 0.9) * rect.width - size / 2)}px`,
      top: `${String(between(0.1, 0.9) * rect.height - size / 2)}px`,
    });
    layer.appendChild(sparkle);
    const turn = between(90, 220) * (Math.random() < 0.5 ? -1 : 1);
    sparkle.animate(
      [
        { transform: "scale(0) rotate(0deg)", opacity: 0 },
        { transform: "scale(1.15) rotate(0deg)", opacity: 1, offset: 0.4 },
        {
          transform: `translate(${String(between(-20, 20))}px, ${String(between(-30, -8))}px) scale(0) rotate(${String(turn)}deg)`,
          opacity: 0,
        },
      ],
      {
        duration: between(MAGIC_MS * 0.7, MAGIC_MS * 1.1),
        delay: between(60, 260),
        easing: "cubic-bezier(.3,.6,.4,1)",
        fill: "both",
      },
    );
  }
  document.body.appendChild(layer);
  window.setTimeout(
    () => {
      layer.remove();
    },
    MAGIC_MS * 1.1 + 300,
  );
}

const relativeOrigin = (rect: DOMRect, origin: { x: number; y: number }) =>
  `${String(origin.x - rect.left)}px ${String(origin.y - rect.top)}px`;

/**
 * A floating window appearing in a puff of magic, grown out of `origin` (a point on screen).
 * The cloud covers `content`, the part of the window that shows, when that's not all of it.
 */
export function poofIn(
  window_: HTMLElement,
  origin: { x: number; y: number },
  content: HTMLElement = window_,
) {
  if (reducedMotion()) return;
  const rect = window_.getBoundingClientRect();
  magicCloud(content.getBoundingClientRect(), origin);
  const grow = window_.animate(
    [
      {
        transformOrigin: relativeOrigin(rect, origin),
        transform: "scale(.6)",
        opacity: 0,
        filter: "blur(14px)",
      },
      {
        transformOrigin: relativeOrigin(rect, origin),
        transform: "scale(1.015)",
        opacity: 1,
        filter: "blur(0)",
        offset: 0.75,
      },
      { transformOrigin: relativeOrigin(rect, origin), transform: "scale(1)", opacity: 1 },
    ],
    { duration: 460, delay: 70, easing: "cubic-bezier(.16,1,.3,1)", fill: "backwards" },
  );
  // A window closed before it finished growing cancels this; that's fine.
  grow.finished.catch(() => undefined);
}

/**
 * A floating window vanishing in a puff of magic back toward `origin`, its cloud over `content`.
 * While it goes it is inert, so nothing in it can be clicked, focused or typed into.
 * Resolves once it is gone, or is null with nothing to wait for (reduced motion);
 * `cancelPoof` brings it back if it should stay.
 */
export function poofOut(
  window_: HTMLElement,
  origin: { x: number; y: number },
  content: HTMLElement = window_,
): Promise<void> | null {
  if (reducedMotion()) return null;
  const rect = window_.getBoundingClientRect();
  window_.style.pointerEvents = "none";
  window_.inert = true;
  magicCloud(content.getBoundingClientRect(), origin);
  const vanish = window_.animate(
    [
      {
        transformOrigin: relativeOrigin(rect, origin),
        transform: "scale(1)",
        opacity: 1,
        filter: "blur(0)",
      },
      {
        transformOrigin: relativeOrigin(rect, origin),
        transform: "scale(.7)",
        opacity: 0,
        filter: "blur(12px)",
      },
    ],
    { duration: 320, easing: "cubic-bezier(.5,0,.75,0)", fill: "forwards" },
  );
  // Settles either way: cancelled by `cancelPoof` when the window stays after all.
  return vanish.finished.then(
    () => undefined,
    () => undefined,
  );
}

/** Slide an element to where it has just been placed from `offset` away. */
export function glideFrom(element: HTMLElement, offset: { x: number; y: number }) {
  if (reducedMotion()) return;
  element.animate(
    [
      { transform: `translate(${String(offset.x)}px, ${String(offset.y)}px)` },
      { transform: "translate(0, 0)" },
    ],
    { duration: 420, easing: "cubic-bezier(.2,.8,.2,1)" },
  );
}

/** Fade a floating window in at its new size and place, once what it moved with is nearly there. */
export function settleIn(window_: HTMLElement) {
  if (reducedMotion()) return;
  window_.animate(
    [
      { opacity: 0, transform: "translateY(14px)" },
      { opacity: 1, transform: "translateY(0)" },
    ],
    { duration: 300, delay: 140, easing: "cubic-bezier(.2,.8,.2,1)", fill: "backwards" },
  );
}

/** Undo `poofOut` on a window that is staying after all. */
export function cancelPoof(window_: HTMLElement) {
  for (const animation of window_.getAnimations()) animation.cancel();
  window_.style.pointerEvents = "";
  window_.inert = false;
}
