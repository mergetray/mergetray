/** Draws Dingus in 3D. Loaded on demand, since three.js is big. */
import {
  Color,
  DirectionalLight,
  HemisphereLight,
  PCFShadowMap,
  PerspectiveCamera,
  Scene,
  SRGBColorSpace,
  WebGLRenderer,
} from "three";

import { buildAura } from "./aura";
import { createBlur } from "./blur";
import { createBounce } from "./bounce";
import { createFade } from "./fade";
import { blendPose, callFlare, callPose, idlePose, thinkPose } from "./idle";
import { buildDingus } from "./model";
import { createSpin } from "./spin";

/** How much bigger the canvas is than Dingus facing front: room to turn, bounce, and glow. */
export const DINGUS_BLEED = 1.65;
/** Half his height in scene units. */
const HALF_HEIGHT = 1.25;
const FIELD_OF_VIEW = 18;
/** Fidgeting is slow, so it's drawn at a low rate to stay cheap. */
const IDLE_FRAME_MS = 1000 / 24;
/** He may call for you for hours, so that's kept cheap too. */
const CALL_FRAME_MS = 1000 / 30;
/** How high his click bounce takes him, and how far it squashes him, in scene units. */
const BOUNCE_HEIGHT = 0.34;
const BOUNCE_SQUASH = 0.1;
/** How long the motion blur's shutter stays open: a little over a frame, for a soft smear. */
const SHUTTER_SECONDS = 0.024;
/** The most moments blurred together. Fewer when he's drawn far larger than the app ever does. */
const MAX_MOMENTS = 20;
const MAX_MOMENTS_LARGE = 9;

/** Waiting, thinking, or calling for you: he has a question or a new reply. */
export type DingusMood = "idle" | "thinking" | "calling";

export interface DingusHandle {
  /** `turns` full turns a random way round, unless he's already turning. */
  whirl: (turns: number) => void;
  /** A hop or two on the spot, on top of any turn under way. */
  bounce: () => void;
  setMood: (mood: DingusMood) => void;
  dispose: () => void;
}

/** Dingus with lights and camera. The lights stay put while he turns. */
export function createDingusScene(shadowSize = 1024) {
  const model = buildDingus();
  const scene = new Scene();
  scene.add(model.figure);

  scene.add(new HemisphereLight("#fff4fb", "#77503e", 1.75));
  const key = new DirectionalLight("#fff1e0", 2.3);
  key.position.set(-2.4, 4, 4.4);
  key.castShadow = true;
  key.shadow.mapSize.set(shadowSize, shadowSize);
  key.shadow.radius = 4;
  key.shadow.normalBias = 0.03;
  Object.assign(key.shadow.camera, { left: -1.7, right: 1.7, top: 1.7, bottom: -1.7, far: 12 });
  scene.add(key);
  const rim = new DirectionalLight("#c9a4ff", 0.7);
  rim.position.set(4, 1.5, -2.5);
  scene.add(rim);

  const camera = new PerspectiveCamera(FIELD_OF_VIEW, 1, 1, 30);
  const half = (FIELD_OF_VIEW * Math.PI) / 360;
  camera.position.z = (HALF_HEIGHT * DINGUS_BLEED) / Math.tan(half);
  const aura = buildAura(HALF_HEIGHT * DINGUS_BLEED, camera.position.z);
  const blur = createBlur();
  let pixels = 0;

  return {
    scene,
    camera,
    /** Poses him turned by `angle`, with his star swung out by `speed` (radians a second). */
    pose(angle: number, speed: number) {
      model.figure.rotation.y = angle;
      model.charm.rotation.z = Math.min(0.9, speed * speed * 0.02);
    },
    /**
     * Moves him on to `seconds`. `thinking` and `calling` say how far he is into
     * each mood, from 0 to 1. While he thinks, `leap` (0 to 1) lifts him as he whirls.
     * `bounce` is his click bounce (see `createBounce`), added on top of the rest.
     */
    animate(
      seconds: number,
      {
        thinking,
        calling,
        leap,
        bounce,
      }: {
        thinking: number;
        calling: number;
        leap: number;
        bounce: { hop: number; squash: number };
      },
    ) {
      const waiting = blendPose(idlePose(seconds), thinkPose(seconds), thinking);
      const pose = blendPose(waiting, callPose(seconds), calling);
      model.express({
        ...pose,
        hop: pose.hop + 0.14 * leap * thinking + BOUNCE_HEIGHT * bounce.hop,
        squash: pose.squash + BOUNCE_SQUASH * bounce.squash,
      });
      aura.glow(seconds, thinking, calling, callFlare(seconds));
    },
    /** Takes the color he calls you in from the theme `element` is in. */
    matchTheme(element: Element) {
      const color = getComputedStyle(element).getPropertyValue("--needs-you").trim();
      if (color === "") return;
      const { r, g, b } = new Color(color).getRGB(new Color(), SRGBColorSpace);
      aura.tint(r, g, b);
    },
    /** Tells him how many pixels across his canvas is. */
    fit(across: number) {
      pixels = across;
      aura.fit(across);
    },
    /** Readies the graphics card in the background, so the first frames don't freeze the app. */
    prepare(renderer: WebGLRenderer) {
      // The glow is hidden until he thinks or calls, and three.js skips hidden scenes.
      // It gathers what to compile right away, so it can be hidden again before the wait.
      const glows = [aura.behind, aura.before].map((glow) => {
        glow.visible = true;
        const ready = renderer.compileAsync(glow, camera);
        glow.visible = false;
        return ready;
      });
      return Promise.all([renderer.compileAsync(scene, camera), ...glows, blur.prepare(renderer)]);
    },
    /** Draws him to the canvas, smeared as if turning at `rate` (radians a second). */
    render(renderer: WebGLRenderer, rate: number) {
      const angle = model.figure.rotation.y;
      const sweep = rate * SHUTTER_SECONDS;
      // One moment for every couple of pixels his widest part travels.
      const travel = (Math.abs(sweep) * pixels) / (2 * DINGUS_BLEED);
      const moments = Math.min(
        pixels > 600 ? MAX_MOMENTS_LARGE : MAX_MOMENTS,
        Math.ceil(travel / 2),
      );
      renderer.autoClear = false;
      // Clearing by hand skips three.js's own setup, and the first frame would come out opaque.
      renderer.setClearColor("#000000", 0);
      let drawHim = () => {
        renderer.render(scene, camera);
      };
      if (moments > 1) {
        drawHim = blur.average(renderer, moments, (index) => {
          model.figure.rotation.y = angle - sweep * (1 - (index + 0.5) / moments);
          // One shadow will do for the whole smear.
          renderer.shadowMap.autoUpdate = index === 0;
          renderer.render(scene, camera);
        });
        renderer.shadowMap.autoUpdate = true;
        model.figure.rotation.y = angle;
      }
      renderer.clear();
      renderer.render(aura.behind, camera);
      drawHim();
      renderer.render(aura.before, camera);
    },
    dispose() {
      model.dispose();
      aura.dispose();
      blur.dispose();
      key.dispose();
    },
  };
}

