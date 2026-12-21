/**
 * The glow round Dingus. While he thinks, it's as if he were the nucleus of an atom:
 * soft electron clouds orbiting him in a faint swirling haze. It's drawn by a
 * shader on two sheets, one behind him and one in front, and each cloud passes
 * from one to the other as it goes round. When he needs you, soft
 * warm light wells up round his face and drifts.
 */
import { MathUtils, Mesh, PlaneGeometry, Scene, ShaderMaterial, Vector3 } from "three";

const vertexShader = /* glsl */ `
  varying vec2 place;
  uniform float reach;
  void main() {
    place = position.xy * reach;
    gl_Position = projectionMatrix * modelViewMatrix * vec4(position.xy * reach, 0.0, 1.0);
  }
`;

const fragmentShader = /* glsl */ `
  varying vec2 place;
  uniform float reach;
  uniform float time;
  uniform float amount;
  uniform float strength;
  uniform float calling;
  uniform float flare;
  uniform vec3 callColor;
  /** 1 for the sheet in front of him, -1 for the one behind. */
  uniform float side;

  const int PUFFS = 22;
  const float TAIL = 2.1;
  const float ORBIT = 1.5;

  float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
  }

  /** Smooth noise from 0 to 1. */
  float noise(vec2 p) {
    vec2 cell = floor(p);
    vec2 f = fract(p);
    f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    return mix(
      mix(hash(cell), hash(cell + vec2(1.0, 0.0)), f.x),
      mix(hash(cell + vec2(0.0, 1.0)), hash(cell + vec2(1.0, 1.0)), f.x),
      f.y
    );
  }

  /**
   * Warm light behind him: big blurred puffs that well up round his face, wander, and melt
   * into each other. Returns how dense the light is, and how hot.
   */
  vec2 wisps(vec2 p) {
    float t = mod(time, 600.0);
    // His hat is only a point on top, so the light gathers round the wide part of him.
    p.y += 0.36;
    // A slow, broad bend, so the puffs are never quite round.
    p += 0.5 * (vec2(noise(p * 0.8 + vec2(3.1, -t * 0.22)), noise(p * 0.8 + vec2(9.4, t * 0.17))) - 0.5);
    float light = 0.0;
    float heat = 0.0;
    for (int i = 0; i < 11; i++) {
      float n = float(i);
      float life = t * (0.13 + 0.07 * hash(vec2(n, 1.7))) + hash(vec2(n, 4.2));
      float age = fract(life);
      vec2 seed = vec2(n * 2.9, floor(life) * 1.3);
      float a = 6.2832 * (n * 0.618 + 0.35 * hash(seed));
      vec2 at = vec2(cos(a) * 0.85, sin(a) * 0.5) * mix(0.7, 1.1, hash(seed + 6.1));
      at += vec2(
        (noise(vec2(t * 0.35, n * 7.0)) - 0.5) * 0.7,
        (age - 0.4) * 0.6 + (noise(vec2(n * 7.0, t * 0.3)) - 0.5) * 0.3
      );
      float size = mix(0.26, 0.5, age) * mix(0.8, 1.15, hash(seed + 3.3)) * (1.0 + 0.14 * flare);
      vec2 gap = p - at;
      float swell = sin(3.1416 * age);
      float puff = exp(-dot(gap, gap) / (2.0 * size * size)) * swell * swell;
      light += puff;
      heat += puff * hash(seed + 8.8);
    }
    float halo = exp(-dot(p, p) / 1.1) * 0.35;
    return vec2((light * 0.6 + halo) * (0.7 + 0.6 * flare), heat / max(light, 1e-3));
  }

  /** Adds one electron's cloud, thinning out behind it along its orbit. */
  void electron(vec3 color, float turn, float angle, float way, inout vec3 light, inout float mist) {
    float lean = 1.16 + 0.1 * sin(time * 0.9 + turn);
    vec3 u = vec3(cos(turn), sin(turn), 0.0);
    vec3 v = vec3(-sin(turn) * cos(lean), cos(turn) * cos(lean), sin(lean));
    float orbit = ORBIT * mix(0.75, 1.0, amount);
    for (int i = 0; i < PUFFS; i++) {
      float t = float(i) / float(PUFFS - 1);
      float a = angle - way * t * TAIL;
      vec3 at = orbit * (cos(a) * u + sin(a) * v);
      // Cross between the sheets gradually, so nothing pops at his sides.
      float here = smoothstep(-0.3, 0.3, at.z * side);
      if (here <= 0.0) continue;
      float size = mix(0.1, 0.2, sqrt(t));
      vec2 gap = place - at.xy;
      float glow = exp(-dot(gap, gap) / (2.0 * size * size)) * pow(1.0 - t, 1.7) * here;
      float core = i == 0 ? exp(-dot(gap, gap) / 0.0075) * here : 0.0;
      light += color * glow * 0.42 + mix(color, vec3(1.0), 0.75) * core * 2.2;
      mist += glow * 0.42 + core * 2.2;
    }
  }

  void main() {
    vec3 violet = vec3(0.62, 0.32, 1.0);
    vec3 blue = vec3(0.18, 0.72, 1.0);
    vec3 gold = vec3(1.0, 0.68, 0.2);
    vec3 light = vec3(0.0);
    float mist = 0.0;

    float drift = time * 0.4;
    if (amount > 0.0) {
    electron(violet, drift, time * 3.5, 1.0, light, mist);
    electron(blue, drift + 1.0472, 2.1 - time * 3.0, -1.0, light, mist);
    electron(gold, drift + 2.0944, 4.2 + time * 4.0, 1.0, light, mist);
    }

    float r = length(place);
    if (side < 0.0) {
      float a = atan(place.y, place.x);
      float swirl = 0.5 + 0.25 * sin(2.0 * a + 3.4 * r - time * 1.9)
        + 0.25 * sin(3.0 * a - 2.6 * r + time * 1.3);
      float haze = exp(-pow((r - 1.0) / 0.42, 2.0)) * mix(0.12, 0.6, swirl);
      light += mix(violet, blue, 0.5 + 0.5 * sin(a + time * 0.8)) * haze;
      mist += haze;
    }

    // In front of him it stays light, so it never hides his face.
    float weight = side > 0.0 ? 0.65 : strength;
    float alpha = (1.0 - exp(-mist * weight)) * smoothstep(reach, reach * 0.82, r) * amount;
    // A touch of grain keeps the soft edges from banding.
    float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - 0.5;
    alpha = clamp(alpha + grain / 200.0 * step(0.004, alpha), 0.0, 1.0);
    vec4 atom = vec4(min(light / max(mist, 1e-4), 1.0) * alpha, alpha);

    vec4 call = vec4(0.0);
    if (side < 0.0 && calling > 0.0) {
      vec3 deep = callColor * vec3(1.0, 0.78, 0.6);
      vec2 fire = wisps(place);
      float density = fire.x * mix(1.0, strength, 0.3);
      vec3 color = mix(deep, mix(callColor, vec3(1.0), 0.15 * min(fire.x, 1.0)), fire.y);
      float shown = (1.0 - exp(-density)) * smoothstep(reach, reach * 0.72, r) * calling;
      shown = clamp(shown + grain / 200.0 * step(0.004, shown), 0.0, 1.0);
      call = vec4(color * shown, shown);
    }
    gl_FragColor = atom + call * (1.0 - atom.a);
  }
`;

