/**
 * Dingus the wizard, modeled in code from design/dingus/wizard.png. Front-on
 * positions are written in that picture's pixels so they can be compared with it;
 * depth (z, toward the viewer) is in scene units.
 */
import {
  BufferGeometry,
  CatmullRomCurve3,
  Color,
  Float32BufferAttribute,
  Group,
  MathUtils,
  Mesh,
  MeshStandardMaterial,
  SphereGeometry,
  TorusGeometry,
  Vector3,
  type Material,
  type Object3D,
} from "three";

import { sculpt, type Solid } from "./clay";
import type { IdlePose } from "./idle";

const TAU = Math.PI * 2;
const PX = 500;
const CENTER = 627;
const x = (px: number) => (px - CENTER) / PX;
const y = (py: number) => (CENTER - py) / PX;

/** A point along a tapered tube: picture x and y, depth, and picture radius. */
type Knot = readonly [px: number, py: number, z: number, radius: number];

const HEAD = { y: -0.15, rx: 0.53, ry: 0.45, rz: 0.52 };
const NOSE = { x: x(638), y: y(860), z: 0.8, rx: 0.268, ry: 0.25 };

/** Depth of the face's surface at a front-on position. */
function faceDepth(atX: number, atY: number) {
  const inside = 1 - (atX / HEAD.rx) ** 2 - ((atY - HEAD.y) / HEAD.ry) ** 2;
  return HEAD.rz * Math.sqrt(Math.max(0, inside));
}

/** A bump of height 1 around `center`, fading over `width`. */
const bump = (at: number, center: number, width: number) =>
  Math.exp(-(((at - center) / width) ** 2));

/** A smooth skin over `rows` rings of `cols` points, each ring closed on itself. */
function skin(
  rows: number,
  cols: number,
  point: (row: number, angle: number) => Vector3,
  tint?: (row: number, angle: number) => Color,
) {
  const positions: number[] = [];
  const colors: number[] = [];
  const index: number[] = [];
  for (let row = 0; row < rows; row += 1) {
    for (let col = 0; col < cols; col += 1) {
      const angle = (col / cols) * TAU;
      const p = point(row, angle);
      positions.push(p.x, p.y, p.z);
      if (tint) colors.push(...tint(row, angle).toArray());
      if (row === rows - 1) continue;
      const a = row * cols + col;
      const b = row * cols + ((col + 1) % cols);
      index.push(a, b, a + cols, b, b + cols, a + cols);
    }
  }
  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new Float32BufferAttribute(positions, 3));
  if (tint) geometry.setAttribute("color", new Float32BufferAttribute(colors, 3));
  geometry.setIndex(index);
  geometry.computeVertexNormals();
  return geometry;
}

/** Rounds off the corners in evenly spaced samples, leaving both ends where they are. */
function relax(values: readonly number[], passes: number) {
  let current = [...values];
  for (let pass = 0; pass < passes; pass += 1) {
    current = current.map((value, i) => {
      const before = current[i - 1];
      const after = current[i + 1];
      return before === undefined || after === undefined ? value : (before + 2 * value + after) / 4;
    });
  }
  return current;
}

/** Evenly spaced samples down the middle of a tapered tube. */
function centerline(knots: readonly Knot[], count: number, passes: number) {
  const path = new CatmullRomCurve3(
    knots.map(([px, py, z]) => new Vector3(x(px), y(py), z)),
    false,
    "catmullrom",
  );
  path.arcLengthDivisions = 1000;
  const sizes = new CatmullRomCurve3(
    knots.map(([, , , radius]) => new Vector3(radius / PX, 0, 0)),
    false,
    "catmullrom",
  );
  const steps = Array.from({ length: count }, (_, i) => path.getUtoTmapping(i / (count - 1), 0));
  const pick = (of: (step: number) => number) => relax(steps.map(of), passes);
  const xs = pick((step) => path.getPoint(step).x);
  const ys = pick((step) => path.getPoint(step).y);
  const zs = pick((step) => path.getPoint(step).z);
  const radii = pick((step) => sizes.getPoint(step).x);
  const at = (values: readonly number[], i: number) =>
    values[MathUtils.clamp(i, 0, values.length - 1)] ?? 0;
  return steps.map((_, i) => ({
    x: at(xs, i),
    y: at(ys, i),
    z: at(zs, i),
    radius: at(radii, i),
    heading: Math.atan2(at(ys, i + 1) - at(ys, i - 1), at(xs, i + 1) - at(xs, i - 1)),
  }));
}

