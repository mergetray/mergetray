import type { InboxGroup } from "../bindings/InboxGroup";
import { angleOf, RING_RADIUS, type LiveGraph, type LiveNode } from "../lib/liveGraph";
import {
  graphEffects,
  springAtRest,
  stepSpring,
  type LiveEffect,
  type SpringState,
} from "../lib/liveMotion";

/**
 * Draws Happening now on one canvas. Layout runs only when the data changes
 * (`setGraph`); each frame steps springs and effects. The loop stops when
 * nothing moves and while the window is hidden, and slows to a trickle when
 * only running sessions turn.
 */

export interface ScenePalette {
  ring: Record<InboxGroup, string>;
  text: string;
  muted: string;
  faint: string;
  border: string;
  surface: string;
  pass: string;
  fail: string;
  /** The resolved `--font-sans`; canvas fonts can't read CSS variables. */
  font: string;
}

interface Body {
  node: LiveNode;
  x: SpringState;
  y: SpringState;
  alpha: SpringState;
  /** Leaving: falls back into its parent, or flares where it stands. */
  leaving: "fall" | "flare" | null;
}

interface Satellite {
  streamId: string;
  angle: number;
  /** 0 inside the node, 1 split out. */
  split: SpringState;
  leaving: boolean;
}

interface Effect {
  effect: LiveEffect;
  start: number;
  x: number;
  y: number;
}

const EFFECT_MS: Record<LiveEffect["kind"], number> = {
  ripple: 1100,
  checks: 900,
  review: 650,
  flare: 1400,
};

/** The longest a frame may count for, so a backgrounded tab doesn't leap. */
const MAX_DT = 0.1;
/**
 * Running sessions turn at this rate while nothing else moves. The loop
 * sleeps on a timer between these frames rather than spinning on vsync.
 */
const AMBIENT_FRAME_MS = 1000 / 30;
const HUB_RADIUS = 15;

export interface SceneOptions {
  /** Full view: larger nodes, every label, reviewer initials. */
  detailed: boolean;
  reducedMotion: boolean;
}

export class LiveScene {
  private readonly context: CanvasRenderingContext2D;
  private width = 0;
  private height = 0;
  private graph: LiveGraph | null = null;
  private readonly bodies = new Map<string, Body>();
  private readonly satellites = new Map<string, Satellite>();
  private effects: Effect[] = [];
  private frame: number | null = null;
  /** The sleep before the next ambient frame, while only sessions turn. */
  private timer: ReturnType<typeof setTimeout> | null = null;
  private last = 0;
  /** Told where the hovered stream is drawn, every frame it is drawn. */
  private onTrack: ((at: { x: number; y: number; r: number } | null) => void) | null = null;
  private labels: Label[] = [];
  private highlight: string | null = null;
  private hover: string | null = null;
  private palette: ScenePalette;
  private options: SceneOptions;

  constructor(
    private readonly canvas: HTMLCanvasElement,
    context: CanvasRenderingContext2D,
    palette: ScenePalette,
    options: SceneOptions,
  ) {
    this.context = context;
    this.palette = palette;
    this.options = options;
    document.addEventListener("visibilitychange", this.onVisibility);
  }

  dispose(): void {
    document.removeEventListener("visibilitychange", this.onVisibility);
    this.stop();
    this.onTrack = null;
  }

  /** Follows the hovered stream, so a tooltip can stay on it as it glides. */
  track(listener: ((at: { x: number; y: number; r: number } | null) => void) | null): void {
    this.onTrack = listener;
  }

  private stop(): void {
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    if (this.timer !== null) clearTimeout(this.timer);
    this.frame = null;
    this.timer = null;
  }

  resize(width: number, height: number): void {
    const ratio = window.devicePixelRatio || 1;
    this.width = width;
    this.height = height;
    this.canvas.width = Math.round(width * ratio);
    this.canvas.height = Math.round(height * ratio);
    this.context.setTransform(ratio, 0, 0, ratio, 0, 0);
    this.wake();
  }

  setPalette(palette: ScenePalette): void {
    this.palette = palette;
    this.wake();
  }

  setOptions(options: SceneOptions): void {
    this.options = options;
    this.wake();
  }

  setHighlight(id: string | null): void {
    if (this.highlight === id) return;
    this.highlight = id;
    this.wake();
  }

  setHover(id: string | null): void {
    if (this.hover === id) return;
    this.hover = id;
    this.wake();
  }