/** `reach` is how far the glow may spread, and `distance` how far away the camera is. */
export function buildAura(reach: number, distance: number) {
  const geometry = new PlaneGeometry(2, 2);
  const layer = (side: number) => {
    const scene = new Scene();
    const material = new ShaderMaterial({
      vertexShader,
      fragmentShader,
      uniforms: {
        reach: { value: reach },
        time: { value: 0 },
        amount: { value: 0 },
        strength: { value: 1 },
        calling: { value: 0 },
        flare: { value: 0 },
        callColor: { value: new Vector3(1, 0.75, 0.14) },
        side: { value: side },
      },
      transparent: true,
      premultipliedAlpha: true,
      depthWrite: false,
    });
    const sheet = new Mesh(geometry, material);
    // Clear of him front and back, sized so both sheets line up from the camera.
    sheet.position.z = side * 1.9;
    sheet.scale.setScalar(1 - sheet.position.z / distance);
    scene.add(sheet);
    scene.visible = false;
    return { scene, material };
  };
  const behind = layer(-1);
  const before = layer(1);
  const sheets = [behind, before];

  return {
    /** Draw this before him, and `before` after. */
    behind: behind.scene,
    before: before.scene,
    /**
     * Shows the atom and the call for you, each from 0 to 1, `seconds` into their
     * movement. `flare` (0 to 1) fans the call's wisps.
     */
    glow(seconds: number, amount: number, calling: number, flare: number) {
      for (const { scene, material } of sheets) {
        const { uniforms } = material;
        scene.visible = amount > 0.005 || calling > 0.005;
        if (uniforms["time"]) uniforms["time"].value = seconds;
        if (uniforms["amount"]) uniforms["amount"].value = amount;
        if (uniforms["calling"]) uniforms["calling"].value = calling;
        if (uniforms["flare"]) uniforms["flare"].value = flare;
      }
    },
    /** Sets the color he calls you in, as red, green, and blue from 0 to 1. */
    tint(red: number, green: number, blue: number) {
      for (const { material } of sheets) {
        const { uniforms } = material;
        if (uniforms["callColor"]) uniforms["callColor"].value = new Vector3(red, green, blue);
      }
    },
    /** Soft light is lost when he's small, so it's stronger the fewer pixels he's drawn across. */
    fit(pixels: number) {
      const small = 1 - MathUtils.smoothstep(pixels, 90, 600);
      for (const { material } of sheets) {
        const { uniforms } = material;
        if (uniforms["strength"]) uniforms["strength"].value = 1 + 1.3 * small;
      }
    },
    dispose() {
      geometry.dispose();
      for (const { material } of sheets) material.dispose();
    },
  };
}
