/**
 * Happening now's pointer gestures: a click on a stream selects it, and a
 * drag on empty space spins the whole system around you. A drag that starts
 * on a stream does neither, so a slip never opens one.
 */

/** How far a press may wander and still count as a click, in CSS pixels. */
export const DRAG_SLOP = 4;

interface Point {
  x: number;
  y: number;
}

export type Gesture =
  | { kind: "idle" }
  /** Down, not yet moved past the slop; `orb` is the stream under it, if any. */
  | { kind: "press"; orb: string | null; at: Point; angle: number }
  /** Spinning: `angle` is the pointer's last angle around you. */
  | { kind: "spin"; angle: number }
  /** A drag that began on a stream: it ends doing nothing. */
  | { kind: "slip" };

/** The pointer's angle around you, on rings `rx` wide and `ry` tall. */
export function pointerAngle(dx: number, dy: number, rx: number, ry: number): number {
  return Math.atan2(dy / ry, dx / rx);
}

/** The signed turn from one angle to another, the short way round. */
export function angleDelta(from: number, to: number): number {
  const turn = (((to - from) % (2 * Math.PI)) + 3 * Math.PI) % (2 * Math.PI);
  return turn - Math.PI;
}

export function pressGesture(orb: string | null, at: Point, angle: number): Gesture {
  return { kind: "press", orb, at, angle };
}

/** A pointer move: how far to turn the system, and the gesture after it. */
export function moveGesture(
  gesture: Gesture,
  at: Point,
  angle: number,
): { gesture: Gesture; rotate: number } {
  switch (gesture.kind) {
    case "idle":
    case "slip":
      return { gesture, rotate: 0 };
    case "press":
      if (Math.hypot(at.x - gesture.at.x, at.y - gesture.at.y) <= DRAG_SLOP)
        return { gesture, rotate: 0 };
      if (gesture.orb !== null) return { gesture: { kind: "slip" }, rotate: 0 };
      // Measured from the press, so the slop isn't lost.
      return { gesture: { kind: "spin", angle }, rotate: angleDelta(gesture.angle, angle) };
    case "spin":
      return { gesture: { kind: "spin", angle }, rotate: angleDelta(gesture.angle, angle) };
  }
}

/** The pointer is up: the stream a click picked, and whether it was a drag. */
export function releaseGesture(gesture: Gesture): { select: string | null; dragged: boolean } {
  switch (gesture.kind) {
    case "idle":
      return { select: null, dragged: false };
    case "press":
      return { select: gesture.orb, dragged: false };
    case "spin":
    case "slip":
      return { select: null, dragged: true };
  }
}