  /** The new layout: retarget springs, start what changed, let go of what left. */
  setGraph(graph: LiveGraph): void {
    const now = performance.now();
    const first = this.graph === null;
    const previous = this.graph;
    this.graph = graph;
    const instant = this.options.reducedMotion;
    for (const effect of graphEffects(previous, graph)) {
      const body = this.bodies.get(effect.id);
      if (body === undefined) continue;
      this.effects.push({ effect, start: now, x: body.x.x, y: body.y.x });
    }
    const present = new Set<string>();
    for (const node of graph.nodes) {
      present.add(node.id);
      const existing = this.bodies.get(node.id);
      if (existing !== undefined) {
        existing.node = node;
        existing.leaving = null;
        continue;
      }
      // New streams grow out of their parent; on first sight, out of you.
      const from = node.parentId === null ? undefined : this.bodies.get(node.parentId);
      const target = this.targetOf(node);
      const start = instant
        ? target
        : first || from === undefined
          ? first
            ? this.center()
            : target
          : { x: from.x.x, y: from.y.x };
      this.bodies.set(node.id, {
        node,
        x: { x: start.x, v: 0 },
        y: { x: start.y, v: 0 },
        alpha: { x: instant ? 1 : 0, v: 0 },
        leaving: null,
      });
    }
    for (const [id, body] of this.bodies)
      if (!present.has(id) && body.leaving === null)
        body.leaving = graph.finished.has(id) ? "flare" : "fall";

    const sessions = new Set<string>();
    for (const node of graph.nodes)
      for (const satellite of node.satellites) {
        sessions.add(satellite.id);
        const existing = this.satellites.get(satellite.id);
        if (existing !== undefined) {
          existing.leaving = false;
          existing.streamId = node.id;
          existing.angle = satellite.angle;
        } else
          this.satellites.set(satellite.id, {
            streamId: node.id,
            angle: satellite.angle,
            split: { x: instant ? 1 : 0, v: 0 },
            leaving: false,
          });
      }
    for (const [id, satellite] of this.satellites) if (!sessions.has(id)) satellite.leaving = true;
    this.wake();
  }

  /** The stream under a point, in CSS pixels. */
  hit(x: number, y: number): LiveNode | null {
    let best: LiveNode | null = null;
    let bestDistance = Infinity;
    for (const body of this.bodies.values()) {
      if (body.leaving !== null) continue;
      const reach = this.radiusOf(body.node) + 6;
      const distance = Math.hypot(body.x.x - x, body.y.x - y);
      if (distance <= reach && distance < bestDistance) {
        best = body.node;
        bestDistance = distance;
      }
    }
    return best;
  }

  /** Where a stream is drawn now, for placing its tooltip. */
  positionOf(id: string): { x: number; y: number; r: number } | null {
    const body = this.bodies.get(id);
    return body === undefined ? null : { x: body.x.x, y: body.y.x, r: this.radiusOf(body.node) };
  }

  private readonly onVisibility = () => {
    if (document.hidden) this.stop();
    else this.wake();
  };

  /** Draws on the next frame, and keeps drawing while something moves. */
  wake(): void {
    if (document.hidden) return;
    // A change cuts an ambient sleep short.
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
    if (this.frame !== null) return;
    this.last = performance.now();
    this.frame = requestAnimationFrame(this.tick);
  }

  private readonly tick = (now: number) => {
    this.frame = null;
    const dt = Math.min(MAX_DT, Math.max(0, (now - this.last) / 1000));
    this.last = now;
    const moving = this.step(dt, now);
    this.draw(now);
    if (moving) this.frame = requestAnimationFrame(this.tick);
    else if (this.turning())
      this.timer = setTimeout(() => {
        this.timer = null;
        this.wake();
      }, AMBIENT_FRAME_MS);
  };

