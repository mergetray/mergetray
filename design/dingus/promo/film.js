// The film. Everything on screen is a function of the time, so any frame can be drawn on its own.
import { PCFShadowMap, WebGLRenderer } from "three";
import { createDingusScene, DINGUS_BLEED } from "../../../apps/desktop/src/lib/dingus/scene.ts";
import { createBounce, BOUNCE_SECONDS } from "../../../apps/desktop/src/lib/dingus/bounce.ts";
import { createSpin } from "../../../apps/desktop/src/lib/dingus/spin.ts";
import { FADE_SECONDS } from "../../../apps/desktop/src/lib/dingus/fade.ts";

const FPS = 60;
const TAU = Math.PI * 2;
const film = document.getElementById("film");
const CLIPS = "/@fs/private/tmp/dingus-promo/clips";

/* ---------- When each scene starts ---------- */
const WHO = 2.7;
const ASK = WHO + 3.2;
const BRAIN = ASK + 12.4;
const PLACE = BRAIN + 6.4;
const HIDE = PLACE + 7.2;
const END = HIDE + 4.1;
const LENGTH = END + 4.0;

/* ---------- Timing ---------- */
const clamp = (v, lo = 0, hi = 1) => Math.min(hi, Math.max(lo, v));
const lerp = (a, b, t) => a + (b - a) * t;
const seg = (t, from, seconds) => clamp((t - from) / seconds);
const easeOut = (t) => 1 - (1 - t) ** 4;
const easeIn = (t) => t ** 3;
const easeInOut = (t) => (t < 0.5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2);
const back = (t) => 1 + 2.4 * (t - 1) ** 3 + 1.4 * (t - 1) ** 2;
const swell = (t) => (t <= 0 || t >= 1 ? 0 : Math.sin(t * Math.PI) ** 2);
/** Follows [time, value] points in straight lines. */
const follow = (points, t) => {
  let [from, value] = points[0];
  for (const [at, next] of points) {
    if (t <= at) return at === from ? next : lerp(value, next, clamp((t - from) / (at - from)));
    [from, value] = [at, next];
  }
  return value;
};
/** Eases between places, each `{ at, take, ...numbers }`, holding in between. */
const travel = (moves, t) => {
  let now = { ...moves[0] };
  for (const move of moves.slice(1)) {
    if (t < move.at) break;
    const e = (move.ease ?? easeInOut)(seg(t, move.at, move.take));
    const next = { ...now };
    for (const key of Object.keys(move))
      if (typeof move[key] === "number" && key !== "at" && key !== "take")
        next[key] = lerp(now[key], move[key], e);
    now = next;
  }
  return now;
};
const random = (seed) => {
  const x = Math.sin(seed * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
};

const make = (className, parent = film, style = {}) => {
  const element = document.createElement("div");
  element.className = className;
  Object.assign(element.style, style);
  parent.append(element);
  return element;
};
const show = (element, on) => {
  element.style.display = on ? "" : "none";
};

/* ---------- Backgrounds: each opens in a circle over the last ---------- */
const backgrounds = [
  { at: -9, color: "var(--gold)" },
  { at: WHO, color: "var(--night)", x: 540, y: 700 },
  { at: BRAIN, color: "var(--lilac)", x: 540, y: 1080 },
  { at: PLACE, color: "var(--gold)", x: 860, y: 330 },
  { at: HIDE, color: "var(--night)", x: 540, y: 540 },
  { at: END, color: "var(--gold)", x: 540, y: 700 },
].map((scene) => ({ ...scene, element: make("bg", film, { background: scene.color }) }));
const WIPE = 0.55;
const drawBackgrounds = (t) => {
  for (const { at, x, y, element } of backgrounds) {
    const open = seg(t, at, WIPE);
    show(element, open > 0);
    element.style.clipPath =
      open < 1 ? `circle(${String(easeInOut(open) * 1550)}px at ${String(x)}px ${String(y)}px)` : "";
  }
};

/* ---------- Words ---------- */
const texts = [];
/** Lines of words that hop in one after another at `from` and drop out by `to`. */
const say = (lines, options) => {
  const { x = 60, y, size, color = "var(--cream)", center = false, layer = "back" } = options;
  const element = make("text", film, {
    top: `${String(y)}px`,
    left: center ? "0" : `${String(x)}px`,
    width: center ? "1080px" : "",
    textAlign: center ? "center" : "left",
    fontSize: `${String(size)}px`,
    color,
    zIndex: layer === "back" ? "2" : "6",
  });
  const words = [];
  for (const line of [lines].flat()) {
    const row = make("line", element);
    (options.letters ? [...line] : line.split(" ")).forEach((word, index) => {
      if (index > 0 && !options.letters) row.append(" ");
      const span = document.createElement("span");
      span.className = "w";
      span.textContent = word === " " ? "\u00a0" : word;
      row.append(span);
      words.push(span);
    });
  }
  texts.push({ element, words, stagger: 0.07, ...options });
};
const drawTexts = (t) => {
  for (const { element, words, from, to, stagger, wave = [], still = false } of texts) {
    const on = t >= from && t < to;
    show(element, on);
    if (!on) continue;
    const leaving = still ? 0 : easeIn(seg(t, to - 0.2, 0.2));
    words.forEach((word, index) => {
      const arrived = still ? 1 : seg(t, from + index * stagger, 0.42);
      const pop = back(arrived);
      let lift = 0;
      for (const at of wave) lift += swell((t - at - index * 0.045) / 0.42);
      const y = (1 - pop) * 90 - lift * 46 - leaving * 40;
      const turn = (1 - pop) * (index % 2 === 0 ? -9 : 9);
      const size = lerp(0.55, 1, pop) * (1 - leaving * 0.25);
      word.style.transform = `translateY(${String(y)}px) rotate(${String(turn)}deg) scale(${String(size)})`;
      word.style.opacity = String(clamp(arrived * 5) * (1 - leaving));
    });
  }
};

const ink = "var(--ink)";
const gold = "var(--gold)";
const title = { size: 281, y: 150, x: 36, color: ink, letters: true };
say("Meet", { from: -9, to: WHO + 0.22, x: 56, y: 56, size: 112, color: ink });
say("DINGUS", { ...title, from: -9, to: WHO + 0.24, wave: [0.72, 1.5] });

say(["He's a", "wizard"], { from: WHO + 0.3, to: WHO + 1.5, y: 70, size: 196, center: true, color: gold });
say(["who runs your", "coding agents."], { from: WHO + 1.5, to: ASK + 0.15, y: 84, size: 146, center: true });

const caption = { y: 40, size: 104, center: true };
say(["Ask him", "what needs you."], { ...caption, from: ASK + 0.5, to: ASK + 6.9 });
say(["Or just", "give him a job."], { ...caption, from: ASK + 6.9, to: ASK + 9.4 });
say(["He puts", "an agent on it."], { ...caption, from: ASK + 9.4, to: BRAIN + 0.1, color: gold });



say("Give him any brain.", { from: BRAIN + 0.36, to: BRAIN + 3.0, y: 70, size: 112, center: true, color: ink });
["Claude Code", "Codex", "Pi", "Antigravity"].forEach((name, index) => {
  const from = BRAIN + 0.55 + index * 0.6;
  say(name, { from, to: index === 3 ? BRAIN + 3.0 : from + 0.6, y: 195, size: 176, center: true, letters: true, stagger: 0.012, color: "#6a1fd6" });
});
say(["Pick", "his agent."], { from: BRAIN + 3.1, to: BRAIN + 4.95, x: 60, y: 100, size: 146, color: ink });
say(["Set his", "limits."], { from: BRAIN + 4.95, to: PLACE + 0.1, x: 60, y: 100, size: 146, color: ink });

const over = { y: 100, size: 122, center: true, color: ink };
say("Drag him anywhere.", { ...over, size: 112, from: PLACE + 0.5, to: PLACE + 3.3 });
say("Dock him left.", { ...over, from: PLACE + 3.3, to: PLACE + 4.7 });
say("Dock him right.", { ...over, from: PLACE + 4.7, to: PLACE + 6.0 });
say("Go full screen.", { ...over, from: PLACE + 6.0, to: HIDE + 0.1 });

say("Need space?", { from: HIDE + 0.25, to: HIDE + 1.45, y: 70, size: 172, center: true });
say("Poof.", { from: HIDE + 1.5, to: HIDE + 2.6, y: 70, size: 172, center: true, color: "var(--lilac)" });
say("He's back!", { from: HIDE + 2.7, to: END + 0.1, y: 70, size: 172, center: true, color: gold });

say("Get", { from: END + 0.45, to: LENGTH - 0.4, x: 56, y: 56, size: 112, color: ink });
say("DINGUS", { ...title, from: END + 0.38, to: LENGTH + 9, stagger: 0.05, wave: [END + 1.4] });
say("Meet", { from: LENGTH - 0.42, to: LENGTH + 9, x: 56, y: 56, size: 112, color: ink });
say("mergetray.com", { from: END + 0.7, to: LENGTH - 0.4, y: 822, size: 128, center: true, color: ink, layer: "front", letters: true, stagger: 0.02 });
say("Free and open source. For Mac.", { from: END + 1.1, to: LENGTH - 0.45, y: 978, size: 56, center: true, color: "#6a1fd6", layer: "front" });

/* ---------- The real app, filmed by film-app.mjs ---------- */
const frame = (name, index) => `${CLIPS}/${name}/${String(Math.round(index)).padStart(4, "0")}.jpg`;
const windows = [];
const place = (options) => {
  const element = make("window", film, {
    left: `${String(options.x)}px`,
    top: `${String(options.y)}px`,
    width: `${String(options.w)}px`,
    height: `${String(options.h)}px`,
    zIndex: String(options.z ?? 3),
  });
  const image = document.createElement("img");
  image.style.width = `${String(options.across)}px`;
  element.append(image);
  const shot = { ...options, element, image };
  windows.push(shot);
  return shot;
};
const WIDE = 1000 / 900;
place({
  name: "ask", across: 900, x: 40, y: 270, w: 1000, h: 840, from: ASK + 0.1, to: BRAIN + WIPE,
  frames: [
    [ASK + 1.05, 34], [ASK + 2.4, 119], [ASK + 3.25, 170], [ASK + 4.2, 245], [ASK + 5.7, 395],
    [ASK + 6.9, 458], [ASK + 7.9, 521], [ASK + 9.0, 636], [ASK + 10.1, 742], [ASK + 12.9, 818],
  ],
  empty: ASK + 1.0,
  camera: [
    { at: 0, s: WIDE, cx: 0, cy: 144 },
    { at: ASK + 1.7, take: 0.9, s: 1.95, cx: 392, cy: 470 },
    { at: ASK + 10.35, take: 0.6, s: 2.7, cx: 0, cy: 326 },
  ],
});
place({
  name: "settings", across: 900, x: 40, y: 440, w: 1000, h: 590, from: BRAIN + 2.95, to: PLACE + WIPE, z: 5,
  frames: [[BRAIN + 3.3, 14], [BRAIN + 6.9, 246]],
  camera: [{ at: 0, s: 1.72, cx: 292, cy: 366 }],
});
place({
  name: "place", across: 960, x: 40, y: 290, w: 1000, h: 729, from: PLACE + 0.1, to: HIDE + WIPE,
  frames: [
    [PLACE + 1.05, 12], [PLACE + 1.75, 72], [PLACE + 2.75, 140], [PLACE + 3.55, 215], [PLACE + 4.4, 268],
    [PLACE + 4.95, 316], [PLACE + 5.8, 371], [PLACE + 6.15, 396], [PLACE + 7.8, 469],
  ],
  empty: PLACE + 1.0,
  camera: [{ at: 0, s: 1000 / 960, cx: 0, cy: 0 }],
});
const drawWindows = async (t) => {
  for (const { element, image, name, from, to, frames, empty, camera } of windows) {
    const on = t >= from && t < to;
    show(element, on);
    if (!on) continue;
    const url = t < (empty ?? 0) ? `${CLIPS}/${name}/empty.jpg` : frame(name, follow(frames, t));
    if (image.dataset.url !== url) {
      image.dataset.url = url;
      image.src = url;
      await image.decode();
    }
    const { s, cx, cy } = travel(camera, t);
    image.style.transform = `scale(${String(s)}) translate(${String(-cx)}px, ${String(-cy)}px)`;
    // It goes with its background: the next one opens over it.
    const next = backgrounds.find(({ at }) => at > from + 0.5);
    const covered = next ? seg(t, next.at, WIPE) : 0;
    element.style.opacity = String(1 - seg(covered, 0.25, 0.4));
    element.style.transform = `translateY(${String((1 - easeOut(seg(t, from, 0.7))) * 900)}px)`;
  }
};

/* ---------- Dingus ---------- */
const canvasHost = make("", film);
canvasHost.id = "dingus";
canvasHost.style.zIndex = "4";
const shadow = make("", film);
shadow.id = "shadow";
shadow.style.zIndex = "1";
const renderer = new WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = PCFShadowMap;
renderer.setPixelRatio(1);
canvasHost.append(renderer.domElement);
const stage = createDingusScene(2048);
const figure = stage.scene.children[0];

/** Where he is, and how tall. */
const HOME = { x: 540, y: 712, size: 640 };
const path = [
  { at: 0, ...HOME },
  { at: WHO, take: 0.6, x: 540, y: 735, size: 560 },
  // Into his place in the app: the middle of his 60px button.
  { at: ASK + 0.12, take: 0.88, x: 40 + 846 * WIDE, y: 270 + (846 - 144) * WIDE, size: 60 * WIDE },
  { at: BRAIN - 0.01, take: 0.001, x: 540, y: 1600, size: 580 },
  { at: BRAIN + 0.12, take: 0.6, y: 725, ease: back },
  { at: BRAIN + 2.9, take: 0.6, x: 885, y: 336, size: 270, ease: back },
  { at: PLACE + 0.1, take: 0.9, x: 40 + 914 * (1000 / 960), y: 290 + 654 * (1000 / 960), size: 60 * (1000 / 960) },
  { at: HIDE - 0.01, take: 0.001, x: 540, y: -500, size: 500 },
  { at: HIDE + 0.15, take: 0.6, y: 770, ease: back },
  { at: END, take: 0.6, x: 540, y: 604, size: 430 },
  { at: LENGTH - 0.45, take: 0.43, ...HOME },
];
/** When the app's own Dingus stands in for him. */
const inApp = (t) => (t > ASK + 1.0 && t < BRAIN) || (t > PLACE + 1.0 && t < HIDE);
const thoughts = [[WHO + 1.0, ASK - 0.35]];
/** [when, turns]: a negative number goes the other way. */
const whirls = [
  [1.1, 2], [WHO + 0.35, -1], [ASK + 0.0, 2],
  [BRAIN + 0.55, 1], [BRAIN + 1.75, -1], [BRAIN + 2.95, 1], [PLACE + 0.05, 2], [HIDE + 2.75, 2], [END + 0.1, -2],
];
const bounces = [0.1, HIDE + 0.7, END + 0.75, END + 2.2];
/** He looks about a little, so he isn't flat to the camera between tricks. */
const glances = [
  [0, 0],
  [BRAIN + 4.1, 0], [BRAIN + 4.4, -0.45], [PLACE - 0.3, -0.45], [PLACE, 0], [LENGTH, 0],
];

const fade = (spans, t) => {
  let value = 0;
  for (const [from, to] of spans) {
    const p = Math.min(seg(t, from, FADE_SECONDS), 1 - seg(t, to, FADE_SECONDS));
    value = Math.max(value, p * p * (3 - 2 * p));
  }
  return value;
};
/** His own whirl, `after` seconds into it. */
const whirlAt = (t) => {
  for (const [at, turns] of whirls) {
    const after = t - at;
    if (after < 0 || after > 2.5) continue;
    const spin = createSpin(() => (turns > 0 ? 0 : 1));
    spin.whirl(Math.abs(turns));
    const angle = spin.step(after);
    if (spin.moving()) return { angle, leap: spin.leap() };
  }
  return { angle: 0, leap: 0 };
};
const bounceAt = (t) => {
  for (const at of bounces) {
    if (t < at || t > at + BOUNCE_SECONDS) continue;
    const bounce = createBounce();
    bounce.start();
    bounce.step(t - at);
    return bounce.now();
  }
  return { hop: 0, squash: 0 };
};
const rateAt = (t) => {
  const moved = whirlAt(t).angle - whirlAt(t - 1 / FPS).angle;
  return Math.atan2(Math.sin(moved), Math.cos(moved)) * FPS;
};
// How fast his star swings out, eased as the app does, for every frame from the start.
const speeds = [0];
for (let i = 1; i <= LENGTH * FPS + 1; i += 1)
  speeds.push(speeds[i - 1] + (Math.abs(rateAt(i / FPS)) - speeds[i - 1]) * Math.min(1, 8 / FPS));
/** Where in his fidgeting he starts. */
const PHASE = 34.4;

/* His ⌘D poof: gone at the first, back at the second. */
const GONE = HIDE + 1.45;
const BACK = HIDE + 2.7;

const drawDingus = (t) => {
  const { x, y, size } = travel(path, t);
  const vanish = seg(t, GONE, 0.3);
  const appear = seg(t, BACK, 0.35);
  const hidden = inApp(t) || (vanish === 1 && appear === 0);
  show(canvasHost, !hidden);
  show(shadow, !hidden);
  if (hidden) return;
  const pixels = Math.round(size * DINGUS_BLEED);
  renderer.setSize(pixels, pixels);
  stage.fit(pixels);
  const { angle, leap } = whirlAt(t);
  const bounce = bounceAt(t);
  const thinking = fade(thoughts, t);
  figure.rotation.x = 0;
  stage.pose(angle + follow(glances, t), speeds[Math.round(t * FPS)] ?? 0);
  stage.animate(t + PHASE, { thinking, calling: 0, leap, bounce });
  stage.render(renderer, rateAt(t));

  const poofing = t >= GONE && t < BACK + 0.4;
  const gone = appear > 0 ? 1 - easeOut(appear) : easeIn(vanish);
  const grow = poofing ? 1 - 0.45 * gone : 1;
  canvasHost.style.transform = `translate(${String(x)}px, ${String(y)}px) scale(${String(grow)}) translate(-50%, -50%)`;
  canvasHost.style.opacity = String(poofing ? 1 - gone : 1);
  canvasHost.style.filter = poofing && gone > 0 ? `blur(${String(gone * 22)}px)` : "";

  // The ground under him: smaller and fainter the higher he goes.
  const height = bounce.hop;
  const across = size * 0.95 * (1 - 0.35 * height);
  const grounded = size > 240 && y > 0 && y < 1000 ? 1 : 0;
  shadow.style.transform = `translate(${String(x - 300)}px, ${String(y + size * 0.5 - 20)}px) scale(${String(across / 600)})`;
  shadow.style.opacity = String(grounded * (1 - 0.5 * height) * (poofing ? 1 - gone : 1) * (size > 310 ? 1 : 0));
};

/* ---------- Magic: his poof (as lib/poof.ts draws it) and the stars he trails ---------- */
const cloud = (at, seed) =>
  Array.from({ length: 34 }, (_, i) => {
    const pick = (n) => random(seed + i * 9.7 + n);
    const angle = pick(1) * TAU;
    const reach = Math.sqrt(pick(2));
    return {
      element: make("puff", film, { zIndex: "5" }),
      at: at + pick(3) * 0.09,
      seconds: 0.62 + pick(4) * 0.2,
      x: 540 + Math.cos(angle) * reach * 300,
      y: 770 + Math.sin(angle) * reach * 270,
      size: 170 + pick(5) * 190,
      rise: 30 + pick(6) * 60,
    };
  });
const puffs = [...cloud(GONE - 0.03, 3), ...cloud(BACK - 0.06, 71)];
const star = (at, x, y, seed, spread) => ({
  element: make("star", film, { zIndex: "7" }),
  at,
  seconds: 0.55 + random(seed) * 0.45,
  x,
  y,
  dx: (random(seed + 1) - 0.5) * spread,
  dy: (random(seed + 2) - 0.6) * spread,
  size: 26 + random(seed + 3) * 52,
  turn: (random(seed + 4) - 0.5) * 420,
});
const stars = [];
for (const at of [GONE, BACK])
  for (let i = 0; i < 20; i += 1) stars.push(star(at + random(i) * 0.12, 540, 740, at * 31 + i * 5.3, 1050));
for (const [from, take] of [[ASK + 0.2, 0.8], [PLACE + 0.18, 0.8], [BRAIN + 2.95, 0.45]])
  for (let i = 0; i < 18; i += 1) {
    const at = from + (i / 18) * take;
    const { x, y, size } = travel(path, at);
    stars.push(star(at, x + (random(i + from) - 0.5) * size * 0.7, y + (random(i * 3 + from) - 0.5) * size * 0.7, from * 17 + i * 7.7, 130));
  }
const drawMagic = (t) => {
  for (const { element, at, seconds, x, y, size, rise } of puffs) {
    const p = seg(t, at, seconds);
    show(element, p > 0 && p < 1);
    if (p <= 0 || p >= 1) continue;
    const e = easeOut(p);
    const grow = p < 0.35 ? lerp(0.2, 1, easeOut(p / 0.35)) : lerp(1, 1.7, (p - 0.35) / 0.65);
    const px = lerp(540, x, clamp(e * 1.15));
    const py = lerp(770, y, clamp(e * 1.15)) - rise * p;
    element.style.width = element.style.height = `${String(size)}px`;
    element.style.transform = `translate(${String(px - size / 2)}px, ${String(py - size / 2)}px) scale(${String(grow)})`;
    element.style.opacity = String(p < 0.3 ? p / 0.3 : 1 - (p - 0.3) / 0.7);
  }
  for (const { element, at, seconds, x, y, dx, dy, size, turn } of stars) {
    const p = seg(t, at, seconds);
    show(element, p > 0 && p < 1);
    if (p <= 0 || p >= 1) continue;
    const e = easeOut(p);
    const grow = p < 0.35 ? back(p / 0.35) : 1 - ((p - 0.35) / 0.65) ** 2;
    element.style.width = element.style.height = `${String(size)}px`;
    element.style.transform = `translate(${String(x + dx * e - size / 2)}px, ${String(y + dy * e + 60 * p * p - size / 2)}px) rotate(${String(turn * p)}deg) scale(${String(Math.max(0, grow))})`;
  }
};

/* ---------- The ring round his new stream, and the ⌘D keys ---------- */
const spotlight = make("", film, {
  position: "absolute",
  left: "58px",
  top: "476px",
  width: "690px",
  height: "128px",
  border: "8px solid var(--gold)",
  borderRadius: "30px",
  zIndex: "6",
});
const keys = ["⌘", "D"].map((label, index) => {
  const key = make("key", film, { left: `${String(335 + index * 220)}px`, top: "272px", zIndex: "2" });
  key.textContent = label;
  return key;
});
const drawProps = (t) => {
  const found = seg(t, ASK + 11.0, 0.4);
  show(spotlight, found > 0 && t < BRAIN + 0.12);
  spotlight.style.transform = `scale(${String(lerp(1.25, 1, back(found)))})`;
  spotlight.style.opacity = String(clamp(found * 4));
  keys.forEach((key, index) => {
    const arrived = seg(t, HIDE + 0.55 + index * 0.08, 0.4);
    const leaving = easeIn(seg(t, END - 0.12, 0.2));
    show(key, arrived > 0 && leaving < 1);
    let down = 0;
    for (const at of [GONE, BACK]) down = Math.max(down, swell((t - at + 0.16 - index * 0.03) / 0.34));
    key.style.transform = `translateY(${String((1 - back(arrived)) * 120 + down * 20)}px) scale(${String(back(arrived) * (1 - 0.08 * down))})`;
    key.style.opacity = String(clamp(arrived * 4) * (1 - leaving));
    key.style.background = down > 0.25 ? "var(--gold)" : "";
    key.style.boxShadow = `0 ${String(18 - 16 * down)}px 0 #b99cf0`;
  });
};

globalThis.film = {
  frames: Math.round(LENGTH * FPS),
  scenes: { WHO, ASK, BRAIN, PLACE, HIDE, END, LENGTH },
  async draw(index) {
    const t = index / FPS;
    drawBackgrounds(t);
    drawTexts(t);
    drawDingus(t);
    drawMagic(t);
    drawProps(t);
    await drawWindows(t);
  },
};
await document.fonts.load("100px Bagel");
await stage.prepare(renderer);
// The page's own words may be wider than the frame; shrink those to fit.
for (const { element, words } of texts) {
  show(element, true);
  const wide = Math.max(...words.map((word) => word.offsetLeft + word.offsetWidth)) - Math.min(...words.map((word) => word.offsetLeft));
  if (wide > 1000) {
    const size = Number.parseFloat(element.style.fontSize);
    element.style.fontSize = `${String(Math.floor((size * 1000) / wide))}px`;
    console.log("shrunk", element.textContent, String(size), element.style.fontSize);
  }
}
globalThis.film.ready = true;
