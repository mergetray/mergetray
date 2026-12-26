import { PCFShadowMap, WebGLRenderer } from "three";
import { createDingusScene } from "/src/lib/dingus/scene.ts";

// ================= TIMELINE (41.0s — Opus v3 script, toned-back sleek MergeTray aesthetic) =================
const WHO = 2.8;        // 2.8 – 6.2   : "He's a wizard" -> "who runs your coding agents."
const ASK = 6.2;        // 6.2 – 18.6  : "Ask him what needs you." -> "Or just give him a job." -> "He puts an agent on it."
const BRAIN = 18.6;     // 18.6 – 26.2 : "Give him any brain." -> "Pick his agent." -> "Set his limits."
const PLACE = 26.2;     // 26.2 – 33.4 : "Drag him anywhere." -> "Dock him left." -> "Dock him right." -> "Go full screen."
const HIDE = 33.4;      // 33.4 – 37.6 : "Need space?" -> "Poof." -> "He's back!"
const END = 37.6;       // 37.6 – 41.0 : "Get Dingus." / mergetray.com / Free and open source. For Mac.
export const DURATION = 41.0;

const TAU = Math.PI * 2;
const CANVAS_PX = 760;

// ================= MATH & EASING =================
const clamp = (v: number, lo: number, hi: number) => Math.max(lo, Math.min(hi, v));
const clamp01 = (v: number) => clamp(v, 0, 1);
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const smoothstep = (e0: number, e1: number, x: number) => {
  const t = clamp01((x - e0) / (e1 - e0));
  return t * t * (3 - 2 * t);
};
const easeOutCubic = (t: number) => 1 - (1 - clamp01(t)) ** 3;
const easeInOutCubic = (t: number) => {
  const x = clamp01(t);
  return x < 0.5 ? 4 * x * x * x : 1 - (-2 * x + 2) ** 3 / 2;
};
const easeOutBack = (t: number) => {
  const x = clamp01(t);
  const c1 = 1.4;
  const c3 = c1 + 1;
  return 1 + c3 * (x - 1) ** 3 + c1 * (x - 1) ** 2;
};
const easeInOutQuad = (t: number) => {
  const x = clamp01(t);
  return x < 0.5 ? 2 * x * x : 1 - (2 - 2 * x) ** 2 / 2;
};
const easeInOutQuadDeriv = (t: number) => {
  const x = clamp01(t);
  return x < 0.5 ? 4 * x : 4 * (1 - x);
};

// Exact click bounce from apps/desktop/src/lib/dingus/bounce.ts
const BOUNCE_PHASES = [
  { seconds: 0.12, hop: 0, squash: 0.8 },
  { seconds: 0.52, hop: 1, squash: -1 },
  { seconds: 0.13, hop: 0, squash: 0.8 },
  { seconds: 0.28, hop: 0.35, squash: -0.45 },
  { seconds: 0.11, hop: 0, squash: 0.35 },
] as const;

function bounceAt(elapsed: number): { hop: number; squash: number } {
  if (elapsed < 0) return { hop: 0, squash: 0 };
  let start = 0;
  for (const phase of BOUNCE_PHASES) {
    const t = (elapsed - start) / phase.seconds;
    start += phase.seconds;
    if (t < 0 || t >= 1) continue;
    if (phase.hop > 0) {
      return {
        hop: phase.hop * 4 * t * (1 - t),
        squash: phase.squash * Math.sin(t * Math.PI * 2) ** 2,
      };
    }
    return { hop: 0, squash: phase.squash * Math.sin(t * Math.PI) };
  }
  return { hop: 0, squash: 0 };
}

// Natural, lively Dingus spins & hops (never called out with cards — just alive!)
const WHIRLS = [
  { start: 0.15, duration: 1.2, turns: 2 },
  { start: WHO + 0.25, duration: 0.95, turns: -1 },
  { start: ASK + 0.05, duration: 1.0, turns: 2 },
  { start: BRAIN + 0.5, duration: 0.85, turns: 1 },
  { start: BRAIN + 1.9, duration: 0.85, turns: -1 },
  { start: PLACE + 0.05, duration: 0.95, turns: 2 },
  { start: HIDE + 2.6, duration: 1.05, turns: 2 },
  { start: END + 0.15, duration: 1.1, turns: -2 },
];

const BOUNCES = [
  1.25,
  ASK + 1.05,
  HIDE + 0.35,
  HIDE + 3.4,
  END + 1.15,
];

function evalWhirls(t: number) {
  let angle = 0;
  let rate = 0;
  let leap = 0;
  for (const w of WHIRLS) {
    const dt = t - w.start;
    if (dt >= 0 && dt < w.duration) {
      const u = dt / w.duration;
      angle += TAU * w.turns * easeInOutQuad(u);
      rate += (TAU * w.turns * easeInOutQuadDeriv(u)) / w.duration;
      leap = Math.max(leap, Math.sin(u * Math.PI));
    }
  }
  return { angle, rate, leap };
}

function evalBounces(t: number) {
  let hop = 0;
  let squash = 0;
  for (const start of BOUNCES) {
    const b = bounceAt(t - start);
    hop += b.hop;
    squash += b.squash;
  }
  return { hop, squash };
}

