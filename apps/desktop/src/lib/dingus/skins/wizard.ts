/**
 * Skin #1: Dingus the wizard, as he's always looked. He fidgets while the window
 * is focused; when it isn't, he's only redrawn while thinking, calling, or turning.
 */
import { PCFShadowMap, WebGLRenderer } from "three";

import { createBounce } from "../bounce";
import { createFade } from "../fade";
import { createDingusScene } from "../scene";
import { SKIN_BLEED, type DingusMood, type SkinFactory } from "../skin";
import { createSpin } from "../spin";

export const wizardSkin = { name: "Dingus", author: "MergeTray" } as const;

/** Fidgeting is slow, so it's drawn at a low rate to stay cheap. */
const IDLE_FRAME_MS = 1000 / 24;
/** He may call for you for hours, so that's kept cheap too. */
const CALL_FRAME_MS = 1000 / 30;

export const createWizard: SkinFactory = async (context) => {
  const { canvas, requestFrame, cancelFrame } = context;
  const renderer = new WebGLRenderer({ canvas, antialias: true, alpha: true });
  const stage = createDingusScene();
  const spin = createSpin();
  const bounce = createBounce();
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = PCFShadowMap;
  const fit = (size: number, pixelRatio: number) => {
    renderer.setPixelRatio(pixelRatio);
    // The canvas arrives sized; this keeps three's drawing size in step with it.
    // An OffscreenCanvas has no style to set, so `false` leaves styles alone.
    renderer.setSize(size * SKIN_BLEED, size * SKIN_BLEED, false);
    stage.fit(size * SKIN_BLEED);
  };
  fit(context.size, context.pixelRatio);
  stage.tint(context.accent);
  const onLost = () => {
    context.lost("His WebGL context was lost.");
  };
  canvas.addEventListener("webglcontextlost", onLost);
  try {
    await stage.prepare(renderer);
  } catch (error) {
    canvas.removeEventListener("webglcontextlost", onLost);
    stage.dispose();
    renderer.dispose();
    renderer.forceContextLoss();
    throw error;
  }

  let frame: number | null = null;
  let last = 0;
  let angle = 0;
  let speed = 0;
  let rate = 0;
  let mood: DingusMood = context.mood;
  let still = context.reducedMotion;
  let focused = context.focused;
  /** How far into each mood he is, from 0 to 1. */
  const thinking = createFade();
  const calling = createFade();
  /** Time spent moving. Stops while he's not drawn, so he picks up where he left off. */
  let idle = 0;
  let drawn = 0;

  const fidgeting = () => !still && focused;
  const draw = () => {
    stage.pose(angle, speed);
    stage.animate(idle, {
      thinking: thinking.value(),
      calling: calling.value(),
      leap: spin.leap(),
      bounce: bounce.now(),
    });
    stage.render(renderer, rate);
  };
  const tick = (now: number) => {
    const busy =
      spin.moving() || bounce.moving() || speed > 0.05 || thinking.value() > 0 || calling.fading();
    const wait = calling.value() > 0 ? CALL_FRAME_MS : IDLE_FRAME_MS;
    if (!busy && now - drawn < wait - 4) {
      frame = requestFrame(tick);
      return;
    }
    drawn = now;
    // Cap the step, so he doesn't jump after the window was hidden.
    const dt = Math.min(0.05, Math.max(0.001, (now - last) / 1000));
    last = now;
    const next = spin.step(dt);
    // A finished whirl goes back to 0, which is the same place and not a move.
    rate = next === 0 ? 0 : (next - angle) / dt;
    // Ease the speed, so the star swings rather than snaps.
    speed += (Math.abs(rate) - speed) * Math.min(1, dt * 8);
    angle = next;
    bounce.step(dt);
    thinking.step(mood === "thinking", dt);
    calling.step(mood === "calling", dt);
    if (!spin.moving() && speed <= 0.05) speed = 0;
    const moving =
      spin.moving() || bounce.moving() || speed > 0 || thinking.value() > 0 || calling.value() > 0;
    idle += dt;
    draw();
    frame = moving || fidgeting() ? requestFrame(tick) : null;
  };
  const wake = () => {
    if (frame !== null) return;
    last = performance.now();
    frame = requestFrame(tick);
  };
  const refresh = () => {
    spin.think(mood === "thinking" && !still);
    if (still) {
      // Hold still, but keep the glow: it's how you can tell his mood.
      if (frame !== null) cancelFrame(frame);
      frame = null;
      [idle, angle, speed, rate] = [0, 0, 0, 0];
      bounce.stop();
      thinking.set(mood === "thinking");
      calling.set(mood === "calling");
      draw();
    } else if (mood !== "idle" || spin.moving() || bounce.moving() || fidgeting()) wake();
  };
  draw();
  refresh();

  return {
    whirl(turns) {
      if (still) return;
      spin.whirl(turns);
      wake();
    },
    bounce() {
      if (still) return;
      bounce.start();
      wake();
    },
    setMood(next) {
      if (next === mood) return;
      mood = next;
      refresh();
    },
    resize(size, pixelRatio) {
      fit(size, pixelRatio);
      draw();
    },
    setReducedMotion(next) {
      still = next;
      refresh();
    },
    setFocused(next) {
      focused = next;
      if (focused) refresh();
    },
    setAccent(accent) {
      stage.tint(accent);
      if (still) draw();
    },
    dispose() {
      if (frame !== null) cancelFrame(frame);
      frame = null;
      canvas.removeEventListener("webglcontextlost", onLost);
      stage.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
    },
  };
};