/** Rings along a tube, not counting its rounded ends. */
const RINGS = 180;
const CAP_RINGS = 14;

/** A tapered tube: `point(t, angle)` is on its skin, for t from 0 to 1 along its length. */
function tube(knots: readonly Knot[], swell?: (t: number, angle: number) => number) {
  const line = centerline(knots, RINGS, 40);
  /** How sharply the tube turns: positive bends toward angle 0. */
  const bends = relax(
    line.map((_, i) => {
      const a = line[Math.max(0, i - 1)];
      const b = line[Math.min(RINGS - 1, i + 1)];
      if (!a || !b) return 0;
      const turn = b.heading - a.heading;
      const length = Math.hypot(b.x - a.x, b.y - a.y);
      return Math.atan2(Math.sin(turn), Math.cos(turn)) / (length || 1);
    }),
    30,
  );

  return (t: number, angle: number, cap = 0) => {
    const i = Math.round(t * (RINGS - 1));
    const middle = line[i];
    if (!middle) return new Vector3();
    const { heading } = middle;
    const radius = middle.radius * (swell?.(t, angle) ?? 1);
    const bend = bends[i] ?? 0;
    // On the inside of a tight bend, stay short of the center it turns about, or the skin folds.
    const room = 0.85 / Math.max(1e-6, Math.abs(bend));
    const inner = (radius ** -6 + room ** -6) ** (-1 / 6);
    const inward = Math.max(0, Math.cos(angle) * Math.sign(bend));
    const reach = radius + (inner - radius) * inward;
    // `cap` runs from 0 to ±1 over a rounded end, closing the ring as it goes.
    const close = Math.max(0.002, Math.cos((cap * Math.PI) / 2));
    const ahead = Math.sin((cap * Math.PI) / 2) * middle.radius;
    const across = Math.cos(angle) * reach * close;
    return new Vector3(
      middle.x - Math.sin(heading) * across + Math.cos(heading) * ahead,
      middle.y + Math.cos(heading) * across + Math.sin(heading) * ahead,
      middle.z + Math.sin(angle) * radius * close,
    );
  };
}

function ball(material: Material, at: Vector3, rx: number, ry = rx, rz = rx) {
  const mesh = new Mesh(new SphereGeometry(1, 48, 32), material);
  mesh.position.copy(at);
  mesh.scale.set(rx, ry, rz);
  return mesh;
}

/** A tapered tube with rounded ends. */
function sausage(material: Material, knots: readonly Knot[]) {
  const point = tube(knots);
  const geometry = skin(RINGS + 2 * CAP_RINGS, 24, (row, angle) => {
    if (row < CAP_RINGS) return point(0, angle, row / CAP_RINGS - 1);
    const ring = row - CAP_RINGS;
    if (ring < RINGS) return point(ring / (RINGS - 1), angle);
    return point(1, angle, (ring - RINGS + 1) / CAP_RINGS);
  });
  return new Mesh(geometry, material);
}

/** Holds a part so that it moves and turns about `at`. */
function hinge(part: Object3D, at: Vector3) {
  const group = new Group();
  group.position.copy(at);
  part.position.sub(at);
  group.add(part);
  return group;
}

const HAT_SPINE: readonly Knot[] = [
  [600, 520, 0, 252],
  [622, 440, 0, 220],
  [640, 372, 0, 194],
  [664, 300, 0, 172],
  [700, 232, 0, 150],
  [762, 165, 0, 122],
  [850, 130, 0, 99],
  [932, 172, 0, 80],
  [1000, 222, 0, 62],
  [1060, 242, 0, 48],
  [1100, 246, 0, 38],
];

/**
 * Creases pressed into the crown. Angles run from the left of the picture (0)
 * round the front (a quarter turn) to the right. Each crease has cloth
 * bulging over it from below.
 */
const CREASES = [
  // The long one that wraps the front, just above the brim.
  {
    at: (a: number) => 0.14 + 0.06 * Math.sin(a) - 0.045 * Math.cos(a),
    strength: (a: number) => 0.35 + 0.65 * (0.5 - 0.5 * Math.cos(a - 0.5)),
    depth: 0.24,
    width: 0.036,
  },
  // The deep pinch under the crook, dying out toward the front.
  {
    at: (a: number) => 0.31 + 0.1 * Math.sin(a),
    strength: (a: number) => bump(a, 2.35, 0.95),
    depth: 0.36,
    width: 0.05,
  },
  // One across the back.
  {
    at: (a: number) => 0.34 + 0.05 * Math.sin(a),
    strength: (a: number) => bump(a, 4.6, 0.9),
    depth: 0.18,
    width: 0.04,
  },
];