  /** Steps springs and effects; true while anything still moves. */
  private step(dt: number, now: number): boolean {
    let moving = false;
    const instant = this.options.reducedMotion;
    for (const [id, body] of this.bodies) {
      const parent =
        body.leaving === "fall" && body.node.parentId !== null
          ? this.bodies.get(body.node.parentId)
          : undefined;
      const target =
        body.leaving === "fall"
          ? parent === undefined
            ? { x: body.x.x, y: body.y.x }
            : { x: parent.x.x, y: parent.y.x }
          : body.leaving === "flare"
            ? { x: body.x.x, y: body.y.x }
            : this.targetOf(body.node);
      const alphaTarget = body.leaving === null ? 1 : 0;
      if (instant) {
        body.x = { x: target.x, v: 0 };
        body.y = { x: target.y, v: 0 };
        body.alpha = { x: alphaTarget, v: 0 };
      } else {
        body.x = stepSpring(body.x, target.x, dt);
        body.y = stepSpring(body.y, target.y, dt);
        // A flare fades over about two seconds; everything else at spring pace.
        body.alpha =
          body.leaving === "flare"
            ? { x: Math.max(0, body.alpha.x - dt / 2), v: 0 }
            : stepSpring(body.alpha, alphaTarget, dt);
      }
      if (body.leaving !== null && body.alpha.x < 0.02) {
        this.bodies.delete(id);
        continue;
      }
      if (
        !springAtRest(body.x, target.x) ||
        !springAtRest(body.y, target.y) ||
        Math.abs(body.alpha.x - alphaTarget) > 0.01
      )
        moving = true;
    }
    for (const [id, satellite] of this.satellites) {
      const target = satellite.leaving || !this.bodies.has(satellite.streamId) ? 0 : 1;
      satellite.split = instant ? { x: target, v: 0 } : stepSpring(satellite.split, target, dt);
      if (satellite.leaving && satellite.split.x < 0.02) {
        this.satellites.delete(id);
        continue;
      }
      if (Math.abs(satellite.split.x - target) > 0.005) moving = true;
    }
    this.effects = this.effects.filter((e) => now - e.start < EFFECT_MS[e.effect.kind]);
    if (this.effects.length > 0) moving = true;
    return moving;
  }

  /**
   * True while a session is running, the only thing that turns once springs
   * settle. Needs you is drawn still: its arrival ripple is its motion.
   */
  private turning(): boolean {
    if (this.options.reducedMotion || this.graph === null) return false;
    return this.graph.nodes.some(
      (node) => node.spark || node.satellites.length > 0 || node.reviews.length > 0,
    );
  }

  private center() {
    return { x: this.width / 2, y: this.height / 2 };
  }

  private extent() {
    const pad = this.options.detailed ? 70 : 30;
    const y = Math.max(HUB_RADIUS + 20, this.height / 2 - (this.options.detailed ? 50 : 18));
    // Wider than tall reads as orbits; much wider reads as a smear.
    return { x: Math.max(HUB_RADIUS + 20, Math.min(this.width / 2 - pad, y * 3)), y };
  }

  /** Ring position: the hub's edge plus a fraction of the way out, per axis. */
  private ringPoint(angle: number, radius: number) {
    const c = this.center();
    const e = this.extent();
    const inner = HUB_RADIUS + 10;
    return {
      x: c.x + Math.cos(angle) * (inner + radius * (e.x - inner)),
      y: c.y + Math.sin(angle) * (inner + radius * (e.y - inner)),
    };
  }

  /** True when no stream is drawn within a box around a point. */
  private clearAround(x: number, y: number, halfWidth: number, halfHeight: number): boolean {
    for (const body of this.bodies.values()) {
      const r = this.radiusOf(body.node) + 4;
      if (Math.abs(body.x.x - x) < halfWidth + r && Math.abs(body.y.x - y) < halfHeight + r)
        return false;
    }
    return true;
  }

  private targetOf(node: LiveNode, depth = 0): { x: number; y: number } {
    if (node.tether !== null && depth < 8) {
      const parent = this.graph?.nodes.find((n) => n.id === node.tether);
      if (parent !== undefined) {
        const at = this.targetOf(parent, depth + 1);
        const distance =
          this.radiusOf(parent) + this.radiusOf(node) + (this.options.detailed ? 16 : 11);
        return {
          x: at.x + Math.cos(node.angle) * distance,
          y: at.y + Math.sin(node.angle) * distance,
        };
      }
    }
    return this.ringPoint(node.angle, node.radius);
  }

  private radiusOf(node: LiveNode): number {
    if (node.ring === "idle") return this.options.detailed ? 3 : 2.2;
    return (this.options.detailed ? 8 : 6) * node.size;
  }

