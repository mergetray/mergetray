/**
 * Flat line art for the exploded module's plates and icons, drawn as segment
 * pairs in a 2D frame (y up) that the scene maps onto each part's faces.
 */

export const PI = Math.PI;
export const TAU = PI * 2;

type Point = readonly [number, number];
/** Art that fits a unit box, about [-0.5, 0.5] on each axis. */
export type Art = (pen: Pen) => void;
/** Art for a whole plate of the given width and height. */
export type Plate = (pen: Pen, w: number, h: number) => void;

/**
 * A single-stroke capital font for engraving labels, in cap heights: each glyph
 * is 0.6 wide and 1 tall, as polylines.
 */
const GLYPH_W = 0.6;
const ADVANCE = 0.9;
const O_SHAPE: Point[] = [
  [0.15, 0],
  [0.45, 0],
  [0.6, 0.18],
  [0.6, 0.82],
  [0.45, 1],
  [0.15, 1],
  [0, 0.82],
  [0, 0.18],
  [0.15, 0],
];
const C_SHAPE: Point[] = [
  [0.6, 0.85],
  [0.45, 1],
  [0.15, 1],
  [0, 0.82],
  [0, 0.18],
  [0.15, 0],
  [0.45, 0],
  [0.6, 0.15],
];
const P_SHAPE: Point[] = [
  [0, 0],
  [0, 1],
  [0.45, 1],
  [0.6, 0.85],
  [0.6, 0.6],
  [0.45, 0.45],
  [0, 0.45],
];
const GLYPHS: Readonly<Record<string, readonly (readonly Point[])[]>> = {
  A: [
    [
      [0, 0],
      [0.3, 1],
      [0.6, 0],
    ],
    [
      [0.12, 0.4],
      [0.48, 0.4],
    ],
  ],
  B: [
    [
      [0, 0],
      [0, 1],
      [0.42, 1],
      [0.55, 0.88],
      [0.55, 0.62],
      [0.42, 0.5],
      [0, 0.5],
    ],
    [
      [0.42, 0.5],
      [0.6, 0.38],
      [0.6, 0.12],
      [0.47, 0],
      [0, 0],
    ],
  ],
  C: [C_SHAPE],
  D: [
    [
      [0, 0],
      [0, 1],
      [0.35, 1],
      [0.6, 0.75],
      [0.6, 0.25],
      [0.35, 0],
      [0, 0],
    ],
  ],
  E: [
    [
      [0.6, 1],
      [0, 1],
      [0, 0],
      [0.6, 0],
    ],
    [
      [0, 0.5],
      [0.45, 0.5],
    ],
  ],
  F: [
    [
      [0.6, 1],
      [0, 1],
      [0, 0],
    ],
    [
      [0, 0.5],
      [0.45, 0.5],
    ],
  ],
  G: [[...C_SHAPE, [0.6, 0.45], [0.35, 0.45]]],
  H: [
    [
      [0, 0],
      [0, 1],
    ],
    [
      [0.6, 0],
      [0.6, 1],
    ],
    [
      [0, 0.5],
      [0.6, 0.5],
    ],
  ],
  I: [
    [
      [0.3, 0],
      [0.3, 1],
    ],
    [
      [0.1, 1],
      [0.5, 1],
    ],
    [
      [0.1, 0],
      [0.5, 0],
    ],
  ],
  J: [
    [
      [0.6, 1],
      [0.6, 0.2],
      [0.45, 0],
      [0.15, 0],
      [0, 0.2],
    ],
  ],
  K: [
    [
      [0, 0],
      [0, 1],
    ],
    [
      [0.6, 1],
      [0, 0.4],
    ],
    [
      [0.2, 0.6],
      [0.6, 0],
    ],
  ],
  L: [
    [
      [0, 1],
      [0, 0],
      [0.6, 0],
    ],
  ],
  M: [
    [
      [0, 0],
      [0, 1],
      [0.3, 0.5],
      [0.6, 1],
      [0.6, 0],
    ],
  ],
  N: [
    [
      [0, 0],
      [0, 1],
      [0.6, 0],
      [0.6, 1],
    ],
  ],
  O: [O_SHAPE],
  P: [P_SHAPE],
  Q: [
    O_SHAPE,
    [
      [0.38, 0.22],
      [0.6, 0],
    ],
  ],
  R: [
    P_SHAPE,
    [
      [0.3, 0.45],
      [0.6, 0],
    ],
  ],
  S: [
    [
      [0.6, 0.85],
      [0.45, 1],
      [0.15, 1],
      [0, 0.85],
      [0, 0.62],
      [0.15, 0.5],
      [0.45, 0.5],
      [0.6, 0.38],
      [0.6, 0.15],
      [0.45, 0],
      [0.15, 0],
      [0, 0.15],
    ],
  ],
  T: [
    [
      [0, 1],
      [0.6, 1],
    ],
    [
      [0.3, 1],
      [0.3, 0],
    ],
  ],
  U: [
    [
      [0, 1],
      [0, 0.18],
      [0.15, 0],
      [0.45, 0],
      [0.6, 0.18],
      [0.6, 1],
    ],
  ],
  V: [
    [
      [0, 1],
      [0.3, 0],
      [0.6, 1],
    ],
  ],
  W: [
    [
      [0, 1],
      [0.15, 0],
      [0.3, 0.6],
      [0.45, 0],
      [0.6, 1],
    ],
  ],
  X: [
    [
      [0, 0],
      [0.6, 1],
    ],
    [
      [0, 1],
      [0.6, 0],
    ],
  ],
  Y: [
    [
      [0, 1],
      [0.3, 0.5],
      [0.6, 1],
    ],
    [
      [0.3, 0.5],
      [0.3, 0],
    ],
  ],
  Z: [
    [
      [0, 1],
      [0.6, 1],
      [0, 0],
      [0.6, 0],
    ],
  ],
  // Hugs the letter before it, since every character takes the same advance.
  ",": [
    [
      [0.1, 0.12],
      [0.1, 0],
      [0, -0.18],
    ],
  ],
  "&": [
    [
      [0.6, 0],
      [0.12, 0.6],
      [0.08, 0.82],
      [0.2, 1],
      [0.36, 1],
      [0.46, 0.86],
      [0.4, 0.7],
      [0.06, 0.38],
      [0, 0.18],
      [0.15, 0],
      [0.35, 0],
      [0.6, 0.32],
    ],
  ],
};