function creased(t: number, angle: number) {
  let swell = 1;
  let shadow = 0;
  for (const { at, strength, depth, width } of CREASES) {
    const center = at(angle);
    const force = strength(angle);
    swell += force * depth * (0.45 * bump(t, center - 1.9 * width, 1.5 * width));
    swell -= force * depth * bump(t, center, width);
    shadow = Math.max(shadow, force * bump(t, center + 0.15 * width, 1.25 * width));
  }
  return { swell, shadow };
}

/**
 * The brim's edge: swept up over his face and to the right, and hanging low
 * behind his head. Evenly spaced: left of the picture, round the front to the
 * right, then the back.
 */
const BRIM_EDGE = [
  [-1.17, -0.4, 0.08],
  [-0.56, -0.13, 0.7],
  [0.14, 0.22, 0.92],
  [0.76, 0.2, 0.62],
  [1.14, -0.16, 0.05],
  [0.88, -0.6, -0.62],
  [0, -0.73, -0.92],
  [-0.88, -0.62, -0.64],
] as const;

function hat(material: Material) {
  const crown = tube(HAT_SPINE, (t, angle) => creased(t, angle).swell);
  const edge = new CatmullRomCurve3(
    BRIM_EDGE.map((p) => new Vector3(...p)),
    true,
    "catmullrom",
  );
  const thickness = 0.075;
  // The hat sits level on his head and only starts to lean above it.
  const body = (t: number, angle: number, cap = 0) => {
    const p = crown(t, angle, cap);
    const level = 1 - MathUtils.smoothstep(t, 0, 0.16);
    return new Vector3(p.x, MathUtils.lerp(p.y, y(520 - 700 * t), level), p.z);
  };
  /** `out` runs from the crown (0) to the edge (1); `down` drops to the underside. */
  const brim = (out: number, down: number, angle: number) => {
    const from = body(0, angle);
    const to = edge.getPoint(angle / TAU);
    return new Vector3(
      MathUtils.lerp(from.x, to.x, out),
      MathUtils.lerp(from.y, to.y, out ** 1.15) - down,
      MathUtils.lerp(from.z, to.z, out),
    );
  };
  const flat = 24;
  const round = 8;
  const deep = new Color("#3f1596");
  const white = new Color("#ffffff");
  const geometry = skin(
    2 * flat + round + RINGS + CAP_RINGS,
    128,
    (row, angle) => {
      if (row === 0) {
        // Close the underside inside his head, or the gap around it shows through the hollow crown.
        const rim = brim(0, thickness, angle);
        return new Vector3(rim.x * 0.3, rim.y, rim.z * 0.3);
      }
      if (row < flat) return brim((row - 1) / (flat - 1), thickness, angle);
      if (row < flat + round) {
        const lip = ((row - flat) / round) * Math.PI;
        return brim(1 + Math.sin(lip) * 0.05, (thickness * (1 + Math.cos(lip))) / 2, angle);
      }
      if (row < 2 * flat + round) return brim(1 - (row - flat - round) / flat, 0, angle);
      const ring = row - 2 * flat - round;
      if (ring < RINGS) return body(ring / (RINGS - 1), angle);
      return body(1, angle, (ring - RINGS + 1) / CAP_RINGS);
    },
    (row, angle) => {
      // Darkest under the brim beside his head, and down in the creases.
      let shadow = 0;
      if (row < flat) shadow = 1 - 0.6 * (row / flat);
      else if (row >= 2 * flat + round)
        shadow = creased((row - 2 * flat - round) / (RINGS - 1), angle).shadow;
      return white.clone().lerp(deep, shadow);
    },
  );
  return new Mesh(geometry, material);
}

/** A puffy four-pointed star with its top point at the origin. */
function star(material: Material) {
  const geometry = new SphereGeometry(1, 96, 32);
  geometry.rotateX(Math.PI / 2);
  const position = geometry.getAttribute("position");
  for (let i = 0; i < position.count; i += 1) {
    const px = position.getX(i);
    const py = position.getY(i);
    const out = Math.hypot(px, py);
    const angle = Math.atan2(py, px);
    // Tapered points with rounded tips; the small constant is what blunts them.
    const taper = (part: number) => (part ** 2 + 0.0015) ** 0.25;
    const reach = 1.42 / (taper(Math.cos(angle)) + taper(Math.sin(angle))) ** 2;
    position.setXYZ(
      i,
      Math.cos(angle) * reach * out * 0.17,
      Math.sin(angle) * reach * out * (py < 0 ? 0.195 : 0.165) - 0.165,
      position.getZ(i) * 0.075,
    );
  }
  geometry.computeVertexNormals();
  return new Mesh(geometry, material);
}