/**
 * Draws Dingus into `host`, `size` pixels across when facing front. He fidgets
 * while the window is focused; when it isn't, he's only redrawn while thinking,
 * calling, or turning. Throws when WebGL isn't available; `onLost` runs if it goes away later.
 */
export async function mountDingus(
  host: HTMLElement,
  size: number,
  onLost: () => void,
): Promise<DingusHandle> {
  const renderer = new WebGLRenderer({ antialias: true, alpha: true });
  const still = window.matchMedia("(prefers-reduced-motion: reduce)");
  const stage = createDingusScene();
  const spin = createSpin();
  const bounce = createBounce();
  const canvas = renderer.domElement;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = PCFShadowMap;
  renderer.setPixelRatio(Math.max(2, window.devicePixelRatio));
  renderer.setSize(size * DINGUS_BLEED, size * DINGUS_BLEED);
  stage.fit(size * DINGUS_BLEED);
  canvas.className = "dingus-canvas";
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
  host.append(canvas);

  let frame: number | null = null;
  let last = 0;
  let angle = 0;
  let speed = 0;
  let rate = 0;
  let mood: DingusMood = "idle";
  /** How far into each mood he is, from 0 to 1. */
  const thinking = createFade();
  const calling = createFade();
  /** Time spent moving. Stops while he's not drawn, so he picks up where he left off. */
  let idle = 0;
  let drawn = 0;

  const fidgeting = () => !still.matches && document.hasFocus();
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
      frame = requestAnimationFrame(tick);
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
    frame = moving || fidgeting() ? requestAnimationFrame(tick) : null;
  };
  const wake = () => {
    if (frame !== null) return;
    last = performance.now();
    frame = requestAnimationFrame(tick);
  };
  const refresh = () => {
    stage.matchTheme(host);
    spin.think(mood === "thinking" && !still.matches);
    if (still.matches) {
      // Hold still, but keep the glow: it's how you can tell his mood.
      if (frame !== null) cancelAnimationFrame(frame);
      frame = null;
      [idle, angle, speed, rate] = [0, 0, 0, 0];
      bounce.stop();
      thinking.set(mood === "thinking");
      calling.set(mood === "calling");
      draw();
    } else if (mood !== "idle" || spin.moving() || bounce.moving() || fidgeting()) wake();
  };
  // The theme changes rarely, so its color is read on a mood or theme change, not every frame.
  const themes = new MutationObserver(() => {
    stage.matchTheme(host);
    if (still.matches) draw();
  });
  themes.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  still.addEventListener("change", refresh);
  window.addEventListener("focus", refresh);
  draw();
  refresh();

  return {
    whirl(turns) {
      if (still.matches) return;
      spin.whirl(turns);
      wake();
    },
    bounce() {
      if (still.matches) return;
      bounce.start();
      wake();
    },
    setMood(next) {
      if (next === mood) return;
      mood = next;
      refresh();
    },
    dispose() {
      if (frame !== null) cancelAnimationFrame(frame);
      themes.disconnect();
      still.removeEventListener("change", refresh);
      window.removeEventListener("focus", refresh);
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.remove();
      stage.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
    },
  };
}
