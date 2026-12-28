import type { SessionId } from "../bindings/SessionId";

/**
 * How a chat moves, as in a messaging app: new bubbles pop in while the ones
 * before them glide up to make room. The layout changes at once and each part
 * then slides from where it was, so nothing here affects what is measured.
 */
export interface ChatMotion {
  /** Animate whatever has moved or appeared since the last call. */
  update: () => void;
  /** The reader scrolled, which isn't movement. */
  scrolled: () => void;
}

const GLIDE = { duration: 420, easing: "cubic-bezier(.22,1,.36,1)" };
/** Dots wait for the message they answer to land. */
const REPLY_DELAY_MS = 160;

/** Bubbles whose text can still be coming in: a chat reply typing on, a streaming reply, live words. */
const STREAMING = ".chat-reply, .message-streaming, .message-live";

const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Resolves once a bubble popping in now, and the dots after it, have settled. */
export function bubbleLanding(): Promise<void> {
  if (reducedMotion()) return Promise.resolve();
  return new Promise((resolve) => {
    setTimeout(resolve, REPLY_DELAY_MS + GLIDE.duration);
  });
}

/** Which animation holds each property of an element at its start, inline. */
const holders = new WeakMap<HTMLElement, Map<string, Animation>>();

/**
 * Plays keyframes, holding the first inline until they've run. Safari runs transform and opacity
 * animations apart from the page and can paint a frame or two before one starts: the new layout
 * without the offset that hides the move, so text jolts up and back as each line comes. Held
 * inline, the start is painted with the layout, however late the animation starts.
 */
function play(element: HTMLElement, keyframes: Keyframe[], options: KeyframeAnimationOptions) {
  const start = Object.entries(keyframes[0] ?? {}).filter(
    (entry): entry is [string, string | number] =>
      !["offset", "easing", "composite"].includes(entry[0]) &&
      (typeof entry[1] === "string" || typeof entry[1] === "number"),
  );
  const held = holders.get(element) ?? new Map<string, Animation>();
  holders.set(element, held);
  for (const [property, value] of start) element.style.setProperty(property, String(value));
  // Filled both ways, so letting go of the inline start at the end shows no change.
  const animation = element.animate(keyframes, { ...options, fill: "both" });
  for (const [property] of start) held.set(property, animation);
  const release = () => {
    for (const [property] of start) {
      // A later animation of the same property holds its own start.
      if (held.get(property) !== animation) continue;
      held.delete(property);
      element.style.removeProperty(property);
    }
  };
  animation.finished.then(() => {
    release();
    animation.cancel();
  }, release);
  return animation;
}

/** An element's place in the window that holds the chat, whatever it's animating. */
function place(element: HTMLElement): { top: number; box: HTMLElement } {
  let top = 0;
  let box = element;
  while (box.offsetParent instanceof HTMLElement) {
    top += box.offsetTop;
    box = box.offsetParent;
  }
  return { top, box };
}

/**
 * How far a chat scrolls when it's at the bottom. `scrollHeight` won't do: a bubble gliding up
 * from below counts towards it, so following it would scroll past the end and undo the glide.
 */
export function bottomOf(scroller: HTMLElement): number {
  const last = scroller.lastElementChild;
  if (!(last instanceof HTMLElement)) return 0;
  const padding = Number.parseFloat(getComputedStyle(scroller).paddingBottom) || 0;
  const height = place(last).top - place(scroller).top + last.offsetHeight + padding;
  return Math.max(0, height - scroller.clientHeight);
}

const children = (parent: Element | null) =>
  [...(parent?.children ?? [])].filter((child) => child instanceof HTMLElement);

function partsOf(chat: HTMLElement) {
  const scroller = chat.querySelector(".session-scroll");
  return {
    scroller,
    /** Every bubble and pill, from the top. */
    content: children(scroller).flatMap((child) =>
      child.classList.contains("conversation")
        ? [...child.querySelectorAll(":scope > li > .conversation-turn")].flatMap(children)
        : [child],
    ),
    footer: children(chat.querySelector(".session-footer")),
  };
}

/** A new chat, and where its message and composer were as its session took over, by session. */
const handOffs = new Map<
  SessionId,
  { chat: HTMLElement; message: number | undefined; footer: number | undefined }
>();

const screenTop = (element: Element | undefined) => element?.getBoundingClientRect().top;

/** Note where a new chat's parts are, for its session's view to carry on from. */
export function handOff(sessionId: SessionId, chat: HTMLElement) {
  const { content, footer } = partsOf(chat);
  handOffs.set(sessionId, {
    chat,
    message: screenTop(content.find((element) => element.matches(".message"))),
    footer: screenTop(footer.at(-1)),
  });
}

/**
 * Whether this session's view is about to take over from a new chat, and the cursor
 * with it. That can be seconds after sending, so someone may be typing elsewhere by now.
 */
export function takesFocus(sessionId: SessionId): boolean {
  const from = handOffs.get(sessionId);
  if (from === undefined) return false;
  const focused = document.activeElement;
  return focused === null || focused === document.body || from.chat.contains(focused);
}