/** The left half, from under the nose out to the tip of its curl. */
const MOUSTACHE: readonly Knot[] = [
  [598, 905, 0.42, 105],
  [545, 945, 0.44, 165],
  [470, 968, 0.44, 198],
  [402, 1025, 0.44, 200],
  [338, 1056, 0.45, 164],
  [280, 1066, 0.47, 134],
  [220, 1056, 0.49, 113],
  [150, 1022, 0.52, 100],
  [104, 955, 0.55, 82],
  [114, 878, 0.58, 64],
  [166, 836, 0.6, 38],
  [208, 850, 0.61, 31],
  [221, 880, 0.61, 27],
];
/** The moustache is a little flatter front to back than top to bottom. */
const FLATTEN = 0.8;
const RIBS = 9;
const RIB_DEPTH = 0.055;

function moustache(material: Material) {
  const line = centerline(MOUSTACHE, 72, 3);

  /** `combed` adds soft ribs that run the length of the hair and fade into the curl. */
  const half = (px: number, py: number, pz: number, combed: boolean) => {
    let best = Infinity;
    let nearest = 0;
    for (let i = 0; i < line.length; i += 1) {
      const s = line[i];
      if (!s) continue;
      // Math.hypot is far slower, and this runs millions of times.
      const [dx, dy, dz] = [px - s.x, py - s.y, (pz - s.z) / FLATTEN];
      const distance = Math.sqrt(dx * dx + dy * dy + dz * dz) - s.radius;
      if (distance < best) {
        best = distance;
        nearest = i;
      }
    }
    const s = line[nearest];
    if (!combed || !s) return best * FLATTEN;
    const t = nearest / (line.length - 1);
    const fade = MathUtils.smoothstep(t, 0, 0.16) * (1 - MathUtils.smoothstep(t, 0.62, 0.9));
    const across = -Math.sin(s.heading) * (px - s.x) + Math.cos(s.heading) * (py - s.y);
    const angle = Math.atan2((pz - s.z) / FLATTEN, across);
    // Uneven widths and a slight twist, so they look combed rather than machined.
    const around = angle + 0.22 * Math.sin(2 * angle + 0.6) + 0.9 * t;
    const ridge = Math.min(1, Math.sqrt(Math.sin((RIBS * around) / 2) ** 2 + 0.03));
    return (best + RIB_DEPTH * s.radius * fade * (1 - ridge)) * FLATTEN;
  };
  const nose: Solid = (px, py, pz) =>
    Math.hypot(px - NOSE.x, py - NOSE.y, pz - NOSE.z) - NOSE.ry * 0.95;

  const geometry = sculpt({
    solid: (px, py, pz) => half(px, py, pz, true),
    surroundings: (px, py, pz) =>
      Math.min(half(px, py, pz, false), half(-px, py, pz, false), nose(px, py, pz)),
    min: new Vector3(-1.32, -1.32, -0.05),
    max: new Vector3(0.24, -0.26, 0.98),
    step: 0.024,
    soften: 2,
    shade: new Color("#bb8a5c"),
  });
  const side = (mirrored: boolean) => {
    const mesh = new Mesh(geometry, material);
    if (mirrored) mesh.scale.x = -1;
    return hinge(mesh, new Vector3(0, y(930), 0.4));
  };
  return { left: side(false), right: side(true) };
}

export interface DingusModel {
  /** Turn this about y to spin him. */
  figure: Group;
  /** The star on his hat. Hangs from its origin, so it can swing. */
  charm: Group;
  /** Sets his face and how he holds himself. */
  express: (pose: IdlePose) => void;
  dispose: () => void;
}