// ================= DETERMINISTIC MAGIC POOF ENGINE =================
function mulberry32(seed: number) {
  let a = seed >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let r = Math.imul(a ^ (a >>> 15), 1 | a);
    r = (r + Math.imul(r ^ (r >>> 7), 61 | r)) ^ r;
    return ((r ^ (r >>> 14)) >>> 0) / 4294967296;
  };
}

interface PuffP {
  el: HTMLSpanElement;
  originX: number;
  originY: number;
  endX: number;
  endY: number;
  driftX: number;
  driftY: number;
  endScale: number;
  size: number;
  delay: number;
  dur: number;
}
interface SparkleP {
  el: HTMLSpanElement;
  x: number;
  y: number;
  dx: number;
  dy: number;
  turn: number;
  size: number;
  delay: number;
  dur: number;
}
interface PoofBurst {
  start: number;
  puffs: PuffP[];
  sparkles: SparkleP[];
}

const poofLayer = document.getElementById("poof-layer")!;

function createPoof(
  seed: number,
  start: number,
  rect: { left: number; top: number; width: number; height: number },
  origin: { x: number; y: number },
  puffCount = 26,
  sparkleCount = 18,
): PoofBurst {
  const rand = mulberry32(seed);
  const between = (lo: number, hi: number) => lo + rand() * (hi - lo);
  const puffs: PuffP[] = [];
  const sparkles: SparkleP[] = [];
  const scale = Math.min(rect.width, rect.height);

  for (let i = 0; i < puffCount; i++) {
    const el = document.createElement("span");
    el.className = "promo-puff";
    const size = between(0.22, 0.45) * scale;
    el.style.width = `${size}px`;
    el.style.height = `${size}px`;
    el.style.opacity = "0";
    poofLayer.appendChild(el);
    puffs.push({
      el,
      originX: origin.x,
      originY: origin.y,
      endX: rect.left + between(0.06, 0.94) * rect.width,
      endY: rect.top + between(0.06, 0.94) * rect.height,
      driftX: between(-28, 28),
      driftY: between(-54, -12),
      endScale: between(1.45, 2.05),
      size,
      delay: between(0, 0.09),
      dur: between(0.56, 0.78),
    });
  }

  for (let i = 0; i < sparkleCount; i++) {
    const el = document.createElement("span");
    el.className = "promo-sparkle";
    const size = between(16, 36);
    el.style.width = `${size}px`;
    el.style.height = `${size}px`;
    el.style.opacity = "0";
    poofLayer.appendChild(el);
    const angle = between(0, TAU);
    const dist = between(40, 130);
    sparkles.push({
      el,
      x: rect.left + between(0.1, 0.9) * rect.width,
      y: rect.top + between(0.1, 0.9) * rect.height,
      dx: Math.cos(angle) * dist,
      dy: Math.sin(angle) * dist - 26,
      turn: between(110, 240) * (rand() < 0.5 ? -1 : 1),
      size,
      delay: between(0.03, 0.22),
      dur: between(0.56, 0.88),
    });
  }

  return { start, puffs, sparkles };
}

const GONE_AT = HIDE + 1.3;
const BACK_AT = HIDE + 2.6;

const POOFS: PoofBurst[] = [
  // Intro magic poof
  createPoof(11, 0.02, { left: 680, top: 430, width: 560, height: 520 }, { x: 960, y: 690 }, 24, 18),
  // Chat open poof in Ask scene
  createPoof(22, ASK + 1.02, { left: 1080, top: 310, width: 580, height: 530 }, { x: 1700, y: 925 }, 26, 16),
  // ⌘D Poof vanish!
  createPoof(33, GONE_AT - 0.02, { left: 680, top: 450, width: 560, height: 480 }, { x: 960, y: 710 }, 32, 22),
  // ⌘D He's back!
  createPoof(44, BACK_AT - 0.04, { left: 680, top: 450, width: 560, height: 480 }, { x: 960, y: 710 }, 32, 24),
];

function renderPoofs(t: number) {
  for (const burst of POOFS) {
    const bt = t - burst.start;
    const active = bt >= -0.02 && bt <= 1.35;
    for (const p of burst.puffs) {
      if (!active) {
        p.el.style.opacity = "0";
        continue;
      }
      const u = (bt - p.delay) / p.dur;
      if (u <= 0 || u >= 1) {
        p.el.style.opacity = "0";
        continue;
      }
      let x: number;
      let y: number;
      let sc: number;
      let op: number;
      if (u < 0.35) {
        const k = easeOutCubic(u / 0.35);
        x = lerp(lerp(p.endX, p.originX, 0.65), p.endX, k);
        y = lerp(lerp(p.endY, p.originY, 0.65), p.endY, k);
        sc = lerp(0.22, 1, k);
        op = lerp(0, 0.92, k);
      } else {
        const k = (u - 0.35) / 0.65;
        x = p.endX + p.driftX * k;
        y = p.endY + p.driftY * k;
        sc = lerp(1, p.endScale, k);
        op = 0.92 * (1 - k) ** 1.4;
      }
      p.el.style.left = `${x - p.size / 2}px`;
      p.el.style.top = `${y - p.size / 2}px`;
      p.el.style.transform = `scale(${sc.toFixed(3)})`;
      p.el.style.opacity = op.toFixed(3);
    }

    for (const s of burst.sparkles) {
      if (!active) {
        s.el.style.opacity = "0";
        continue;
      }
      const u = (bt - s.delay) / s.dur;
      if (u <= 0 || u >= 1) {
        s.el.style.opacity = "0";
        continue;
      }
      const x = s.x + s.dx * easeOutCubic(u);
      const y = s.y + s.dy * easeOutCubic(u);
      const sc = u < 0.38 ? lerp(0, 1.2, easeOutCubic(u / 0.38)) : lerp(1.2, 0, (u - 0.38) / 0.62);
      const op = u < 0.35 ? u / 0.35 : 1 - (u - 0.35) / 0.65;
      s.el.style.left = `${x - s.size / 2}px`;
      s.el.style.top = `${y - s.size / 2}px`;
      s.el.style.transform = `scale(${sc.toFixed(3)}) rotate(${(s.turn * u).toFixed(1)}deg)`;
      s.el.style.opacity = op.toFixed(3);
    }
  }
}