export class Pen {
  /** x1, y1, x2, y2 for each segment. */
  readonly segments: number[] = [];
  private frame = { x: 0, y: 0, k: 1 };

  line(x1: number, y1: number, x2: number, y2: number) {
    const { x, y, k } = this.frame;
    this.segments.push(x + x1 * k, y + y1 * k, x + x2 * k, y + y2 * k);
    return this;
  }

  /** Draws `art` moved to (x, y) and scaled by k; a negative k also turns it 180°. */
  at(x: number, y: number, k: number, art: Art) {
    const outer = this.frame;
    this.frame = { x: outer.x + x * outer.k, y: outer.y + y * outer.k, k: outer.k * k };
    art(this);
    this.frame = outer;
    return this;
  }

  poly(points: readonly Point[], closed = false) {
    for (let i = 0; i + 1 < points.length; i++) {
      const a = points[i];
      const b = points[i + 1];
      if (a && b) this.line(a[0], a[1], b[0], b[1]);
    }
    const first = points[0];
    const last = points[points.length - 1];
    if (closed && points.length > 2 && first && last)
      this.line(last[0], last[1], first[0], first[1]);
    return this;
  }

  ellipse(cx: number, cy: number, rx: number, ry: number, a0 = 0, a1 = TAU, n = 40) {
    const points: Point[] = [];
    for (let i = 0; i <= n; i++) {
      const a = a0 + ((a1 - a0) * i) / n;
      points.push([cx + Math.cos(a) * rx, cy + Math.sin(a) * ry]);
    }
    return this.poly(points);
  }

  circle(cx: number, cy: number, r: number, n = 28) {
    return this.ellipse(cx, cy, r, r, 0, TAU, n);
  }

  rect(cx: number, cy: number, w: number, h: number) {
    return this.poly(
      [
        [cx - w / 2, cy - h / 2],
        [cx + w / 2, cy - h / 2],
        [cx + w / 2, cy + h / 2],
        [cx - w / 2, cy + h / 2],
      ],
      true,
    );
  }

  rrect(cx: number, cy: number, w: number, h: number, radius: number, n = 6) {
    const r = Math.min(radius, w / 2, h / 2);
    const corners: [number, number, number][] = [
      [cx + w / 2 - r, cy - h / 2 + r, -PI / 2],
      [cx + w / 2 - r, cy + h / 2 - r, 0],
      [cx - w / 2 + r, cy + h / 2 - r, PI / 2],
      [cx - w / 2 + r, cy - h / 2 + r, PI],
    ];
    const points: Point[] = [];
    for (const [x, y, a0] of corners)
      for (let i = 0; i <= n; i++) {
        const a = a0 + ((PI / 2) * i) / n;
        points.push([x + Math.cos(a) * r, y + Math.sin(a) * r]);
      }
    return this.poly(points, true);
  }

