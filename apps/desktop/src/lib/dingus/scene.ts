/** Dingus in 3D: his figure, lights, camera, glow, and motion blur. */
import {
  Color,
  DirectionalLight,
  HemisphereLight,
  PerspectiveCamera,
  Scene,
  SRGBColorSpace,
  WebGLRenderer,
} from "three";

import { buildAura } from "./aura";
import { createBlur } from "./blur";
import { blendPose, callFlare, callPose, idlePose, thinkPose } from "./idle";
import { buildDingus } from "./model";
import { SKIN_BLEED } from "./skin";

/** How much bigger the canvas is than Dingus facing front: room to turn, bounce, and glow. */
export const DINGUS_BLEED = SKIN_BLEED;
/** Half his height in scene units. */
const HALF_HEIGHT = 1.25;
const FIELD_OF_VIEW = 18;
/** How high his click bounce takes him, and how far it squashes him, in scene units. */
const BOUNCE_HEIGHT = 0.34;
const BOUNCE_SQUASH = 0.1;
/** How long the motion blur's shutter stays open: a little over a frame, for a soft smear. */
const SHUTTER_SECONDS = 0.024;
/** The most moments blurred together. Fewer when he's drawn far larger than the app ever does. */
const MAX_MOMENTS = 20;
const MAX_MOMENTS_LARGE = 9;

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
  /** Calls you in `color` (CSS), the theme's "needs you". */
  const tint = (color: string) => {
    if (color === "") return;
    const { r, g, b } = new Color(color).getRGB(new Color(), SRGBColorSpace);
    aura.tint(r, g, b);
  };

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
    tint,
    /** Takes the color he calls you in from the theme `element` is in. */
    matchTheme(element: Element) {
      tint(getComputedStyle(element).getPropertyValue("--needs-you").trim());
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
