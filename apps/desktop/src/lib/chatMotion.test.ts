// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { bottomOf, createChatMotion, handOff } from "./chatMotion";

interface Played {
  element: Element;
  frames: Keyframe[];
  progress: number;
  finish: () => void;
}
let played: Played[];
let tops: Map<Element, number>;
let chat: HTMLDivElement;
let scroller: HTMLDivElement;
let turn: HTMLElement;
let composer: HTMLDivElement;
let boxHeight: number;

const add = (parent: Element, top: number, className = "message") => {
  const element = document.createElement("div");
  element.className = className;
  parent.append(element);
  tops.set(element, top);
  return element;
};
const glides = () =>
  played.flatMap(({ element, frames }) => {
    const from = frames[0]?.["transform"];
    return typeof from === "string" ? [[element, from] as const] : [];
  });
const pops = () =>
  played.filter(({ frames }) => frames[0]?.["opacity"] === 0).map(({ element }) => element);

beforeEach(() => {
  played = [];
  tops = new Map();
  boxHeight = 500;
  const box = document.createElement("div");
  chat = document.createElement("div");
  chat.innerHTML = `<div class="session-body"><div class="session-scroll"><ol class="conversation"><li><section class="conversation-turn"></section></li></ol></div></div><div class="session-footer"></div>`;
  box.append(chat);
  document.body.append(box);
  const found = [".session-scroll", ".conversation-turn", ".session-footer"].map((selector) =>
    chat.querySelector(selector),
  );
  const [scroll, section, footer] = found;
  if (!(scroll instanceof HTMLDivElement) || !(section instanceof HTMLElement) || !footer)
    throw new Error("Missing chat");
  scroller = scroll;
  turn = section;
  composer = add(footer, 400, "composer");
  Object.defineProperty(HTMLElement.prototype, "offsetParent", {
    configurable: true,
    get(this: HTMLElement) {
      return this === box ? null : box;
    },
  });
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (
    this: HTMLElement,
  ) {
    return tops.get(this) ?? 0;
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(() => boxHeight);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  Object.defineProperty(Element.prototype, "animate", {
    configurable: true,
    value(this: Element, frames: Keyframe[]) {
      let settle: { resolve: () => void; reject: (reason: unknown) => void } | undefined;
      const finished = new Promise<void>((resolve, reject) => {
        settle = { resolve, reject };
      });
      const animation: Played = {
        element: this,
        frames,
        progress: 0,
        finish: () => settle?.resolve(),
      };
      played.push(animation);
      return {
        playState: "running",
        finished,
        cancel: () => settle?.reject(new DOMException("Cancelled", "AbortError")),
        effect: { getComputedTiming: () => ({ progress: animation.progress }) },
      };
    },
  });
});
afterEach(() => {
  document.body.replaceChildren();
  Reflect.deleteProperty(Element.prototype, "animate");
  Reflect.deleteProperty(HTMLElement.prototype, "offsetParent");
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("shows what's already there without moving it", () => {
  add(turn, 300);
  const motion = createChatMotion(chat);
  motion.update();
  expect(played).toEqual([]);
});

it("glides earlier bubbles up as a new one pops in with them", () => {
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  tops.set(old, 240);
  const bubble = add(turn, 320);
  motion.update();
  expect(glides()).toEqual([
    [old, "translateY(60px)"],
    [bubble, "translateY(60px)"],
  ]);
  expect(pops()).toEqual([bubble]);
});

it("holds where a bubble starts until its animation has run", async () => {
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  tops.set(old, 240);
  const bubble = add(turn, 320, "message chat-reply");
  motion.update();
  // Safari can paint the new layout before an animation starts, so the start is held inline.
  expect(old.style.transform).toBe("translateY(60px)");
  expect(bubble.style.opacity).toBe("0");
  for (const animation of played) animation.finish();
  await Promise.resolve();
  await Promise.resolve();
  expect(old.style.transform).toBe("");
  expect(bubble.style.opacity).toBe("");
  expect(bubble.style.scale).toBe("");
});

it("keeps holding a bubble's new start when its earlier glide is cut short", async () => {
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  tops.set(old, 240);
  motion.update();
  tops.set(old, 220);
  motion.update();
  await Promise.resolve();
  await Promise.resolve();
  expect(old.style.transform).toBe("translateY(80px)");
});

it("carries on from where a bubble is when it has to move again", () => {
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  tops.set(old, 240);
  motion.update();
  const [first] = played;
  if (first) first.progress = 0.5;
  tops.set(old, 220);
  motion.update();
  expect(glides().at(-1)).toEqual([old, "translateY(50px)"]);
});

it("counts scrolling to the bottom as movement, but not the reader's own", () => {
  let scrollTop = 0;
  vi.spyOn(scroller, "scrollTop", "get").mockImplementation(() => scrollTop);
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  scrollTop = 40;
  motion.scrolled();
  motion.update();
  expect(played).toEqual([]);
  scrollTop = 100;
  motion.update();
  expect(glides()).toEqual([[old, "translateY(60px)"]]);
});

it("moves the composer when it's pushed, but not when it only changes size", () => {
  let height = 40;
  Object.defineProperty(composer, "offsetHeight", { get: () => height });
  const motion = createChatMotion(chat);
  // Taller from the bottom up, as above Dingus.
  height = 55;
  tops.set(composer, 385);
  motion.update();
  // Taller from the top down, as below him.
  height = 70;
  motion.update();
  expect(played).toEqual([]);

  // Pushed 60px down by a new bubble while shrinking back.
  height = 40;
  tops.set(composer, 445);
  motion.update();
  expect(glides()).toEqual([[composer, "translateY(-30px)"]]);
});

it("finds the bottom from the layout, since a gliding bubble adds height to scroll", () => {
  const last = scroller.lastElementChild;
  if (last === null) throw new Error("Missing conversation");
  scroller.style.paddingBottom = "18px";
  tops.set(scroller, 100);
  tops.set(last, 106);
  boxHeight = 900;
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(1100);
  // 6px down, 900px tall and 18px of padding, in 400px of room.
  expect(bottomOf(scroller)).toBe(524);
});

it("stays put while the chat is resized", () => {
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  boxHeight = 520;
  tops.set(old, 200);
  motion.update();
  expect(played).toEqual([]);
});

it("continues from the new-chat view without popping its messages again", () => {
  const message = add(turn, 200, "message message-user");
  const pill = add(turn, 160, "turn-date");
  const rect = (top: number) => () => new DOMRect(0, top, 10, 10);
  message.getBoundingClientRect = rect(230);
  composer.getBoundingClientRect = rect(400);
  handOff("s", chat);
  message.getBoundingClientRect = rect(260);
  createChatMotion(chat, "s");
  expect(glides()).toEqual([
    [message, "translateY(-30px)"],
    [pill, "translateY(-30px)"],
  ]);
  expect(pops()).toEqual([pill]);
  played = [];
  createChatMotion(chat, "s");
  expect(played).toEqual([]);
});

it("doesn't animate with reduced motion", () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  const old = add(turn, 300);
  const motion = createChatMotion(chat);
  tops.set(old, 240);
  add(turn, 320);
  motion.update();
  expect(played).toEqual([]);
});