  dash(x1: number, y1: number, x2: number, y2: number, d = 0.07, g = 0.045) {
    const length = Math.hypot(x2 - x1, y2 - y1);
    const ux = (x2 - x1) / length;
    const uy = (y2 - y1) / length;
    for (let t = 0; t < length; t += d + g) {
      const e = Math.min(t + d, length);
      this.line(x1 + ux * t, y1 + uy * t, x1 + ux * e, y1 + uy * e);
    }
    return this;
  }

  dashRect(cx: number, cy: number, w: number, h: number) {
    const x0 = cx - w / 2;
    const x1 = cx + w / 2;
    const y0 = cy - h / 2;
    const y1 = cy + h / 2;
    return this.dash(x0, y0, x1, y0).dash(x1, y0, x1, y1).dash(x1, y1, x0, y1).dash(x0, y1, x0, y0);
  }

  cubic(a: Point, b: Point, c: Point, d: Point, n = 14) {
    const points: Point[] = [];
    for (let i = 0; i <= n; i++) {
      const t = i / n;
      const u = 1 - t;
      const w0 = u * u * u;
      const w1 = 3 * u * u * t;
      const w2 = 3 * u * t * t;
      const w3 = t * t * t;
      points.push([
        w0 * a[0] + w1 * b[0] + w2 * c[0] + w3 * d[0],
        w0 * a[1] + w1 * b[1] + w2 * c[1] + w3 * d[1],
      ]);
    }
    return this.poly(points);
  }

  /** The width of `label` engraved at cap height h. */
  static textWidth(label: string, h: number) {
    return label.length === 0 ? 0 : ((label.length - 1) * ADVANCE + GLYPH_W) * h;
  }

  /** Splits `label` into as few lines as fit `maxWidth` at cap height h, as even in length as they can be. */
  static wrap(label: string, h: number, maxWidth: number) {
    const words = label.split(/\s+/).filter((word) => word !== "");
    const greedy = (width: number) => {
      const lines: string[] = [];
      for (const word of words) {
        const last = lines[lines.length - 1];
        if (last !== undefined && Pen.textWidth(`${last} ${word}`, h) <= width)
          lines[lines.length - 1] = `${last} ${word}`;
        else lines.push(word);
      }
      return lines;
    };
    let best = greedy(maxWidth);
    // Narrow the width a character at a time while it takes no more lines.
    for (let width = maxWidth - ADVANCE * h; width > 0; width -= ADVANCE * h) {
      const lines = greedy(width);
      if (lines.length > best.length || lines.some((line) => Pen.textWidth(line, h) > width)) break;
      best = lines;
    }
    return best;
  }

  /** Engraves `label` in capitals, centered on (cx, cy), h tall. Characters without a glyph leave a space. */
  text(label: string, cx: number, cy: number, h: number) {
    const x0 = cx - Pen.textWidth(label, h) / 2;
    const y0 = cy - h / 2;
    const upper = label.toUpperCase();
    for (let i = 0; i < upper.length; i++)
      for (const stroke of GLYPHS[upper.charAt(i)] ?? [])
        this.poly(stroke.map(([x, y]): Point => [x0 + (i * ADVANCE + x) * h, y0 + y * h]));
    return this;
  }

  /** A line between two circles of radius r, stopping at their edges. */
  link(a: Point, b: Point, r: number) {
    const dx = b[0] - a[0];
    const dy = b[1] - a[1];
    const length = Math.hypot(dx, dy);
    return this.line(
      a[0] + (dx / length) * r,
      a[1] + (dy / length) * r,
      b[0] - (dx / length) * r,
      b[1] - (dy / length) * r,
    );
  }
}