// ================= THREE.JS REAL DINGUS =================
const dingusHost = document.getElementById("dingus-host")!;
const dingusLayer = document.getElementById("dingus-layer")!;
const renderer = new WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
renderer.shadowMap.enabled = true;
renderer.shadowMap.type = PCFShadowMap;
renderer.setPixelRatio(1.5);
renderer.setSize(CANVAS_PX, CANVAS_PX);
dingusHost.appendChild(renderer.domElement);

const dingusScene = createDingusScene(1024);
dingusScene.fit(CANVAS_PX);
const figure = dingusScene.scene.children[0]!;

// ================= DOM REFS =================
const $ = (id: string) => document.getElementById(id)!;
const glowViolet = $("glow-violet");
const glowAmber = $("glow-amber");

const scMeet = $("sc-meet");
const scWho = $("sc-who");
const scApp = $("sc-app");
const scBrain = $("sc-brain");
const scHide = $("sc-hide");
const scEnd = $("sc-end");

const meetEyeline = $("meet-eyeline");
const meetTitle = $("meet-title");
const whoLine1 = $("who-line-1");
const whoLine2 = $("who-line-2");

const appCaption = $("app-caption");
const mtWindow = $("mt-window");
const mtDockLeft = $("mt-dock-left");
const mtDockRight = $("mt-dock-right");
const mtScrim = $("mt-scrim");
const newStreamRow = $("new-stream-row");
const oracleFlyout = $("oracle-flyout");
const ofControls = $("of-controls");
const ofBtnDock = $("of-btn-dock");
const ofBtnExpand = $("of-btn-expand");
const msgU1 = $("msg-u1");
const msgDots1 = $("msg-dots1");
const msgD1 = $("msg-d1");
const msgU2 = $("msg-u2");
const msgDots2 = $("msg-dots2");
const msgD2 = $("msg-d2");
const ofInputText = $("of-input-text");
const ofCaret = $("of-caret");

const brainCaption = $("brain-caption");
const brainAgentWord = $("brain-agent-word");
const settingsCard = $("settings-card");
const setRowAgent = $("set-row-agent");
const setRowModel = $("set-row-model");
const setRowApproval = $("set-row-approval");
const setAgentVal = $("set-agent-val");
const setModelVal = $("set-model-val");
const setApprovalVal = $("set-approval-val");
const setDropdown = $("set-dropdown");
const ddClaude = $("dd-claude");
const ddCodex = $("dd-codex");
const ddPi = $("dd-pi");
const ddAgy = $("dd-agy");

const hideCaption = $("hide-caption");
const bigKeys = $("big-keys");
const keyCmd = $("key-cmd");
const keyD = $("key-d");

const endSmall = $("end-small");
const endTitle = $("end-title");
const endBottom = $("end-bottom");

const cursorEl = $("cursor");
const cursorRipple = $("cursor-ripple");

// ================= CURSOR =================
interface CursorKey {
  t: number;
  x: number;
  y: number;
  vis: number;
  clickAt?: number;
}
const CURSOR_KEYS: CursorKey[] = [
  // Click Dingus to open chat in Ask scene
  { t: ASK + 0.35, x: 1480, y: 760, vis: 0 },
  { t: ASK + 0.55, x: 1520, y: 800, vis: 1 },
  { t: ASK + 0.98, x: 1692, y: 955, vis: 1, clickAt: ASK + 1.02 },
  { t: ASK + 1.55, x: 1600, y: 860, vis: 0 },
  // Drag Dingus across the window in Place scene (bottom-right -> bottom-left)
  { t: PLACE + 0.4, x: 1560, y: 860, vis: 0 },
  { t: PLACE + 0.65, x: 1692, y: 955, vis: 1, clickAt: PLACE + 0.72 },
  { t: PLACE + 2.35, x: 222, y: 955, vis: 1 },
  { t: PLACE + 2.75, x: 300, y: 860, vis: 0 },
];

function renderCursor(t: number) {
  let x = 0;
  let y = 0;
  let vis = 0;
  for (let i = 0; i < CURSOR_KEYS.length - 1; i++) {
    const a = CURSOR_KEYS[i]!;
    const b = CURSOR_KEYS[i + 1]!;
    if (t >= a.t && t <= b.t) {
      const k = easeInOutCubic((t - a.t) / Math.max(0.001, b.t - a.t));
      x = lerp(a.x, b.x, k);
      y = lerp(a.y, b.y, k);
      vis = lerp(a.vis, b.vis, k);
      break;
    }
  }
  cursorEl.style.opacity = vis.toFixed(3);
  cursorEl.style.transform = `translate(${x.toFixed(1)}px, ${y.toFixed(1)}px)`;

  let rippleOp = 0;
  let rippleSc = 0.2;
  for (const k of CURSOR_KEYS) {
    if (k.clickAt !== undefined) {
      const dt = t - k.clickAt;
      if (dt >= 0 && dt <= 0.42) {
        const u = dt / 0.42;
        rippleSc = lerp(0.3, 1.85, easeOutCubic(u));
        rippleOp = (1 - u) ** 1.3;
      }
    }
  }
  cursorRipple.style.opacity = rippleOp.toFixed(3);
  cursorRipple.style.transform = `translate(-50%, -50%) scale(${rippleSc.toFixed(3)})`;
}

