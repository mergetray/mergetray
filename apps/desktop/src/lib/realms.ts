/**
 * Type checks that work for any of the app's windows. An undocked panel
 * window runs this window's code, but its nodes and events belong to its
 * own window, so `instanceof Node` or `instanceof PointerEvent` is false there.
 */

export function isNode(value: unknown): value is Node {
  return (
    typeof value === "object" &&
    value !== null &&
    "nodeType" in value &&
    typeof value.nodeType === "number" &&
    "ownerDocument" in value
  );
}

export function isPointerEvent(event: Event): event is PointerEvent {
  return "pointerId" in event && typeof event.pointerId === "number";
}

/**
 * The window `node` is in, for anything tied to a window's drawing: frames
 * (`requestAnimationFrame`) and `ResizeObserver` or `IntersectionObserver`.
 * The main window's own don't see, or stop for, an undocked panel's window.
 */
export function windowOf(node: Node): Window & typeof globalThis {
  return node.ownerDocument?.defaultView ?? window;
}