/** A small seeded random source, so plate art looks the same on every render. */
function seeded(start: number) {
  let seed = start;
  return () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const polar = (r: number, a: number): Point => [Math.cos(a) * r, Math.sin(a) * r];

/* ---------------- Icons ---------------- */

const play: Art = (p) => {
  p.poly(
    [
      [-0.15, 0.22],
      [-0.15, -0.22],
      [0.22, 0],
    ],
    true,
  );
};

const check: Art = (p) => {
  p.poly([
    [-0.2, 0],
    [-0.06, -0.15],
    [0.22, 0.17],
  ]);
};

const doc: Art = (p) => {
  p.poly(
    [
      [-0.22, 0.32],
      [0.1, 0.32],
      [0.24, 0.18],
      [0.24, -0.32],
      [-0.22, -0.32],
    ],
    true,
  );
  p.poly([
    [0.1, 0.32],
    [0.1, 0.18],
    [0.24, 0.18],
  ]);
  for (const y of [0.05, -0.07, -0.19]) p.line(-0.12, y, 0.14, y);
};

const term: Art = (p) => {
  p.rrect(0, 0, 0.52, 0.38, 0.05);
  p.poly([
    [-0.16, 0.06],
    [-0.06, -0.02],
    [-0.16, -0.1],
  ]);
  p.line(0, -0.1, 0.14, -0.1);
};

const clock: Art = (p) => {
  p.circle(0, 0, 0.28, 32);
  p.line(0, 0, 0, 0.18).line(0, 0, 0.12, -0.06);
  for (let i = 0; i < 12; i += 3) {
    const [x, y] = polar(0.28, (i * TAU) / 12);
    const [ix, iy] = polar(0.22, (i * TAU) / 12);
    p.line(ix, iy, x, y);
  }
};

const bolt: Art = (p) => {
  p.poly(
    [
      [0.06, 0.32],
      [-0.18, -0.02],
      [-0.02, -0.02],
      [-0.08, -0.32],
      [0.18, 0.06],
      [0.02, 0.06],
    ],
    true,
  );
};

const diamond: Art = (p) => {
  p.poly(
    [
      [0, 0.26],
      [0.26, 0],
      [0, -0.26],
      [-0.26, 0],
    ],
    true,
  );
  p.line(-0.06, 0, 0.06, 0).line(0, -0.06, 0, 0.06);
};

const comment: Art = (p) => {
  p.poly(
    [
      [-0.28, 0.22],
      [0.28, 0.22],
      [0.28, -0.12],
      [-0.06, -0.12],
      [-0.18, -0.26],
      [-0.18, -0.12],
      [-0.28, -0.12],
    ],
    true,
  );
  p.line(-0.18, 0.1, 0.18, 0.1).line(-0.18, 0, 0.08, 0);
};

/** Git's pull request mark: a branch line, and a line arrowing back into it. */
const pullRequest: Art = (p) => {
  const r = 0.06;
  p.circle(-0.2, 0.26, r, 16).circle(-0.2, -0.26, r, 16).circle(0.2, -0.26, r, 16);
  p.line(-0.2, 0.26 - r, -0.2, -0.26 + r);
  p.line(0.2, -0.26 + r, 0.2, 0.08);
  p.cubic([0.2, 0.08], [0.2, 0.2], [0.14, 0.26], [0.0, 0.26], 10);
  p.line(0, 0.26, 0.07, 0.33).line(0, 0.26, 0.07, 0.19);
};

/** Two branches joining. */
const merge: Art = (p) => {
  const r = 0.06;
  p.circle(-0.18, 0.27, r, 16).circle(-0.18, -0.27, r, 16).circle(0.2, -0.06, r, 16);
  p.line(-0.18, 0.27 - r, -0.18, -0.27 + r);
  p.cubic([-0.18, 0.27 - r], [-0.18, 0.02], [0.0, -0.06], [0.2 - r, -0.06], 12);
};

/** A branch leaving its line. */
const branch: Art = (p) => {
  const r = 0.06;
  p.circle(-0.18, 0.27, r, 16).circle(-0.18, -0.27, r, 16).circle(0.18, 0.2, r, 16);
  p.line(-0.18, 0.27 - r, -0.18, -0.27 + r);
  p.cubic([0.18, 0.2 - r], [0.18, -0.06], [-0.18, -0.02], [-0.18, -0.16], 12);
};

const commit: Art = (p) => {
  p.circle(0, 0, 0.12, 22);
  p.line(-0.34, 0, -0.12, 0).line(0.12, 0, 0.34, 0);
};

/** Three steps of a workflow: a trigger feeding two branches. */
const flow: Art = (p) => {
  p.rrect(-0.3, 0, 0.22, 0.16, 0.04);
  p.rrect(0.3, 0.2, 0.22, 0.16, 0.04);
  p.rrect(0.3, -0.2, 0.22, 0.16, 0.04);
  p.cubic([-0.19, 0], [0.02, 0], [0.0, 0.2], [0.19, 0.2], 12);
  p.cubic([-0.19, 0], [0.02, 0], [0.0, -0.2], [0.19, -0.2], 12);
  p.at(-0.3, 0, 0.3, bolt);
};

/** The MergeTray logo in outline, traced from the app icon: a circle cut by three lines and the branches between them. */
const logo: Art = (p) => {
  // Measured in the icon's own pixels from the circle's center.
  const r = 324;
  const rim = (side: 1 | -1, y: number): Point => [side * Math.sqrt(r * r - y * y), y];
  const arc = (q: Pen, a: Point, b: Point, n: number) =>
    q.ellipse(0, 0, r, r, Math.atan2(a[1], a[0]), Math.atan2(b[1], b[0]), n);
  p.at(0, 0, 0.6 / r, (q) => {
    // The caps.
    for (const y of [216, -216]) {
      const left = rim(-1, y);
      const right = rim(1, y);
      arc(q, right, left, 24).poly([left, right]);
    }
    // Upper left.
    const a0 = rim(-1, 141);
    const a1 = rim(-1, 31);
    const a2: Point = [-99.5, 31];
    arc(q, a0, a1, 8).poly([a1, a2]);
    q.cubic(a0, [-217.2, 133.3], [-149.3, 67.7], a2);
    // Upper right.
    const b0 = rim(1, 31);
    const b1 = rim(1, 154.5);
    const b2: Point = [-159.5, 154.5];
    const b3: Point = [72, 31];
    arc(q, b0, b1, 8).poly([b1, b2]).poly([b3, b0]);
    q.cubic(b2, [-56.8, 81.3], [-29.2, 34.7], b3);
    // Lower left.
    const c0 = rim(-1, -31);
    const c1 = rim(-1, -154.5);
    const c2: Point = [-86, -154.5];
    const c3: Point = [146, -31];
    arc(q, c0, c1, 8).poly([c1, c2]).poly([c3, c0]);
    q.cubic(c3, [56.2, -100.7], [24.3, -151.8], c2);
    // Lower right.
    const d0 = rim(1, -154.5);
    const d1 = rim(1, -31);
    const d2: Point = [317, -31];
    const d3: Point = [92.5, -154.5];
    arc(q, d0, d1, 8).poly([d1, d2]).poly([d3, d0]);
    q.cubic(d3, [206.3, -65.3], [213.7, -39.7], d2);
  });
};

export const ICONS = {
  logo,
  play,
  check,
  doc,
  term,
  clock,
  bolt,
  diamond,
  comment,
  pullRequest,
  merge,
  branch,
  commit,
  flow,
  code: (p) => {
    p.poly([
      [-0.18, 0.3],
      [-0.48, 0],
      [-0.18, -0.3],
    ]);
    p.line(0.1, 0.38, -0.1, -0.38);
    p.poly([
      [0.18, 0.3],
      [0.48, 0],
      [0.18, -0.3],
    ]);
  },
  brace: (p) => {
    for (const dx of [-0.03, 0.03])
      p.at(dx, 0, 1, (q) => {
        q.cubic([0.15, 0.45], [0.03, 0.45], [0, 0.4], [0, 0.3]);
        q.line(0, 0.3, 0, 0.12);
        q.cubic([0, 0.12], [0, 0.03], [-0.05, 0], [-0.13, 0]);
        q.cubic([-0.13, 0], [-0.05, 0], [0, -0.03], [0, -0.12]);
        q.line(0, -0.12, 0, -0.3);
        q.cubic([0, -0.3], [0, -0.4], [0.03, -0.45], [0.15, -0.45]);
      });
  },
  tri: (p) => {
    const v: [Point, Point, Point] = [
      [0, 0.26],
      [-0.25, -0.17],
      [0.25, -0.17],
    ];
    for (const c of v) p.circle(c[0], c[1], 0.07, 18);
    p.link(v[0], v[1], 0.07).link(v[1], v[2], 0.07).link(v[2], v[0], 0.07);
  },
  db: (p) => {
    p.ellipse(0, 0.25, 0.3, 0.1);
    p.line(-0.3, 0.25, -0.3, -0.25).line(0.3, 0.25, 0.3, -0.25);
    p.ellipse(0, -0.25, 0.3, 0.1, PI, TAU, 20);
    p.ellipse(0, 0, 0.3, 0.1, PI, TAU, 20);
  },
  cloud: (p) => {
    p.line(-0.28, -0.18, 0.27, -0.18);
    p.ellipse(-0.28, -0.05, 0.13, 0.13, -PI / 2, (-3 * PI) / 2, 16);
    p.ellipse(-0.12, 0.06, 0.16, 0.16, 3.02, 0.6, 18);
    p.ellipse(0.14, 0.04, 0.155, 0.155, 2.43, 0, 18);
    p.ellipse(0.27, -0.07, 0.11, 0.11, PI / 2, -PI / 2, 14);
  },
  ethernet: (p) => {
    p.poly(
      [
        [-0.3, -0.25],
        [0.3, -0.25],
        [0.3, 0.15],
        [0.15, 0.15],
        [0.15, 0.25],
        [-0.15, 0.25],
        [-0.15, 0.15],
        [-0.3, 0.15],
      ],
      true,
    );
    for (let i = -3; i <= 3; i++) p.line(i * 0.06, 0.08, i * 0.06, 0.0);
  },
  usbc: (p) => {
    p.rrect(0, 0, 0.6, 0.22, 0.11);
    p.line(-0.17, 0, 0.17, 0);
  },
  usba: (p) => {
    p.rect(0, 0, 0.6, 0.3);
    p.rect(0, 0.04, 0.44, 0.1);
  },
  playWindow: (p) => {
    p.rrect(0, 0, 0.92, 0.64, 0.07);
    p.line(-0.46, 0.18, 0.46, 0.18);
    for (let i = 0; i < 3; i++) p.circle(-0.38 + i * 0.08, 0.25, 0.025, 10);
    p.at(0.02, -0.08, 0.7, play);
  },
  gear: (p) => {
    const n = 8;
    const step = TAU / n;
    const points: Point[] = [];
    for (let k = 0; k < n; k++) {
      const a = k * step;
      points.push(
        polar(0.23, a - step * 0.32),
        polar(0.3, a - step * 0.18),
        polar(0.3, a + step * 0.18),
        polar(0.23, a + step * 0.32),
      );
    }
    p.poly(points, true);
    p.circle(0, 0, 0.09, 18);
  },
  monitor: (p) => {
    p.rect(0, 0.06, 0.5, 0.34);
    p.line(-0.08, -0.11, -0.1, -0.2).line(0.08, -0.11, 0.1, -0.2).line(-0.16, -0.2, 0.16, -0.2);
  },
  tablet: (p) => {
    p.rrect(0, 0, 0.3, 0.42, 0.04);
    p.circle(0, -0.16, 0.015, 8);
  },
  phone: (p) => {
    p.rrect(0, 0, 0.2, 0.4, 0.04);
    p.line(-0.03, 0.16, 0.03, 0.16);
  },
  cross: (p) => {
    p.line(-0.17, -0.17, 0.17, 0.17).line(-0.17, 0.17, 0.17, -0.17);
  },
  pending: (p) => {
    p.circle(0, 0, 0.2, 28);
    for (const x of [-0.09, 0, 0.09]) p.circle(x, 0, 0.022, 8);
  },
  refresh: (p) => {
    p.ellipse(0, 0, 0.2, 0.2, 0.6, TAU - 0.25, 30);
    const [x, y] = polar(0.2, 0.6);
    p.poly([
      [x + 0.1, y + 0.02],
      [x, y],
      [x - 0.02, y + 0.11],
    ]);
  },
  pkg: (p) => {
    const v = (a: number) => polar(0.3, (a * PI) / 180);
    p.poly([30, 90, 150, 210, 270, 330].map(v), true);
    for (const a of [150, 30, 270]) {
      const [x, y] = v(a);
      p.line(0, 0, x, y);
    }
  },
  globe: (p) => {
    p.circle(0, 0, 0.28, 36);
    p.ellipse(0, 0, 0.12, 0.28, 0, TAU, 30);
    p.line(-0.28, 0, 0.28, 0).line(-0.242, 0.14, 0.242, 0.14).line(-0.242, -0.14, 0.242, -0.14);
  },
} satisfies Record<string, Art>;

/* ---------------- Whole plates ---------------- */

function windowDots(p: Pen, w: number, h: number) {
  for (let i = 0; i < 3; i++) p.circle(-w / 2 + 0.18 + i * 0.15, h / 2 - 0.16, 0.045, 14);
}

function codeLines(
  p: Pen,
  x0: number,
  x1: number,
  y0: number,
  y1: number,
  step: number,
  seed: number,
  gutter = false,
) {
  const r = seeded(seed);
  let indent = 0;
  for (let y = y0; y > y1; y -= step) {
    if (gutter) p.line(x0 - 0.2, y, x0 - 0.13, y);
    if (r() < 0.12) continue;
    indent = Math.max(0, Math.min(3, indent + (r() < 0.3 ? 1 : 0) - (r() < 0.3 ? 1 : 0)));
    let x = x0 + indent * 0.14;
    const n = 1 + Math.floor(r() * 3);
    for (let i = 0; i < n && x < x1 - 0.05; i++) {
      const e = Math.min(x + 0.12 + r() * 0.5, x1);
      p.line(x, y, e, y);
      x = e + 0.08;
    }
  }
}

/** The circuit traces on the housing floor and the logic board. */
export function boardArt(p: Pen, chip: number) {
  const c = chip / 2;
  for (let i = -3; i <= 3; i++) {
    const t = (i * c) / 3.6;
    p.line(t, c, t, c + 0.07)
      .line(t, -c, t, -c - 0.07)
      .line(c, t, c + 0.07, t)
      .line(-c, t, -c - 0.07, t);
  }
  const traces: Point[][] = [
    [
      [c + 0.07, 0.1],
      [0.6, 0.1],
      [0.8, 0.3],
      [1.05, 0.3],
    ],
    [
      [c + 0.07, -0.1],
      [0.7, -0.1],
      [0.85, -0.25],
      [1.1, -0.25],
    ],
    [
      [-c - 0.07, 0.05],
      [-0.7, 0.05],
      [-0.9, 0.25],
    ],
    [
      [-c - 0.07, -0.12],
      [-0.65, -0.12],
      [-0.82, -0.3],
      [-1.05, -0.3],
    ],
    [
      [0.1, c + 0.07],
      [0.1, 0.5],
      [0.3, 0.62],
    ],
    [
      [-0.15, -c - 0.07],
      [-0.15, -0.5],
      [-0.35, -0.62],
    ],
  ];
  for (const trace of traces) {
    p.poly(trace);
    const end = trace[trace.length - 1];
    if (end) p.circle(end[0], end[1], 0.035, 12);
  }
  p.rect(-0.95, 0.55, 0.22, 0.12)
    .rect(0.95, -0.58, 0.18, 0.1)
    .rect(0.62, 0.55, 0.12, 0.12)
    .rect(-0.62, -0.55, 0.1, 0.16);
}

/** Icons evenly spaced across a front plate, with a screw hole at each end. */
function ports(icons: readonly Art[], k = 0.55): Plate {
  return (p, w) => {
    const span = w - 0.45;
    icons.forEach((icon, i) => p.at(-span / 2 + (span * (i + 0.5)) / icons.length, 0, k, icon));
    p.circle(-w / 2 + 0.1, 0, 0.03, 10);
    p.circle(w / 2 - 0.1, 0, 0.03, 10);
  };
}

/** Rows of a short icon and a line of text. */
function rows(icons: readonly Art[], seed: number): Plate {
  return (p, w, h) => {
    const r = seeded(seed);
    let i = 0;
    for (let y = h / 2 - 0.22; y > -h / 2 + 0.12; y -= 0.2, i++) {
      const icon = icons[i % icons.length];
      if (icon) p.at(-w / 2 + 0.3, y, 0.28, icon);
      p.line(-w / 2 + 0.48, y, -w / 2 + 0.6 + r() * 1.4, y);
    }
  };
}

/** Lines of code at random lengths and indents, the same for each seed. */
const code =
  (seed: number): Plate =>
  (p, w, h) => {
    codeLines(p, -w / 2 + 0.22, w / 2 - 0.2, h / 2 - 0.2, -h / 2 + 0.12, 0.17, seed);
  };

const SIMPLE_PLATES = {
  codePanel: (p, w, h) => {
    windowDots(p, w, h);
    codeLines(p, -w / 2 + 0.42, w / 2 - 0.2, h / 2 - 0.42, -h / 2 + 0.1, 0.17, 7, true);
  },
  browser: (p, w, h) => {
    windowDots(p, w, h);
    p.rrect(0.25, h / 2 - 0.16, 1.5, 0.13, 0.065);
    p.line(-w / 2, h / 2 - 0.32, w / 2, h / 2 - 0.32);
    p.rect(0, 0.18, w - 0.5, 0.42);
    p.at(0, 0.18, 0.5, play);
    for (let i = 0; i < 3; i++) {
      const cx = -w / 2 + 0.25 + ((w - 0.5) / 3) * (i + 0.5);
      p.rect(cx, -0.45, (w - 0.5) / 3 - 0.12, 0.42);
      p.line(cx - 0.25, -0.32, cx + 0.15, -0.32);
    }
  },
  buildLog: rows([check], 3),
  progress: (p, w) => {
    [0.85, 0.55, 0.25].forEach((fill, i) => {
      const y = 0.42 - i * 0.42;
      const bw = w - 0.5;
      const x0 = -bw / 2;
      p.rrect(0, y, bw, 0.18, 0.04);
      p.line(x0, y + 0.17, x0 + 0.5, y + 0.17);
      for (let x = x0 + 0.06; x < x0 + bw * fill; x += 0.07)
        p.line(x, y - 0.09, x + 0.07, y + 0.09);
    });
  },
  wireframe: (p, w, h) => {
    p.rect(0, h / 2 - 0.22, w - 0.3, 0.16);
    p.rect(-w / 2 + 0.45, -0.12, 0.6, h - 0.65);
    for (let i = 0; i < 2; i++)
      for (let j = 0; j < 2; j++) p.rect(-0.25 + i * 0.95, 0.2 - j * 0.6, 0.85, 0.5);
  },

  /** A pull request page: title, state, and a conversation down a timeline. */
  prPage: (p, w, h) => {
    windowDots(p, w, h);
    const x0 = -w / 2 + 0.22;
    p.line(x0, h / 2 - 0.36, x0 + 1.3, h / 2 - 0.36);
    p.rrect(x0 + 0.16, h / 2 - 0.52, 0.32, 0.1, 0.05);
    p.line(x0 + 0.4, h / 2 - 0.52, x0 + 1.0, h / 2 - 0.52);
    const lineX = x0 + 0.12;
    p.line(lineX, h / 2 - 0.66, lineX, -h / 2 + 0.12);
    [0.0, -0.42].forEach((y, i) => {
      p.circle(lineX, y, 0.07, 16);
      p.rrect(0.2, y - 0.03, w - 0.9, 0.3, 0.04);
      p.line(-0.3, y + 0.03, 0.4 + i * 0.3, y + 0.03).line(-0.3, y - 0.07, 0.1, y - 0.07);
    });
  },
  /** A split diff with + and − in the gutter. */
  diff: (p, w, h) => {
    const r = seeded(19);
    p.line(0, h / 2 - 0.1, 0, -h / 2 + 0.1);
    for (let y = h / 2 - 0.2, i = 0; y > -h / 2 + 0.12; y -= 0.17, i++) {
      for (const side of [-1, 1]) {
        const gx = side < 0 ? -w / 2 + 0.16 : 0.12;
        const mark = r();
        if (mark < 0.3) {
          p.line(gx - 0.04, y, gx + 0.04, y);
          if (side > 0) p.line(gx, y - 0.04, gx, y + 0.04);
        }
        p.line(gx + 0.12, y, gx + 0.2 + r() * (w / 2 - 0.55), y);
      }
    }
  },
  /** Review threads: comment bubbles with replies indented under them. */
  review: (p, w, h) => {
    const x0 = -w / 2 + 0.25;
    for (const [y, indent] of [
      [h / 2 - 0.3, 0],
      [h / 2 - 0.7, 0.3],
      [-h / 2 + 0.38, 0],
    ] as const) {
      p.at(x0 + indent, y, 0.32, comment);
      p.rrect(0.2 + indent / 2, y, w - 0.85 - indent, 0.26, 0.04);
      p.line(-0.6 + indent, y + 0.04, 0.6, y + 0.04).line(-0.6 + indent, y - 0.05, 0.1, y - 0.05);
    }
  },
  checks: rows([check, ICONS.cross, ICONS.pending], 29),

  /** The workflow editor: nodes and their edges on a dotted canvas. */
  canvas: (p, w, h) => {
    windowDots(p, w, h);
    for (let x = -w / 2 + 0.2; x < w / 2 - 0.1; x += 0.25)
      for (let y = -h / 2 + 0.15; y < h / 2 - 0.3; y += 0.25) p.line(x - 0.008, y, x + 0.008, y);
    const node = (x: number, y: number) => p.rrect(x, y, 0.46, 0.26, 0.05);
    node(-0.85, 0);
    node(0, 0.3);
    node(0, -0.3);
    node(0.85, 0);
    p.cubic([-0.62, 0], [-0.4, 0], [-0.45, 0.3], [-0.23, 0.3]);
    p.cubic([-0.62, 0], [-0.4, 0], [-0.45, -0.3], [-0.23, -0.3]);
    p.cubic([0.23, 0.3], [0.45, 0.3], [0.4, 0], [0.62, 0]);
    p.cubic([0.23, -0.3], [0.45, -0.3], [0.4, 0], [0.62, 0]);
    p.at(-0.85, 0, 0.3, bolt);
    p.at(0.85, 0, 0.3, check);
  },
  runs: rows([check, check, ICONS.cross, check, clock], 41),
  /** A week of scheduled runs. */
  schedule: (p, w, h) => {
    const cols = 7;
    const rowsN = 4;
    const cw = (w - 0.4) / cols;
    const rh = (h - 0.5) / rowsN;
    const x0 = -w / 2 + 0.2;
    const y0 = h / 2 - 0.3;
    p.line(x0, y0, x0 + cw * cols, y0);
    for (let c = 0; c < cols; c++)
      p.line(x0 + cw * (c + 0.3), y0 + 0.1, x0 + cw * (c + 0.7), y0 + 0.1);
    for (let rI = 0; rI < rowsN; rI++)
      for (let c = 0; c < cols; c++) {
        const cx = x0 + cw * (c + 0.5);
        const cy = y0 - rh * (rI + 0.5);
        p.rect(cx, cy, cw - 0.06, rh - 0.06);
        if ((c * 3 + rI) % 4 === 0) p.circle(cx, cy, 0.05, 12);
      }
  },
  /** A task prompt: a document of lines with a {placeholder}. */
  prompt: (p, w, h) => {
    const r = seeded(53);
    const x0 = -w / 2 + 0.22;
    for (let y = h / 2 - 0.22; y > -h / 2 + 0.12; y -= 0.19) {
      const end = x0 + 0.6 + r() * (w - 1.0);
      p.line(x0, y, end, y);
    }
    p.rrect(0.4, 0.02, 0.55, 0.14, 0.04);
    p.at(0.4, 0.02, 0.22, ICONS.brace);
  },
} satisfies Record<string, Plate>;

export const PLATES = { ...SIMPLE_PLATES, ports, code };