  private draw(now: number): void {
    const ctx = this.context;
    const p = this.palette;
    const t = now / 1000;
    const turning = !this.options.reducedMotion;
    ctx.clearRect(0, 0, this.width, this.height);
    const c = this.center();

    // Guides: one faint orbit per readiness ring.
    ctx.lineWidth = 1;
    for (const ring of ["needs_you", "working", "waiting"] as const) {
      const e = this.extent();
      const inner = HUB_RADIUS + 10;
      const r = {
        x: inner + RING_RADIUS[ring] * (e.x - inner),
        y: inner + RING_RADIUS[ring] * (e.y - inner),
      };
      ctx.strokeStyle = withAlpha(p.ring[ring], 0.16);
      ctx.setLineDash(ring === "waiting" ? [2, 5] : []);
      ctx.beginPath();
      ctx.ellipse(c.x, c.y, r.x, r.y, 0, 0, 2 * Math.PI);
      ctx.stroke();
      if (this.options.detailed) {
        ctx.fillStyle = withAlpha(p.ring[ring], 0.7);
        ctx.font = `500 10px ${p.font}`;
        ctx.textAlign = "center";
        // Above the orbit, or below it, wherever no stream sits.
        const spot = [c.y - r.y - 6, c.y + r.y + 12].find((y) => this.clearAround(c.x, y, 44, 14));
        if (spot !== undefined) ctx.fillText(RING_LABEL[ring].toUpperCase(), c.x, spot);
      }
    }
    ctx.setLineDash([]);

    // Edges: what is on you is tied to you, and sub-streams to their parent.
    for (const body of this.bodies.values()) {
      const node = body.node;
      const a = body.alpha.x;
      if (node.ring === "needs_you" && body.leaving === null) {
        ctx.strokeStyle = withAlpha(p.ring.needs_you, 0.28 * a);
        ctx.lineWidth = 1.2;
        ctx.beginPath();
        ctx.moveTo(c.x, c.y);
        ctx.lineTo(body.x.x, body.y.x);
        ctx.stroke();
      }
      if (node.parentId !== null) {
        const parent = this.bodies.get(node.parentId);
        if (parent !== undefined) {
          ctx.strokeStyle = withAlpha(p.muted, (node.tether === null ? 0.16 : 0.32) * a);
          ctx.lineWidth = 1;
          ctx.setLineDash(node.tether === null ? [3, 4] : []);
          ctx.beginPath();
          ctx.moveTo(parent.x.x, parent.y.x);
          ctx.lineTo(body.x.x, body.y.x);
          ctx.stroke();
          ctx.setLineDash([]);
        }
      }
    }

    // Hub: you.
    ctx.fillStyle = p.surface;
    ctx.strokeStyle = p.border;
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.arc(c.x, c.y, HUB_RADIUS, 0, 2 * Math.PI);
    ctx.fill();
    ctx.stroke();
    ctx.fillStyle = p.text;
    ctx.font = `600 10px ${p.font}`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText("You", c.x, c.y + 0.5);

    // Idle dust first, so live work draws over it.
    const ordered = [...this.bodies.values()].sort(
      (a, b) => DRAW_ORDER[a.node.ring] - DRAW_ORDER[b.node.ring],
    );
    this.labels = [];
    for (const body of ordered) this.drawNode(body, t, turning);
    this.placeLabels();

    for (const effect of this.effects) this.drawEffect(effect, now);

    if (this.onTrack !== null) {
      const body = this.hover === null ? undefined : this.bodies.get(this.hover);
      this.onTrack(
        body === undefined || body.leaving !== null
          ? null
          : { x: body.x.x, y: body.y.x, r: this.radiusOf(body.node) },
      );
    }
  }

