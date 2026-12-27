/**
 * The exploded module: a small line-drawn device that turns slowly in an empty
 * tab. Clicking it pulls its parts apart (and the element grows to fit them);
 * once apart, hovering or tapping a part names it. Loaded on demand, since three.js is big.
 */
import {
  Box3,
  BoxGeometry,
  BufferGeometry,
  Color,
  CylinderGeometry,
  EdgesGeometry,
  ExtrudeGeometry,
  Group,
  InterleavedBufferAttribute,
  MathUtils,
  Matrix4,
  Mesh,
  MeshBasicMaterial,
  type Object3D,
  Path,
  PerspectiveCamera,
  Raycaster,
  Scene,
  Shape,
  Vector2,
  Vector3,
  WebGLRenderer,
} from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { LineMaterial } from "three/examples/jsm/lines/LineMaterial.js";
import { LineSegments2 } from "three/examples/jsm/lines/LineSegments2.js";
import { LineSegmentsGeometry } from "three/examples/jsm/lines/LineSegmentsGeometry.js";

import { boardArt, Pen, PI, TAU, type Art } from "./pen";
import {
  MODULE_THEMES,
  partInfo,
  PLATE_SIZES,
  type ModuleTheme,
  type ModuleThemeKey,
  type PartInfo,
  type PartKey,
} from "./themes";

type Vec3 = readonly [number, number, number];
type Frame = readonly [origin: Vec3, u: Vec3, v: Vec3];

const W = 3;
const D = 2;
const EPS = 0.004;
/** The shared screw axes, as (x, z). */
const HOLES: readonly (readonly [number, number])[] = [
  [-1.2, -0.7],
  [1.2, -0.7],
  [1.2, 0.7],
  [-1.2, 0.7],
];
/** Visible height in scene units, assembled and apart. */
const UNITS_H = { together: 3.74, apart: 10.32 } as const;
/** Width the view needs in scene units, assembled and apart. */
const UNITS_W = { together: 4.6, apart: 9.6 } as const;
/** Pixels per scene unit when there's room: 300 px tall when assembled. */
const MAX_PPU = 300 / UNITS_H.together;
/** Width and height, in scene units, a filling module frames around itself, assembled and apart. */
interface ModuleRoom {
  together: { w: number; h: number };
  apart: { w: number; h: number };
}
const TILT = { min: 0.3, max: 1.32 };
/** Assembled, it takes about a third of the width. */
const FILL_UNITS: ModuleRoom = { together: { w: 10, h: 7 }, apart: { w: 9.6, h: 10.32 } };
const VIEW_Y = { together: 0.69, apart: 1.15 } as const;
/** Where the panel and the plates under it sit when apart, and the gap under a hovered one. */
const SPACING = { y: [3.3, 2.85, 2.5, 2.15], gap: 0.8 } as const;

interface Silhouette {
  w: number;
  h: number;
  r: number;
  t: number;
  inner: { w: number; h: number; r: number } | null;
  /** Every transform applied after the slab was centered. */
  m: Matrix4;
}

/** A rounded slab in XY with its thickness along Z, centered. Rounded corners have no crease, so its outline is drawn per frame. */
class Slab extends ExtrudeGeometry {
  readonly sil: Silhouette;
  private tracking = false;

  constructor({
    w,
    h,
    t,
    r = 0.1,
    holes = [],
    inner = null,
  }: {
    w: number;
    h: number;
    t: number;
    r?: number;
    holes?: readonly (readonly [number, number, number])[];
    inner?: Silhouette["inner"];
  }) {
    const shape = roundedRect(new Shape(), w, h, r);
    for (const [x, y, hr] of holes) {
      const hole = new Path();
      hole.absarc(x, y, hr, 0, TAU, true);
      shape.holes.push(hole);
    }
    if (inner) shape.holes.push(roundedRect(new Path(), inner.w, inner.h, inner.r));
    super(shape, { depth: t, bevelEnabled: false, curveSegments: 12 });
    this.sil = { w, h, r, t, inner, m: new Matrix4() };
    this.translate(0, 0, -t / 2);
    this.tracking = true;
  }

  override applyMatrix4(matrix: Matrix4) {
    if (this.tracking) this.sil.m.premultiply(matrix);
    return super.applyMatrix4(matrix);
  }
}

function roundedRect<T extends Path>(path: T, w: number, h: number, r: number): T {
  const x0 = -w / 2;
  const x1 = w / 2;
  const y0 = -h / 2;
  const y1 = h / 2;
  path.moveTo(x0 + r, y0);
  path.lineTo(x1 - r, y0);
  path.absarc(x1 - r, y0 + r, r, -PI / 2, 0, false);
  path.lineTo(x1, y1 - r);
  path.absarc(x1 - r, y1 - r, r, 0, PI / 2, false);
  path.lineTo(x0 + r, y1);
  path.absarc(x0 + r, y1 - r, r, PI / 2, PI, false);
  path.lineTo(x0, y0 + r);
  path.absarc(x0 + r, y0 + r, r, PI, 1.5 * PI, false);
  return path;
}

/** Lays a slab down; art "up" points to the back (-Z). */
const flat = (slab: Slab) => slab.rotateX(-PI / 2);
const TOP = (y: number): Frame => [
  [0, y + EPS, 0],
  [1, 0, 0],
  [0, 0, -1],
];
const FRONT = (z: number, y = 0, x = 0): Frame => [
  [x, y, z + EPS],
  [1, 0, 0],
  [0, 1, 0],
];
const draw = (art: Art) => {
  const pen = new Pen();
  art(pen);
  return pen;
};
const icon = (art: Art, k: number) => draw((p) => p.at(0, 0, k, art));

const ease = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);
const clamp01 = (x: number) => Math.max(0, Math.min(1, x));
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

interface Part {
  g: Group;
  a: Vector3;
  e: Vector3;
  delay: number;
}

interface Pickable {
  g: Group;
  info: PartInfo;
  /** Which way it moves when hovered. */
  lift: Vector3;
  /** Its resting place inside its parent, for parts that move within one. */
  base: Vector3 | null;
  /** How hovered it is, 0 to 1. */
  h: number;
  fills: Mesh[];
  edges: LineSegments2[];
  arts: LineSegments2[];
}

export interface ExplodedModuleHandle {
  /** Takes the module apart, or puts it back together. */
  toggle: () => void;
  /** Runs a sheen across the module, in its own perspective. */
  shimmer: () => void;
  /** Leaves a snapshot of the drawing and whatever is laid over it in place, fading out. Call while the host is still on the page. */
  leave: () => void;
  dispose: () => void;
}

const LEAVE_MS = 180;
/** How long a shimmer takes to cross the module, and how wide its band is in scene units. */
const SHIMMER = { ms: 1400, width: 1.6, reach: 3.6 } as const;
const DOUBLE_TAP_MS = 300;

/** Where the camera looked from last, so the next tab's module picks up at the same angle. */
const lastDirection = new Vector3(1, 0.78, 1.3).normalize();
/** Whether the last module was left apart, so the next one opens the same way. */
let lastApart = 0;

