/** Turns a solid described by a distance function into a smooth mesh (naive surface nets). */
import { BufferGeometry, Color, Float32BufferAttribute, MathUtils, Vector3 } from "three";

/** Distance to the surface: negative inside. */
export type Solid = (x: number, y: number, z: number) => number;

type Axis = 0 | 1 | 2;
const AXES: readonly Axis[] = [0, 1, 2];

/**
 * Meshes `solid` inside the box from `min` to `max` on a grid `step` apart.
 * `soften` rounds off creases, as a thumb would. Crevices are tinted toward
 * `shade`, judged by how close `surroundings` crowds the surface.
 */
export function sculpt({
  solid,
  surroundings,
  min,
  max,
  step,
  soften,
  shade,
}: {
  solid: Solid;
  surroundings: Solid;
  min: Vector3;
  max: Vector3;
  step: number;
  soften: number;
  shade: Color;
}) {
  const size = AXES.map((a) => Math.ceil((max.getComponent(a) - min.getComponent(a)) / step) + 1);
  const [nx = 0, ny = 0, nz = 0] = size;
  const stride = [1, nx, nx * ny] as const;
  const id = (i: number, j: number, k: number) => i + j * nx + k * nx * ny;

  let field = new Float32Array(nx * ny * nz);
  for (let k = 0; k < nz; k += 1)
    for (let j = 0; j < ny; j += 1)
      for (let i = 0; i < nx;) {
        const distance = solid(min.x + i * step, min.y + j * step, min.z + k * step);
        // Nothing can be nearer than the distance, so skip ahead, stopping short of the surface.
        const skip = Math.max(1, Math.floor(Math.abs(distance) / step) - 4);
        for (const end = Math.min(nx, i + skip); i < end; i += 1) field[id(i, j, k)] = distance;
      }
  for (let pass = 0; pass < soften; pass += 1) {
    for (const axis of AXES) {
      const d = stride[axis];
      const from = field;
      field = from.map((value, n) => {
        const c = Math.floor(n / d) % (size[axis] ?? 1);
        if (c === 0 || c === (size[axis] ?? 1) - 1) return value;
        return ((from[n - d] ?? 0) + 2 * value + (from[n + d] ?? 0)) / 4;
      });
    }
  }
  const value = (n: number) => field[n] ?? 0;

  const sample = (p: Vector3) => {
    const g = AXES.map((a) =>
      MathUtils.clamp((p.getComponent(a) - min.getComponent(a)) / step, 0, (size[a] ?? 2) - 1.001),
    );
    const [gx = 0, gy = 0, gz = 0] = g;
    const [i, j, k] = [Math.floor(gx), Math.floor(gy), Math.floor(gz)];
    const [u, v, w] = [gx - i, gy - j, gz - k];
    const n = id(i, j, k);
    const row = (m: number) => MathUtils.lerp(value(m), value(m + 1), u);
    const slab = (m: number) => MathUtils.lerp(row(m), row(m + nx), v);
    return MathUtils.lerp(slab(n), slab(n + nx * ny), w);
  };
  const slope = (p: Vector3) => {
    const probe = new Vector3();
    const along = (a: Axis) => {
      const reach = step * 0.75;
      probe.copy(p).setComponent(a, p.getComponent(a) + reach);
      const ahead = sample(probe);
      probe.setComponent(a, p.getComponent(a) - reach);
      return (ahead - sample(probe)) / (2 * reach);
    };
    return new Vector3(along(0), along(1), along(2));
  };

  const positions: number[] = [];
  const normals: number[] = [];
  const colors: number[] = [];
  const vertexOf = new Int32Array(nx * ny * nz).fill(-1);
  const white = new Color(1, 1, 1);
  const tint = new Color();

  const addVertex = (cell: number, at: Vector3) => {
    const gradient = slope(at);
    at.addScaledVector(gradient, -sample(at) / Math.max(0.1, gradient.lengthSq()));
    const normal = slope(at).normalize();
    let open = 0;
    for (const reach of [0.05, 0.1, 0.18]) {
      const clear = surroundings(
        at.x + normal.x * reach,
        at.y + normal.y * reach,
        at.z + normal.z * reach,
      );
      open += MathUtils.clamp(clear / reach, 0, 1) / 3;
    }
    tint.copy(shade).lerp(white, MathUtils.smoothstep(open, 0.15, 0.95));
    vertexOf[cell] = positions.length / 3;
    positions.push(at.x, at.y, at.z);
    normals.push(normal.x, normal.y, normal.z);
    colors.push(tint.r, tint.g, tint.b);
  };

  for (let k = 0; k < nz - 1; k += 1) {
    for (let j = 0; j < ny - 1; j += 1) {
      for (let i = 0; i < nx - 1; i += 1) {
        const n0 = id(i, j, k);
        const inside = value(n0) < 0;
        let mixed = false;
        for (let corner = 1; corner < 8 && !mixed; corner += 1)
          mixed =
            value(n0 + (corner & 1) + ((corner >> 1) & 1) * nx + (corner >> 2) * nx * ny) < 0 !==
            inside;
        if (!mixed) continue;
        const sum = new Vector3();
        let crossings = 0;
        for (const axis of AXES) {
          const b = (axis + 1) % 3;
          const c = (axis + 2) % 3;
          for (let corner = 0; corner < 4; corner += 1) {
            const offset = [0, 0, 0];
            offset[b] = corner & 1;
            offset[c] = corner >> 1;
            const [oi = 0, oj = 0, ok = 0] = offset;
            const n = id(i + oi, j + oj, k + ok);
            const from = value(n);
            const to = value(n + stride[axis]);
            if (from < 0 === to < 0) continue;
            offset[axis] = from / (from - to);
            const [px = 0, py = 0, pz = 0] = offset;
            sum.add(new Vector3(px, py, pz));
            crossings += 1;
          }
        }
        sum
          .divideScalar(crossings)
          .add(new Vector3(i, j, k))
          .multiplyScalar(step)
          .add(min);
        addVertex(n0, sum);
      }
    }
  }

  const index: number[] = [];
  for (let n = 0; n < field.length; n += 1) {
    for (const axis of AXES) {
      const inside = value(n) < 0;
      if (inside === value(n + stride[axis]) < 0) continue;
      const b = stride[axis === 2 ? 0 : axis === 1 ? 2 : 1];
      const c = stride[axis === 2 ? 1 : axis === 1 ? 0 : 2];
      const quad = [n - b - c, n - c, n, n - b].map((cell) => vertexOf[cell] ?? -1);
      const [p = -1, q = -1, r = -1, s = -1] = quad;
      if (Math.min(p, q, r, s) < 0) continue;
      if (inside) index.push(p, q, r, p, r, s);
      else index.push(p, r, q, p, s, r);
    }
  }

  const geometry = new BufferGeometry();
  geometry.setAttribute("position", new Float32BufferAttribute(positions, 3));
  geometry.setAttribute("normal", new Float32BufferAttribute(normals, 3));
  geometry.setAttribute("color", new Float32BufferAttribute(colors, 3));
  geometry.setIndex(index);
  return geometry;
}