  private drawNode(body: Body, t: number, turning: boolean): void {
    const ctx = this.context;
    const p = this.palette;
    const node = body.node;
    const a = body.alpha.x;
    if (a <= 0.01) return;
    const x = body.x.x;
    const y = body.y.x;
    const r = this.radiusOf(node);
    const color = p.ring[node.ring];
    const marked = node.id === this.highlight || node.id === this.hover;

    if (node.ring === "idle") {
      ctx.fillStyle = withAlpha(color, (marked ? 0.9 : 0.4) * a);
      ctx.beginPath();
      ctx.arc(x, y, marked ? r + 1.5 : r, 0, 2 * Math.PI);
      ctx.fill();
      if (marked) this.labels.push({ node, x, y, r, a, marked });
      return;
    }

    // Needs you glows, still: it moved once, when it arrived.
    if (node.ring === "needs_you") {
      const halo = ctx.createRadialGradient(x, y, r * 0.6, x, y, r * 3.2);
      halo.addColorStop(0, withAlpha(color, 0.32 * a));
      halo.addColorStop(1, withAlpha(color, 0));
      ctx.fillStyle = halo;
      ctx.beginPath();
      ctx.arc(x, y, r * 3.2, 0, 2 * Math.PI);
      ctx.fill();
    }

    // The body: Delivery filled, Issue a hollow ring.
    ctx.lineWidth = node.kind === "issue" ? 2.2 : 1.5;
    if (node.kind === "issue") {
      ctx.fillStyle = withAlpha(color, 0.12 * a);
      ctx.strokeStyle = withAlpha(color, a);
      ctx.beginPath();
      ctx.arc(x, y, r, 0, 2 * Math.PI);
      ctx.fill();
      ctx.stroke();
    } else {
      ctx.fillStyle = withAlpha(color, (node.ring === "waiting" ? 0.75 : 0.95) * a);
      ctx.beginPath();
      ctx.arc(x, y, r, 0, 2 * Math.PI);
      ctx.fill();
    }

    if (marked) {
      ctx.strokeStyle = withAlpha(p.text, 0.7 * a);
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.arc(x, y, r + 5.5, 0, 2 * Math.PI);
      ctx.stroke();
    }

    // The pull request on the rim: checks fill like a clock.
    if (node.pr !== null) {
      const rim = r + 2.6;
      ctx.lineWidth = 1.6;
      ctx.strokeStyle = withAlpha(p.muted, 0.25 * a);
      ctx.beginPath();
      ctx.arc(x, y, rim, 0, 2 * Math.PI);
      ctx.stroke();
      if (node.pr.progress > 0) {
        ctx.strokeStyle = withAlpha(p.text, 0.75 * a);
        ctx.beginPath();
        ctx.arc(x, y, rim, -Math.PI / 2, -Math.PI / 2 + node.pr.progress * 2 * Math.PI);
        ctx.stroke();
      }
      if (node.pr.checks === "failing") {
        // A notch where the clock stopped.
        const at = -Math.PI / 2 + node.pr.progress * 2 * Math.PI;
        ctx.strokeStyle = withAlpha(p.text, 0.9 * a);
        ctx.beginPath();
        ctx.moveTo(x + Math.cos(at) * (rim - 2.5), y + Math.sin(at) * (rim - 2.5));
        ctx.lineTo(x + Math.cos(at) * (rim + 2.5), y + Math.sin(at) * (rim + 2.5));
        ctx.stroke();
      }
    }

    // One running work session: the node itself turns.
    if (node.spark) {
      const turn = turning ? t * 3.6 : 0;
      ctx.strokeStyle = withAlpha(p.surface, 0.95 * a);
      ctx.lineWidth = Math.max(1.4, r * 0.28);
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.arc(x, y, r * 0.5, turn, turn + 1.9);
      ctx.stroke();
      ctx.lineCap = "butt";
    }

    // Two or more: each session splits off and orbits.
    for (const satellite of this.satellites.values()) {
      if (satellite.streamId !== node.id) continue;
      const split = Math.max(0, satellite.split.x);
      const orbit = r + 7 + 4 * split;
      const angle = satellite.angle + (turning ? t * 1.3 : 0);
      const sx = x + Math.cos(angle) * orbit * split;
      const sy = y + Math.sin(angle) * orbit * split;
      ctx.strokeStyle = withAlpha(color, 0.45 * a * split);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x, y);
      ctx.lineTo(sx, sy);
      ctx.stroke();
      ctx.fillStyle = withAlpha(color, a);
      ctx.beginPath();
      ctx.arc(sx, sy, 2.2 + 1.2 * split, 0, 2 * Math.PI);
      ctx.fill();
      ctx.strokeStyle = withAlpha(p.surface, a);
      ctx.lineWidth = 1;
      ctx.stroke();
    }

    // Agent reviews: marks travelling the rim.
    node.reviews.forEach((review, i) => {
      const angle =
        angleOf(review) + (turning ? -t * 2.2 : 0) + (i * 2 * Math.PI) / node.reviews.length;
      const rim = r + (node.pr === null ? 3 : 6);
      ctx.strokeStyle = withAlpha(p.text, 0.85 * a);
      ctx.lineWidth = 2;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.arc(x, y, rim, angle, angle + 0.7);
      ctx.stroke();
      ctx.lineCap = "butt";
    });