export function createChatMotion(chat: HTMLElement, sessionId?: SessionId): ChatMotion {
  let places = new Map<HTMLElement, { top: number; height: number }>();
  let scrollTop = 0;
  let size = "";
  const glides = new WeakMap<HTMLElement, { animation: Animation; from: number }>();

  const glide = (element: HTMLElement, shift: number) => {
    // Places are whole pixels, so one pixel may be rounding.
    if (Math.abs(shift) <= 1) return;
    const last = glides.get(element);
    const progress =
      last?.animation.playState === "running"
        ? (last.animation.effect?.getComputedTiming().progress ?? 1)
        : 1;
    const limit = chat.clientHeight;
    const from = Math.max(
      -limit,
      Math.min(limit, shift + (last === undefined ? 0 : last.from * (1 - progress))),
    );
    last?.animation.cancel();
    const animation = play(
      element,
      [{ transform: `translateY(${String(from)}px)` }, { transform: "translateY(0px)" }],
      GLIDE,
    );
    glides.set(element, { animation, from });
  };
  const pop = (element: HTMLElement) => {
    play(
      element,
      element.matches(".message")
        ? [
            { opacity: 0, scale: "0.9" },
            { opacity: 1, offset: 0.45 },
            { opacity: 1, scale: "1" },
          ]
        : [{ opacity: 0 }, { opacity: 1 }],
      {
        ...GLIDE,
        delay: element.matches(".chat-reply") ? REPLY_DELAY_MS : 0,
      },
    );
  };

  /**
   * Whether the last change was one of a reply growing, so that the scroll pinning it to the
   * bottom is too. Following a streaming reply that way would glide every bubble above it a
   * line at a time, many times a second, so the chat would jitter. Only a change to what's
   * in the chat moves it.
   */
  let growing = false;
  /**
   * Whether only streaming bubbles changed height, or undefined if nothing in the chat changed.
   * More than one can stream at once: a chat reply still typing on as the next one starts, or
   * the person's live words after Dingus's reply.
   */
  const grewOnly = (
    content: HTMLElement[],
    footer: HTMLElement[],
    next: typeof places,
  ): boolean | undefined => {
    if (next.size !== places.size) return false;
    for (const element of footer) {
      const before = places.get(element);
      const now = next.get(element);
      if (before?.top !== now?.top || before?.height !== now?.height) return false;
    }
    const last = content.findLast((element) => element.matches(".message"));
    let grew = false;
    for (const element of content) {
      const before = places.get(element);
      if (before === undefined) return false;
      if (before.height === next.get(element)?.height) continue;
      if (element !== last && !element.matches(STREAMING)) return false;
      grew = true;
    }
    // Only scrolled or shifted: whatever moved it last moves it now.
    return grew ? true : undefined;
  };

  const measure = (animate: boolean) => {
    const { scroller, content, footer } = partsOf(chat);
    const { box } = place(chat);
    const nextSize = `${String(box.offsetWidth)}x${String(box.offsetHeight)}`;
    const nextScroll = scroller?.scrollTop ?? 0;
    const next: typeof places = new Map();
    for (const element of [...content, ...footer])
      next.set(element, { top: place(element).top, height: element.offsetHeight });
    growing = grewOnly(content, footer, next) ?? growing;
    // Resizing the chat moves everything with the pointer.
    const moves = animate && nextSize === size && !reducedMotion();
    let carried = 0;
    for (const element of content) {
      const top = next.get(element)?.top ?? 0;
      const before = places.get(element);
      if (!moves || growing) continue;
      if (before !== undefined) carried = before.top - scrollTop - (top - nextScroll);
      else pop(element);
      glide(element, carried);
    }
    for (const element of footer) {
      const { top, height } = next.get(element) ?? { top: 0, height: 0 };
      const before = places.get(element);
      if (!moves) continue;
      if (before === undefined) pop(element);
      else {
        // One edge stays put when it only changes size, so it hasn't moved.
        const byTop = before.top - top;
        const byBottom = byTop + before.height - height;
        glide(element, Math.abs(byTop) < Math.abs(byBottom) ? byTop : byBottom);
      }
    }
    places = next;
    scrollTop = nextScroll;
    size = nextSize;
  };

  measure(false);
  const from = sessionId === undefined ? undefined : handOffs.get(sessionId);
  if (sessionId !== undefined && from !== undefined) {
    handOffs.delete(sessionId);
    if (!reducedMotion()) {
      const { content, footer } = partsOf(chat);
      const shift = (before: number | undefined, element: Element | undefined) =>
        before === undefined ? 0 : before - (screenTop(element) ?? before);
      const moved = shift(
        from.message,
        content.find((element) => element.matches(".message")),
      );
      const composer = shift(from.footer, footer.at(-1));
      for (const element of content) {
        glide(element, moved);
        if (!element.matches(".message")) pop(element);
      }
      for (const element of footer) glide(element, composer);
    }
  }

  return {
    update: () => {
      measure(true);
    },
    scrolled: () => {
      scrollTop = partsOf(chat).scroller?.scrollTop ?? 0;
    },
  };
}
