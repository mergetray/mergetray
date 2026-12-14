// The headline keeps "Merge" and types a new ending after it: it types,
// waits with the cursor blinking, backspaces to what the next ending shares
// with this one, and types the rest. Screen readers and reduced motion get the
// fixed headline that's in the page.

// Each ending, and how long it stays before the cursor moves on.
const ENDINGS = [
  [" more code.", 1600],
  [" better code.", 1600],
  [" better design.", 1800],
  [" with confidence.", 1800],
  [" faster.", 1800],
  [" everything.", 2400],
  // Joins "Merge" with no space, and holds before starting over.
  ["Tray.", 4200],
];
const TYPE = 75;
const ERASE = 38;
const BEFORE_TYPING = 380;

const STOPPED = Symbol("stopped");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// Lays out "Merge" plus an ending as the line's text and the last word with
// the cursor after it. The last word and the cursor sit in one span that
// doesn't wrap, so the cursor always moves to a new line with its word and
// never ends up alone.
function line(into) {
  const head = document.createTextNode("");
  const word = document.createTextNode("");
  const cursor = document.createElement("span");
  cursor.className = "typed-cursor";
  const tail = document.createElement("span");
  tail.className = "typed-tail";
  tail.append(word, cursor);
  into.replaceChildren(head, tail);
  return (full) => {
    const split = full.search(/\S*\s*$/);
    head.data = full.slice(0, split);
    word.data = full.slice(split);
  };
}

// Types the headline while reduced motion is off. Turning it on stops typing
// and puts back the fixed headline; turning it off starts typing again.
export function startTyping(headline) {
  if (!headline) return;
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  let stop = reduce.matches ? null : type(headline);
  reduce.addEventListener("change", () => {
    if (reduce.matches) {
      stop?.();
      stop = null;
    } else {
      stop ??= type(headline);
    }
  });
}

// Starts the typing loop and returns a function that stops it and restores
// the headline as it was in the page.
function type(headline) {
  const live = headline.querySelector(".typed-live");
  if (!live) return null;
  const original = [...live.childNodes];
  const text = live.querySelector(".typed-text");
  // Start from the headline already on screen, so the first pass backspaces
  // it like any other ending instead of making it vanish at once.
  let shown = text?.textContent ?? "";
  let stopped = false;

  // Every ending sits invisibly in the same spot, laid out like the live
  // line, so the headline is always the size of the longest and its height
  // doesn't jump. The live line is centered within it.
  const sizers = ENDINGS.map(([ending]) => {
    const sizer = document.createElement("span");
    sizer.className = "typed-sizer";
    line(sizer)(`Merge${ending}`);
    live.before(sizer);
    return sizer;
  });
  const render = line(live);
  headline.classList.add("typing");

  // The cursor blinks while it waits and stays solid while it types.
  const busy = (on) => headline.classList.toggle("busy", on);
  const show = (next) => {
    shown = next;
    render(`Merge${next}`);
  };
  const jitter = (ms) => ms * (0.6 + Math.random() * 0.8);
  // Every pause ends the loop once typing has stopped.
  const wait = async (ms) => {
    await sleep(ms);
    if (stopped) throw STOPPED;
  };

  const run = async () => {
    show(shown);
    await wait(900);
    for (;;) {
      for (const [ending, hold] of ENDINGS) {
        let shared = 0;
        while (shared < shown.length && shown[shared] === ending[shared])
          shared += 1;
        if (shown.length > shared) {
          busy(true);
          while (shown.length > shared) {
            show(shown.slice(0, -1));
            await wait(jitter(ERASE));
          }
          busy(false);
          await wait(BEFORE_TYPING);
        }
        busy(true);
        while (shown.length < ending.length) {
          show(ending.slice(0, shown.length + 1));
          await wait(jitter(TYPE));
        }
        busy(false);
        await wait(hold);
      }
    }
  };
  run().catch((error) => {
    if (error !== STOPPED) throw error;
  });

  return () => {
    stopped = true;
    for (const sizer of sizers) sizer.remove();
    live.replaceChildren(...original);
    headline.classList.remove("typing", "busy");
  };
}