    // People asked to review: initials on the rim, in the full view.
    if (this.options.detailed && node.reviewers.length > 0) {
      ctx.font = `600 8px ${p.font}`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      node.reviewers.slice(0, 3).forEach((reviewer, i) => {
        const angle = -Math.PI / 4 + i * 0.6;
        const rx = x + Math.cos(angle) * (r + 12);
        const ry = y + Math.sin(angle) * (r + 12);
        ctx.fillStyle = withAlpha(p.surface, a);
        ctx.strokeStyle = withAlpha(p.border, a);
        ctx.beginPath();
        ctx.arc(rx, ry, 6.5, 0, 2 * Math.PI);
        ctx.fill();
        ctx.stroke();
        ctx.fillStyle = withAlpha(p.muted, a);
        ctx.fillText(reviewer, rx, ry + 0.5);
      });
    }

    if (this.options.detailed || node.ring === "needs_you" || marked)
      this.labels.push({ node, x, y, r, a, marked });
  }

  /** Labels in priority order: the marked stream, Needs you, then the rest; none overlap. */
  private placeLabels(): void {
    const placed: { left: number; top: number; right: number; bottom: number }[] = [];
    // Live streams are obstacles too; their own label starts at their edge.
    for (const body of this.bodies.values()) {
      if (body.node.ring === "idle" || body.leaving !== null) continue;
      const r = this.radiusOf(body.node) + 3;
      placed.push({
        left: body.x.x - r,
        right: body.x.x + r,
        top: body.y.x - r,
        bottom: body.y.x + r,
      });
    }
    const sorted = [...this.labels].sort((a, b) => labelRank(b) - labelRank(a));
    for (const label of sorted) {
      const box = this.drawLabel(label, placed);
      if (box !== null) placed.push(box);
    }
  }

  private drawLabel(
    { node, x, y, r, a, marked }: Label,
    placed: readonly { left: number; top: number; right: number; bottom: number }[],
  ): { left: number; top: number; right: number; bottom: number } | null {
    const ctx = this.context;
    const right = x >= this.width / 2;
    const title = node.title.length > 30 ? `${node.title.slice(0, 29)}…` : node.title;
    ctx.font = `${node.ring === "needs_you" ? 600 : 500} 11px ${this.palette.font}`;
    ctx.textAlign = right ? "left" : "right";
    ctx.textBaseline = "middle";
    const offset = r + (node.pr === null ? 7 : 10);
    const lx = right ? x + offset : x - offset;
    const width = ctx.measureText(title).width;
    const box = {
      left: right ? lx - 2 : lx - width - 2,
      right: right ? lx + width + 2 : lx + 2,
      top: y - 8,
      bottom: y + 8,
    };
    if (
      !marked &&
      placed.some(
        (other) =>
          box.left < other.right &&
          box.right > other.left &&
          box.top < other.bottom &&
          box.bottom > other.top,
      )
    )
      return null;
    // A halo in the page's color keeps text legible over edges.
    ctx.lineWidth = 3;
    ctx.strokeStyle = withAlpha(this.palette.surface, 0.9 * a);
    ctx.strokeText(title, lx, y);
    ctx.fillStyle = withAlpha(
      node.ring === "needs_you" ? this.palette.text : this.palette.muted,
      a,
    );
    ctx.fillText(title, lx, y);
    return box;
  }

  private drawEffect(effect: Effect, now: number): void {
    const ctx = this.context;
    const p = this.palette;
    const body = this.bodies.get(effect.effect.id);
    const x = body?.x.x ?? effect.x;
    const y = body?.y.x ?? effect.y;
    const r = body === undefined ? 6 : this.radiusOf(body.node);
    const k = Math.min(1, (now - effect.start) / EFFECT_MS[effect.effect.kind]);
    const ease = 1 - (1 - k) ** 3;
    switch (effect.effect.kind) {
      case "ripple": {
        ctx.strokeStyle = withAlpha(p.ring.needs_you, 0.7 * (1 - k));
        ctx.lineWidth = 2 * (1 - k) + 0.5;
        ctx.beginPath();
        ctx.arc(x, y, r + ease * 34, 0, 2 * Math.PI);
        ctx.stroke();
        // One bead runs the edge to you, saying where it now waits.
        const c = this.center();
        ctx.fillStyle = withAlpha(p.ring.needs_you, 0.9 * Math.sin(Math.PI * k));
        ctx.beginPath();
        ctx.arc(x + (c.x - x) * ease, y + (c.y - y) * ease, 2.2, 0, 2 * Math.PI);
        ctx.fill();
        break;
      }
      case "checks": {
        const color = effect.effect.result === "pass" ? p.pass : p.fail;
        if (effect.effect.result === "pass") {
          const glow = ctx.createRadialGradient(x, y, r, x, y, r + 18 * ease + 4);
          glow.addColorStop(0, withAlpha(color, 0.55 * (1 - k)));
          glow.addColorStop(1, withAlpha(color, 0));
          ctx.fillStyle = glow;
          ctx.beginPath();
          ctx.arc(x, y, r + 18 * ease + 4, 0, 2 * Math.PI);
          ctx.fill();
        } else {
          // A crack: short jagged strokes out from the rim.
          ctx.strokeStyle = withAlpha(color, 1 - k);
          ctx.lineWidth = 1.5;
          for (let i = 0; i < 5; i++) {
            const angle = angleOf(`${effect.effect.id}${String(i)}`);
            const reach = r + 3 + 10 * ease;
            ctx.beginPath();
            ctx.moveTo(x + Math.cos(angle) * r, y + Math.sin(angle) * r);
            ctx.lineTo(
              x + Math.cos(angle + 0.25) * (r + reach) * 0.55,
              y + Math.sin(angle + 0.25) * (r + reach) * 0.55,
            );
            ctx.lineTo(x + Math.cos(angle) * reach, y + Math.sin(angle) * reach);
            ctx.stroke();
          }
        }
        break;
      }
      case "review": {
        // The review lands: a pulse from the rim into the node.
        const from = r + 14;
        const at = from - (from - r * 0.3) * ease;
        ctx.strokeStyle = withAlpha(p.text, 0.8 * (1 - k * 0.6));
        ctx.lineWidth = 1.5;
        ctx.beginPath();
        ctx.arc(x, y, Math.max(0.5, at), 0, 2 * Math.PI);
        ctx.stroke();
        break;
      }
      case "flare": {
        const flare = ctx.createRadialGradient(x, y, 0, x, y, r + 30 * ease);
        flare.addColorStop(0, withAlpha(p.pass, 0.7 * (1 - k)));
        flare.addColorStop(1, withAlpha(p.pass, 0));
        ctx.fillStyle = flare;
        ctx.beginPath();
        ctx.arc(x, y, r + 30 * ease, 0, 2 * Math.PI);
        ctx.fill();
        break;
      }
    }
  }
}