export function buildDingus(): DingusModel {
  const clay = (color: string, roughness: number, tinted = false) =>
    new MeshStandardMaterial({ color, roughness, vertexColors: tinted });
  const felt = clay("#8433f5", 0.66, true);
  const skinTone = clay("#20151d", 0.85);
  const hair = clay("#fcebc8", 0.72, true);
  const beard = clay("#c9a57c", 0.8);
  const brow = clay("#f3d6bd", 0.7);
  const eye = clay("#fff0d2", 0.5);
  const coral = clay("#ff603a", 0.62);
  const gold = clay("#ffb20f", 0.42);

  const figure = new Group();
  figure.add(hat(felt));
  figure.add(ball(skinTone, new Vector3(0, HEAD.y, 0), HEAD.rx, HEAD.ry, HEAD.rz));

  // The back of his head, short enough for the hat to hide from behind, and a little beard.
  figure.add(ball(skinTone, new Vector3(0, -0.28, -0.1), 0.53, 0.43, 0.5));
  figure.add(ball(beard, new Vector3(0, -0.8, 0.28), 0.36, 0.31, 0.26));

  const mouth = moustache(hair);
  figure.add(mouth.left, mouth.right);
  const nose = ball(coral, new Vector3(NOSE.x, NOSE.y, NOSE.z), NOSE.rx, NOSE.ry, NOSE.ry);
  figure.add(nose);

  const eyes = (
    [
      [552, 714, -0.08],
      [695, 694, 0.12],
    ] as const
  ).map(([px, py, tilt]) => {
    const mesh = ball(eye, new Vector3(x(px), y(py), faceDepth(x(px), y(py))), 0.048, 0.077, 0.03);
    mesh.rotation.z = tilt;
    figure.add(mesh);
    return mesh;
  });

  const eyebrow = (points: readonly (readonly [number, number, number])[]) => {
    const knots = points.map(([px, py, r]) => [px, py, faceDepth(x(px), y(py)) + 0.03, r] as const);
    const [px, py, z] = knots[1] ?? [0, 0, 0];
    const part = hinge(sausage(brow, knots), new Vector3(x(px), y(py), z));
    figure.add(part);
    return part;
  };
  const leftBrow = eyebrow([
    [468, 680, 22],
    [520, 664, 27],
    [566, 632, 21],
  ]);
  const rightBrow = eyebrow([
    [672, 588, 21],
    [716, 604, 26],
    [742, 638, 18],
  ]);

  const charm = new Group();
  charm.position.set(x(1092), y(262), 0);
  const ring = new Mesh(new TorusGeometry(0.036, 0.014, 16, 32), gold);
  ring.scale.y = 1.5;
  ring.position.y = -0.045;
  const pendant = star(gold);
  pendant.position.y = -0.08;
  charm.add(ring, pendant);
  figure.add(charm);

  figure.traverse((part) => {
    part.castShadow = true;
    // The brim would shade his eyes and brows until they no longer read at button size.
    part.receiveShadow = !(
      part instanceof Mesh &&
      (part.material === eye || part.material === brow)
    );
  });

  // The star is too small to throw a clean shadow on the brim.
  charm.traverse((part) => {
    part.castShadow = false;
  });

  const browHeights = [leftBrow.position.y, rightBrow.position.y] as const;
  const mouthHeight = mouth.left.position.y;

  return {
    figure,
    charm,
    express(pose) {
      figure.rotation.z = pose.lean;
      figure.scale.set(1 + pose.squash / 2, 1 - pose.squash, 1 + pose.squash / 2);
      // Squash him toward his base, not his middle.
      figure.position.y = pose.hop - 1.2 * pose.squash;
      leftBrow.position.y = browHeights[0] + pose.leftBrowLift;
      leftBrow.rotation.z = pose.leftBrowTilt;
      rightBrow.position.y = browHeights[1] + pose.rightBrowLift;
      rightBrow.rotation.z = pose.rightBrowTilt;
      for (const mesh of eyes) mesh.scale.y = 0.077 * (1 - 0.9 * pose.blink);
      nose.position.set(NOSE.x + pose.noseShift, NOSE.y + pose.noseLift, NOSE.z);
      nose.scale.set(
        NOSE.rx * (1 + pose.noseSquash),
        NOSE.ry * (1 - pose.noseSquash),
        NOSE.ry * (1 + pose.noseSquash),
      );
      for (const part of [mouth.left, mouth.right]) {
        part.position.x = pose.mouthShift;
        part.position.y = mouthHeight + pose.mouthLift;
      }
      mouth.left.rotation.z = -pose.leftCurl;
      mouth.right.rotation.z = pose.rightCurl;
    },
    dispose() {
      figure.traverse((part) => {
        if (part instanceof Mesh && part.geometry instanceof BufferGeometry)
          part.geometry.dispose();
      });
      for (const material of [felt, skinTone, hair, beard, brow, eye, coral, gold])
        material.dispose();
    },
  };
}