function reveal(el: HTMLElement, t: number, start: number, dur = 0.4, dist = 28) {
  const k = easeOutCubic((t - start) / dur);
  el.style.opacity = k.toFixed(3);
  el.style.transform = `translateY(${lerp(dist, 0, k).toFixed(1)}px)`;
}

function typed(text: string, t: number, start: number, dur: number): string {
  const k = clamp01((t - start) / dur);
  return text.slice(0, Math.floor(k * text.length));
}

// ================= MASTER FRAME RENDERER =================
function renderFrame(t: number) {
  // ---------- Scene Opacities ----------
  const opMeet = 1 - smoothstep(WHO - 0.35, WHO + 0.05, t);
  const opWho = smoothstep(WHO - 0.1, WHO + 0.3, t) * (1 - smoothstep(ASK - 0.35, ASK + 0.05, t));
  const opAppAsk = smoothstep(ASK - 0.05, ASK + 0.35, t) * (1 - smoothstep(BRAIN - 0.35, BRAIN + 0.05, t));
  const opBrain = smoothstep(BRAIN - 0.05, BRAIN + 0.35, t) * (1 - smoothstep(PLACE - 0.35, PLACE + 0.05, t));
  const opAppPlace = smoothstep(PLACE - 0.05, PLACE + 0.35, t) * (1 - smoothstep(HIDE - 0.35, HIDE + 0.05, t));
  const opApp = Math.max(opAppAsk, opAppPlace);
  const opHide = smoothstep(HIDE - 0.05, HIDE + 0.35, t) * (1 - smoothstep(END - 0.35, END + 0.05, t));
  const opEnd = smoothstep(END - 0.05, END + 0.35, t);

  scMeet.style.opacity = opMeet.toFixed(3);
  scWho.style.opacity = opWho.toFixed(3);
  scApp.style.opacity = opApp.toFixed(3);
  scBrain.style.opacity = opBrain.toFixed(3);
  scHide.style.opacity = opHide.toFixed(3);
  scEnd.style.opacity = opEnd.toFixed(3);

  // ---------- SCENE 1: MEET DINGUS (0.0 – 2.8s) ----------
  if (opMeet > 0.001) {
    reveal(meetEyeline, t, 0.05, 0.38, 18);
    reveal(meetTitle, t, 0.12, 0.44, 28);
  }

  // ---------- SCENE 2: HE'S A WIZARD / WHO RUNS YOUR CODING AGENTS (2.8 – 6.2s) ----------
  if (opWho > 0.001) {
    const l1 = smoothstep(WHO, WHO + 0.32, t) * (1 - smoothstep(WHO + 1.35, WHO + 1.65, t));
    const l2 = smoothstep(WHO + 1.55, WHO + 1.9, t);
    whoLine1.style.opacity = l1.toFixed(3);
    whoLine1.style.transform = `translateY(${lerp(24, 0, clamp01((t - WHO) / 0.35)).toFixed(1)}px)`;
    whoLine2.style.opacity = l2.toFixed(3);
    whoLine2.style.transform = `translateY(${lerp(26, 0, clamp01((t - (WHO + 1.55)) / 0.35)).toFixed(1)}px)`;
  }

  // ---------- SCENE 3 (ASK) & SCENE 5 (PLACE): MERGETRAY WINDOW ----------
  let appDingusX = 1700;
  let appDingusY = 925;
  let appDingusScale = 0.25;

  if (opApp > 0.001) {
    const inAsk = t < BRAIN + 0.1;

    if (inAsk) {
      // Subtle entrance of window
      const wk = easeOutCubic((t - ASK) / 0.55);
      mtWindow.style.transform = `translateY(${lerp(36, 0, wk).toFixed(1)}px) scale(${lerp(0.97, 1, wk).toFixed(4)})`;

      // Caption beats (exact Opus script!)
      // 6.2 – 12.6 : "Ask him what needs you."
      // 12.6 – 15.2: "Or just give him a job."
      // 15.2 – 18.6: "He puts an agent on it."
      if (t < ASK + 6.4) {
        appCaption.textContent = "Ask him what needs you.";
        appCaption.classList.remove("is-gold");
        reveal(appCaption, t, ASK + 0.1, 0.38, 18);
      } else if (t < ASK + 9.0) {
        appCaption.textContent = "Or just give him a job.";
        appCaption.classList.remove("is-gold");
        reveal(appCaption, t, ASK + 6.4, 0.35, 18);
      } else {
        appCaption.textContent = "He puts an agent on it.";
        appCaption.classList.add("is-gold");
        reveal(appCaption, t, ASK + 9.0, 0.35, 18);
      }

      // Reset dock / scrim
      mtDockLeft.style.width = "0px";
      mtDockRight.style.width = "0px";
      mtDockLeft.classList.remove("open");
      mtDockRight.classList.remove("open");
      mtScrim.style.opacity = "0";
      oracleFlyout.classList.remove("is-anchored");
      ofControls.className = "of-controls align-right";
      ofBtnDock.classList.remove("active");
      ofBtnExpand.classList.remove("active");

      // Floating borderless chat above Dingus (real MergeTray layout!)
      const openK = easeOutBack((t - (ASK + 1.04)) / 0.45);
      const openAlpha = clamp01((t - (ASK + 1.02)) / 0.22);
      oracleFlyout.style.left = "1020px";
      oracleFlyout.style.top = "66px";
      oracleFlyout.style.width = "612px";
      oracleFlyout.style.height = "716px";
      oracleFlyout.style.opacity = openAlpha.toFixed(3);
      oracleFlyout.style.transformOrigin = "bottom right";
      oracleFlyout.style.transform = `scale(${(t < ASK + 1.7 ? lerp(0.65, 1, openK) : 1).toFixed(4)})`;

      // Typing, animated dots, & replies choreography
      const sent1 = t >= ASK + 2.8;
      const dots1 = sent1 && t < ASK + 3.6;
      const reply1 = t >= ASK + 3.6;
      const sent2 = t >= ASK + 8.3;
      const dots2 = sent2 && t < ASK + 9.1;
      const reply2 = t >= ASK + 9.1;

      msgU1.style.display = sent1 ? "block" : "none";
      msgDots1.style.display = dots1 ? "block" : "none";
      msgD1.style.display = reply1 ? "block" : "none";
      msgU2.style.display = sent2 ? "block" : "none";
      msgDots2.style.display = dots2 ? "block" : "none";
      msgD2.style.display = reply2 ? "block" : "none";

      if (dots1 || dots2) {
        const activeDots = (dots1 ? msgDots1 : msgDots2).querySelectorAll<HTMLElement>(".typing-dots > span");
        activeDots.forEach((dot, i) => {
          const wave = Math.sin(t * 7.5 - i * 0.9);
          dot.style.opacity = lerp(0.35, 0.95, 0.5 + 0.5 * wave).toFixed(2);
          dot.style.transform = `translateY(${(-3.5 * Math.max(0, wave)).toFixed(1)}px)`;
        });
      }

      if (sent1) reveal(msgU1, t, ASK + 2.8, 0.25, 12);
      if (reply1) reveal(msgD1, t, ASK + 3.6, 0.3, 14);
      if (sent2) reveal(msgU2, t, ASK + 8.3, 0.25, 12);
      if (reply2) reveal(msgD2, t, ASK + 9.1, 0.3, 14);

      // Composer live typing text
      if (t >= ASK + 1.65 && !sent1) {
        const s = typed("What needs me?", t, ASK + 1.7, 0.85);
        ofInputText.textContent = s || "Ask Dingus…";
        ofInputText.classList.toggle("typing", s.length > 0);
        ofCaret.style.opacity = "1";
      } else if (t >= ASK + 6.65 && !sent2) {
        const s = typed("Fix the flaky checkout test", t, ASK + 6.7, 1.35);
        ofInputText.textContent = s || "Ask Dingus…";
        ofInputText.classList.toggle("typing", s.length > 0);
        ofCaret.style.opacity = "1";
      } else {
        ofInputText.textContent = "Ask Dingus…";
        ofInputText.classList.remove("typing");
        ofCaret.style.opacity = "0";
      }

      // Spawn new stream in sidebar with warm gold spotlight!
      const spawned = t >= ASK + 9.15;
      newStreamRow.style.display = spawned ? "flex" : "none";
      if (spawned) {
        const sk = easeOutBack((t - (ASK + 9.15)) / 0.42);
        newStreamRow.style.opacity = clamp01((t - (ASK + 9.15)) / 0.2).toFixed(3);
        newStreamRow.style.transform = `scale(${lerp(0.92, 1, clamp01(sk)).toFixed(4)})`;
      }

      appDingusX = 1692;
      appDingusY = 955;
      appDingusScale = 0.24;
    } else {
      // SCENE 5: PLACE (26.2 – 33.4s)
      // 26.2 – 29.0 : "Drag him anywhere."
      // 29.0 – 30.5 : "Dock him left."
      // 30.5 – 32.0 : "Dock him right."
      // 32.0 – 33.4 : "Go full screen."
      const wk = easeOutCubic((t - PLACE) / 0.5);
      mtWindow.style.transform = `translateY(${lerp(30, 0, wk).toFixed(1)}px)`;

      appCaption.classList.remove("is-gold");
      if (t < PLACE + 2.8) {
        appCaption.textContent = "Drag him anywhere.";
        reveal(appCaption, t, PLACE + 0.05, 0.35, 18);
      } else if (t < PLACE + 4.3) {
        appCaption.textContent = "Dock him left.";
        reveal(appCaption, t, PLACE + 2.8, 0.32, 18);
      } else if (t < PLACE + 5.8) {
        appCaption.textContent = "Dock him right.";
        reveal(appCaption, t, PLACE + 4.3, 0.32, 18);
      } else {
        appCaption.textContent = "Go full screen.";
        reveal(appCaption, t, PLACE + 5.8, 0.32, 18);
      }

      // Keep the clean Q&A visible in chat
      msgU1.style.display = "block";
      msgU1.style.opacity = "1";
      msgU1.style.transform = "none";
      msgDots1.style.display = "none";
      msgD1.style.display = "block";
      msgD1.style.opacity = "1";
      msgD1.style.transform = "none";
      msgU2.style.display = "none";
      msgDots2.style.display = "none";
      msgD2.style.display = "none";
      ofInputText.textContent = "Ask Dingus…";
      ofInputText.classList.remove("typing");
      ofCaret.style.opacity = "0";
      newStreamRow.style.display = "flex";
      newStreamRow.style.opacity = "1";
      newStreamRow.style.transform = "none";

      // Drag from bottom-right -> bottom-left (PLACE+0.72 -> PLACE+2.35)
      const dragK = easeInOutCubic((t - (PLACE + 0.72)) / 1.63);
      const dockLeftK = smoothstep(PLACE + 2.85, PLACE + 3.3, t) * (1 - smoothstep(PLACE + 4.25, PLACE + 4.65, t));
      const dockRightK = smoothstep(PLACE + 4.35, PLACE + 4.8, t) * (1 - smoothstep(PLACE + 5.75, PLACE + 6.15, t));
      const expandK = smoothstep(PLACE + 5.85, PLACE + 6.3, t);

      mtDockLeft.style.width = `${(dockLeftK * 540).toFixed(1)}px`;
      mtDockRight.style.width = `${(dockRightK * 540).toFixed(1)}px`;
      mtDockLeft.classList.toggle("open", dockLeftK > 0.05);
      mtDockRight.classList.toggle("open", dockRightK > 0.05);
      mtScrim.style.opacity = expandK.toFixed(3);

      const isDocked = dockLeftK > 0.35 || dockRightK > 0.35;
      oracleFlyout.classList.toggle("is-anchored", isDocked || expandK > 0.35);
      ofBtnDock.classList.toggle("active", isDocked);
      ofBtnExpand.classList.toggle("active", expandK > 0.5);

      const dingusOnLeft = (t < PLACE + 2.85 && dragK > 0.5) || dockLeftK > 0.35 || expandK > 0.35;
      ofControls.className = dingusOnLeft ? "of-controls align-left" : "of-controls align-right";

      const floatBox = { left: lerp(1020, 44, dragK), top: 66, width: 612, height: 716 };
      const leftBox = { left: 0, top: 0, width: 540, height: 786 };
      const rightBox = { left: 1680 - 540, top: 0, width: 540, height: 786 };
      const expBox = { left: 370, top: 44, width: 940, height: 726 };

      const blendBox = (a: typeof floatBox, b: typeof floatBox, k: number) => ({
        left: lerp(a.left, b.left, k),
        top: lerp(a.top, b.top, k),
        width: lerp(a.width, b.width, k),
        height: lerp(a.height, b.height, k),
      });

      let box = floatBox;
      if (t >= PLACE + 2.85 && t < PLACE + 4.35) {
        box = blendBox(floatBox, leftBox, easeInOutCubic((t - (PLACE + 2.85)) / 0.45));
      } else if (t >= PLACE + 4.35 && t < PLACE + 5.85) {
        box = blendBox(leftBox, rightBox, easeInOutCubic((t - (PLACE + 4.35)) / 0.45));
      } else if (t >= PLACE + 5.85) {
        box = blendBox(rightBox, expBox, easeInOutCubic((t - (PLACE + 5.85)) / 0.45));
      }

      oracleFlyout.style.left = `${box.left.toFixed(1)}px`;
      oracleFlyout.style.top = `${box.top.toFixed(1)}px`;
      oracleFlyout.style.width = `${box.width.toFixed(1)}px`;
      oracleFlyout.style.height = `${box.height.toFixed(1)}px`;
      oracleFlyout.style.opacity = "1";
      oracleFlyout.style.transform = "scale(1)";

      const floatFabX = lerp(1692, 222, dragK);
      const floatFabY = 955;
      const leftFab = { x: 184, y: 958 };
      const rightFab = { x: 1736, y: 958 };
      const expFab = { x: 552, y: 944 };

      if (t < PLACE + 2.85) {
        appDingusX = floatFabX;
        appDingusY = floatFabY;
        appDingusScale = 0.24;
      } else if (t < PLACE + 4.35) {
        const k = easeInOutCubic((t - (PLACE + 2.85)) / 0.45);
        appDingusX = lerp(floatFabX, leftFab.x, k);
        appDingusY = lerp(floatFabY, leftFab.y, k);
        appDingusScale = 0.24;
      } else if (t < PLACE + 5.85) {
        const k = easeInOutCubic((t - (PLACE + 4.35)) / 0.45);
        appDingusX = lerp(leftFab.x, rightFab.x, k);
        appDingusY = lerp(leftFab.y, rightFab.y, k);
        appDingusScale = 0.24;
      } else {
        const k = easeInOutCubic((t - (PLACE + 5.85)) / 0.45);
        appDingusX = lerp(rightFab.x, expFab.x, k);
        appDingusY = lerp(rightFab.y, expFab.y, k);
        appDingusScale = lerp(0.24, 0.27, k);
      }
    }
  }

  // ---------- SCENE 4: GIVE HIM ANY BRAIN / PICK HIS AGENT / SET HIS LIMITS (18.6 – 26.2s) ----------
  if (opBrain > 0.001) {
    const bt = t - BRAIN;
    // 0.0 – 3.2 : "Give him any brain." + cycling agent word (Claude Code -> Codex -> Pi -> Antigravity)
    // 3.2 – 5.4 : "Pick his agent." + Settings panel with open dropdown cycling to Codex
    // 5.4 – 7.6 : "Set his limits." + Model & Approval level highlighted
    const showSettings = bt >= 3.2;

    if (!showSettings) {
      brainCaption.textContent = "Give him any brain.";
      reveal(brainCaption, bt, 0.05, 0.38, 22);
      brainAgentWord.style.display = "block";
      settingsCard.style.opacity = "0";

      const agents = ["Claude Code", "Codex", "Pi", "Antigravity"];
      const idx = clamp(Math.floor((bt - 0.3) / 0.72), 0, 3);
      brainAgentWord.textContent = agents[idx]!;
      const localStep = bt - (0.3 + idx * 0.72);
      const pop = easeOutBack(clamp01(localStep / 0.28));
      brainAgentWord.style.opacity = clamp01(localStep / 0.12).toFixed(3);
      brainAgentWord.style.transform = `scale(${lerp(0.86, 1, pop).toFixed(4)})`;
    } else {
      brainAgentWord.style.display = "none";
      const sk = easeOutCubic((bt - 3.2) / 0.45);
      settingsCard.style.opacity = sk.toFixed(3);
      settingsCard.style.transform = `translateX(-50%) translateY(${lerp(36, 0, sk).toFixed(1)}px)`;

      if (bt < 5.4) {
        brainCaption.textContent = "Pick his agent.";
        reveal(brainCaption, bt, 3.2, 0.35, 18);
        setRowAgent.classList.add("highlight");
        setRowModel.classList.remove("highlight");
        setRowApproval.classList.remove("highlight");

        // Open dropdown & cycle selection: Claude Code -> Pi -> Codex
        const ddOp = smoothstep(3.55, 3.75, bt) * (1 - smoothstep(5.0, 5.2, bt));
        setDropdown.style.opacity = ddOp.toFixed(3);
        const sel = bt < 4.15 ? 0 : bt < 4.65 ? 2 : 1; // 0=Claude, 1=Codex, 2=Pi
        ddClaude.classList.toggle("selected", sel === 0);
        ddCodex.classList.toggle("selected", sel === 1);
        ddPi.classList.toggle("selected", sel === 2);
        ddAgy.classList.remove("selected");
        setAgentVal.textContent = bt >= 4.7 ? "Codex" : "Claude Code";
        setModelVal.textContent = bt >= 4.7 ? "6.3 Astra" : "Claude Opus · High";
      } else {
        brainCaption.textContent = "Set his limits.";
        reveal(brainCaption, bt, 5.4, 0.35, 18);
        setDropdown.style.opacity = "0";
        setRowAgent.classList.remove("highlight");
        setRowModel.classList.add("highlight");
        setRowApproval.classList.add("highlight");
        setAgentVal.textContent = "Codex";
        setModelVal.textContent = "6.3 Astra";
        setApprovalVal.textContent = bt >= 6.4 ? "Ask before edits" : "Standard";
      }
    }
  }

  // ---------- SCENE 6: NEED SPACE? / POOF. / HE'S BACK! (33.4 – 37.6s) ----------
  if (opHide > 0.001) {
    const ht = t - HIDE;
    if (ht < 1.3) {
      hideCaption.textContent = "Need space?";
      hideCaption.style.color = "#ffffff";
      reveal(hideCaption, ht, 0.05, 0.35, 22);
    } else if (ht < 2.6) {
      hideCaption.textContent = "Poof.";
      hideCaption.style.color = "#c4b5fd";
      reveal(hideCaption, ht, 1.3, 0.28, 18);
    } else {
      hideCaption.textContent = "He’s back!";
      hideCaption.style.color = "#fbbf24";
      reveal(hideCaption, ht, 2.6, 0.28, 18);
    }

    const keysK = easeOutBack(clamp01((ht - 0.25) / 0.38));
    bigKeys.style.opacity = clamp01((ht - 0.2) / 0.2).toFixed(3);
    bigKeys.style.transform = `translateX(-50%) scale(${lerp(0.85, 1, keysK).toFixed(4)})`;

    const press1 = t >= GONE_AT - 0.16 && t <= GONE_AT + 0.16;
    const press2 = t >= BACK_AT - 0.16 && t <= BACK_AT + 0.16;
    keyCmd.classList.toggle("pressed", press1 || press2);
    keyD.classList.toggle("pressed", press1 || press2);
  }

  // ---------- SCENE 7: OUTRO (37.6 – 41.0s) ----------
  if (opEnd > 0.001) {
    const et = t - END;
    const loopFade = 1 - smoothstep(DURATION - 0.45, DURATION - 0.08, t);
    endSmall.textContent = t >= DURATION - 0.28 ? "Meet" : "Get";
    reveal(endSmall, et, 0.08, 0.35, 18);
    reveal(endTitle, et, 0.16, 0.42, 24);
    reveal(endBottom, et, 0.45, 0.45, 22);
    endBottom.style.opacity = (Number(endBottom.style.opacity) * loopFade).toFixed(3);
  }

  // ---------- AMBIENT GLOW ----------
  const thinkAura =
    smoothstep(WHO + 1.5, WHO + 2.1, t) * (1 - smoothstep(ASK - 0.3, ASK + 0.1, t)) +
    smoothstep(ASK + 2.8, ASK + 3.1, t) * (1 - smoothstep(ASK + 3.55, ASK + 3.85, t)) +
    smoothstep(ASK + 8.3, ASK + 8.6, t) * (1 - smoothstep(ASK + 9.05, ASK + 9.35, t));

  glowViolet.style.opacity = lerp(0.55, 0.88, clamp01(opMeet + opBrain * 0.7 + thinkAura)).toFixed(3);
  glowAmber.style.opacity = lerp(0.4, 0.75, clamp01(opEnd + opWho * 0.4)).toFixed(3);

  // ---------- POSITION & SCALE 3D DINGUS ----------
  let dx = 960;
  let dy = 680;
  let dScale = 1.02;
  let dAlpha = 1;
  let dBlur = 0;

  if (t < WHO) {
    const pop = easeOutBack(clamp01(t / 0.55));
    dx = 960;
    dy = 685;
    dScale = lerp(0.5, 1.04, pop);
    dAlpha = clamp01(t / 0.14);
  } else if (t < ASK) {
    const k = easeInOutCubic((t - (ASK - 0.5)) / 0.5);
    dx = lerp(960, 1692, k);
    dy = lerp(695, 955, k);
    dScale = lerp(0.96, 0.24, k);
  } else if (t < BRAIN) {
    const k = easeInOutCubic((t - (BRAIN - 0.45)) / 0.45);
    dx = lerp(appDingusX, 960, k);
    dy = lerp(appDingusY, 725, k);
    dScale = lerp(appDingusScale, 0.94, k);
  } else if (t < PLACE) {
    const bt = t - BRAIN;
    if (bt < 3.2) {
      dx = 960;
      dy = 725;
      dScale = 0.94;
    } else {
      // Peek cleanly top-right of Settings card, then glide into Place scene
      const kPeek = easeOutBack(clamp01((bt - 3.2) / 0.5));
      const kLeave = easeInOutCubic((t - (PLACE - 0.45)) / 0.45);
      const px = lerp(960, 1595, clamp01(kPeek));
      const py = lerp(725, 336, clamp01(kPeek));
      const ps = lerp(0.94, 0.48, clamp01(kPeek));
      dx = lerp(px, 1692, kLeave);
      dy = lerp(py, 955, kLeave);
      dScale = lerp(ps, 0.24, kLeave);
    }
  } else if (t < HIDE) {
    const k = easeInOutCubic((t - (HIDE - 0.45)) / 0.45);
    dx = lerp(appDingusX, 960, k);
    dy = lerp(appDingusY, 715, k);
    dScale = lerp(appDingusScale, 0.9, k);
  } else if (t < END) {
    const kEnd = easeInOutCubic((t - (END - 0.45)) / 0.45);
    dx = 960;
    dy = lerp(715, 560, kEnd);
    dScale = lerp(0.9, 0.78, kEnd);

    // ⌘D Poof vanish & reappear!
    const vanish = clamp01((t - GONE_AT) / 0.26);
    const appear = clamp01((t - BACK_AT) / 0.32);
    if (t >= GONE_AT && t < BACK_AT) {
      dAlpha = 1 - vanish;
      dScale *= lerp(1, 0.55, vanish);
      dBlur = vanish * 18;
    } else if (t >= BACK_AT && appear < 1) {
      dAlpha = easeOutCubic(appear);
      dScale *= lerp(0.55, 1, easeOutBack(appear));
      dBlur = (1 - appear) * 18;
    }
  } else {
    const loopBack = easeInOutCubic((t - (DURATION - 0.45)) / 0.45);
    dx = 960;
    dy = lerp(560, 685, loopBack);
    dScale = lerp(0.78, 1.04, loopBack);
  }

  dingusLayer.style.transform = `translate(${dx.toFixed(1)}px, ${dy.toFixed(1)}px)`;
  dingusHost.style.transform = `translate(-50%, -50%) scale(${dScale.toFixed(4)})`;
  dingusLayer.style.opacity = dAlpha.toFixed(3);
  dingusLayer.style.filter = dBlur > 0.2 ? `blur(${dBlur.toFixed(1)}px)` : "";

  // ---------- RENDER REAL THREE.JS DINGUS ----------
  const whirl = evalWhirls(t);
  const bounce = evalBounces(t);

  const gentleYaw = Math.sin(t * 0.85) * 0.13;
  const gentleTilt = Math.sin(t * 0.6) * 0.035;
  figure.rotation.x = gentleTilt;

  dingusScene.pose(gentleYaw + whirl.angle, Math.min(14, Math.abs(whirl.rate)));
  dingusScene.animate(t + 7.2, {
    thinking: clamp01(thinkAura),
    calling: 0,
    leap: whirl.leap,
    bounce,
  });
  dingusScene.render(renderer, whirl.rate);

  renderPoofs(t);
  renderCursor(t);
}

const readyPromise = dingusScene.prepare(renderer).then(() => {
  renderFrame(0);
  (window as unknown as { __promoReady: boolean }).__promoReady = true;
});

declare global {
  interface Window {
    __promoReady: boolean;
    __promoDuration: number;
    __renderTime: (t: number) => void;
    __waitReady: () => Promise<void>;
  }
}

window.__promoReady = false;
window.__promoDuration = DURATION;
window.__waitReady = () => readyPromise;
window.__renderTime = (t: number) => {
  renderFrame(t);
};