interface Label {
  node: LiveNode;
  x: number;
  y: number;
  r: number;
  a: number;
  marked: boolean;
}

function labelRank(label: Label): number {
  return label.marked ? 10 : 3 - DRAW_ORDER_RANK[label.node.ring];
}

const DRAW_ORDER_RANK: Record<InboxGroup, number> = {
  needs_you: 0,
  working: 1,
  waiting: 2,
  idle: 3,
};

export const RING_LABEL: Record<InboxGroup, string> = {
  needs_you: "Needs you",
  working: "Working",
  waiting: "Waiting",
  idle: "Idle",
};

const DRAW_ORDER: Record<InboxGroup, number> = { idle: 0, waiting: 1, working: 2, needs_you: 3 };

/** A CSS hex or rgb() color with an alpha, for canvas strokes and fills. */
export function withAlpha(color: string, alpha: number): string {
  const a = Math.max(0, Math.min(1, alpha));
  const hex = /^#([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(color.trim());
  if (hex?.[1] !== undefined) {
    const digits =
      hex[1].length === 3
        ? hex[1]
            .split("")
            .map((d) => d + d)
            .join("")
        : hex[1];
    const n = Number.parseInt(digits, 16);
    return `rgb(${String((n >> 16) & 255)} ${String((n >> 8) & 255)} ${String(n & 255)} / ${a.toFixed(3)})`;
  }
  const rgb = /^rgba?\(([^)]+)\)$/.exec(color.trim());
  if (rgb?.[1] !== undefined) {
    const parts = rgb[1]
      .split(/[\s,/]+/)
      .filter(Boolean)
      .slice(0, 3);
    return `rgb(${parts.join(" ")} / ${a.toFixed(3)})`;
  }
  return color;
}