/** Draws the module into `host` and keeps it running until disposed. Throws when WebGL isn't available. */
export function mountExplodedModule(
  host: HTMLElement,
  variant: ModuleThemeKey | ModuleTheme,
  {
    label = null,
    fill = false,
    room = FILL_UNITS,
    tilt = TILT,
    zoom = fill,
    apart = lastApart === 1,
    idleMotion = false,
    pauseOnBlur = true,
    hoverTogether = false,
    onToggle,
    onPart,
    partLink,
  }: {
    /** Engraved on the top cover, under its icon. */
    label?: string | null;
    /** Fill the host and keep the drawing centered in it; otherwise the host's height follows the drawing. */
    fill?: boolean;
    /** How much of the scene a filling module frames. Less room draws it bigger. */
    room?: ModuleRoom;
    /** How far it can be tipped toward a view from above (min) or from the side (max), in radians from straight down. */
    tilt?: { min: number; max: number };
    /** Let the wheel and pinch zoom a filling module. Off where the page scrolls. */
    zoom?: boolean;
    /** Start apart. Otherwise it starts the way the last module was left. */
    apart?: boolean;
    /** Keep slowly turning and bobbing while idle. Off by default to avoid continuous WebGL redraws when sitting still. */
    idleMotion?: boolean;
    /** Stop idle motion while the window isn't focused. A web page wants it turning from the start. */
    pauseOnBlur?: boolean;
    /** Light up the part under the pointer while it's together too, without naming it or stopping the turn. */
    hoverTogether?: boolean;
    /** Called when the module starts coming apart or going together. */
    onToggle?: (apart: boolean) => void;
    /**
     * A part clicked while apart, by name. Return true if it was handled (the
     * homepage links parts to its sections); otherwise the click toggles.
     */
    onPart?: (name: string) => boolean;
    /** A line under a part's name saying where clicking it goes, if anywhere. */
    partLink?: (name: string) => string | null;
  } = {},
): ExplodedModuleHandle {
  // The window the drawing is in: an undocked panel has its own, with its
  // own frames, size, and visibility.
  const doc = host.ownerDocument;
  const view = doc.defaultView ?? window;
  const theme: ModuleTheme = typeof variant === "string" ? MODULE_THEMES[variant] : variant;
  const spacing = theme.spacing ?? SPACING;
  const reducedMotion = view.matchMedia("(prefers-reduced-motion: reduce)").matches;

  // The drawing buffer is kept so leave() can copy the last frame.
  const renderer = new WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true });
  renderer.setPixelRatio(Math.min(view.devicePixelRatio, 2));
  renderer.setClearColor(0x000000, 0);
  const canvas = renderer.domElement;
  canvas.setAttribute("aria-hidden", "true");
  host.prepend(canvas);

  const tip = doc.createElement("div");
  tip.className = "exploded-tip";
  tip.setAttribute("aria-hidden", "true");
  const tipName = doc.createElement("b");
  const tipLine = doc.createElement("span");
  const tipLink = doc.createElement("i");
  tip.append(tipName, tipLine, tipLink);
  // Fixed to the viewport, outside any scrolled or transformed ancestor.
  doc.body.append(tip);

  const scene = new Scene();
  const camera = new PerspectiveCamera(20, 1, 0.5, 400);
  const controls = new OrbitControls(camera, canvas);
  controls.enableDamping = true;
  controls.enablePan = false;
  controls.enableZoom = false;
  controls.minPolarAngle = tilt.min;
  controls.maxPolarAngle = tilt.max;
  controls.autoRotateSpeed = 0.5;

  /* ---------------- Materials ---------------- */
  const fillMat = new MeshBasicMaterial({
    polygonOffset: true,
    polygonOffsetFactor: 1,
    polygonOffsetUnits: 1,
  });
  const fillHot = new MeshBasicMaterial({
    polygonOffset: true,
    polygonOffsetFactor: 1,
    polygonOffsetUnits: 1,
  });
  const edgeMat = new LineMaterial({ linewidth: 1.5 });
  const artMat = new LineMaterial({ linewidth: 1.15 });
  const guideMat = new LineMaterial({
    linewidth: 1,
    dashed: true,
    dashSize: 0.1,
    gapSize: 0.07,
    transparent: true,
    opacity: 0,
  });
  const edgeDim = new LineMaterial({ linewidth: 1.2 });
  const artDim = new LineMaterial({ linewidth: 1 });
  const edgeHot = new LineMaterial({ linewidth: 2.4 });
  const artHot = new LineMaterial({ linewidth: 1.8 });
  const lineMats = [edgeMat, artMat, guideMat, edgeDim, artDim, edgeHot, artHot];
  // The shimmer: a band across the module in world space, so it follows the
  // drawing's perspective. Every line and face lights up as the band passes.
  const shimmerUniforms = {
    shimmerAt: { value: -99 },
    shimmerDir: { value: new Vector3(1, 0, 0) },
    shimmerWidth: { value: SHIMMER.width },
    shimmerLine: { value: new Color() },
    shimmerFace: { value: new Color() },
  };
  const SHIMMER_PARS = `
    uniform float shimmerAt;
    uniform vec3 shimmerDir;
    uniform float shimmerWidth;
    varying vec3 vShimmerPos;
    float shimmerBand() {
      float d = abs(dot(vShimmerPos, shimmerDir) - shimmerAt) / shimmerWidth;
      return 1.0 - smoothstep(0.0, 1.0, d);
    }
  `;
  function shimmerLines(m: LineMaterial) {
    m.onBeforeCompile = (shader) => {
      Object.assign(shader.uniforms, shimmerUniforms);
      shader.vertexShader = shader.vertexShader
        .replace("void main() {", "varying vec3 vShimmerPos;\nvoid main() {")
        .replace(
          "#include <fog_vertex>",
          "#include <fog_vertex>\nvShimmerPos = (modelMatrix * vec4(position.y < 0.5 ? instanceStart : instanceEnd, 1.0)).xyz;",
        );
      shader.fragmentShader = shader.fragmentShader
        .replace("void main() {", `${SHIMMER_PARS}\nuniform vec3 shimmerLine;\nvoid main() {`)
        .replace(
          "#include <color_fragment>",
          "#include <color_fragment>\ndiffuseColor.rgb = mix(diffuseColor.rgb, shimmerLine, shimmerBand());",
        );
    };
  }
  function shimmerFaces(m: MeshBasicMaterial) {
    m.onBeforeCompile = (shader) => {
      Object.assign(shader.uniforms, shimmerUniforms);
      shader.vertexShader = shader.vertexShader
        .replace("void main() {", "varying vec3 vShimmerPos;\nvoid main() {")
        .replace(
          "#include <project_vertex>",
          "#include <project_vertex>\nvShimmerPos = (modelMatrix * vec4(transformed, 1.0)).xyz;",
        );
      shader.fragmentShader = shader.fragmentShader
        .replace("void main() {", `${SHIMMER_PARS}\nuniform vec3 shimmerFace;\nvoid main() {`)
        .replace(
          "#include <opaque_fragment>",
          "outgoingLight = mix(outgoingLight, shimmerFace, shimmerBand());\n#include <opaque_fragment>",
        );
    };
  }
  for (const m of [edgeMat, artMat, edgeDim, artDim]) shimmerLines(m);
  shimmerFaces(fillMat);
  const MATS = {
    normal: { edge: edgeMat, art: artMat, fill: fillMat },
    dim: { edge: edgeDim, art: artDim, fill: fillMat },
    hot: { edge: edgeHot, art: artHot, fill: fillHot },
  };

  /** The first solid background behind the module, so its faces hide the lines behind them. */
  function backdrop() {
    const probe = new Color();
    for (let el: HTMLElement | null = host; el; el = el.parentElement) {
      const bg = view.getComputedStyle(el).backgroundColor;
      const alpha = /rgba\(.*,\s*([\d.]+)\)/.exec(bg)?.[1];
      if (bg && bg !== "transparent" && (alpha === undefined || Number(alpha) > 0.5)) {
        probe.setStyle(bg);
        return probe;
      }
    }
    return probe.setStyle(cssVar("--bg", "#f6f6f4"));
  }
  const cssVar = (name: string, fallback: string) =>
    view.getComputedStyle(doc.documentElement).getPropertyValue(name).trim() || fallback;

  function applyColors() {
    const bg = backdrop();
    const ink = new Color().setStyle(cssVar("--text", "#1d1d1f"));
    const accent = new Color().setStyle(cssVar("--accent", "#e8552e"));
    fillMat.color.copy(bg);
    host.style.setProperty("--exploded-bg", `#${bg.getHexString()}`);
    for (const m of lineMats) m.color.copy(ink);
    // Parts beside the lit one fade toward the page; on a light page less, or
    // they all but vanish against white.
    const lightPage = bg.getHSL({ h: 0, s: 0, l: 0 }).l > 0.5;
    const dim = ink.clone().lerp(bg, lightPage ? 0.45 : 0.7);
    edgeDim.color.copy(dim);
    artDim.color.copy(dim);
    fillHot.color.copy(bg).lerp(accent, 0.06);
    edgeHot.color.copy(accent);
    artHot.color.copy(accent);
    shimmerUniforms.shimmerLine.value.copy(ink).lerp(accent, 0.2);
    shimmerUniforms.shimmerFace.value.copy(bg).lerp(ink, 0.025);
  }

  /* ---------------- Geometry ---------------- */
  // Keyed by object, so a scene walk finds them without type checks.
  const fills = new Map<Object3D, Mesh>();
  const zones = new Map<Object3D, Mesh>();
  const edgeLines = new Map<Object3D, LineSegments2>();
  const artLines = new Map<Object3D, LineSegments2>();
  const geometries: BufferGeometry[] = [];
  const silhouettes: { line: LineSegments2; mesh: Mesh; sil: Silhouette }[] = [];

  function addSolid(parent: Object3D, geo: BufferGeometry, threshold = 25) {
    const mesh = new Mesh(geo, fillMat);
    fills.set(mesh, mesh);
    geometries.push(geo);
    parent.add(mesh);
    const edges = new EdgesGeometry(geo, threshold);
    const line = new LineSegments2(
      new LineSegmentsGeometry().setPositions(
        Float32Array.from(edges.getAttribute("position").array),
      ),
      edgeMat,
    );
    edges.dispose();
    edgeLines.set(line, line);
    geometries.push(line.geometry);
    parent.add(line);
    if (geo instanceof Slab) {
      const outline = new LineSegments2(
        new LineSegmentsGeometry().setPositions(new Float32Array(geo.sil.inner ? 24 : 12)),
        edgeMat,
      );
      outline.frustumCulled = false;
      edgeLines.set(outline, outline);
      geometries.push(outline.geometry);
      parent.add(outline);
      silhouettes.push({ line: outline, mesh, sil: geo.sil });
    }
  }

  /** Maps 2D art onto a plane: point = origin + u·U + v·V. */
  function addArt(parent: Object3D, pen: Pen, [o, U, V]: Frame, mat: LineMaterial = artMat) {
    const s = pen.segments;
    if (s.length === 0) return;
    const out = new Float32Array((s.length / 2) * 3);
    for (let i = 0, j = 0; i + 1 < s.length; i += 2, j += 3) {
      const u = s[i] ?? 0;
      const v = s[i + 1] ?? 0;
      out[j] = o[0] + u * U[0] + v * V[0];
      out[j + 1] = o[1] + u * U[1] + v * V[1];
      out[j + 2] = o[2] + u * U[2] + v * V[2];
    }
    const line = new LineSegments2(new LineSegmentsGeometry().setPositions(out), mat);
    if (mat === artMat) artLines.set(line, line);
    geometries.push(line.geometry);
    parent.add(line);
  }

  function flatPlate(w: number, h: number, t: number, r: number, art: Pen, holeR = 0.035) {
    const g = new Group();
    addSolid(
      g,
      flat(new Slab({ w, h, t, r, holes: HOLES.map(([x, z]) => [x, -z, holeR] as const) })),
    );
    addArt(g, art, TOP(t / 2));
    return g;
  }

  function screw() {
    const g = new Group();
    addSolid(g, new CylinderGeometry(0.045, 0.045, 0.34, 8).translate(0, 0.17, 0));
    addSolid(g, new CylinderGeometry(0.1, 0.1, 0.09, 6).translate(0, 0.385, 0));
    for (const y of [0.08, 0.15, 0.22])
      addArt(
        g,
        draw((p) => p.circle(0, 0, 0.05, 12)),
        [
          [0, y, 0],
          [1, 0, 0],
          [0, 0, 1],
        ],
      );
    return g;
  }

  function box(parent: Object3D, w: number, h: number, d: number, x = 0, y = 0, z = 0) {
    addSolid(parent, new BoxGeometry(w, h, d).translate(x, y, z));
  }

  /** An invisible box that catches the pointer for a thin plate. */
  function zone(g: Group, w: number, h: number, d: number, y = 0) {
    const mesh = new Mesh(new BoxGeometry(w, h, d).translate(0, y, 0), fillMat);
    mesh.visible = false;
    zones.set(mesh, mesh);
    geometries.push(mesh.geometry);
    g.add(mesh);
    return g;
  }

  const parts: Part[] = [];
  const pickOf = new Map<Object3D, Pickable>();
  const v = (x: number, y: number, z: number) => new Vector3(x, y, z);

  function pick(g: Group, part: PartKey, lift: Vector3, base: Vector3 | null = null) {
    pickOf.set(g, {
      g,
      info: partInfo(theme, part),
      lift,
      base,
      h: 0,
      fills: [],
      edges: [],
      arts: [],
    });
    return g;
  }
  function sub(parent: Group, part: PartKey) {
    const g = new Group();
    parent.add(g);
    return pick(g, part, v(0, 1, 0), g.position.clone());
  }
  function add(g: Group, a: Vector3, e: Vector3, delay: number, part?: PartKey) {
    g.position.copy(a);
    parts.push({ g, a, e, delay });
    if (part) {
      const d = e.clone().sub(a);
      pick(g, part, d.lengthSq() > 0 ? d.normalize() : v(0, 1, 0));
    }
    return g;
  }

  // Housing: the anchor, which never moves.
  const housing = new Group();
  addSolid(
    housing,
    flat(new Slab({ w: W, h: D, t: 0.9, r: 0.22, inner: { w: W - 0.18, h: D - 0.18, r: 0.13 } })),
  );
  addSolid(
    housing,
    flat(new Slab({ w: W - 0.18, h: D - 0.18, t: 0.05, r: 0.13 })).translate(0, -0.42, 0),
  );
  addArt(
    housing,
    draw((p) => {
      boardArt(p, 0.7);
    }),
    TOP(-0.395),
  );
  const core = sub(housing, "core");
  box(core, 0.7, 0.12, 0.7, 0, -0.335, 0);
  addArt(
    core,
    draw((p) => {
      p.rect(0, 0, 0.56, 0.56);
      p.at(0, 0, 0.36, theme.core);
    }),
    TOP(-0.275),
  );
  addSolid(housing, new CylinderGeometry(0.07, 0.07, 0.2, 10).translate(0.95, -0.295, -0.55));
  for (const [x, z] of HOLES) {
    addSolid(housing, new CylinderGeometry(0.11, 0.11, 0.84, 10).translate(x, -0.03, z));
    addArt(
      housing,
      draw((p) => p.circle(0, 0, 0.045, 14)),
      [
        [x, 0.39 + EPS, z],
        [1, 0, 0],
        [0, 0, -1],
      ],
    );
  }
  addArt(
    housing,
    draw((p) => {
      if (theme.front) {
        theme.front(p);
        return;
      }
      p.rrect(-0.6, 0, 1.2, 0.3, 0.05);
      for (let i = -6; i <= 6; i++) p.line(-0.6 + i * 0.06, -0.06, -0.6 + i * 0.06, 0.06);
      p.rrect(0.75, -0.05, 0.8, 0.26, 0.06).rrect(0.75, -0.05, 0.66, 0.12, 0.04);
      p.rect(1.28, -0.05, 0.08, 0.14);
    }),
    FRONT(D / 2),
  );
  const sideStrip = draw((p) => {
    p.rect(0.3, 0, 0.5, 0.14);
    for (let i = -3; i <= 3; i++) p.line(0.3 + i * 0.06, -0.04, 0.3 + i * 0.06, 0.04);
    p.rrect(-0.35, -0.05, 0.14, 0.4, 0.05);
  });
  addArt(housing, sideStrip, [
    [-W / 2 - EPS, 0, 0],
    [0, 0, 1],
    [0, 1, 0],
  ]);
  addArt(housing, sideStrip, [
    [W / 2 + EPS, 0, 0],
    [0, 0, -1],
    [0, 1, 0],
  ]);
  add(housing, v(0, 0.75, 0), v(0, 0.75, 0), 0, "housing");

  // Top cover and its screws.
  const top = new Group();
  addSolid(
    top,
    flat(
      new Slab({
        w: W,
        h: D,
        t: 0.18,
        r: 0.22,
        holes: HOLES.map(([x, z]) => [x, -z, 0.06] as const),
      }),
    ),
  );
  addArt(
    top,
    draw((p) => {
      if (label === null) p.at(0, 0, 0.95, theme.top);
      else {
        // The icon above, the label under it in as few lines as fit between the screws.
        const h = 0.14;
        const lines = Pen.wrap(label, h, 2.2);
        const lead = h * 1.7;
        const iconY = 0.2 + ((lines.length - 1) * lead) / 2;
        p.at(0, iconY, 0.62, theme.top);
        lines.forEach((line, i) => p.text(line, 0, iconY - 0.58 - i * lead, h));
      }
      for (const [x, z] of HOLES) p.circle(x, -z, 0.11, 20);
    }),
    TOP(0.09),
  );
  addArt(
    top,
    draw((p) => {
      for (let i = 0; i < 3; i++) p.line(-0.25, -0.03 + i * 0.03, 0.25, -0.03 + i * 0.03);
    }),
    [
      [W / 2 + EPS, 0, 0.3],
      [0, 0, -1],
      [0, 1, 0],
    ],
  );
  add(top, v(0, 1.29, 0), v(0, 4.0, 0), 0.06, "top");
  const topScrews = new Group();
  for (const [x, z] of HOLES) {
    const s = screw();
    s.position.set(x, 0, z);
    topScrews.add(s);
  }
  add(topScrews, v(0, 1.03, 0), v(0, 4.75, 0), 0, "screws");

  // The panel and the three plates stacked under it.
  const [panelW, panelH] = PLATE_SIZES.panel;
  const [stackW, stackH] = PLATE_SIZES.stack;
  const stack: Group[] = [
    zone(
      add(
        flatPlate(
          panelW,
          panelH,
          0.06,
          0.1,
          draw((p) => {
            theme.panel(p, panelW, panelH);
          }),
        ),
        v(0, 1.11, 0),
        v(0, spacing.y[0], 0),
        0.12,
        "panel",
      ),
      panelW,
      0.5,
      panelH,
      0.05,
    ),
  ];
  const stackKeys = ["stack0", "stack1", "stack2"] as const;
  spacing.y.slice(1).forEach((ey, i) => {
    const plate = theme.stack[i];
    const partKey = stackKeys[i];
    if (!plate || !partKey) return;
    stack.push(
      zone(
        add(
          flatPlate(
            stackW,
            stackH,
            0.05,
            0.1,
            draw((p) => {
              plate(p, stackW, stackH);
            }),
          ),
          v(0, 1.02 - i * 0.08, 0),
          v(0, ey, 0),
          0.16 + i * 0.04,
          partKey,
        ),
        stackW,
        0.35,
        stackH,
      ),
    );
  });

  // Side braces, clips, and side screws.
  for (const side of [-1, 1]) {
    const brace = new Group();
    const body = new Group();
    brace.add(body);
    body.rotation.y = side < 0 ? -PI / 2 : PI / 2;
    // u maps to +z on the left and -z on the right; screws sit at (z=-0.45, y=+0.2) and (z=0.45, y=-0.2).
    const holes = (
      [
        [-0.45, 0.2],
        [0.45, -0.2],
      ] as const
    ).map(([z, y]) => [side < 0 ? z : -z, y, 0.04] as const);
    addSolid(body, new Slab({ w: 1.3, h: 0.72, t: 0.08, r: 0.1, holes }));
    addArt(
      body,
      draw((p) => {
        p.at(0, 0, 0.75, theme.brace);
        for (const [x, y] of holes) p.circle(x, y, 0.07, 16);
      }),
      [
        [0, 0, 0.04 + EPS],
        [1, 0, 0],
        [0, 1, 0],
      ],
    );
    add(brace, v(side * (W / 2 + 0.04), 0.75, 0), v(side * 3.3, 0.75, 0), 0.08, "brace");

    const clip = new Group();
    const clipShape = new Shape(
      (
        [
          [0, 0],
          [0.25, 0],
          [0.25, 0.08],
          [0.08, 0.08],
          [0.08, 0.72],
          [0.25, 0.72],
          [0.25, 0.8],
          [0, 0.8],
        ] as const
      ).map(([x, y]) => new Vector2(x, y)),
    );
    const clipGeo = new ExtrudeGeometry(clipShape, { depth: 1.0, bevelEnabled: false }).translate(
      -0.125,
      -0.4,
      -0.5,
    );
    if (side > 0) clipGeo.rotateY(PI);
    addSolid(clip, clipGeo);
    add(clip, v(side * (W / 2 - 0.2), 0.75, 0), v(side * 2.35, 0.75, 0), 0.16, "clip");

    const sideScrews = new Group();
    for (const [z, y] of [
      [-0.45, 0.2],
      [0.45, -0.2],
    ] as const) {
      const s = screw();
      s.rotation.z = side < 0 ? PI / 2 : -PI / 2;
      s.position.set(0, y, z);
      sideScrews.add(s);
    }
    add(sideScrews, v(side * 1.24, 0.75, 0), v(side * 3.9, 0.75, 0), 0, "screws");
  }

  // Front plate.
  const [portW, portH] = PLATE_SIZES.port;
  const port = new Group();
  addSolid(port, new Slab({ w: portW, h: portH, t: 0.1, r: 0.08 }));
  addArt(
    port,
    draw((p) => {
      theme.port(p, portW, portH);
    }),
    FRONT(0.05),
  );
  add(port, v(-0.6, 0.75, D / 2 + 0.05), v(-0.6, 0.75, 2.9), 0.1, "port");

  // Node cubes.
  const nodes = new Group();
  const cubeKeys = ["cube0", "cube1", "cube2"] as const;
  theme.nodes.forEach((art, i) => {
    const x = -0.42 + i * 0.42;
    const s = 0.34;
    const c = sub(nodes, cubeKeys[i] ?? "cube0");
    box(c, s, s, s, x);
    addArt(c, icon(art, 0.62 * s), [
      [x, 0, s / 2 + EPS],
      [1, 0, 0],
      [0, 1, 0],
    ]);
    addArt(
      c,
      draw((p) => p.rect(0, 0, s * 0.7, s * 0.7)),
      [
        [x, s / 2 + EPS, 0],
        [1, 0, 0],
        [0, 0, -1],
      ],
    );
  });
  add(nodes, v(0.8, 0.55, 0.4), v(1.9, 1.6, 2.6), 0.2);

  // Logic board.
  const board = new Group();
  addSolid(
    board,
    flat(
      new Slab({
        w: 2.7,
        h: 1.65,
        t: 0.06,
        r: 0.06,
        holes: HOLES.map(([x, z]) => [x, -z, 0.05] as const),
      }),
    ),
  );
  addArt(
    board,
    draw((p) => {
      if (theme.board) theme.board(p);
      else boardArt(p, 0.6);
    }),
    TOP(0.03),
  );
  box(board, 0.6, 0.08, 0.6, 0, 0.07, 0);
  addArt(
    board,
    draw((p) => {
      p.rect(0, 0, 0.46, 0.46);
      p.circle(-0.17, 0.17, 0.03, 10);
    }),
    TOP(0.11),
  );
  box(board, 0.22, 0.06, 0.12, -0.95, 0.06, -0.55);
  box(board, 0.18, 0.06, 0.1, 0.95, 0.06, 0.58);
  add(board, v(0, 0.25, 0), v(0, -0.85, 0), 0.14, "board");

  // Cartridges.
  const carts = new Group();
  const cartKeys = ["cart0", "cart1", "cart2"] as const;
  theme.carts.forEach((art, i) => {
    const x = -0.8 + i * 0.8;
    const c = sub(carts, cartKeys[i] ?? "cart0");
    box(c, 0.68, 0.24, 0.5, x);
    addArt(c, icon(art, 0.42), [
      [x, 0.12 + EPS, 0],
      [1, 0, 0],
      [0, 0, -1],
    ]);
    box(c, 0.46, 0.1, 0.1, x, -0.06, 0.3);
    addArt(
      c,
      draw((p) => {
        for (let k = -5; k <= 5; k++) p.line(k * 0.035, -0.035, k * 0.035, 0.035);
      }),
      [
        [x, -0.06, 0.35 + EPS],
        [1, 0, 0],
        [0, 1, 0],
      ],
    );
  });
  add(carts, v(0, 0.13, 0), v(0, -1.8, 0.1), 0.22);

  // Bottom cover.
  const bottom = new Group();
  addSolid(
    bottom,
    flat(new Slab({ w: W, h: D, t: 0.3, r: 0.22, inner: { w: W - 0.16, h: D - 0.16, r: 0.14 } })),
  );
  addSolid(bottom, flat(new Slab({ w: W, h: D, t: 0.05, r: 0.22 })).translate(0, -0.125, 0));
  for (const [x, z] of HOLES) {
    addSolid(bottom, new CylinderGeometry(0.06, 0.06, 0.45, 8).translate(x, 0.125, z));
    addArt(
      bottom,
      draw((p) => p.circle(0, 0, 0.025, 10)),
      [
        [x, 0.35 + EPS, z],
        [1, 0, 0],
        [0, 0, -1],
      ],
    );
  }
  addArt(
    bottom,
    draw((p) => {
      for (let i = 0; i < 3; i++) p.line(-0.25, -0.04 + i * 0.04, 0.25, -0.04 + i * 0.04);
    }),
    [
      [W / 2 + EPS, 0, 0.3],
      [0, 0, -1],
      [0, 1, 0],
    ],
  );
  add(bottom, v(0, 0.15, 0), v(0, -2.85, 0), 0.1, "bottom");

  // Assembly guides: dashed, only while apart.
  const guidePoints: number[] = [];
  for (const [x, z] of HOLES) guidePoints.push(x, -3.0, z, x, 5.3, z);
  for (const [z, y] of [
    [-0.45, 0.95],
    [0.45, 0.55],
  ] as const)
    guidePoints.push(-4.4, y, z, 4.4, y, z);
  for (const x of [-1.2, 0.0]) guidePoints.push(x, 0.75, D / 2, x, 0.75, 3.2);
  const guides = new LineSegments2(new LineSegmentsGeometry().setPositions(guidePoints), guideMat);
  guides.computeLineDistances();

  const root = new Group();
  for (const part of parts) root.add(part.g);
  root.add(guides);
  scene.add(root);

  // Each pickable owns its lines and faces, apart from nested pickables.
  const picks = [...pickOf.values()];
  function collect(o: Object3D, into: Pickable) {
    for (const child of o.children) {
      if (pickOf.has(child)) continue;
      const fill = fills.get(child);
      const edge = edgeLines.get(child);
      const art = artLines.get(child);
      if (fill) into.fills.push(fill);
      if (edge) into.edges.push(edge);
      if (art) into.arts.push(art);
      collect(child, into);
    }
  }
  for (const pk of picks) collect(pk.g, pk);
  const faceMeshes = [...fills.values()];
  const hitMeshes = [...faceMeshes, ...zones.values()];
  const stackPicks = stack.flatMap((g) => {
    const pk = pickOf.get(g);
    return pk ? [pk] : [];
  });

  /* ---------------- Silhouettes ---------------- */
  const _M = new Matrix4();
  const _view = new Vector3();
  const _d = new Vector3();
  const _p = new Vector3();
  function updateSilhouettes() {
    for (const { line, mesh, sil } of silhouettes) {
      _view
        .set(0, 0, 0)
        .applyMatrix4(sil.m)
        .applyMatrix4(mesh.matrixWorld)
        .sub(camera.position)
        .normalize();
      _M.multiplyMatrices(mesh.matrixWorld, sil.m).invert();
      _d.copy(_view).transformDirection(_M); // the view direction in the slab's own frame
      const start = line.geometry.getAttribute("instanceStart");
      if (!(start instanceof InterleavedBufferAttribute)) continue;
      const arr = start.data.array;
      let k = 0;
      const put = (x: number, y: number) => {
        for (const z of [-sil.t / 2, sil.t / 2]) {
          _p.set(x, y, z).applyMatrix4(sil.m);
          arr[k++] = _p.x;
          arr[k++] = _p.y;
          arr[k++] = _p.z;
        }
      };
      const base = Math.atan2(_d.y, _d.x) + PI / 2; // the wall normal across the view
      for (const a of [base, base + PI]) {
        const th = ((((a + PI / 2) % TAU) + TAU) % TAU) - PI / 2;
        const q = Math.min(3, Math.floor((th + PI / 2) / (PI / 2)));
        const sx = q <= 1 ? 1 : -1;
        const sy = q === 1 || q === 2 ? 1 : -1;
        const c = Math.cos(th);
        const n = Math.sin(th);
        put(sx * (sil.w / 2 - sil.r) + sil.r * c, sy * (sil.h / 2 - sil.r) + sil.r * n);
        if (sil.inner) {
          const inner = sil.inner;
          put(
            sx * (inner.w / 2 - inner.r) + inner.r * c,
            sy * (inner.h / 2 - inner.r) + inner.r * n,
          );
        }
      }
      start.data.needsUpdate = true;
    }
  }

  /* ---------------- Interaction ---------------- */
  let prog = apart ? 1 : 0;
  let target = prog;
  const bounds = new Box3();
  const corner = new Vector3();
  function overModel(event: { clientX: number; clientY: number }) {
    const r = canvas.getBoundingClientRect();
    const x = event.clientX - r.left;
    const y = event.clientY - r.top;
    bounds.makeEmpty();
    for (const part of parts) bounds.expandByObject(part.g);
    let x0 = Infinity;
    let y0 = Infinity;
    let x1 = -Infinity;
    let y1 = -Infinity;
    for (let i = 0; i < 8; i++) {
      corner
        .set(
          i & 1 ? bounds.max.x : bounds.min.x,
          i & 2 ? bounds.max.y : bounds.min.y,
          i & 4 ? bounds.max.z : bounds.min.z,
        )
        .project(camera);
      const sx = ((corner.x + 1) / 2) * r.width;
      const sy = ((1 - corner.y) / 2) * r.height;
      x0 = Math.min(x0, sx);
      x1 = Math.max(x1, sx);
      y0 = Math.min(y0, sy);
      y1 = Math.max(y1, sy);
    }
    const pad = 12;
    return x > x0 - pad && x < x1 + pad && y > y0 - pad && y < y1 + pad;
  }

  let down: [number, number] | null = null;
  const pointer = { x: 0, y: 0, nx: 0, ny: 0, inside: false };
  function toggle() {
    target = target ? 0 : 1;
    lastApart = target;
    pinned = null;
    onToggle?.(target === 1);
    requestFrame();
  }
  // There's no hover on a touchscreen, so a tap names a part and keeps it named.
  // A double tap puts the module together; a tap on it then takes it apart.
  let pinned: Pickable | null = null;
  let lastTap: { x: number; y: number; at: number } | null = null;
  function tap(event: PointerEvent) {
    const { clientX: x, clientY: y, timeStamp: at } = event;
    if (target === 0) {
      if (!overModel(event)) return;
      const part = hoverTogether ? partNear(x, y) : null;
      toggle();
      // The part tapped stays lit while it comes apart, then it's named.
      if (part) {
        pinned = part;
        dockTip(true);
      }
      return;
    }
    if (lastTap && at - lastTap.at < DOUBLE_TAP_MS && near(event, lastTap.x, lastTap.y, 30)) {
      lastTap = null;
      if (overModel(event)) toggle();
      return;
    }
    lastTap = { x, y, at };
    const part = prog < 0.97 ? null : partNear(x, y);
    // Tapping the named part again goes where it links, like a click.
    if (part !== null && part === pinned && follow(part)) return;
    pinned = part;
    if (pinned) dockTip(true);
    requestFrame();
  }
  /** Goes where a named part links. If it went, the part is let go and the tip undocked. */
  function follow(part: Pickable) {
    if (onPart?.(part.info[0]) !== true) return false;
    pinned = null;
    lastTap = null;
    dockTip(false);
    requestFrame();
    return true;
  }
  // Docked under the drawing, the tip's link line can be tapped too.
  const onTipLink = (event: MouseEvent) => {
    event.stopPropagation();
    const part = pinned ?? hot;
    if (part) follow(part);
  };
  tipLink.addEventListener("click", onTipLink);
  const near = (event: PointerEvent, x: number, y: number, distance: number) =>
    Math.hypot(event.clientX - x, event.clientY - y) < distance;

  // The part pressed while apart. A press stops the hover, so it's kept here.
  let pressed: Pickable | null = null;
  const onDown = (event: PointerEvent) => {
    // A second finger means a gesture, not a tap.
    down = event.isPrimary ? [event.clientX, event.clientY] : null;
    pressed = prog >= 0.97 ? hot : null;
    if (hot !== null && !pinned) requestFrame();
  };
  const onUp = (event: PointerEvent) => {
    const touch = event.pointerType === "touch";
    if (down && near(event, down[0], down[1], touch ? 10 : 4)) {
      if (touch) tap(event);
      else if (overModel(event)) {
        if (pressed !== null && onPart?.(pressed.info[0]) === true) {
          down = null;
          pressed = null;
          return;
        }
        // The part clicked together stays lit while it comes apart, then it's named.
        const part = lightsTogether() ? hot : null;
        toggle();
        held = part;
        heldAt = [event.clientX, event.clientY];
      }
    }
    down = null;
    if (pointer.inside && (named() || lightsTogether() || hot !== null || held !== null))
      requestFrame();
  };
  // The browser took the touch over, to scroll the page.
  const onCancel = () => {
    down = null;
    if (pointer.inside && (named() || lightsTogether() || hot !== null || held !== null))
      requestFrame();
  };
  const onMove = (event: PointerEvent) => {
    if (event.pointerType === "touch") return;
    const hadPinned = pinned !== null;
    pinned = null;
    dockTip(false);
    const r = canvas.getBoundingClientRect();
    pointer.x = event.clientX;
    pointer.y = event.clientY;
    pointer.nx = ((event.clientX - r.left) / r.width) * 2 - 1;
    pointer.ny = -((event.clientY - r.top) / r.height) * 2 + 1;
    pointer.inside = true;
    if (!down) setCursor();
    if (hadPinned || hot !== null || held !== null || (!down && (named() || lightsTogether())))
      requestFrame();
  };
  /** A click anywhere over the model toggles it, together or apart, so the cursor says so. */
  function setCursor() {
    canvas.style.cursor = overModel({ clientX: pointer.x, clientY: pointer.y })
      ? "pointer"
      : "grab";
  }
  const onLeave = () => {
    pointer.inside = false;
    if (hot !== null || held !== null) requestFrame();
  };
  canvas.addEventListener("pointerdown", onDown);
  canvas.addEventListener("pointerup", onUp);
  canvas.addEventListener("pointercancel", onCancel);
  canvas.addEventListener("pointermove", onMove);
  canvas.addEventListener("pointerleave", onLeave);

  // Wheel and trackpad pinch (a wheel event with ctrlKey) zoom the drawing, not the element.
  let userZoom = 1;
  const onWheel = (event: WheelEvent) => {
    if (!fill || !zoom) return;
    event.preventDefault();
    const rate = event.ctrlKey ? 0.01 : 0.0015;
    const nextZoom = Math.min(3, Math.max(0.6, userZoom * Math.exp(-event.deltaY * rate)));
    if (nextZoom !== userZoom) {
      userZoom = nextZoom;
      requestFrame();
    }
  };
  canvas.addEventListener("wheel", onWheel, { passive: false });

  let resumeTimer = 0;
  let autoTurn = idleMotion && !reducedMotion;
  controls.addEventListener("start", () => {
    autoTurn = false;
    view.clearTimeout(resumeTimer);
  });
  controls.addEventListener("end", () => {
    if (!idleMotion || reducedMotion) return;
    resumeTimer = view.setTimeout(() => {
      autoTurn = true;
      requestFrame();
    }, 2500);
  });
  controls.addEventListener("change", () => {
    if (!inFrame) requestFrame();
  });

  const ray = new Raycaster();
  let hot: Pickable | null = null;
  let hotSince = 0;
  let wasNaming = false;
  /** Apart, a part under the pointer is named. Together, it only lights up. */
  const named = () => prog >= 0.97;
  const lightsTogether = () => hoverTogether && target === 0 && prog <= 0.03;
  /** A part clicked while together. It stays lit until the pointer moves away from where it clicked. */
  let held: Pickable | null = null;
  let heldAt: [number, number] = [0, 0];
  function pickAt() {
    if (pinned) return pinned;
    if (held && target === 0) held = null;
    if (held && Math.hypot(pointer.x - heldAt[0], pointer.y - heldAt[1]) < 24) return held;
    held = null;
    // A part pressed while apart stays lit through the press, so it doesn't dip.
    if (down && pressed !== null && named()) return pressed;
    if (!pointer.inside || down || !(named() || lightsTogether())) return null;
    return partAt(pointer.nx, pointer.ny);
  }
  function partAt(nx: number, ny: number) {
    ray.setFromCamera(new Vector2(nx, ny), camera);
    // Together, only what's drawn: the zones that catch thin plates apart sit inside the box.
    const hit = ray.intersectObjects(named() ? hitMeshes : faceMeshes, false)[0];
    for (let o: Object3D | null = hit?.object ?? null; o; o = o.parent) {
      const pk = pickOf.get(o);
      if (pk) return pk;
    }
    return null;
  }
  /** The part under a fingertip as drawn, or the closest one within reach of it. */
  function partNear(x: number, y: number) {
    const r = canvas.getBoundingClientRect();
    for (const reach of [0, 6, 12, 18])
      for (let i = 0; i < (reach === 0 ? 1 : 8); i++) {
        const a = (i / 8) * TAU;
        const px = x + Math.cos(a) * reach - r.left;
        const py = y + Math.sin(a) * reach - r.top;
        const part = partAt((px / r.width) * 2 - 1, 1 - (py / r.height) * 2);
        if (part) return part;
      }
    return null;
  }
  /** Docked, the label sits under the drawing, clear of the finger, and scrolls with it. Otherwise it follows the pointer. */
  let docked = false;
  function dockTip(dock: boolean) {
    if (dock === docked) return;
    docked = dock;
    tip.classList.toggle("docked", dock);
    Object.assign(
      tip.style,
      dock
        ? {
            position: "absolute",
            inset: "auto auto 0 50%",
            width: "max-content",
            maxWidth: "100%",
            transform: "translateX(-50%)",
          }
        : { position: "", inset: "", width: "", maxWidth: "", transform: "" },
    );
    (dock ? host : doc.body).append(tip);
  }
  function setHot(next: Pickable | null, now: number) {
    if (next === hot) return;
    hot = next;
    hotSince = now;
    for (const pk of picks) {
      const m = MATS[!hot ? "normal" : pk === hot ? "hot" : "dim"];
      for (const o of pk.fills) o.material = m.fill;
      for (const o of pk.edges) o.material = m.edge;
      for (const o of pk.arts) o.material = m.art;
    }
    if (hot) {
      tipName.textContent = hot.info[0];
      if (docked) tipLine.textContent = hot.info[1];
      tipLink.textContent = partLink?.(hot.info[0]) ?? "";
    }
  }

  /* ---------------- Framing and the frame loop ---------------- */
  camera.position
    .copy(lastDirection.clone().multiplyScalar(30))
    .add(new Vector3(0, VIEW_Y.together, 0));
  controls.target.set(0, VIEW_Y.together, 0);
  const _off = new Vector3();
  const _prevCam = new Vector3();
  const size = new Vector2();

  function setSize(w: number, h: number) {
    renderer.getSize(size);
    if (size.x === w && size.y === h) return;
    renderer.setSize(w, h);
    for (const m of lineMats) m.resolution.set(w, h);
  }

  let last = view.performance.now();
  let raf = 0;
  let inFrame = false;
  let tipBlinkTimer = 0;
  let visible = true;
  let focused = !pauseOnBlur || doc.hasFocus();
  let needsFrame = true;
  let lastAspect = 0;
  let lastPpu = "";
  let lastProgress = "";
  let shimmerStart: number | null = null;

  function clearTipBlink() {
    if (tipBlinkTimer !== 0) {
      view.clearTimeout(tipBlinkTimer);
      tipBlinkTimer = 0;
    }
  }
  /** Blinks the tooltip cursor in the DOM once typing finishes so hovering still doesn't drive WebGL. */
  function scheduleTipBlink(now: number) {
    clearTipBlink();
    if (!hot || !named() || docked || !visible || doc.hidden || !focused) return;
    const delay = Math.max(16, 500 - (now % 500));
    tipBlinkTimer = view.setTimeout(() => {
      tipBlinkTimer = 0;
      if (!hot || !named() || docked || !visible || doc.hidden || !focused || raf !== 0) return;
      const tickNow = view.performance.now();
      tipLine.textContent = hot.info[1] + (Math.floor(tickNow / 500) % 2 ? "▌" : "\u00a0");
      scheduleTipBlink(tickNow);
    }, delay);
  }
  function idleActive() {
    return idleMotion && !reducedMotion && focused && ((autoTurn && !wasNaming) || prog < 1);
  }
  function stopLoop() {
    if (raf !== 0) {
      view.cancelAnimationFrame(raf);
      raf = 0;
    }
    clearTipBlink();
  }

  function frame(now: number) {
    raf = 0;
    inFrame = true;
    needsFrame = false;
    clearTipBlink();
    try {
      // After a slow frame, `now` can be earlier than `last`. Never step backwards.
      const dt = Math.max(0, Math.min(0.05, (now - last) / 1000));
      last = now;
      const step = reducedMotion ? 1 : dt / 0.85;
      const moving = prog !== target;
      prog = target > prog ? Math.min(target, prog + step) : Math.max(target, prog - step);
      const exploding = prog !== target;

      for (const p of parts) {
        const k = ease(clamp01((prog * 1.25 - p.delay) / 1.0));
        p.g.position.lerpVectors(p.a, p.e, k);
      }
      // Pick against the resting layout, so a part sliding away never changes what's under the pointer.
      for (const pk of picks) if (pk.base) pk.g.position.copy(pk.base);
      root.updateMatrixWorld(true);
      setHot(pickAt(), now);
      // The model changed size under a still pointer.
      if (moving && prog === target && pointer.inside && !down) setCursor();
      const naming = hot !== null && named();
      // A part held through coming apart starts typing its name once it's named.
      if (naming && !wasNaming) hotSince = now;
      wasNaming = naming;
      tip.classList.toggle("on", naming);
      let hoverMoving = false;
      for (const pk of picks) {
        const goal = pk === hot && naming ? 1 : 0;
        if (pk.h === goal) continue;
        if (reducedMotion) {
          pk.h = goal;
        } else {
          pk.h += (goal - pk.h) * Math.min(1, dt * 12);
          if (Math.abs(goal - pk.h) < 0.001) pk.h = goal;
          else hoverMoving = true;
        }
      }
      // The hovered plate and everything under it slide down, opening a gap above it.
      let open = 0;
      for (const pk of stackPicks) {
        open += pk.h;
        pk.g.position.y -= spacing.gap * open;
      }
      for (const pk of picks) {
        if (stackPicks.includes(pk)) continue;
        if (pk.base) pk.g.position.copy(pk.base).addScaledVector(pk.lift, 0.12 * pk.h);
        else pk.g.position.addScaledVector(pk.lift, 0.18 * pk.h);
      }
      let typing = false;
      if (hot && naming && !docked) {
        const line = hot.info[1];
        const n = Math.floor((now - hotSince) / 24);
        typing = n < line.length;
        tipLine.textContent =
          line.slice(0, n) + (typing || Math.floor(now / 500) % 2 ? "▌" : "\u00a0");
        const tw = tip.offsetWidth;
        const th = tip.offsetHeight;
        const tx = pointer.x + 18 + tw > view.innerWidth - 8 ? pointer.x - 18 - tw : pointer.x + 18;
        const ty = Math.min(pointer.y + 18, view.innerHeight - th - 8);
        tip.style.transform = `translate(${String(tx)}px, ${String(ty)}px)`;
      }
      controls.autoRotate = autoTurn && focused && !naming;
      const ge = ease(clamp01((prog - 0.55) / 0.45));
      guideMat.opacity = ge * 0.45;
      guides.visible = ge > 0.01;

      // Grow the element as the parts fly apart, shrinking the drawing only when it's narrow.
      const fe = ease(prog);
      const width = Math.max(1, host.clientWidth);
      const needH = lerp(UNITS_H.together, UNITS_H.apart, fe);
      const needW = lerp(UNITS_W.together, UNITS_W.apart, fe);
      let height: number;
      let unitsH: number;
      if (fill) {
        height = Math.max(1, host.clientHeight);
        const fillW = lerp(room.together.w, room.apart.w, fe);
        const fillH = lerp(room.together.h, room.apart.h, fe);
        unitsH = height / Math.min(width / fillW, height / fillH);
      } else {
        height = Math.round(needH * Math.min(MAX_PPU, width / needW));
        unitsH = needH;
        if (host.style.height !== `${String(height)}px`) host.style.height = `${String(height)}px`;
      }
      setSize(width, height);
      const aspect = width / height;
      if (aspect !== lastAspect) {
        lastAspect = aspect;
        camera.aspect = aspect;
        camera.updateProjectionMatrix();
      }
      const ty = lerp(VIEW_Y.together, VIEW_Y.apart, fe);
      const dy = ty - controls.target.y;
      controls.target.y = ty;
      camera.position.y += dy;
      const dist = unitsH / 2 / Math.tan(MathUtils.degToRad(camera.fov / 2)) / userZoom;
      _off.copy(camera.position).sub(controls.target).setLength(dist);
      camera.position.copy(controls.target).add(_off);
      // For anything laid over the drawing: pixels per scene unit, and how far apart it is.
      const nextPpu = ((height / unitsH) * userZoom).toFixed(2);
      if (nextPpu !== lastPpu) {
        lastPpu = nextPpu;
        host.style.setProperty("--exploded-ppu", nextPpu);
      }
      const nextProgress = fe.toFixed(4);
      if (nextProgress !== lastProgress) {
        lastProgress = nextProgress;
        host.style.setProperty("--exploded-progress", nextProgress);
      }
      root.position.y = idleMotion && !reducedMotion ? Math.sin(now / 900) * 0.03 * (1 - fe) : 0;
      // The band crosses from one side to the other.
      const st = shimmerStart === null ? 1 : clamp01((now - shimmerStart) / SHIMMER.ms);
      shimmerUniforms.shimmerAt.value =
        st < 1 ? lerp(-SHIMMER.reach, SHIMMER.reach, ease(st)) : -99;
      if (st >= 1) shimmerStart = null;
      _prevCam.copy(camera.position);
      controls.update();
      const cameraMoving = _prevCam.distanceToSquared(camera.position) > 1e-6;
      lastDirection.subVectors(camera.position, controls.target).normalize();
      scene.updateMatrixWorld();
      updateSilhouettes();
      renderer.render(scene, camera);
      // Keep animating while a transition, damping tail, hover, typewriter, or shimmer is active.
      if (exploding || hoverMoving || typing || cameraMoving || shimmerStart !== null) {
        needsFrame = true;
      }
      schedule();
      if (raf === 0 && hot && naming && !docked && !typing) scheduleTipBlink(now);
    } finally {
      inFrame = false;
    }
  }

  function schedule() {
    if (raf !== 0 || !visible || doc.hidden) return;
    if (!needsFrame && !idleActive()) return;
    if (!inFrame) last = view.performance.now();
    raf = view.requestAnimationFrame(frame);
  }
  function requestFrame() {
    needsFrame = true;
    schedule();
  }
  const onVisibility = () => {
    if (doc.hidden) {
      stopLoop();
      return;
    }
    schedule();
    if (raf === 0 && hot && named() && !docked) scheduleTipBlink(view.performance.now());
  };
  const onFocus = () => {
    focused = true;
    schedule();
    if (raf === 0 && hot && named() && !docked) scheduleTipBlink(view.performance.now());
  };
  const onBlur = () => {
    if (!pauseOnBlur) return;
    focused = false;
    clearTipBlink();
    if (raf !== 0 && !needsFrame) {
      view.cancelAnimationFrame(raf);
      raf = 0;
    }
  };
  doc.addEventListener("visibilitychange", onVisibility);
  view.addEventListener("focus", onFocus);
  view.addEventListener("blur", onBlur);
  const seen = new view.IntersectionObserver((entries) => {
    visible = entries.some((entry) => entry.isIntersecting);
    if (visible) requestFrame();
    else stopLoop();
  });
  seen.observe(host);
  const resized = new view.ResizeObserver(requestFrame);
  resized.observe(host);

  const themeWatch = new view.MutationObserver(() => {
    applyColors();
    requestFrame();
  });
  themeWatch.observe(doc.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme", "data-vision", "class"],
  });

  applyColors();
  requestFrame();

  return {
    toggle,
    shimmer() {
      if (reducedMotion) return;
      // Across the view, left to right, tipped a little, in the module's own space.
      camera.updateMatrixWorld();
      const right = new Vector3().setFromMatrixColumn(camera.matrixWorld, 0);
      const up = new Vector3().setFromMatrixColumn(camera.matrixWorld, 1);
      shimmerUniforms.shimmerDir.value.copy(right).addScaledVector(up, -0.35).normalize();
      shimmerStart = view.performance.now();
      requestFrame();
    },
    leave() {
      if (reducedMotion || !host.isConnected) return;
      const r = host.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return;
      const ghost = doc.createElement("div");
      ghost.className = "exploded-ghost";
      ghost.setAttribute("aria-hidden", "true");
      Object.assign(ghost.style, {
        left: `${String(r.left)}px`,
        top: `${String(r.top)}px`,
        width: `${String(r.width)}px`,
        height: `${String(r.height)}px`,
      });
      for (const name of ["--exploded-bg", "--exploded-ppu", "--exploded-progress"])
        ghost.style.setProperty(name, host.style.getPropertyValue(name));
      const snapshot = doc.createElement("canvas");
      snapshot.width = canvas.width;
      snapshot.height = canvas.height;
      snapshot.getContext("2d")?.drawImage(canvas, 0, 0);
      ghost.append(snapshot);
      const overlay = host.querySelector(".exploded-overlay");
      if (overlay) ghost.append(overlay.cloneNode(true));
      doc.body.append(ghost);
      view.setTimeout(() => {
        ghost.remove();
      }, LEAVE_MS + 60);
    },
    dispose() {
      stopLoop();
      visible = false;
      view.clearTimeout(resumeTimer);
      seen.disconnect();
      resized.disconnect();
      themeWatch.disconnect();
      doc.removeEventListener("visibilitychange", onVisibility);
      view.removeEventListener("focus", onFocus);
      view.removeEventListener("blur", onBlur);
      canvas.removeEventListener("pointerdown", onDown);
      canvas.removeEventListener("pointerup", onUp);
      canvas.removeEventListener("pointercancel", onCancel);
      canvas.removeEventListener("pointermove", onMove);
      canvas.removeEventListener("pointerleave", onLeave);
      canvas.removeEventListener("wheel", onWheel);
      tipLink.removeEventListener("click", onTipLink);
      controls.dispose();
      for (const geo of [...geometries, guides.geometry]) geo.dispose();
      for (const m of [fillMat, fillHot, ...lineMats]) m.dispose();
      renderer.dispose();
      renderer.forceContextLoss();
      canvas.remove();
      tip.remove();
      host.style.height = "";
      for (const name of ["--exploded-bg", "--exploded-ppu", "--exploded-progress"])
        host.style.removeProperty(name);
    },
  };
}
